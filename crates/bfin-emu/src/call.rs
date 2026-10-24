//! Memory access helpers, ROM trapping and the Blackfin function-call harness.

use std::collections::HashMap;

use icicle_cpu::mem::perm;
use icicle_cpu::ExceptionCode;
use icicle_vm::VmExit;

use crate::error::EmuError;
use crate::machine::Machine;
use crate::reg::Reg;

/// Return-address sentinel: unmapped, so reaching it means the callee returned.
pub(crate) const RETURN_SENTINEL: u32 = 0xFFFF_FFF0;
/// Boot-ROM range (deliberately unmapped; entry is trapped).
const ROM: std::ops::Range<u32> = 0x0400_0000..0x0408_0000;
/// Top of L1 scratch; default stack when the caller has not set SP.
const STACK_TOP: u32 = 0x11B0_2000 - 64;
/// Blackfin ABI: 12-byte argument save area below the stack arguments.
const ARG_SAVE_AREA: u32 = 12;

/// High-level emulation of a ROM function: reads args from R0-R2/stack, sets R0.
/// The trap returns to RETS afterwards.
pub type RomFn = fn(&mut Machine) -> Result<(), EmuError>;
pub(crate) type RomTable = HashMap<u32, RomFn>;

impl Machine {
    /// Registers an HLE handler for `addr`. Any address can be hooked (boot ROM routines and
    /// firmware functions alike, e.g. the FreeRTOS calls replaced by [`crate::boot`]): when
    /// [`Machine::call`] or [`Machine::run_until`] reaches `addr`, the handler runs instead of the
    /// code there and execution continues at RETS (unless the handler moved PC).
    pub fn hook_rom(&mut self, addr: u32, f: RomFn) {
        self.rom.insert(addr, f);
    }

    /// Alias of [`Machine::hook_rom`] for hooks outside the ROM.
    pub fn hook(&mut self, addr: u32, f: RomFn) {
        self.hook_rom(addr, f);
    }

    pub fn insn_count(&self) -> u64 {
        self.vm.borrow().cpu.icount
    }

    /// Reads one byte. Panics on unmapped memory (host-side misuse); HLE
    /// handlers should use the `try_*` variants.
    pub fn read_u8(&self, a: u32) -> u8 {
        self.read_bytes(a, 1)[0]
    }

    pub fn read_u32(&self, a: u32) -> u32 {
        self.try_read_u32(a).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn write_u32(&mut self, a: u32, v: u32) {
        self.try_write_u32(a, v).unwrap_or_else(|e| panic!("{e}"));
    }

    pub fn read_bytes(&self, a: u32, n: usize) -> Vec<u8> {
        self.try_read_bytes(a, n).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn write_bytes(&mut self, a: u32, b: &[u8]) {
        self.try_write_bytes(a, b).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Reads guest memory; unmapped memory yields `UnmappedRead` (pc = current PC).
    /// 1-, 2- and 4-byte reads are single accesses (as an MMR handler sees a guest load).
    pub fn try_read_bytes(&self, a: u32, n: usize) -> Result<Vec<u8>, EmuError> {
        let mut vm = self.vm.borrow_mut();
        let pc = vm.cpu.read_pc() as u32;
        let mem = &mut vm.cpu.mem;
        let addr = a.into();
        let r = match n {
            1 => mem.read::<1>(addr, perm::NONE).map(Vec::from),
            2 => mem.read::<2>(addr, perm::NONE).map(Vec::from),
            4 => mem.read::<4>(addr, perm::NONE).map(Vec::from),
            _ => {
                let mut buf = vec![0u8; n];
                mem.read_bytes(addr, &mut buf, perm::NONE).map(|()| buf)
            }
        };
        r.map_err(|_| EmuError::UnmappedRead { pc, addr: a })
    }

    /// Writes guest memory; unmapped memory yields `UnmappedWrite` (pc = current PC).
    /// 1-, 2- and 4-byte writes are single accesses.
    pub fn try_write_bytes(&mut self, a: u32, b: &[u8]) -> Result<(), EmuError> {
        let cpu = &mut self.vm.get_mut().cpu;
        let pc = cpu.read_pc() as u32;
        let addr = a.into();
        let r = match *b {
            [x] => cpu.mem.write(addr, [x], perm::NONE),
            [x, y] => cpu.mem.write(addr, [x, y], perm::NONE),
            [x, y, z, w] => cpu.mem.write(addr, [x, y, z, w], perm::NONE),
            _ => cpu.mem.write_bytes(addr, b, perm::NONE),
        };
        r.map_err(|_| EmuError::UnmappedWrite { pc, addr: a })
    }

    pub fn try_read_u32(&self, a: u32) -> Result<u32, EmuError> {
        Ok(u32::from_le_bytes(
            self.try_read_bytes(a, 4)?.try_into().unwrap(),
        ))
    }

    pub fn try_write_u32(&mut self, a: u32, v: u32) -> Result<(), EmuError> {
        self.try_write_bytes(a, &v.to_le_bytes())
    }

    /// Calls `func` with the Blackfin ABI and runs until it returns to the
    /// sentinel, returning R0. At most `budget` instructions are executed.
    pub fn call(&mut self, func: u32, args: &[u32], budget: u64) -> Result<u32, EmuError> {
        if self.reg(Reg::SP) == 0 {
            self.set_reg(Reg::SP, STACK_TOP);
        }
        let saved_sp = self.reg(Reg::SP);
        let extra = args.get(3..).unwrap_or(&[]);
        let sp = (saved_sp - ARG_SAVE_AREA - 4 * extra.len() as u32) & !3;
        for (i, v) in extra.iter().enumerate() {
            self.write_u32(sp + ARG_SAVE_AREA + 4 * i as u32, *v);
        }
        for (i, v) in args.iter().take(3).enumerate() {
            self.set_reg(Reg::R(i as u8), *v);
        }
        self.set_reg(Reg::SP, sp);
        self.set_reg(Reg::RETS, RETURN_SENTINEL);
        self.set_pc(func);
        let result = self.run_until(RETURN_SENTINEL, budget);
        self.set_reg(Reg::SP, saved_sp);
        result.map(|()| self.reg(Reg::R(0)))
    }

    /// [`Machine::call`], calling `at(machine, pc)` each time execution reaches one of `stops`
    /// (before the instruction there runs), then continuing. `stops` must be plain code
    /// addresses, not hooked ones.
    pub fn call_observed(
        &mut self,
        func: u32,
        args: &[u32],
        budget: u64,
        stops: &[u32],
        at: &mut dyn FnMut(&mut Machine, u32),
    ) -> Result<u32, EmuError> {
        if self.reg(Reg::SP) == 0 {
            self.set_reg(Reg::SP, STACK_TOP);
        }
        let saved_sp = self.reg(Reg::SP);
        let extra = args.get(3..).unwrap_or(&[]);
        let sp = (saved_sp - ARG_SAVE_AREA - 4 * extra.len() as u32) & !3;
        for (i, v) in extra.iter().enumerate() {
            self.write_u32(sp + ARG_SAVE_AREA + 4 * i as u32, *v);
        }
        for (i, v) in args.iter().take(3).enumerate() {
            self.set_reg(Reg::R(i as u8), *v);
        }
        self.set_reg(Reg::SP, sp);
        self.set_reg(Reg::RETS, RETURN_SENTINEL);
        self.set_pc(func);
        let start = self.insn_count();
        let mut all = stops.to_vec();
        all.push(RETURN_SENTINEL);
        let result = loop {
            let left = budget.saturating_sub(self.insn_count() - start);
            match self.run_until_any(&all, left) {
                Ok(RETURN_SENTINEL) => break Ok(()),
                Ok(pc) => {
                    at(self, pc);
                    if self.pc() == pc {
                        if let Err(e) = self.step_raw() {
                            break Err(e);
                        }
                    }
                }
                Err(e) => break Err(e),
            }
        };
        self.set_reg(Reg::SP, saved_sp);
        result.map(|()| self.reg(Reg::R(0)))
    }

    /// Runs from the current PC until it equals `stop`, with the same hook/ROM trapping as
    /// [`Machine::call`]. At most `budget` instructions are executed.
    pub fn run_until(&mut self, stop: u32, budget: u64) -> Result<(), EmuError> {
        self.run_until_any(&[stop], budget).map(|_| ())
    }

    /// [`Machine::run_until`] with several stop addresses; returns the one reached.
    pub fn run_until_any(&mut self, stops: &[u32], budget: u64) -> Result<u32, EmuError> {
        let start = self.insn_count();
        loop {
            let pc = self.pc();
            if stops.contains(&pc) {
                return Ok(pc);
            }
            let hook = self.rom.get(&pc).copied();
            if hook.is_some() || ROM.contains(&pc) {
                let f = hook.ok_or(EmuError::UnimplementedRom {
                    pc: self.reg(Reg::RETS),
                    target: pc,
                })?;
                f(self)?;
                // A handler that transfers control itself (the JUMP-entered switch helper) moves
                // PC; every other routine returns to RETS.
                if self.pc() == pc {
                    let rets = self.reg(Reg::RETS);
                    self.set_pc(rets);
                }
                continue;
            }
            let executed = self.insn_count() - start;
            if executed >= budget {
                return Err(EmuError::Budget { pc, executed });
            }
            self.step_raw()?;
        }
    }

    /// One instruction with VM exits mapped to typed errors.
    fn step_raw(&mut self) -> Result<(), EmuError> {
        let vm = self.vm.get_mut();
        let pc = vm.cpu.read_pc() as u32;
        match vm.step(1) {
            VmExit::InstructionLimit => Ok(()),
            VmExit::UnhandledException((code, value)) => {
                let addr = value as u32;
                Err(match code {
                    ExceptionCode::ReadUnmapped | ExceptionCode::ReadPerm => {
                        EmuError::UnmappedRead { pc, addr }
                    }
                    ExceptionCode::WriteUnmapped | ExceptionCode::WritePerm => {
                        EmuError::UnmappedWrite { pc, addr }
                    }
                    ExceptionCode::InvalidInstruction => EmuError::Decode { pc },
                    _ => EmuError::Exit {
                        pc,
                        exit: VmExit::UnhandledException((code, value)),
                    },
                })
            }
            exit => Err(EmuError::Exit { pc, exit }),
        }
    }
}
