//! Feeding MIDI to the firmware. Discovery and evidence: `re/findings/midi-input.md`.
//!
//! Hardware path (UART0 at 31 250 baud):
//! - the UART RX interrupt FUN_080e144e finds the byte the UART driver wrote at
//!   `RX_RING[wr]` (1024-byte ring at 0x080F0030, `wr` = 0x11901A60); unless it is 0xFE (active
//!   sensing, dropped there) it counts it (0x11901A58), stamps it with the sample clock
//!   (`RX_STAMPS[wr]`, 0x080F0430), advances `wr` and gives the semaphore 0x080120DC; it then
//!   re-arms a one-byte UART read into the new `RX_RING[wr]`;
//! - the `UART_RX_H` task FUN_080f0000 takes that semaphore once per byte, counts the wake-up
//!   (0x08012138) and calls the byte parser FUN_080e15fc, which consumes `RX_RING[rd]`
//!   (`rd` = 0x118031B0) with running status and, for a complete channel message, calls
//!   FUN_080e111a -> FUN_080d5a7e (current mode's MIDI slot) -> FUN_080DE076 for CC and PC.
//!
//! [`send`] replaces only the UART hardware and the interrupt: per byte it does what the
//! interrupt does (minus the semaphore give, which the hooked take does not need) and runs one
//! iteration of the firmware's own `UART_RX_H` task loop. [`cc`] is a convenience on top of
//! [`send`].

use crate::boot;
use crate::{EmuError, Machine};

/// Receive ring written by the UART driver (one byte per transfer) and its per-byte sample-clock
/// stamps (the parser uses them for MIDI clock).
const RX_RING: u32 = 0x080F_0030;
const RX_STAMPS: u32 = 0x080F_0430;
const RX_RING_LEN: u32 = 0x400;
/// Ring write index (the interrupt's) and received-byte count.
const RX_WRITE: u32 = 0x1190_1A60;
const RX_COUNT: u32 = 0x1190_1A58;
/// Byte the interrupt ignores (MIDI active sensing; also what the parser skips).
const ACTIVE_SENSING: u8 = 0xFE;
/// Sample clock (0x11B00968, advanced 16 per audio block).
const SAMPLE_CLOCK: u32 = 0x11B0_0968;

/// `UART_RX_H` task function and its loop top (`R0 = [P5]` before `xQueueSemaphoreTake`).
const UART_RX_TASK: u32 = 0x080F_0000;
const UART_RX_TASK_LOOP: u32 = 0x080F_000C;
/// Instruction budget for one byte (a Program Change runs the preset-select path, a CC the knob
/// path; both well under this).
const BYTE_BUDGET: u64 = 10_000_000;

/// Delivers raw MIDI bytes to the firmware through its own UART receive path, one byte at a
/// time: running status, real-time bytes and channel filtering all behave as on the pedal.
/// Program Change selects a preset and Control Change moves a knob at once (the preset itself is
/// loaded on the next control tick, see [`crate::audio::process_block`]).
pub fn send(m: &mut Machine, bytes: &[u8]) -> Result<(), EmuError> {
    for &b in bytes {
        let wr = m.try_read_u32(RX_WRITE)? % RX_RING_LEN;
        m.try_write_bytes(RX_RING + wr, &[b])?;
        if b == ACTIVE_SENSING {
            continue; // FUN_080e144e re-arms the read at the same slot
        }
        let count = m.try_read_u32(RX_COUNT)?;
        m.try_write_u32(RX_COUNT, count.wrapping_add(1))?;
        let clock = m.try_read_u32(SAMPLE_CLOCK)?;
        m.try_write_u32(RX_STAMPS + 4 * wr, clock)?;
        m.try_write_u32(RX_WRITE, (wr + 1) % RX_RING_LEN)?;
        boot::run_task_iteration(m, UART_RX_TASK, UART_RX_TASK_LOOP, BYTE_BUDGET)?;
    }
    Ok(())
}

/// Sends a Control Change (`num` = controller, `val` = value) on MIDI channel 1 through
/// [`send`]. The firmware boots in omni mode, so every channel is accepted.
pub fn cc(m: &mut Machine, num: u8, val: u8) -> Result<(), EmuError> {
    send(m, &[0xB0, num & 0x7F, val & 0x7F])
}

/// Sends a Program Change (`program` = MIDI program number, 0-based: the manual's PC #1 is 0)
/// on MIDI channel 1 through [`send`].
pub fn pc(m: &mut Machine, program: u8) -> Result<(), EmuError> {
    send(m, &[0xC0, program & 0x7F])
}

/// Application object (`&DAT_0800cdbc`): app+0x335 = preset load pending (FUN_080D7058 sets it,
/// FUN_080DD626 clears it), app+0x310 = descriptor index of the loaded preset.
const APP: u32 = 0x0800_CDBC;
const APP_LOAD_PENDING: u32 = APP + 0x335;
const APP_PRESET: u32 = APP + 0x310;

/// Whether a preset load requested by a Program Change (or the power-up load of preset 20) is
/// still waiting for the control tick to perform it (re/findings/midi-input.md §2).
pub fn preset_load_pending(m: &Machine) -> Result<bool, EmuError> {
    Ok(m.try_read_bytes(APP_LOAD_PENDING, 1)?[0] != 0)
}

/// Index (= MIDI program number) of the preset whose descriptor is selected.
pub fn loaded_preset(m: &Machine) -> Result<u8, EmuError> {
    Ok(m.try_read_bytes(APP_PRESET, 1)?[0])
}
