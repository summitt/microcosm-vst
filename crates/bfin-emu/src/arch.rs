//! Builds an icicle CPU for bare-metal Blackfin from the SLEIGH spec in `sleigh/`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context};
use icicle_cpu::{cpu::CallCov, lifter, Arch, Cpu};
use icicle_vm::Vm;

const LANGUAGE_ID: &str = "Blackfin:LE:32:default";

fn ldefs_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("sleigh/blackfin.ldefs")
}

/// Compiles the Blackfin spec and returns an icicle VM with no memory mapped.
pub(crate) fn build_vm() -> anyhow::Result<Vm> {
    let mut lang = sleigh_compile::SleighLanguageBuilder::new(ldefs_path(), LANGUAGE_ID)
        .build()
        .map_err(|e| anyhow!("compiling Blackfin SLEIGH spec: {e}"))?;

    let reg_next_pc = lang
        .sleigh
        .add_custom_reg("NEXT_PC", 8)
        .context("adding NEXT_PC varnode")?;

    let arch = Arch {
        triple: target_lexicon::Triple::unknown(),
        reg_pc: lang.pc,
        reg_next_pc,
        reg_sp: lang.sp,
        reg_isa_mode: None,
        isa_mode_context: vec![lang.initial_ctx],
        reg_init: vec![],
        temporaries: vec![],
        calling_cov: CallCov {
            integers: lang.default_calling_cov.int_args,
            stack_align: 4,
            stack_offset: 0,
        },
        on_boot: |cpu, entry| {
            cpu.reset();
            cpu.write_pc(entry);
        },
        sleigh: lang.sleigh,
    };

    let cpu = Cpu::new_boxed(arch);
    let lifter = lifter::BlockLifter::new(
        lifter::Settings::default(),
        lifter::InstructionLifter::new(),
    );
    let mut vm = Vm::new(cpu, lifter);
    // The interpreter is enough for now; the JIT is a later performance step.
    vm.enable_jit = false;
    Ok(vm)
}
