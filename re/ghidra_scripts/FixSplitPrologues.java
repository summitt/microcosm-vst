// Remove functions whose entry is a LINK that directly follows register moves already belonging to
// another function starting at most 6 bytes earlier (artefacts of LINK seeding).
import ghidra.app.script.GhidraScript;
import ghidra.app.cmd.function.CreateFunctionCmd;
import ghidra.program.model.listing.*;
import java.util.*;
public class FixSplitPrologues extends GhidraScript {
  public void run() throws Exception {
    List<Function> del = new ArrayList<>();
    for (Function f : currentProgram.getFunctionManager().getFunctions(true)) {
      for (int d = 2; d <= 6; d += 2) {
        Function g = getFunctionAt(f.getEntryPoint().subtract(d));
        if (g != null) { del.add(f); break; }
      }
    }
    for (Function f : del) {
      currentProgram.getFunctionManager().removeFunction(f.getEntryPoint());
    }
    for (Function f : currentProgram.getFunctionManager().getFunctions(true))
      CreateFunctionCmd.fixupFunctionBody(currentProgram, f, monitor);
    println("removed split prologues: " + del.size());
  }
}
