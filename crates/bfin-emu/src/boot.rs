//! Boots the firmware to its post-init state: the C runtime and global constructors run from
//! the ELF entry, `main` runs until it hands over to the FreeRTOS scheduler, and then the
//! Init_Task body runs to completion on its own task stack. The scheduler is never started; no
//! task other than Init_Task runs. Every stub and the boot sequence are documented in
//! `re/findings/emulator-boot.md`.
//!
//! FreeRTOS objects (tasks, queues, semaphores, timers) are created by the firmware's own
//! FreeRTOS code, which works before the scheduler starts; only the calls that would block or
//! yield are replaced (see `RTOS_HOOKS`). The hooks stay installed on the returned machine.

use std::path::Path;

use anyhow::Context;

use crate::error::EmuError;
use crate::machine::Machine;
use crate::mmr::{DefaultMmr, MmrHandler};
use crate::reg::Reg;

const ENTRY: u32 = 0x11A0_0000;
/// `vTaskStartScheduler` (called at the end of `main` FUN_080e1008, never returns).
const START_SCHEDULER: u32 = 0x080E_686A;
/// Init_Task body, created by `main` with priority 7 (clamped to 6) and a 2000-word stack.
const INIT_TASK: u32 = 0x080E_0D68;
/// Instruction budgets. Observed (deterministic): 185 245 instructions from the entry to
/// vTaskStartScheduler, 32 444 909 in all after Init_Task.
const STARTUP_BUDGET: u64 = 20_000_000;
const INIT_TASK_BUDGET: u64 = 200_000_000;

/// L1 not covered by the ELF. Sizes from the startup's L1 parity scrub FUN_11a014b8, which
/// reads and rewrites every word of each bank: data A 0x2000 words at 0x11800000, data B 0x2000
/// words at 0x11900000, scratch 0x800 words at 0x11B00000, instruction 0x4000 words at
/// 0x11A00000. The startup stack (SP = 0x11803FFC) and the C heap (0x11903800, 0x7FC bytes, from
/// the heap table at 0x11902528) live in the unloaded parts.
const L1_UNLOADED: &[(u32, u32)] = &[
    (0x1180_3800, 0x1180_8000),
    (0x1190_3800, 0x1190_8000),
    (0x11A0_C000, 0x11A1_0000),
];

/// `RAISE 0xf` in the startup (entry+0xBC). The startup then does `RETI = 0x11A000C8; RTI`, so
/// the core leaves the reset level and takes the pending IVG15 at once: execution continues at
/// the IVG15 vector the startup wrote to EVT15, where the C runtime runs at the lowest interrupt
/// level. Interrupt entry is not emulated, so the hook jumps there directly.
const RAISE_IVG15: u32 = 0x11A0_00BC;
/// EVT15: core event vector table entry for IVG15 (EVT0 is at 0x1FC02000, 4 bytes per level);
/// the startup stores 0x11A000CA there (0x11A00088).
const EVT15: u32 = 0x1FC0_203C;

fn enter_ivg15(m: &mut Machine) -> Result<(), EmuError> {
    let handler = m.try_read_u32(EVT15)?;
    m.set_pc(handler);
    Ok(())
}

/// FreeRTOS calls replaced during boot (the scheduler is not running, so these cannot work):
const RTOS_HOOKS: &[(u32, &str, crate::RomFn)] = &[
    // xQueueSemaphoreTake(sem, ticks): would block and yield (RAISE 14). Returns pdTRUE.
    (0x080E_528A, "xQueueSemaphoreTake", rtos_take),
    // vTaskDelayUntil(&wake, ticks): Init_Task ends with an infinite delay. Returns at once.
    (0x080E_72F0, "vTaskDelayUntil", rtos_return),
    // FatFs f_mount(fs, path, opt=1) FUN_080d2a38: Init_Task retries it until the SD card mounts
    // (`do { r = f_mount(&fs, "", 1); } while (r != 0)`), which needs an SD card behind the MSI
    // host (DesignWare-style, 0x20076000). Returns FR_OK without registering the volume, so
    // FatFs[0] (0x119037F8) stays NULL and every later file call fails with FR_NOT_ENABLED
    // before touching the disk: the firmware boots as with an SD card holding no files.
    (0x080D_2A38, "f_mount", fatfs_mount),
];

fn fatfs_mount(m: &mut Machine) -> Result<(), EmuError> {
    m.set_reg(Reg::R(0), 0); // FR_OK
    Ok(())
}

fn rtos_take(m: &mut Machine) -> Result<(), EmuError> {
    m.set_reg(Reg::R(0), 1);
    Ok(())
}

fn rtos_return(_: &mut Machine) -> Result<(), EmuError> {
    Ok(())
}

/// Fatal paths turned into errors instead of idle loops.
const FATAL_HOOKS: &[(u32, crate::RomFn)] = &[
    // vAssertCalled(file, line): FreeRTOS configASSERT, spins forever.
    (0x080E_20E8, freertos_assert),
    // adi_fatal_error-style handler: saves R0-R2/RETS at 0x118037F0, then IDLE forever
    // (e.g. operator new failing, FUN_080ef210).
    (0x11A0_08F4, fatal_error),
];

fn freertos_assert(m: &mut Machine) -> Result<(), EmuError> {
    let file = read_cstr(m, m.reg(Reg::R(0)));
    let line = m.reg(Reg::R(1));
    Err(EmuError::Firmware {
        pc: m.reg(Reg::RETS),
        msg: format!("configASSERT failed at {file}:{line}"),
    })
}

fn fatal_error(m: &mut Machine) -> Result<(), EmuError> {
    let (a, b, c) = (m.reg(Reg::R(0)), m.reg(Reg::R(1)), m.reg(Reg::R(2)));
    Err(EmuError::Firmware {
        pc: m.reg(Reg::RETS),
        msg: format!("fatal error ({a:#x}, {b:#x}, {c:#x})"),
    })
}

fn read_cstr(m: &Machine, mut a: u32) -> String {
    let mut s = Vec::new();
    while let Ok(b) = m.try_read_bytes(a, 1) {
        if b[0] == 0 || s.len() >= 256 {
            break;
        }
        s.push(b[0]);
        a += 1;
    }
    String::from_utf8_lossy(&s).into_owned()
}

/// Boots with the default peripheral model ([`boot_mmr`]).
pub fn boot(elf: &Path) -> anyhow::Result<Machine> {
    boot_with_mmr(elf, Box::new(boot_mmr()))
}

/// Boots with a caller-supplied peripheral model.
pub fn boot_with_mmr(elf: &Path, mmr: Box<dyn MmrHandler>) -> anyhow::Result<Machine> {
    let mut m = prepare(elf, mmr)?;
    run(&mut m)?;
    Ok(m)
}

/// Runs a [`prepare`]d machine to the post-init state. On error the machine is left where it
/// stopped (for diagnosis).
pub fn run(m: &mut Machine) -> anyhow::Result<()> {
    m.run_until(START_SCHEDULER, STARTUP_BUDGET)
        .context("C startup and main (entry -> vTaskStartScheduler)")?;
    // Run Init_Task on the stack FreeRTOS allocated for it: the newest task, pxCurrentTCB.
    let tcb = m.try_read_u32(PX_CURRENT_TCB)?;
    let task = task_at(m, tcb)?;
    anyhow::ensure!(
        task.name == "Init_Task" && task.entry == INIT_TASK,
        "pxCurrentTCB is {task:?}, expected Init_Task"
    );
    m.set_reg(Reg::SP, task.stack_top);
    m.set_reg(Reg::FP, 0);
    m.call(INIT_TASK, &[0], INIT_TASK_BUDGET)
        .context("Init_Task (FUN_080e0d68)")?;
    Ok(())
}

/// Loads the firmware, maps the rest of L1, installs the ROM, boot and RTOS hooks and the MMR
/// handler, and leaves PC at the ELF entry.
pub fn prepare(elf: &Path, mmr: Box<dyn MmrHandler>) -> anyhow::Result<Machine> {
    let mut m = Machine::load_elf(elf)?;
    crate::rom::install_all(&mut m);
    for &(start, end) in L1_UNLOADED {
        m.map_ram(start, end - start)?;
    }
    m.set_mmr_handler(mmr);
    m.hook(RAISE_IVG15, enter_ivg15);
    for &(addr, _, f) in RTOS_HOOKS {
        m.hook(addr, f);
    }
    for &(addr, f) in FATAL_HOOKS {
        m.hook(addr, f);
    }
    m.set_pc(ENTRY);
    Ok(m)
}

/// Peripheral registers the boot path reads, with the values it sees. Every register below is
/// read at least once between the entry and the end of Init_Task (found by running the boot with
/// unknown reads as errors); writes read back. Names come from the code that uses them (the BF70x
/// HRM is not available): CONFIDENCE medium where the access pattern matches the ADI register
/// layout, low otherwise. A read of any other MMR stops the boot with `UnmappedRead`.
pub fn boot_mmr() -> DefaultMmr {
    let mut m = DefaultMmr::default();
    // ---- core MMRs (Blackfin core MMR offsets, base 0x1FC00000) ----
    // DMEM_CONTROL / IMEM_CONTROL: the startup (FUN_11a00684, FUN_11a014b8, FUN_11a002a8)
    // read-modify-writes them while setting up L1 and the CPLBs. Reset value assumed 0.
    m.set(0x1FC0_0004, 0); // DMEM_CONTROL
    m.set(0x1FC0_1004, 0); // IMEM_CONTROL
                           // IPEND: FreeRTOS critical-section helpers (FUN_080edfc0 / FUN_080ee004) test
                           // `IPEND & ~(IVG15 | bit 4)` to tell task level from interrupt level. Tasks and the C runtime
                           // run at IVG15 after the startup's RAISE 15, so IVG15 (bit 15) is the only active level.
    m.set(0x1FC0_2108, 1 << 15); // IPEND
                                 // ---- system MMRs ----
                                 // Startup L1 parity scrub FUN_11a014b8: bit 16 clear -> rewrite every L1 word (harmless).
    m.set(0x2000_0060, 0);
    // CGU0 (base 0x20002000; FUN_080f79f4 decodes CTL MSEL 0x7F00 and DIV CSEL/SYSSEL/S0SEL/...):
    // CGU0_STAT: bit 0 clear = PLL not enabled -> every derived clock equals CLKIN (25 MHz,
    // FUN_080f7744(0, 25000000)). The real PLL setting is made by the LDR's init block, which
    // the emulator does not run; CONFIDENCE low (affects only clock bookkeeping, not audio).
    m.set(0x2000_2008, 0); // CGU0_STAT
                           // SEC0 (system event controller): GCTL / GSTAT read-modify-written by FUN_080f8c5a /
                           // FUN_080f8b58; SCTL[n] = 0x20004800 + 8n (n < 0x6B) read-modify-written by FUN_080f8d2c
                           // (core target, bits 24-27) and FUN_080f8f20 (enable, bit 0) for each installed interrupt.
    m.set(0x2000_4400, 0); // SEC0_GCTL
    m.set(0x2000_4404, 0); // SEC0_GSTAT
    for n in [1, 26, 32, 33, 34, 35, 41, 42, 43, 48, 60, 62] {
        m.set(0x2000_4800 + 8 * n, 0); // SEC0_SCTL[n]
    }
    // GPIO ports A/B/C (base 0x20040000, stride 0x80; FUN_080eed74 sets/clears bits through
    // the INEN register, FUN_080ee9ce reads DATA): all inputs read low.
    m.set(0x2004_000C, 0); // PORTA_DATA (read by the IO code at 0x11A0AF24)
    m.set(0x2004_0024, 0); // PORTA_INEN
    m.set(0x2004_00A4, 0); // PORTB_INEN
    m.set(0x2004_0124, 0); // PORTC_INEN
                           // TWI (I2C master, 16-bit registers, base 0x2004A000; FUN_080ebfb2 resets it: IMSK = 0,
                           // MSTRSTAT = 0x3E and ISTAT = 0xFF write-1-to-clear, FIFOCTL flush bits 0-1).
    m.set(0x2004_A004, 0); // TWI_CTL
    m.set(0x2004_A028, 0); // TWI_FIFOCTL
                           // TWI_FIFOSTAT: polled before each byte (0x080EBDDE); 0 = transmit FIFO empty.
    m.set(0x2004_A02C, 0);
    // SPI (adi_spi transfer start FUN_080ea488, register block at 0x20056004): status.
    m.set(0x2005_6040, 0); // SPI_STAT
                           // Peripheral at 0x20074000 opened by FUN_080e8014 (CTL = 0x2029, +8 = 0x2FFFF): the status
                           // word at +0xC is read and written back (write-1-to-clear). Name unknown.
    m.set(0x2007_400C, 0);
    m
}

// ---- FreeRTOS task introspection --------------------------------------------------------

/// FreeRTOS kernel variables (FreeRTOS 10.0.0, located from prvAddNewTaskToReadyList
/// FUN_080e66f0).
const PX_CURRENT_TCB: u32 = 0x1190_1EF4;
/// pxReadyTasksLists[configMAX_PRIORITIES = 7], 20-byte List_t each.
const READY_LISTS: u32 = 0x1180_34C8;
const MAX_PRIORITIES: u32 = 7;

/// A FreeRTOS task as created by the firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub priority: u32,
    /// TCB address (the task handle).
    pub tcb: u32,
    /// Task function, from the initial stack frame (valid until the task first runs).
    pub entry: u32,
    /// Initial stack top (8-byte aligned end of the task's stack).
    pub stack_top: u32,
}

/// TCB layout (prvInitialiseNewTask FUN_080e5b38): +0x00 pxTopOfStack, +0x2C uxPriority,
/// +0x30 pxStack, +0x34 pcTaskName[10]. pxPortInitialiseStack FUN_080e43a6 builds a 0xBC-byte
/// frame below the aligned top with the task function at top - 0x10.
fn task_at(m: &Machine, tcb: u32) -> Result<Task, EmuError> {
    let sp = m.try_read_u32(tcb)?;
    let top = sp + 0xBC;
    Ok(Task {
        name: read_cstr(m, tcb + 0x34).chars().take(10).collect(),
        priority: m.try_read_u32(tcb + 0x2C)?,
        tcb,
        entry: m.try_read_u32(top - 0x10)?,
        stack_top: top,
    })
}

/// Every task in the ready lists (all created tasks, since the scheduler never ran), highest
/// priority first.
pub fn tasks(m: &Machine) -> Result<Vec<Task>, EmuError> {
    let mut out = Vec::new();
    for prio in (0..MAX_PRIORITIES).rev() {
        let list = READY_LISTS + prio * 20;
        let end = list + 8; // xListEnd
        let n = m.try_read_u32(list)?;
        let mut item = m.try_read_u32(end + 4)?; // xListEnd.pxNext
        for _ in 0..n {
            let tcb = m.try_read_u32(item + 12)?; // pvOwner
            out.push(task_at(m, tcb)?);
            item = m.try_read_u32(item + 4)?;
        }
    }
    Ok(out)
}
