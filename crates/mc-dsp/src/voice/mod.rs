//! The grain engine's voices (Plan 3 Tasks 10-12): the shared random generator, the grain
//! window shapes and the voice with its trigger (re/findings/voice-trigger.md). The render
//! (Task 11) and the engine that owns the 12 voices (Task 12) build on these.

pub mod rng;
#[allow(clippy::module_inception)]
pub mod voice;
pub mod window;

pub use rng::Rng;
pub use voice::{OnsetHistory, TriggerCtx, Voice};
pub use window::{window_block, WindowShape};
