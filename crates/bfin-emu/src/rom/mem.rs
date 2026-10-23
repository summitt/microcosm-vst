//! memcpy, memset and the sparse-switch dispatcher.

use super::{arg, r};
use crate::error::EmuError;
use crate::machine::Machine;
use crate::reg::Reg;

type R = Result<(), EmuError>;

/// `memcpy(dst, src, n)`, returns `dst` (already in R0). Evidence: 57 sites, e.g. 0x080C66C2
/// (`dst = obj + 0x6C`, n = 7). Copies through a buffer, so overlapping ranges behave like
/// memmove. CONFIDENCE: low for overlap (C leaves it undefined; the ROM's copy order is unknown).
pub fn memcpy(m: &mut Machine) -> R {
    let (dst, src, n) = (r(m, 0), r(m, 1), r(m, 2));
    let bytes = m.try_read_bytes(src, n as usize)?;
    m.try_write_bytes(dst, &bytes)
}

/// `memset(dst, value, n)` with the low byte of `value`, returns `dst`. Evidence: 0x080BA548
/// (`R1 = 0`, `R2 = 0x94`), 0x080E344A (n = 0x30).
pub fn memset(m: &mut Machine) -> R {
    let (dst, val, n) = (r(m, 0), r(m, 1), r(m, 2));
    m.try_write_bytes(dst, &vec![val as u8; n as usize])
}

/// Sparse switch 0x04022A84, entered by `JUMP.A` (not CALL: RETS is the enclosing function's).
/// `P0` = table `{n, key[n], default, target[n]}` (32-bit words), key in `R0`; jumps to the target
/// of the first equal key, else to `default`. Sets PC; the trap does not return to RETS.
/// Evidence: 23 sites, e.g. 0x080C3C70 with table 0x11900028 =
/// `{4, 1, 2, 4, 8, 0x080C3C90, 0x080C3C78, 0x080C3C7E, 0x080C3C84, 0x080C3C8A}`.
pub fn switch_dispatch(m: &mut Machine) -> R {
    let table = m.reg(Reg::P(0));
    let key = arg(m, 0)?;
    let n = m.try_read_u32(table)?;
    let word = |i: u32| table.wrapping_add(i.wrapping_mul(4));
    let mut target = m.try_read_u32(word(n.wrapping_add(1)))?;
    for i in 0..n {
        if m.try_read_u32(word(1 + i))? == key {
            target = m.try_read_u32(word(n.wrapping_add(2 + i)))?;
            break;
        }
    }
    m.set_pc(target);
    Ok(())
}
