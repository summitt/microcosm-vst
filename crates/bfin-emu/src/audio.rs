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
    Ok(process_block_checked(m, input)?.unwrap_or([[0; 2]; FRAMES]))
}

/// [`process_block`], but `None` when the callback did not produce the block (muted or audio
/// disabled, step 5), where [`process_block`] returns silence.
pub fn process_block_checked(
    m: &mut Machine,
    input: &[[i32; 2]; FRAMES],
) -> Result<Option<[[i32; 2]; FRAMES]>, EmuError> {
    let block = begin_block(m, input)?;
    finish_block_checked(m, block)
}

/// Audio object the callback runs on (FUN_11a02f48's `param_1`).
const AUDIO_OBJ: u32 = 0x0800_4780;
/// Gain ramps the callback's gain update FUN_11a027f0 advances once per block, as (current,
/// target) offsets in the audio object: obj+0x170 -> +0x174 and obj+0x17C -> +0x180 (the two
/// gains a preset load fades to 0 and back up: FUN_080D7058 / FUN_080DD626 via FUN_11a01aa4 /
/// FUN_11a01a90), and the wet gain obj+0x18C -> +0x190.
const OBJ_RAMPS: [(u32, u32); 3] = [(0x170, 0x174), (0x17C, 0x180), (0x18C, 0x190)];
/// Dry gain (current obj+0x1D8): while engaged (obj+0x10F5 == 1) it ramps to the Mix target
/// obj+0x21C; otherwise it ramps to unity, unless held in true bypass (obj+0x1100 == 1).
const DRY_GAIN: u32 = 0x1D8;
const DRY_TARGET: u32 = 0x21C;
const ENGAGED: u32 = 0x10F5;
const DRY_HELD: u32 = 0x1100;
/// Granular engine object (0x08006450): output gain current +0x120 -> target +0x124
/// (FUN_080ba72c; FUN_080b79b0 sets the target when a preset load starts and ends).
const ENGINE_OBJ: u32 = 0x0800_6450;
const ENGINE_RAMP: (u32, u32) = (0x120, 0x124);

/// Whether every gain ramp of the audio path has reached its target: the dry and wet gains, the
/// two preset-load fade gains and the engine's output gain (see the constants above). After the
/// power-up preset load (or any load) completes, the output reaches its steady level only once
/// this holds. Re/findings/audio-io.md §5 and midi-input.md §2.
pub fn gains_settled(m: &Machine) -> Result<bool, EmuError> {
    let at = |obj: u32, (cur, target): (u32, u32)| -> Result<bool, EmuError> {
        Ok(m.try_read_u32(obj + cur)? == m.try_read_u32(obj + target)?)
    };
    for r in OBJ_RAMPS {
        if !at(AUDIO_OBJ, r)? {
            return Ok(false);
        }
    }
    if !at(ENGINE_OBJ, ENGINE_RAMP)? {
        return Ok(false);
    }
    let dry = m.try_read_u32(AUDIO_OBJ + DRY_GAIN)? as i32;
    let dry_settled = if m.try_read_bytes(AUDIO_OBJ + ENGAGED, 1)?[0] == 1 {
        dry == m.try_read_u32(AUDIO_OBJ + DRY_TARGET)? as i32
    } else {
        dry == i32::MAX || m.try_read_u32(AUDIO_OBJ + DRY_HELD)? == 1
    };
    Ok(dry_settled)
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
    Ok(finish_block_checked(m, block)?.unwrap_or([[0; 2]; FRAMES]))
}

/// [`finish_block`], but `None` when the callback did not produce the block.
pub fn finish_block_checked(
    m: &mut Machine,
    block: Block,
) -> Result<Option<[[i32; 2]; FRAMES]>, EmuError> {
    finish_block_observed(m, block, &[], &mut |_, _| {})
}

/// [`finish_block_checked`], calling `at(machine, pc)` whenever the block's timer tick reaches
/// one of `stops` (see [`boot::timer_tick_observed`]).
pub fn finish_block_observed(
    m: &mut Machine,
    block: Block,
    stops: &[u32],
    at: &mut dyn FnMut(&mut Machine, u32),
) -> Result<Option<[[i32; 2]; FRAMES]>, EmuError> {
    if block.at_callback {
        m.run_until(AUDIO_TASK_LOOP, BLOCK_BUDGET)?;
    }
    let idx = block.idx;
    if m.try_read_u32(SAMPLE_CLOCK)? % boot::TICK_SAMPLES == 0 {
        boot::timer_tick_observed(m, stops, at)?;
    }
    let mut out = [[0; 2]; FRAMES];
    if m.try_read_bytes(RING_INDEX, 1)?[0] != (idx + 1) % SLOTS {
        return Ok(None);
    }
    let bytes = m.try_read_bytes(slot((idx + SLOTS - 1) % SLOTS), SLOT_BYTES as usize)?;
    for (s, w) in out.iter_mut().flatten().zip(bytes.chunks(4)) {
        *s = i32::from_le_bytes(w.try_into().unwrap()) << CODEC_SHIFT;
    }
    Ok(Some(out))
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
