//! Memory-mapped registers (MMRs): BF70x core MMRs (`0x1FC0_0000..0x2000_0000`) and system
//! MMRs (`0x2000_0000..0x3000_0000`) are routed to a host [`MmrHandler`].
//!
//! Without a handler the range stays unmapped, so any access is an `UnmappedRead`/
//! `UnmappedWrite`. A handler that declines an access (`None` / `false`) produces the same errors.

use std::any::Any;
use std::collections::HashMap;

use icicle_cpu::mem::{IoHandler, IoMemory, MemError, MemResult};

use crate::machine::Machine;

/// Core plus system MMR space (contiguous on BF70x).
pub const MMR_RANGE: std::ops::Range<u32> = 0x1FC0_0000..0x3000_0000;

/// Host model of the peripherals. `size` is the access width in bytes (1, 2 or 4).
pub trait MmrHandler: Any {
    /// Value for a load, or `None` if the register is unknown (-> `UnmappedRead`).
    fn read(&mut self, addr: u32, size: u8) -> Option<u32>;
    /// Accepts a store; `false` rejects it (-> `UnmappedWrite`).
    fn write(&mut self, addr: u32, size: u8, v: u32) -> bool;
}

/// Records every write and answers reads only for registers registered with
/// [`DefaultMmr::set`] or [`DefaultMmr::set_w1c`]; a read of any other address returns `None`
/// (-> `UnmappedRead`), whether or not the firmware wrote it.
///
/// A register is a 32-bit value keyed by its registered address. An access at that address, or
/// inside the aligned word containing it (e.g. the high half of a 16-bit register), sees or
/// updates the bytes it covers: a narrow write merges into the value by size. Writes to a
/// plain register replace those bytes; writes to a write-1-to-clear register clear the bits
/// written as 1. Writes to unregistered addresses are accepted and only logged.
#[derive(Debug, Default, Clone)]
pub struct DefaultMmr {
    regs: HashMap<u32, Register>,
    writes: Vec<(u32, u8, u32)>,
}

#[derive(Debug, Clone, Copy)]
struct Register {
    value: u32,
    w1c: bool,
}

impl DefaultMmr {
    /// Registers a plain read/write register at `addr` with reset value `value`.
    pub fn set(&mut self, addr: u32, value: u32) {
        self.regs.insert(addr, Register { value, w1c: false });
    }

    /// Registers a write-1-to-clear status register at `addr` with reset value `value`.
    pub fn set_w1c(&mut self, addr: u32, value: u32) {
        self.regs.insert(addr, Register { value, w1c: true });
    }

    /// Every write so far, in order, as `(addr, size, value)`.
    pub fn writes(&self) -> &[(u32, u8, u32)] {
        &self.writes
    }

    /// The register an access at `addr` hits and the byte offset of `addr` within it.
    fn lookup(&mut self, addr: u32) -> Option<(&mut Register, u32)> {
        if self.regs.contains_key(&addr) {
            return self.regs.get_mut(&addr).map(|r| (r, 0));
        }
        let word = addr & !3;
        self.regs.get_mut(&word).map(|r| (r, addr - word))
    }
}

impl MmrHandler for DefaultMmr {
    fn read(&mut self, addr: u32, size: u8) -> Option<u32> {
        self.lookup(addr)
            .map(|(r, off)| (r.value >> (8 * off)) & size_mask(size))
    }

    fn write(&mut self, addr: u32, size: u8, v: u32) -> bool {
        self.writes.push((addr, size, v));
        if let Some((r, off)) = self.lookup(addr) {
            let mask = size_mask(size).checked_shl(8 * off).unwrap_or(0);
            let bits = v.checked_shl(8 * off).unwrap_or(0) & mask;
            r.value = if r.w1c {
                r.value & !bits
            } else {
                (r.value & !mask) | bits
            };
        }
        true
    }
}

fn size_mask(size: u8) -> u32 {
    match size {
        4.. => u32::MAX,
        n => (1u32 << (8 * n as u32)) - 1,
    }
}

/// icicle I/O adapter owning the current handler.
struct Bridge(Box<dyn MmrHandler>);

impl IoMemory for Bridge {
    fn read(&mut self, addr: u64, buf: &mut [u8]) -> MemResult<()> {
        if buf.len() > 4 {
            return Err(MemError::Unmapped);
        }
        let v = self
            .0
            .read(addr as u32, buf.len() as u8)
            .ok_or(MemError::Unmapped)?;
        buf.copy_from_slice(&v.to_le_bytes()[..buf.len()]);
        Ok(())
    }

    fn write(&mut self, addr: u64, value: &[u8]) -> MemResult<()> {
        if value.len() > 4 {
            return Err(MemError::Unmapped);
        }
        let mut b = [0u8; 4];
        b[..value.len()].copy_from_slice(value);
        match self
            .0
            .write(addr as u32, value.len() as u8, u32::from_le_bytes(b))
        {
            true => Ok(()),
            false => Err(MemError::Unmapped),
        }
    }
}

impl Machine {
    /// Routes the MMR range to `handler`, replacing any previous handler.
    pub fn set_mmr_handler(&mut self, handler: Box<dyn MmrHandler>) {
        let mem = &mut self.vm.get_mut().cpu.mem;
        match self.mmr {
            Some(id) => bridge(mem.get_io_memory_mut(id)).0 = handler,
            None => {
                let id = mem.register_io_handler(Bridge(handler));
                let ok = mem.map_memory_len(
                    MMR_RANGE.start.into(),
                    (MMR_RANGE.end - MMR_RANGE.start).into(),
                    id,
                );
                assert!(ok, "MMR range overlaps a loaded segment");
                self.mmr = Some(id);
            }
        }
    }

    /// The installed handler, if it is a `T`.
    pub fn mmr_handler<T: MmrHandler>(&mut self) -> Option<&mut T> {
        let id: IoHandler = self.mmr?;
        let h = &mut *bridge(self.vm.get_mut().cpu.mem.get_io_memory_mut(id)).0;
        (h as &mut dyn Any).downcast_mut::<T>()
    }
}

fn bridge(io: &mut dyn icicle_cpu::mem::IoMemoryAny) -> &mut Bridge {
    io.as_mut_any()
        .downcast_mut::<Bridge>()
        .expect("MMR I/O handler is a Bridge")
}
