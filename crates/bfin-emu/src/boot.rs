//! Boots the firmware to its post-init state: the C runtime and global constructors run from
//! the ELF entry, `main` runs until it hands over to the FreeRTOS scheduler, then the
//! Init_Task body runs to completion on its own task stack, then the first RTOS timer tick runs
//! ([`timer_tick`]) and silent audio blocks run until the control layer has scanned the pots
//! once (~30 ms, see `settle_pots`). The scheduler is never started; besides Init_Task only the
//! Audio_Process loop and the timer callback run during boot. Every stub and the boot sequence
//! are documented in `re/findings/emulator-boot.md`.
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
    run_init(m)?;
    // The first 1 ms tick after the scheduler starts: the control layer enters normal mode
    // (power-up preset, knob state) before anything else can reach it, as on the pedal.
    timer_tick(m).context("first RTOS timer tick (FUN_080e0bf0)")?;
    settle_pots(m).context("power-up pot scan")?;
    Ok(())
}

/// The first part of [`run`]: the C startup, `main` and Init_Task, stopping before the first
/// timer tick (the power-on state of the control layer: no mode entered, no tick run, sample
/// clock 0).
pub fn run_init(m: &mut Machine) -> anyhow::Result<()> {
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

/// Knob objects (8 pointers at 0x0800D860; struct layout in re/findings/controls.md).
const KNOBS: u32 = 0x0800_D860;
const KNOB_COUNT: u32 = 8;
/// Knob +0x22: pot reading at the previous scan, 0x472 until the first scan.
const KNOB_LAST_POT: u32 = 0x22;
const POT_NEVER_READ: u16 = 0x472;
/// The first scan comes ~31 ticks after power-up (observed: block 92).
const SETTLE_MAX_BLOCKS: usize = 1_000;

/// Runs silent audio blocks (with their control ticks) until the control layer has scanned every
/// pot once. The normal-mode tick reads the pots every 11 ticks (FUN_080d93b8 ->
/// FUN_080d8f94); a pot never read before (+0x22 = 0x472) counts as moved, so the first scan
/// sets every knob to its pot position and would overwrite a MIDI CC sent before it. On the
/// pedal that scan happens ~30 ms after power-up, before any MIDI can matter; here the pots read
/// 0 (the IO Handler task that samples them never runs), so every knob ends fully
/// counter-clockwise (Mix fully dry).
fn settle_pots(m: &mut Machine) -> Result<(), EmuError> {
    for _ in 0..SETTLE_MAX_BLOCKS {
        if pots_scanned(m)? {
            return Ok(());
        }
        crate::audio::process_block(m, &[[0; 2]; crate::audio::FRAMES])?;
    }
    Err(EmuError::Firmware {
        pc: m.pc(),
        msg: format!("pots not scanned after {SETTLE_MAX_BLOCKS} blocks"),
    })
}

fn pots_scanned(m: &Machine) -> Result<bool, EmuError> {
    for i in 0..KNOB_COUNT {
        let knob = m.try_read_u32(KNOBS + 4 * i)?;
        let b = m.try_read_bytes(knob + KNOB_LAST_POT, 2)?;
        if u16::from_le_bytes([b[0], b[1]]) == POT_NEVER_READ {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Loads the firmware, maps the rest of L1, installs the ROM, boot and RTOS hooks and the MMR
/// handler, and leaves PC at the ELF entry.
pub fn prepare(elf: &Path, mmr: Box<dyn MmrHandler>) -> anyhow::Result<Machine> {
    let mut m = Machine::load_elf(elf)?;
    for &(start, end) in L1_UNLOADED {
        m.map_ram(start, end - start)?;
    }
    install_hooks(&mut m, mmr);
    m.set_pc(ENTRY);
    Ok(m)
}

/// Loads a snapshot of a booted machine ([`Machine::save_snapshot`]) and puts back what a
/// snapshot does not hold, so the result runs blocks, MIDI and timer ticks as the saved machine
/// would: the ROM, boot and RTOS hooks, the MMR handler `mmr` (the caller supplies it in the
/// saved machine's state), and the parts of the unloaded L1 the firmware had not yet written
/// (never-written pages are not dumped).
pub fn restore(elf: &Path, dir: &Path, mmr: Box<dyn MmrHandler>) -> anyhow::Result<Machine> {
    let mut m = Machine::load_snapshot(elf, dir)?;
    for &(start, end) in L1_UNLOADED {
        let mut a = start;
        while a < end {
            if m.try_read_bytes(a, 1).is_ok() {
                a += 1;
                continue;
            }
            let run = a;
            while a < end && m.try_read_bytes(a, 1).is_err() {
                a += 1;
            }
            m.map_ram(run, a - run)?;
        }
    }
    install_hooks(&mut m, mmr);
    Ok(m)
}

/// The ROM, boot and RTOS hooks and the MMR handler (everything [`prepare`] adds besides memory).
fn install_hooks(m: &mut Machine, mmr: Box<dyn MmrHandler>) {
    crate::rom::install_all(m);
    m.set_mmr_handler(mmr);
    m.hook(RAISE_IVG15, enter_ivg15);
    for &(addr, _, f) in RTOS_HOOKS {
        m.hook(addr, f);
    }
    for &(addr, f) in FATAL_HOOKS {
        m.hook(addr, f);
    }
}

/// Peripheral registers the firmware reads (boot, audio blocks, MIDI, preset loads), with the
/// values it sees. Every register below is read at least once (found by running with unknown
/// reads as errors). Only registers listed here read back what the firmware writes to them
/// ([`DefaultMmr`]); write-1-to-clear status registers are modelled as such (`set_w1c`). Names
/// come from the code that uses them (the BF70x HRM is not available): CONFIDENCE medium where
/// the access pattern matches the ADI register layout, low otherwise. A read of any other MMR
/// stops execution with `UnmappedRead`.
pub fn boot_mmr() -> DefaultMmr {
    let mut m = DefaultMmr::default();
    // ---- core MMRs (Blackfin core MMR offsets, base 0x1FC00000) ----
    // DMEM_CONTROL / IMEM_CONTROL: the startup (FUN_11a00684, FUN_11a014b8, FUN_11a002a8)
    // read-modify-writes them while setting up L1 and the CPLBs. Reset value assumed 0.
    m.set(0x1FC0_0004, 0); // DMEM_CONTROL
    m.set(0x1FC0_1004, 0); // IMEM_CONTROL

    // EVT15: the startup stores the IVG15 vector (0x11A000CA) here and `enter_ivg15` reads it
    // back to take the RAISE 15. EVT3: the interrupt-vector install helper FUN_080efe6a returns
    // the previous vector (read after the startup wrote it). Reset values assumed 0.
    m.set(0x1FC0_200C, 0); // EVT3
    m.set(EVT15, 0);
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

    // Control register at 0x20004000: FUN_080f91aa sets / clears bit 0 (read-modify-write).
    // Name unknown, CONFIDENCE low; reset value assumed 0.
    m.set(0x2000_4000, 0);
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
    // MSTRSTAT = 0x3E and ISTAT = 0xFF write-1-to-clear, FIFOCTL flush bits 0-1). ISTAT is
    // written but never read, so it is not listed.
    m.set(0x2004_A004, 0); // TWI_CTL
    m.set(0x2004_A014, 0); // TWI_MSTRCTL (read-modify-written by FUN_080ebd3c)

    // TWI_MSTRSTAT (read by FUN_080ec19a): write-1-to-clear; no transfer ever runs, so it reads
    // 0 (no error, not busy) after the reset's clear. CONFIDENCE medium.
    m.set_w1c(0x2004_A018, 0);
    m.set(0x2004_A028, 0); // TWI_FIFOCTL

    // TWI_FIFOSTAT: polled before each byte (0x080EBDDE); 0 = transmit FIFO empty.
    m.set(0x2004_A02C, 0);
    // Two instances of a peripheral at 0x2004E000 / 0x2004E080 (FUN_080eb252 / FUN_080eb090
    // read-modify-write +0x0, +0x4 and +0x20). Name unknown, CONFIDENCE low; reset value 0.
    for base in [0x2004_E000, 0x2004_E080] {
        m.set(base, 0);
        m.set(base + 0x4, 0);
        m.set(base + 0x20, 0);
    }
    // SPI (adi_spi, register block at 0x20056004): CTL / RXCTL / TXCTL read-modify-written by
    // FUN_080e997c / FUN_080e94a6 / FUN_080e991c (ADI SPI layout, CONFIDENCE medium) and the
    // status polled by the transfer start FUN_080ea488.
    m.set(0x2005_6004, 0); // SPI_CTL
    m.set(0x2005_6008, 0); // SPI_RXCTL
    m.set(0x2005_600C, 0); // SPI_TXCTL
    m.set(0x2005_6040, 0); // SPI_STAT

    // Peripheral at 0x2005F000: FUN_080ed34e read-modify-writes +0x4 (bits 4-5) and +0x10.
    // Name unknown, CONFIDENCE low; reset value 0.
    m.set(0x2005_F004, 0);
    m.set(0x2005_F010, 0);
    // Peripheral at 0x20074000 opened by FUN_080e8014 (CTL = 0x2029, +8 = 0x2FFFF; FUN_080e7f74
    // read-modify-writes CTL); the status word at +0xC is read and written back
    // (write-1-to-clear). Name unknown, CONFIDENCE low.
    m.set(0x2007_4000, 0);
    m.set_w1c(0x2007_400C, 0);
    // DMA channel status (ADI DMA layout, STAT at +0x30: bits 0-2 IRQDONE / ERR / PIRQ are
    // write-1-to-clear, bits 8-10 RUN = 0 idle) of the two channels the SPORT driver
    // FUN_080f522e checks before queueing a buffer. No DMA runs: idle, no flags. CONFIDENCE
    // medium.
    m.set_w1c(0x2007_E030, 0);
    m.set_w1c(0x2007_F030, 0);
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

/// Initial frame pxPortInitialiseStack builds below a task's stack top (left intact by
/// [`run_task_iteration`], so [`tasks`] keeps working).
const TASK_FRAME: u32 = 0xC0;
/// A task prologue (LINK, loading its pointer registers) runs in a few instructions.
const PROLOGUE_BUDGET: u64 = 100;

/// Runs one iteration of a FreeRTOS task's endless loop, as the scheduler would after the task's
/// blocking call returns: from the task function `entry`, on the task's own stack (below its
/// initial frame), through the prologue to `loop_top`, then once around the loop back to
/// `loop_top`. Blocking calls in the loop are the [`RTOS_HOOKS`] (a semaphore take succeeds at
/// once), so each iteration does the work of one wake-up.
pub(crate) fn run_task_iteration(
    m: &mut Machine,
    entry: u32,
    loop_top: u32,
    budget: u64,
) -> Result<(), EmuError> {
    start_task_iteration(m, entry, loop_top)?;
    m.run_until(loop_top, budget)
}

/// The first part of [`run_task_iteration`]: enters the task on its own stack and runs the
/// prologue to `loop_top`, then one instruction past it (so that a later `run_until(loop_top)`
/// stops at the next arrival).
pub(crate) fn start_task_iteration(
    m: &mut Machine,
    entry: u32,
    loop_top: u32,
) -> Result<(), EmuError> {
    enter_task_stack(m, entry)?;
    m.set_pc(entry);
    m.run_until(loop_top, PROLOGUE_BUDGET)?;
    m.step()
}

/// The FreeRTOS software timer "AutoReload" (handle at 0x080120B4) that `main` creates with a
/// period of 1 tick and Init_Task starts; its callback FUN_080e0bf0 drives the control layer:
/// every tick it calls the tempo clock FUN_080da01e(app, _, 4) (which runs the current mode's
/// tick, slot +0x18: pending preset loads, preset step clock, envelope/level logic), and every
/// 12th tick FUN_080d77dc. The very first tick enters normal mode (FUN_080de74e: power-up
/// preset 20, knob-derived gains). See re/findings/midi-input.md.
const TIMER_HANDLE: u32 = 0x0801_20B4;
const TIMER_CALLBACK: u32 = 0x080E_0BF0;
/// One callback costs ~500-10 000 instructions (~30 000 for the first).
const TIMER_BUDGET: u64 = 10_000_000;
/// The task the callback borrows a stack from (see [`timer_tick`]).
const TIMER_STACK_TASK: u32 = 0x080E_0A74;

/// Samples per RTOS tick: the port programs the core timer with period 400 000 core cycles
/// (FUN_080e4558), 1 ms at the BF70x's 400 MHz core clock (CONFIDENCE medium: the core clock is
/// set by the LDR init block, not visible in the ELF), i.e. 48 samples at 48 kHz.
pub const TICK_SAMPLES: u32 = 48;

/// Runs the RTOS timer callback once, as the timer service task would when the 1 ms
/// "AutoReload" timer expires. The timer service task does not exist (it is created when the
/// scheduler starts), so the callback runs on the `Audio_Process` task's stack below its initial
/// frame, where nothing is live between that task's loop iterations.
pub fn timer_tick(m: &mut Machine) -> Result<(), EmuError> {
    let handle = m.try_read_u32(TIMER_HANDLE)?;
    enter_task_stack(m, TIMER_STACK_TASK)?;
    m.call(TIMER_CALLBACK, &[handle], TIMER_BUDGET)?;
    Ok(())
}

/// [`timer_tick`], calling `at(machine, pc)` whenever the tick reaches one of `stops` (before
/// the instruction there runs; see [`Machine::call_observed`]).
pub fn timer_tick_observed(
    m: &mut Machine,
    stops: &[u32],
    at: &mut dyn FnMut(&mut Machine, u32),
) -> Result<(), EmuError> {
    let handle = m.try_read_u32(TIMER_HANDLE)?;
    enter_task_stack(m, TIMER_STACK_TASK)?;
    m.call_observed(TIMER_CALLBACK, &[handle], TIMER_BUDGET, stops, at)?;
    Ok(())
}

/// Points SP below the initial frame of the task whose function is `entry` (FP = 0).
fn enter_task_stack(m: &mut Machine, entry: u32) -> Result<(), EmuError> {
    let stack_top = tasks(m)?
        .into_iter()
        .find(|t| t.entry == entry)
        .map(|t| t.stack_top)
        .ok_or_else(|| EmuError::Firmware {
            pc: entry,
            msg: format!("task {entry:#010x} not created (machine not booted?)"),
        })?;
    m.set_reg(Reg::SP, stack_top - TASK_FRAME);
    m.set_reg(Reg::FP, 0);
    Ok(())
}
