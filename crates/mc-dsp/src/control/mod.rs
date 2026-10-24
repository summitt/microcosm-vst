//! The control layer between the plugin's [`crate::ControlState`] and the engine: the knob
//! curves (`knobs`) and the 1 ms control tick with the tempo and step clock (`tick`).

pub mod knobs;
pub mod tick;
