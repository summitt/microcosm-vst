//! Engine contract for the Microcosm plugin: presets, controls and the `Engine` trait.
//! Pure library; no firmware code or data.

pub mod chain;
pub mod control;
pub mod controls;
pub mod engine;
pub mod fixed;
pub mod idioms;
pub mod microcosm;
pub mod placeholder;
pub mod presets;
pub mod rom;
pub mod voice;

pub use controls::{
    looper_speed_ratio, ControlState, FadeShape, HoldStyle, LoopOrder, ReverbMode, Subdivision,
};
pub use engine::{Actions, BlockContext, Engine, EngineStatus, LooperState};
pub use microcosm::{is_ported, MicrocosmEngine};
pub use placeholder::DryEngine;
pub use presets::{Category, Effect, PresetId, FACTORY_COUNT, PRESET_COUNT, USER_SLOTS};

/// Internal engine sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
/// Engine block size in frames.
pub const BLOCK: usize = 16;
