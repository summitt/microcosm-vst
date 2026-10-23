//! One 16-frame audio block through the firmware: the block the SPORT DMA interrupts hand to the
//! `Audio_Process` task, processed by the firmware's own task loop and audio callback.
//! Discovery and evidence: `re/findings/audio-io.md`.
//!
//! Hardware path (BF70x SPORT0, 24-bit words, 16 stereo frames per DMA buffer):
//! - RX interrupt (FUN_11a05a10, event 0x40) copies the received buffer into slot `b868` of the
//!   16-slot ring at 0x11800590 (0x80 bytes per slot, L/R interleaved `i32`) and gives the
//!   semaphore at 0x080120E4;
//! - TX interrupt (same function, event 0x80) copies ring slot `b868 + 2` out and advances the
//!   sample clock 0x11B00968 by 16;
//! - the `Audio_Process` task (FUN_080e0a74) takes the semaphore, runs the one-time audio init
//!   (FUN_11a021f2) on its first pass, then calls the callback 0x11A03D20 -> FUN_11a02f48, which
//!   reads ring slot `idx` (byte 0x11902B80), writes its output to slot `idx - 1` and advances
//!   `idx`.
//!
//! [`process_block`] keeps the firmware's processing exactly and replaces only the DMA copies:
//! the input goes straight into slot `idx` and the output is read back from slot `idx - 1` after
//! the task iteration, so a block's output belongs to that block's input (no ring latency; the
//! hardware adds a fixed delay, see audio-io.md). The sample clock is advanced as the TX
//! interrupt does.

use crate::boot;
use crate::error::EmuError;
use crate::machine::Machine;
use crate::reg::Reg;

/// Frames per block (one DMA buffer).
pub const FRAMES: usize = 16;

/// Instruction budget for one task iteration (a block costs ~26 000 instructions, audio-io.md).
pub const BLOCK_BUDGET: u64 = 2_000_000;

/// Sample ring shared by the DMA interrupts and the callback: 16 slots of 16 L/R `i32` frames.
const RING: u32 = 0x1180_0590;
const SLOT_BYTES: u32 = 0x80;
const SLOTS: u8 = 16;
/// Ring slot the callback reads next (it writes slot `idx - 1` and increments `idx`).
const RING_INDEX: u32 = 0x1190_2B80;
/// Set by the callback while the output is muted (FUN_11a04f6e): the DMA interrupts then stop
/// copying between the ring and the DMA buffers.
const RING_COPY_OFF: u32 = 0x1190_2FE4;
/// Sample clock: +16 per TX interrupt, reset to 0 with a flag once it passes 30 min at 48 kHz.
const SAMPLE_CLOCK: u32 = 0x11B0_0968;
const SAMPLE_CLOCK_WRAP: u32 = 86_400_000;
const SAMPLE_CLOCK_WRAPPED: u32 = 0x1190_2FF8;

/// `Audio_Process` task function and its loop top (`R0 = [P3]` before `xQueueSemaphoreTake`).
const AUDIO_TASK: u32 = 0x080E_0A74;
const AUDIO_TASK_LOOP: u32 = 0x080E_0A92;
/// Prologue of the task function (LINK and loading P3/P4/P5/R7) runs in a few instructions.
const PROLOGUE_BUDGET: u64 = 100;
/// Initial frame pxPortInitialiseStack builds below the task's stack top (left intact).
const TASK_FRAME: u32 = 0xC0;

/// Codec words are 24-bit samples, right-justified and sign-extended in an `i32`
/// (FS = 2^23); the interface is 1.31 (FS = 2^31).
const CODEC_SHIFT: u32 = 8;

/// Runs one block: `input` (1.31 L/R frames) in, the firmware's output (1.31 L/R frames) out.
///
/// Per block, in the order the hardware produces it:
/// 1. TX interrupt bookkeeping: sample clock += 16 (reset to 0 and flag 0x11902FF8 set when it
///    passes 86 400 000);
/// 2. RX: unless the firmware disabled the ring copies (muted), the input, converted to codec
///    words (`x >> 8`), is written to ring slot `idx`;
/// 3. one iteration of the `Audio_Process` task loop, from the task entry on its own stack: the
///    semaphore take (hooked by [`crate::boot`]), the one-time init on the first block, and the
///    callback when the audio-enable byte 0x11901940 is 1;
/// 4. if the callback produced a block (it advanced `idx`), slot `idx - 1` holds it and is
///    returned as `word << 8` (the SPORT sends the low 24 bits of each word); otherwise (muted or
///    audio disabled) the output is silence.
pub fn process_block(
    m: &mut Machine,
    input: &[[i32; 2]; FRAMES],
) -> Result<[[i32; 2]; FRAMES], EmuError> {
    advance_sample_clock(m)?;
    let idx = m.try_read_bytes(RING_INDEX, 1)?[0] % SLOTS;
    if m.try_read_bytes(RING_COPY_OFF, 1)?[0] == 0 {
        let words: Vec<u8> = input
            .iter()
            .flatten()
            .flat_map(|&x| (x >> CODEC_SHIFT).to_le_bytes())
            .collect();
        m.try_write_bytes(slot(idx), &words)?;
    }
    run_audio_task_iteration(m)?;
    let mut out = [[0; 2]; FRAMES];
    if m.try_read_bytes(RING_INDEX, 1)?[0] != (idx + 1) % SLOTS {
        return Ok(out);
    }
    let bytes = m.try_read_bytes(slot((idx + SLOTS - 1) % SLOTS), SLOT_BYTES as usize)?;
    for (s, w) in out.iter_mut().flatten().zip(bytes.chunks(4)) {
        *s = i32::from_le_bytes(w.try_into().unwrap()) << CODEC_SHIFT;
    }
    Ok(out)
}

fn slot(i: u8) -> u32 {
    RING + SLOT_BYTES * i as u32
}

/// The TX half of FUN_11a05a10 (event 0x80): `clock += 16; if (clock > 86400000) { flag = 1;
/// clock = 0; }`.
fn advance_sample_clock(m: &mut Machine) -> Result<(), EmuError> {
    let mut clock = m.try_read_u32(SAMPLE_CLOCK)?.wrapping_add(FRAMES as u32);
    if clock > SAMPLE_CLOCK_WRAP {
        m.try_write_bytes(SAMPLE_CLOCK_WRAPPED, &[1])?;
        clock = 0;
    }
    m.try_write_u32(SAMPLE_CLOCK, clock)
}

/// Runs the `Audio_Process` task function from its entry on its own stack (below the initial
/// frame, so [`boot::tasks`] keeps working) through its prologue to the loop top, then one loop
/// iteration back to the loop top.
fn run_audio_task_iteration(m: &mut Machine) -> Result<(), EmuError> {
    let stack_top = boot::tasks(m)?
        .into_iter()
        .find(|t| t.entry == AUDIO_TASK)
        .map(|t| t.stack_top)
        .ok_or_else(|| EmuError::Firmware {
            pc: AUDIO_TASK,
            msg: "Audio_Process task not created (machine not booted?)".into(),
        })?;
    m.set_reg(Reg::SP, stack_top - TASK_FRAME);
    m.set_reg(Reg::FP, 0);
    m.set_pc(AUDIO_TASK);
    m.run_until(AUDIO_TASK_LOOP, PROLOGUE_BUDGET)?;
    m.step()?; // leave the loop top so that run_until stops at the next arrival
    m.run_until(AUDIO_TASK_LOOP, BLOCK_BUDGET)
}
