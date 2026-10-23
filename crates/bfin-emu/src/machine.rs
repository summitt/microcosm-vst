use std::cell::RefCell;
use std::path::Path;

use anyhow::{anyhow, Context};
use icicle_cpu::mem::perm;
use icicle_vm::{Vm, VmExit};

use crate::reg::{Reg, ASTAT_BITS, ASTAT_RSV_MASK};

/// Longest Blackfin+ instruction (64-bit forms and multi-issue packets).
const MAX_INSN_BYTES: usize = 8;

/// Why a single step did not complete normally.
#[derive(Debug, thiserror::Error)]
pub enum EmuError {
    #[error("emulator stopped at {pc:#010x}: {exit:?}")]
    Exit { pc: u32, exit: VmExit },
}

/// A Blackfin+ core with the firmware ELF loaded.
pub struct Machine {
    // RefCell: icicle's memory and register reads take `&mut` (TLB and
    // register-handler bookkeeping) but are logically read-only.
    vm: RefCell<Vm>,
}

impl Machine {
    /// Compiles the SLEIGH spec, maps every PT_LOAD segment of `path`, and
    /// sets PC to the ELF entry point.
    pub fn load_elf(path: &Path) -> anyhow::Result<Machine> {
        let elf = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let mut vm = crate::arch::build_vm()?;
        let entry = crate::loader::load(&mut vm.cpu.mem, &elf)?;
        vm.cpu.write_pc(entry.into());
        Ok(Machine {
            vm: RefCell::new(vm),
        })
    }

    /// Disassembles the instruction at `addr`, returning its text and length in bytes.
    pub fn disasm(&self, addr: u32) -> anyhow::Result<(String, u32)> {
        let mut vm = self.vm.borrow_mut();
        let mut bytes = [0u8; MAX_INSN_BYTES];
        let mut len = 0;
        // Read as many bytes as are mapped (an instruction may end at a region edge).
        while len < MAX_INSN_BYTES
            && vm
                .cpu
                .mem
                .read_bytes(
                    addr as u64 + len as u64,
                    &mut bytes[len..len + 1],
                    perm::NONE,
                )
                .is_ok()
        {
            len += 1;
        }
        let sleigh = &vm.cpu.arch.sleigh;
        let mut runtime = sleigh_runtime::Runtime::new(vm.cpu.arch.isa_mode_context[0]);
        let size = runtime
            .decode(sleigh, addr.into(), &bytes[..len])
            .ok_or_else(|| anyhow!("no instruction decodes at {addr:#010x}"))?
            .num_bytes();
        let text = runtime
            .disasm(sleigh)
            .ok_or_else(|| anyhow!("disassembly failed at {addr:#010x}"))?
            .to_string();
        Ok((text, size as u32))
    }

    /// Executes one instruction.
    pub fn step(&mut self) -> Result<(), EmuError> {
        let vm = self.vm.get_mut();
        match vm.step(1) {
            VmExit::InstructionLimit => Ok(()),
            exit => Err(EmuError::Exit {
                pc: vm.cpu.read_pc() as u32,
                exit,
            }),
        }
    }

    pub fn reg(&self, r: Reg) -> u32 {
        let mut vm = self.vm.borrow_mut();
        let cpu = &mut vm.cpu;
        let Some(name) = r.sleigh_name() else {
            return match r {
                Reg::ASTAT => {
                    let rsv = cpu.read_reg(varnode(cpu, "ASTAT_RSV")) as u32 & ASTAT_RSV_MASK;
                    ASTAT_BITS.iter().fold(rsv, |acc, &(flag, bit)| {
                        acc | ((cpu.read_reg(varnode(cpu, flag)) as u32 & 1) << bit)
                    })
                }
                _ => panic!("no such register: {r:?}"),
            };
        };
        let var = varnode(cpu, &name);
        cpu.read_reg(var) as u32
    }

    pub fn set_reg(&mut self, r: Reg, v: u32) {
        let cpu = &mut self.vm.get_mut().cpu;
        let Some(name) = r.sleigh_name() else {
            match r {
                Reg::ASTAT => {
                    let rsv = varnode(cpu, "ASTAT_RSV");
                    cpu.write_reg(rsv, (v & ASTAT_RSV_MASK).into());
                    for &(flag, bit) in ASTAT_BITS {
                        let var = varnode(cpu, flag);
                        cpu.write_reg(var, ((v >> bit) & 1).into());
                    }
                    return;
                }
                _ => panic!("no such register: {r:?}"),
            }
        };
        let var = varnode(cpu, &name);
        cpu.write_reg(var, v.into());
    }

    pub fn pc(&self) -> u32 {
        self.vm.borrow().cpu.read_pc() as u32
    }

    pub fn set_pc(&mut self, pc: u32) {
        self.vm.get_mut().cpu.write_pc(pc.into());
    }
}

fn varnode(cpu: &icicle_cpu::Cpu, name: &str) -> pcode::VarNode {
    cpu.arch
        .sleigh
        .get_varnode(name)
        .unwrap_or_else(|| panic!("register {name} missing from Blackfin SLEIGH spec"))
}
