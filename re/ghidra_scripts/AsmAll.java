// Dump every instruction as "addr<TAB>function<TAB>text" (arg: outfile).
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import java.io.*;
public class AsmAll extends GhidraScript {
  public void run() throws Exception {
    try (PrintWriter pw = new PrintWriter(new FileWriter(getScriptArgs()[0]))) {
      for (Instruction ins : currentProgram.getListing().getInstructions(true)) {
        Function f = getFunctionContaining(ins.getAddress());
        pw.printf("%s\t%s\t%s%n", ins.getAddress(), f == null ? "-" : f.getName(), ins);
      }
    }
  }
}
