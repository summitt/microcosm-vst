//! Blackfin+ (ADSP-BF70x) firmware emulator.
//!
//! Decoding and execution come from icicle-emu driven by the Blackfin SLEIGH
//! spec in `sleigh/` (compiled at run time by icicle's SLEIGH compiler).

mod arch;
mod loader;
mod machine;
mod reg;

pub use machine::{EmuError, Machine};
pub use reg::Reg;
