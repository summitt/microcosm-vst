// After analysis: shrink every ROM-range function body to its entry halfword (analysis grows them over the
// unloaded ROM, which swallowed f_add at 0x040218E2 into f_sub) and clear no-return flags. Run DefineRom after.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
public class RomFixups extends GhidraScript {
  public void run() throws Exception {
    int n = 0;
    for (Function f : currentProgram.getFunctionManager().getFunctions(true)) {
      long a = f.getEntryPoint().getOffset();
      if (a < 0x04000000L || a >= 0x04080000L) continue;
      f.setBody(new AddressSet(f.getEntryPoint(), f.getEntryPoint().add(1)));
      f.setNoReturn(false);
      n++;
    }
    println("ROM bodies shrunk: " + n);
  }
}
