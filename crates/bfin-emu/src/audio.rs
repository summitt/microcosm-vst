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

/// Frames per block (one DMA buffer).
pub const FRAMES: usize = 16;

/// Instruction budget for one task iteration (a block costs ~26 000 instructions, audio-io.md);
/// [`begin_block`] and [`finish_block`] each get this budget.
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
/// 4. the 1 ms RTOS timer tick ([`boot::timer_tick`], the control layer: preset loads, step
///    clock) when the sample clock reaches a multiple of [`boot::TICK_SAMPLES`] (every third
///    block);
/// 5. if the callback produced a block (it advanced `idx`), slot `idx - 1` holds it and is
///    returned as `word << 8` (the SPORT sends the low 24 bits of each word); otherwise (muted or
///    audio disabled) the output is silence.
pub fn process_block(
    m: &mut Machine,
    input: &[[i32; 2]; FRAMES],
) -> Result<[[i32; 2]; FRAMES], EmuError> {
    let block = begin_block(m, input)?;
    finish_block(m, block)
}

/// Audio callback the `Audio_Process` task calls once per block (it calls FUN_11a02f48 on the
/// audio object 0x08004780).
pub const CALLBACK: u32 = 0x11A0_3D20;

/// A block started by [`begin_block`] and not yet finished.
#[derive(Debug)]
#[must_use = "a started block must be finished with finish_block"]
pub struct Block {
    /// Ring slot the input went to (`idx` before the callback).
    idx: u8,
    /// Whether the task stopped at the [`CALLBACK`] entry (otherwise it is back at its loop top
    /// without calling it: audio disabled).
    at_callback: bool,
}

impl Block {
    /// Whether execution is stopped at the entry of [`CALLBACK`] (PC = `CALLBACK`, RETS = its
    /// return address in the task). The machine may be inspected or snapshotted there, and the
    /// callback may be run to its return before [`finish_block`] continues the task.
    pub fn at_callback(&self) -> bool {
        self.at_callback
    }
}

/// The first half of [`process_block`]: steps 1 and 2, then step 3 up to the entry of the
/// callback (or the end of the task iteration if the task does not call it).
pub fn begin_block(m: &mut Machine, input: &[[i32; 2]; FRAMES]) -> Result<Block, EmuError> {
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
    boot::start_task_iteration(m, AUDIO_TASK, AUDIO_TASK_LOOP)?;
    let stop = m.run_until_any(&[CALLBACK, AUDIO_TASK_LOOP], BLOCK_BUDGET)?;
    Ok(Block {
        idx,
        at_callback: stop == CALLBACK,
    })
}

/// The second half of [`process_block`]: the rest of step 3 (from wherever the callback has got
/// to, e.g. its entry or its return address), then steps 4 and 5.
pub fn finish_block(m: &mut Machine, block: Block) -> Result<[[i32; 2]; FRAMES], EmuError> {
    if block.at_callback {
        m.run_until(AUDIO_TASK_LOOP, BLOCK_BUDGET)?;
    }
    let idx = block.idx;
    if m.try_read_u32(SAMPLE_CLOCK)? % boot::TICK_SAMPLES == 0 {
        boot::timer_tick(m)?;
    }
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
