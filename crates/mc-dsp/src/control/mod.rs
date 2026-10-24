//! The control layer between the plugin's [`crate::ControlState`] and the engine: the knob
//! curves (`knobs`), the Hold sampler's setter (`hold`), Reverse's
//! setter (`reverse`) and the 1 ms control tick with the tempo
//! and step clock (`tick`).

pub mod hold;
pub mod knobs;
pub mod reverse;
pub mod tick;
