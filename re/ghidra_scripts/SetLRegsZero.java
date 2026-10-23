// CCES ABI: L0-L3 are zero (linear addressing) at every function boundary.
// Record that as a register-value assumption over all initialized memory so the
// decompiler drops the circular-buffer fallbacks.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.lang.Register;
import ghidra.program.model.listing.ProgramContext;
import ghidra.program.model.mem.MemoryBlock;
import java.math.BigInteger;
public class SetLRegsZero extends GhidraScript {
  public void run() throws Exception {
    ProgramContext ctx = currentProgram.getProgramContext();
    for (String n : new String[] {"L0", "L1", "L2", "L3"}) {
      Register r = currentProgram.getRegister(n);
      for (MemoryBlock b : currentProgram.getMemory().getBlocks()) {
        if (b.isInitialized()) ctx.setValue(r, b.getStart(), b.getEnd(), BigInteger.ZERO);
      }
    }
    println("L0-L3 set to 0");
  }
}
