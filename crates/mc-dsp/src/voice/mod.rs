//! The grain engine's voices (Plan 3 Tasks 10-12): the shared random generator, the grain
//! window shapes, the voice with its trigger (re/findings/voice-trigger.md) and its render
//! (re/findings/voice-render.md), the record buffer and the edge-fade tables. The engine that
//! owns the 12 voices (Task 12) builds on these.

pub mod rng;
#[allow(clippy::module_inception)]
pub mod voice;
pub mod window;

pub use rng::Rng;
pub use voice::{EdgeFades, OnsetHistory, RecordBuffer, RenderCtx, TriggerCtx, Voice};
pub use window::{window_block, WindowShape};
