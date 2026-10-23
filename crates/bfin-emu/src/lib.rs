//! Blackfin+ (ADSP-BF70x) firmware emulator.
//!
//! Decoding and execution come from icicle-emu driven by the Blackfin SLEIGH
//! spec in `sleigh/` (compiled at run time by icicle's SLEIGH compiler).

mod arch;
pub mod audio;
pub mod boot;
mod call;
mod error;
mod loader;
mod machine;
pub mod midi;
pub mod mmr;
mod reg;
pub mod rom;
mod snapshot;

pub use call::RomFn;
pub use error::EmuError;
pub use machine::Machine;
pub use mmr::{DefaultMmr, MmrHandler};
pub use reg::Reg;
pub use snapshot::{RegisterValue, Snapshot};
