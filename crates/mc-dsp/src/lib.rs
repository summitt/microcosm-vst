//! Engine contract for the Microcosm plugin: presets, controls and the `Engine` trait.
//! Pure library; no firmware code or data.

pub mod controls;
pub mod engine;
pub mod placeholder;
pub mod presets;

/// Internal engine sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Engine block size in frames.
pub const BLOCK: usize = 16;
