//! Maps a firmware ELF's PT_LOAD segments into icicle memory.
//!
//! Regions are mapped as icicle "unallocated" memory, which only gets
//! physical pages when written, so multi-gigabyte zero-fill (`filesz == 0`)
//! segments cost nothing until the firmware touches them.

use anyhow::{bail, Context};
use icicle_cpu::mem::{perm, Mapping};
use icicle_cpu::Mmu;
use object::elf::{FileHeader32, PT_LOAD};
use object::read::elf::{FileHeader, ProgramHeader};
use object::LittleEndian as LE;

const EM_BLACKFIN: u16 = 106;
/// BF70x boot ROM; the ELF declares it without data.
const BOOT_ROM: std::ops::Range<u64> = 0x0400_0000..0x0408_0000;
const RWX: u8 = perm::READ | perm::WRITE | perm::EXEC | perm::INIT | perm::MAP;

struct Segment<'a> {
    vaddr: u64,
    memsz: u64,
    data: &'a [u8],
}

/// Loads every PT_LOAD segment outside the boot ROM (file bytes, zero-filled to `memsz`) and
/// returns the ELF entry point.
pub(crate) fn load(mem: &mut Mmu, elf: &[u8]) -> anyhow::Result<u32> {
    let header = FileHeader32::<LE>::parse(elf).context("parsing ELF header")?;
    let endian = header.endian().context("ELF endianness")?;
    if header.e_machine(endian) != EM_BLACKFIN {
        bail!(
            "not a Blackfin ELF (e_machine {})",
            header.e_machine(endian)
        );
    }

    let mut segments = Vec::new();
    for ph in header
        .program_headers(endian, elf)
        .context("reading program headers")?
    {
        if ph.p_type(endian) != PT_LOAD || ph.p_memsz(endian) == 0 {
            continue;
        }
        let vaddr: u64 = ph.p_vaddr(endian).into();
        // Boot ROM is left unmapped so ROM calls fault (naming the PC) instead of running zero NOPs.
        if BOOT_ROM.contains(&vaddr) {
            continue;
        }
        let data = ph
            .data(endian, elf)
            .ok()
            .context("segment data out of file bounds")?;
        segments.push(Segment {
            vaddr,
            memsz: ph.p_memsz(endian).into(),
            data,
        });
    }

    for (start, end) in merged_ranges(&segments) {
        map_zeroed(mem, start, end - start)?;
    }
    for seg in &segments {
        mem.write_bytes(seg.vaddr, seg.data, perm::NONE)
            .map_err(|e| anyhow::anyhow!("writing segment at {:#x}: {e:?}", seg.vaddr))?;
    }
    Ok(header.e_entry(endian))
}

/// Maps `len` bytes at `start` as zero-filled RWX memory.
pub(crate) fn map_zeroed(mem: &mut Mmu, start: u64, len: u64) -> anyhow::Result<()> {
    let mapping = Mapping {
        perm: RWX,
        value: 0,
    };
    if !mem.map_memory_len(start, len, mapping) {
        bail!("failed to map {start:#x}..{:#x}", start + len);
    }
    Ok(())
}

/// Union of the segments' `[vaddr, vaddr + memsz)` ranges, sorted.
fn merged_ranges(segments: &[Segment]) -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = segments
        .iter()
        .map(|s| (s.vaddr, s.vaddr + s.memsz))
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}
