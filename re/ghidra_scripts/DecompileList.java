// Decompile the functions at the given addresses (args: outfile addr...).
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class DecompileList extends GhidraScript {
  public void run() throws Exception {
    String[] a = getScriptArgs();
    DecompInterface di = new DecompInterface();
    di.openProgram(currentProgram);
    try (PrintWriter pw = new PrintWriter(new FileWriter(a[0]))) {
      for (int i = 1; i < a.length; i++) {
        Function f = getFunctionContaining(toAddr(Long.parseLong(a[i], 16)));
        if (f == null) {
          new ghidra.app.cmd.disassemble.DisassembleCommand(toAddr(Long.parseLong(a[i], 16)), null, true).applyTo(currentProgram, monitor);
          new ghidra.app.cmd.function.CreateFunctionCmd(toAddr(Long.parseLong(a[i], 16))).applyTo(currentProgram, monitor);
          f = getFunctionAt(toAddr(Long.parseLong(a[i], 16)));
        }
        if (f == null) { pw.println("// no function at " + a[i]); continue; }
        DecompileResults r = di.decompileFunction(f, 120, monitor);
        pw.printf("%n// ==== %s @ %s ====%n", f.getName(), f.getEntryPoint());
        pw.println(r.decompileCompleted() ? r.getDecompiledFunction().getC() : "// failed " + r.getErrorMessage());
      }
    }
  }
}
