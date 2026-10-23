use icicle_vm::VmExit;

/// Why execution stopped abnormally.
#[derive(Debug, thiserror::Error)]
pub enum EmuError {
    /// The instruction budget ran out; `pc` is where execution would resume.
    #[error("budget exhausted after {executed} instructions at {pc:#010x}")]
    Budget { pc: u32, executed: u64 },
    /// Control entered the boot ROM at `target` and no HLE handler is registered.
    /// `pc` is RETS at entry: the return address of the CALL (the instruction after it), or
    /// `0xFFFF_FFF0` (the return sentinel) when the host called the ROM address directly.
    #[error("unimplemented ROM function {target:#010x} (called from {pc:#010x})")]
    UnimplementedRom { pc: u32, target: u32 },
    #[error("read of unmapped memory {addr:#010x} at {pc:#010x}")]
    UnmappedRead { pc: u32, addr: u32 },
    #[error("write to unmapped memory {addr:#010x} at {pc:#010x}")]
    UnmappedWrite { pc: u32, addr: u32 },
    #[error("undecodable instruction at {pc:#010x}")]
    Decode { pc: u32 },
    /// The firmware reported a fatal condition through a hooked handler (failed assertion, fatal
    /// error); `pc` is the handler's return address.
    #[error("firmware error (called from {pc:#010x}): {msg}")]
    Firmware { pc: u32, msg: String },
    /// Any other VM stop (unimplemented user op, halt, ...), with the raw exit.
    #[error("emulator stopped at {pc:#010x}: {exit:?}")]
    Exit { pc: u32, exit: VmExit },
}
