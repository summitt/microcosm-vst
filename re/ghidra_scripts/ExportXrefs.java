// Dump every reference as from_addr, from_function, to_addr, ref_type.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.symbol.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class ExportXrefs extends GhidraScript {
  public void run() throws Exception {
    try (PrintWriter pw = new PrintWriter(new FileWriter(getScriptArgs()[0] + "/xrefs.tsv"))) {
      ReferenceIterator it = currentProgram.getReferenceManager().getReferenceIterator(currentProgram.getMinAddress());
      while (it.hasNext()) {
        Reference r = it.next();
        Function f = getFunctionContaining(r.getFromAddress());
        pw.printf("%s\t%s\t%s\t%s%n", r.getFromAddress(), f == null ? "-" : f.getName(), r.getToAddress(), r.getReferenceType());
      }
    }
  }
}
