//! The grain engine (Plan 3 Tasks 10-12): the shared random generator, the grain window
//! shapes, the voice with its trigger (re/findings/voice-trigger.md) and its render
//! (re/findings/voice-render.md), the record buffer and the edge-fade tables, and the engine
//! that owns the 12 voices, its delay and its setters (re/findings/grain-engine.md).

pub mod delay;
pub mod engine;
pub mod rng;
pub mod setters;
#[allow(clippy::module_inception)]
pub mod voice;
pub mod window;

pub use delay::GrainDelay;
pub use engine::{GrainEngine, Launcher};
pub use rng::Rng;
pub use setters::LaunchArgs;
pub use voice::{EdgeFades, OnsetHistory, RecordBuffer, RenderCtx, TriggerCtx, Voice};
pub use window::{window_block, WindowShape};
