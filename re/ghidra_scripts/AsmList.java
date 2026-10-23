// Print the disassembly of the functions at the given addresses (args: outfile addr...).
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import java.io.*;
public class AsmList extends GhidraScript {
  public void run() throws Exception {
    String[] a = getScriptArgs();
    try (PrintWriter pw = new PrintWriter(new FileWriter(a[0]))) {
      for (int i = 1; i < a.length; i++) {
        Function f = getFunctionContaining(toAddr(Long.parseLong(a[i], 16)));
        if (f == null) { pw.println("; no function at " + a[i]); continue; }
        pw.printf("%n; ==== %s @ %s ====%n", f.getName(), f.getEntryPoint());
        for (Instruction ins : currentProgram.getListing().getInstructions(f.getBody(), true))
          pw.printf("%s  %s%n", ins.getAddress(), ins);
      }
    }
  }
}
