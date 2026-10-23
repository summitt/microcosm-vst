//! Machine snapshots on disk, for resuming a run elsewhere (e.g. in Ghidra's p-code emulator,
//! `re/ghidra_scripts/RunBlockPcodeEmu.java`) and comparing the results.
//!
//! A snapshot directory holds:
//! - `registers.json`: `{"pc": "0x…", "registers": [{"name", "offset", "size", "value"}]}`, every
//!   register of the SLEIGH spec's register space (`offset`/`size` as in the spec, `value` a hex
//!   string), except the decode context `contextreg`;
//! - `memory.json`: `{"page_size": n, "regions": [{"start": "0x…", "len": n, "file": "…"}]}`, one
//!   region per run of adjacent written pages, and the region files with their raw bytes.
//!
//! "Written" pages are the pages icicle has backed with physical memory: every page the ELF loader
//! or the firmware has stored to (memory never written reads as zero and is not dumped). MMR state
//! (the [`crate::MmrHandler`]) and HLE hooks are not part of a snapshot.

use std::path::Path;

use anyhow::{bail, ensure, Context};
use icicle_cpu::mem::{perm, MemoryMapping};
use serde::{Deserialize, Serialize};

use crate::machine::Machine;

const REGISTERS_FILE: &str = "registers.json";
const MEMORY_FILE: &str = "memory.json";
/// Decode context (`lbot0`/`lbot1`/`par`), not machine state.
const CONTEXT_REG: &str = "contextreg";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterValue {
    pub name: String,
    /// Offset in the SLEIGH register space.
    pub offset: u32,
    /// Size in bytes (at most 8).
    pub size: u8,
    #[serde(with = "hex")]
    pub value: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Registers {
    #[serde(with = "hex32")]
    pc: u32,
    registers: Vec<RegisterValue>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Region {
    #[serde(with = "hex32")]
    start: u32,
    len: u32,
    file: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Memory {
    page_size: u32,
    regions: Vec<Region>,
}

impl Machine {
    /// Every register of the spec's register space (see the module docs), in spec order.
    pub fn registers(&self) -> Vec<RegisterValue> {
        let mut vm = self.vm.borrow_mut();
        let cpu = &mut vm.cpu;
        let infos: Vec<(String, u32, u8)> = {
            let sleigh = &cpu.arch.sleigh;
            sleigh
                .registers
                .iter()
                .map(|r| (sleigh.get_str(r.name).to_owned(), r.offset, r.size))
                .collect()
        };
        let mut out = Vec::new();
        for (name, offset, size) in infos {
            if name == CONTEXT_REG || size > 8 {
                continue;
            }
            // Registers icicle adds itself (NEXT_PC) are not in the spec's register space.
            let Some(var) = cpu.arch.sleigh.get_varnode(&name) else {
                continue;
            };
            if !cpu.arch.sleigh.register_mapping.contains_key(&offset) {
                continue;
            }
            out.push(RegisterValue {
                value: cpu.read_reg(var),
                name,
                offset,
                size,
            });
        }
        out.sort_by_key(|r| r.offset);
        out
    }

    /// Start and length of every run of mapped bytes in written pages, ascending. A page the ELF
    /// maps only in part (a segment edge) contributes only its mapped bytes.
    pub fn written_regions(&self) -> Vec<(u32, u32)> {
        let pages: Vec<u64> = {
            let vm = self.vm.borrow();
            let mem = &vm.cpu.mem;
            let page = mem.page_size();
            let mut pages = Vec::new();
            for (start, end, entry) in mem.get_mapping().iter() {
                if let MemoryMapping::Physical(p) = entry {
                    if p.index.is_zero_page() {
                        continue;
                    }
                    // Ranges include `end`.
                    let mut a = start & !(page - 1);
                    while a <= end {
                        pages.push(a);
                        a += page;
                    }
                }
            }
            pages.sort_unstable();
            pages.dedup();
            pages
        };
        let page = self.vm.borrow().cpu.mem.page_size() as u32;
        let mut regions: Vec<(u32, u32)> = Vec::new();
        let mut push = |a: u32, len: u32| match regions.last_mut() {
            Some((s, l)) if u64::from(*s) + u64::from(*l) == u64::from(a) => *l += len,
            _ => regions.push((a, len)),
        };
        for a in pages {
            let a = a as u32;
            if self.try_read_bytes(a, page as usize).is_ok() {
                push(a, page);
            } else {
                for b in a..a + page {
                    if self.try_read_bytes(b, 1).is_ok() {
                        push(b, 1);
                    }
                }
            }
        }
        regions
    }

    /// Writes a snapshot of the registers and every written page to `dir` (created if needed).
    pub fn save_snapshot(&self, dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let regs = Registers {
            pc: self.pc(),
            registers: self.registers(),
        };
        write_json(&dir.join(REGISTERS_FILE), &regs)?;
        let page_size = self.vm.borrow().cpu.mem.page_size() as u32;
        let mut regions = Vec::new();
        for (start, len) in self.written_regions() {
            let file = format!("mem_{start:08x}.bin");
            let bytes = self.try_read_bytes(start, len as usize)?;
            std::fs::write(dir.join(&file), bytes).with_context(|| format!("writing {file}"))?;
            regions.push(Region { start, len, file });
        }
        write_json(&dir.join(MEMORY_FILE), &Memory { page_size, regions })
    }

    /// Loads `elf` as [`Machine::load_elf`] does, then restores the snapshot in `dir`: maps any
    /// dumped page the ELF does not declare, writes every dump and sets every register and PC.
    /// Like `load_elf`, the result has no hooks and no MMR handler.
    pub fn load_snapshot(elf: &Path, dir: &Path) -> anyhow::Result<Machine> {
        let snap = Snapshot::read(dir)?;
        let mut m = Machine::load_elf(elf)?;
        for (start, bytes) in &snap.regions {
            // Map whatever the ELF does not (memory the firmware's own maps added, e.g. the
            // unloaded parts of L1), byte-exact: pages at segment edges are mapped in part.
            let end = start + bytes.len() as u32;
            let mut page = start & !(snap.page_size - 1);
            while page < end {
                let (lo, hi) = (page.max(*start), (page + snap.page_size).min(end));
                if m.try_read_bytes(lo, (hi - lo) as usize).is_err() {
                    let mut a = lo;
                    while a < hi {
                        let mapped = |m: &mut Machine, a: u32| {
                            m.vm.get_mut().cpu.mem.get_perm(a.into()) & perm::MAP != 0
                        };
                        if mapped(&mut m, a) {
                            a += 1;
                            continue;
                        }
                        let run = a;
                        while a < hi && !mapped(&mut m, a) {
                            a += 1;
                        }
                        m.map_ram(run, a - run)?;
                    }
                }
                page += snap.page_size;
            }
            m.try_write_bytes(*start, bytes)?;
        }
        {
            let cpu = &mut m.vm.get_mut().cpu;
            for r in &snap.registers {
                let Some(var) = cpu.arch.sleigh.get_varnode(&r.name) else {
                    bail!("snapshot register {} is not in the spec", r.name);
                };
                cpu.write_reg(var, r.value);
            }
        }
        m.set_pc(snap.pc);
        Ok(m)
    }
}

/// A snapshot directory read back into memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub pc: u32,
    pub registers: Vec<RegisterValue>,
    pub page_size: u32,
    /// `(start, bytes)` per region, as dumped.
    pub regions: Vec<(u32, Vec<u8>)>,
}

impl Snapshot {
    pub fn read(dir: &Path) -> anyhow::Result<Snapshot> {
        let mem: Memory = read_json(&dir.join(MEMORY_FILE))?;
        let regs: Registers = read_json(&dir.join(REGISTERS_FILE))?;
        let mut regions = Vec::new();
        for r in mem.regions {
            let bytes =
                std::fs::read(dir.join(&r.file)).with_context(|| format!("reading {}", r.file))?;
            ensure!(bytes.len() == r.len as usize, "{}: size mismatch", r.file);
            regions.push((r.start, bytes));
        }
        Ok(Snapshot {
            pc: regs.pc,
            registers: regs.registers,
            page_size: mem.page_size,
            regions,
        })
    }

    /// The page at `addr` (page-aligned) with every byte not dumped as zero, or `None` if no
    /// byte of it was dumped.
    pub fn page(&self, addr: u32) -> Option<Vec<u8>> {
        let ps = u64::from(self.page_size);
        let (lo, hi) = (u64::from(addr), u64::from(addr) + ps);
        let mut out = vec![0u8; ps as usize];
        let mut any = false;
        for (start, bytes) in &self.regions {
            let (s, e) = (u64::from(*start), u64::from(*start) + bytes.len() as u64);
            let (from, to) = (s.max(lo), e.min(hi));
            if from < to {
                out[(from - lo) as usize..(to - lo) as usize]
                    .copy_from_slice(&bytes[(from - s) as usize..(to - s) as usize]);
                any = true;
            }
        }
        any.then_some(out)
    }

    /// Start address of every page with dumped bytes, ascending.
    pub fn pages(&self) -> Vec<u32> {
        let ps = self.page_size;
        let mut v: Vec<u32> = Vec::new();
        for (start, bytes) in &self.regions {
            if bytes.is_empty() {
                continue;
            }
            let last = start + (bytes.len() as u32 - 1);
            let mut p = start & !(ps - 1);
            while p <= last {
                v.push(p);
                match p.checked_add(ps) {
                    Some(n) => p = n,
                    None => break,
                }
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

fn write_json<T: Serialize>(path: &Path, v: &T) -> anyhow::Result<()> {
    let s = serde_json::to_string_pretty(v)?;
    std::fs::write(path, s).with_context(|| format!("writing {}", path.display()))
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> anyhow::Result<T> {
    let s = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&s).with_context(|| format!("parsing {}", path.display()))
}

/// `u64` as a `"0x…"` string (JSON numbers lose precision above 2^53).
mod hex {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:#x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = String::deserialize(d)?;
        let digits = s
            .strip_prefix("0x")
            .ok_or_else(|| D::Error::custom(format!("expected 0x…, got {s:?}")))?;
        u64::from_str_radix(digits, 16).map_err(D::Error::custom)
    }
}

mod hex32 {
    use serde::{de::Error, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u32, s: S) -> Result<S::Ok, S::Error> {
        super::hex::serialize(&u64::from(*v), s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        let v = super::hex::deserialize(d)?;
        u32::try_from(v).map_err(D::Error::custom)
    }
}
