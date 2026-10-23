//! Feeding MIDI to the firmware.

use crate::{EmuError, Machine};

/// Firmware MIDI dispatcher FUN_080DE076(status, channel, data1, data2), the function the UART
/// MIDI parser calls for a complete message (re/findings/controls.md).
const MIDI_DISPATCH: u32 = 0x080d_e076;
const CALL_BUDGET: u64 = 10_000_000;

/// Delivers a Control Change (`num` = controller, `val` = value) on the firmware's omni channel
/// (channel 0, the setting it boots with) by calling its MIDI dispatcher directly.
pub fn cc(m: &mut Machine, num: u8, val: u8) -> Result<(), EmuError> {
    m.call(
        MIDI_DISPATCH,
        &[0xb0, 0, u32::from(num), u32::from(val)],
        CALL_BUDGET,
    )?;
    Ok(())
}
