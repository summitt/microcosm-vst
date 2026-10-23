// Export decompiled C for every function plus a function list.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class ExportDecomp extends GhidraScript {
  public void run() throws Exception {
    String out = getScriptArgs()[0];
    DecompInterface di = new DecompInterface();
    di.openProgram(currentProgram);
    try (PrintWriter pw = new PrintWriter(new FileWriter(out + "/decomp.c"));
         PrintWriter fl = new PrintWriter(new FileWriter(out + "/functions.tsv"))) {
      for (Function f : currentProgram.getFunctionManager().getFunctions(true)) {
        if (monitor.isCancelled()) break;
        fl.printf("%s\t%s\t%d%n", f.getEntryPoint(), f.getName(), f.getBody().getNumAddresses());
        DecompileResults r = di.decompileFunction(f, 60, monitor);
        pw.printf("%n// ==== %s @ %s ====%n", f.getName(), f.getEntryPoint());
        if (r != null && r.decompileCompleted()) pw.println(r.getDecompiledFunction().getC());
        else pw.println("// decompile failed: " + (r == null ? "null" : r.getErrorMessage()));
      }
    }
  }
}
