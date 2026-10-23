//! The shared signal chain of the main block process (FUN_11A02F48), one module per stage, in
//! the firmware's order (re/findings/voice_engine.md § Main block process).

pub mod band_filter;
pub mod envelope;
pub mod gains;
pub mod input;
pub mod lowpass;
pub mod pitch_mod;
pub mod reverb;
