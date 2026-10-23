// Create functions at LINK prologues (bytes 00 E8) in the code regions, then re-analyze.
// CCES often emits register moves (e.g. "P1 = R0", 0x3xxx) before LINK; the entry is moved back over
// up to three such moves when the halfword before them ends the previous routine (RTS, RTI, NOP, JUMP.S).
import ghidra.app.script.GhidraScript;
import ghidra.app.cmd.function.CreateFunctionCmd;
import ghidra.app.cmd.disassemble.DisassembleCommand;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.mem.*;
public class SeedLinkFunctions extends GhidraScript {
  Memory mem;
  int hw(long a) throws Exception { Address ad = toAddr(a); return (mem.getByte(ad) & 0xff) | ((mem.getByte(ad.add(1)) & 0xff) << 8); }
  boolean isEnd(int h) { return h == 0x0010 || h == 0x0011 || h == 0x0000 || (h >> 12) == 2; }
  public void run() throws Exception {
    long[][] code = {{0x080b79b0L,0x080f2400L},{0x11a00000L,0x11a0c000L},{0x8c040900L,0x8c055a10L}};
    mem = currentProgram.getMemory();
    int n = 0, moved = 0;
    for (long[] r : code) {
      for (long a = r[0] + 8; a + 4 <= r[1]; a += 2) {
        try {
          if (hw(a) != 0xe800) continue;
          long s = a;
          for (int k = 0; k < 3; k++) {
            if (((hw(s - 2) >> 12) == 3) && isEnd(hw(s - 4))) s -= 2; else break;
          }
          Function cont = getFunctionContaining(toAddr(s));
          if (cont != null) continue;
          Instruction ex = getInstructionContaining(toAddr(s));
          if (ex != null && !ex.getAddress().equals(toAddr(s))) continue;
          if (s != a) moved++;
          new DisassembleCommand(toAddr(s), null, true).applyTo(currentProgram, monitor);
          new CreateFunctionCmd(toAddr(s)).applyTo(currentProgram, monitor);
          n++;
        } catch (MemoryAccessException e) {}
      }
    }
    println("seeded " + n + " (" + moved + " moved back over register moves)");
    analyzeChanges(currentProgram);
  }
}
