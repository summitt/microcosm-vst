//! High-level emulation (HLE) of the BF70x boot-ROM routines the firmware calls.
//!
//! The ROM (0x0400_0000..0x0408_0000) is not part of the firmware update, so each routine is
//! re-implemented from its call-site contract. Evidence for every contract (call-site addresses,
//! argument constants, how results are consumed) is in `re/findings/rom-routines.md`; each handler's
//! doc comment names its key call sites. Routines whose behaviour is a choice rather than a
//! finding are marked `CONFIDENCE: low` and pinned by a test in `tests/rom.rs`.
//!
//! Calling convention (CrossCore Blackfin): arguments in R0, R1, R2, then on the stack at
//! `SP + 12 + 4i` at entry; results in R0 (R0:R1 for pairs and 64-bit values); compare helpers
//! report through CC. Handlers write only their documented outputs: every other register is
//! left unchanged (a superset of what the real routines preserve; e.g. 0x080C1B4C keeps using
//! P0 across `i_div`).
//!
//! Families: [`float`] (soft-float, conversions, `sinf`), [`int`] (division), [`mem`]
//! (memcpy/memset/switch), [`fract`] (fract32 transcendental and vector ops).

pub mod float;
pub mod fract;
pub mod int;
pub mod mem;

use crate::call::RomFn;
use crate::error::EmuError;
use crate::machine::Machine;
use crate::reg::Reg;

pub use mem::switch_dispatch;

/// Every implemented routine. Routines listed OPEN in rom-routines.md are deliberately absent so
/// that reaching them is an `UnimplementedRom` error rather than a guess.
pub const ROUTINES: &[(u32, &str, RomFn)] = &[
    // float arithmetic and compares
    (0x0402_18E2, "f_add", float::f_add),
    (0x0402_18E0, "f_sub", float::f_sub),
    (0x0402_1AC0, "f_mul", float::f_mul),
    (0x0402_19E4, "f_div", float::f_div),
    (0x0402_17FC, "f_lt", float::f_lt),
    (0x0402_17D0, "f_ge", float::f_ge),
    (0x0402_1788, "f_eq", float::f_eq),
    // conversions
    (0x0402_1854, "i2f", float::i2f),
    (0x0402_18A0, "u2f", float::u2f),
    (0x0402_0FD8, "f2i", float::f2i),
    (0x0402_101C, "f2u", float::f2u),
    (0x0402_051C, "fr32_to_f", float::fr32_to_f),
    (0x0402_12CC, "f_to_fr32", float::f_to_fr32),
    (0x0402_13D4, "f_to_accum", float::f_to_accum),
    (0x0402_16D8, "i64_to_f", float::i64_to_f),
    (0x0402_1CC8, "f_to_f64", float::f_to_f64),
    (0x0401_CFB8, "sinf", float::sinf),
    (0x0401_ADEC, "modff", float::modff),
    (0x0401_75A4, "floorf", float::floorf),
    (0x0401_D7E0, "sqrtf", float::sqrtf),
    (0x0401_5188, "cosf", float::cosf),
    // integer division
    (0x0402_058C, "i_div", int::i_div),
    (0x0402_0610, "u_div", int::u_div),
    (0x0402_279C, "i_mod", int::i_mod),
    (0x0402_287C, "u_mod", int::u_mod),
    (0x0402_0A70, "divmod", int::divmod),
    (0x0402_0B84, "udivmod", int::udivmod),
    (0x0402_0B22, "divmod64", int::divmod64),
    (0x0402_2340, "shl64", int::shl64),
    // memory and control
    (0x0402_01C4, "memcpy", mem::memcpy),
    (0x0402_2EA8, "memset", mem::memset),
    (0x0402_2A84, "switch", mem::switch_dispatch),
    // fract32
    (0x0401_CCA4, "sin_fr32", fract::sin_fr32),
    (0x0401_4E40, "cos_fr32", fract::cos_fr32),
    (0x0401_ED14, "vecvmlt_fr32", fract::vecvmlt),
    (0x0401_EB70, "vecsmlt_fr32", fract::vecsmlt),
    (0x0401_EC90, "vecvadd_fr32", fract::vecvadd),
    (0x0401_8634, "gen_window", fract::gen_window),
    (0x0401_730C, "fir_fr32", fract::fir_fr32),
    (0x0401_ACFC, "mean_fr32", fract::mean_fr32),
    // 9.31 accum
    (0x0402_0E98, "accum_div", fract::accum_div),
    (0x0402_2680, "accum_mul", fract::accum_mul),
];

/// Hooks every routine in [`ROUTINES`].
pub fn install_all(m: &mut Machine) {
    for &(addr, _, f) in ROUTINES {
        m.hook_rom(addr, f);
    }
}

/// Argument `i` (0-based) at routine entry: R0-R2, then the stack.
pub(crate) fn arg(m: &Machine, i: u32) -> Result<u32, EmuError> {
    match i {
        0..=2 => Ok(m.reg(Reg::R(i as u8))),
        _ => m.try_read_u32(m.reg(Reg::SP) + 12 + 4 * (i - 3)),
    }
}

pub(crate) fn r(m: &Machine, n: u8) -> u32 {
    m.reg(Reg::R(n))
}

pub(crate) fn set_r0(m: &mut Machine, v: u32) {
    m.set_reg(Reg::R(0), v);
}

/// Writes a 64-bit result to R0 (low) and R1 (high).
pub(crate) fn set_r01(m: &mut Machine, v: u64) {
    m.set_reg(Reg::R(0), v as u32);
    m.set_reg(Reg::R(1), (v >> 32) as u32);
}
