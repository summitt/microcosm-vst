// Clear the no-return flag on every function in the (unloaded) ROM range after analysis.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
public class RomNoReturnOff extends GhidraScript {
  public void run() throws Exception {
    int n = 0;
    for (Function f : currentProgram.getFunctionManager().getFunctions(true)) {
      long a = f.getEntryPoint().getOffset();
      if (a >= 0x04000000L && a < 0x04080000L && f.hasNoReturn()) { f.setNoReturn(false); n++; }
    }
    println("cleared noreturn on " + n);
  }
}
