//! Blackfin+ (ADSP-BF70x) firmware emulator.
//!
//! Decoding and execution come from icicle-emu driven by the Blackfin SLEIGH
//! spec in `sleigh/` (compiled at run time by icicle's SLEIGH compiler).

mod arch;
mod call;
mod error;
mod loader;
mod machine;
mod reg;

pub use call::RomFn;
pub use error::EmuError;
pub use machine::Machine;
pub use reg::Reg;
