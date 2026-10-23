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

/// Records every write and answers reads from values set with [`DefaultMmr::set`] or
/// written earlier. Registers are keyed by the exact access address; a narrower access at that
/// address sees the low bytes. Reads of any other address return `None`.
#[derive(Debug, Default, Clone)]
pub struct DefaultMmr {
    values: HashMap<u32, u32>,
    writes: Vec<(u32, u8, u32)>,
}

impl DefaultMmr {
    /// Value that reads of `addr` return (until the firmware writes it).
    pub fn set(&mut self, addr: u32, value: u32) {
        self.values.insert(addr, value);
    }

    /// Every write so far, in order, as `(addr, size, value)`.
    pub fn writes(&self) -> &[(u32, u8, u32)] {
        &self.writes
    }
}

impl MmrHandler for DefaultMmr {
    fn read(&mut self, addr: u32, size: u8) -> Option<u32> {
        self.values.get(&addr).map(|v| v & size_mask(size))
    }

    fn write(&mut self, addr: u32, size: u8, v: u32) -> bool {
        self.writes.push((addr, size, v));
        self.values.insert(addr, v);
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
