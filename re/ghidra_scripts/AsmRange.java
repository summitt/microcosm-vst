// Print instructions in [start, end) (args: outfile start end), disassembling as needed (not saved with -readOnly).
import ghidra.app.script.GhidraScript;
import ghidra.app.cmd.disassemble.DisassembleCommand;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import java.io.*;
public class AsmRange extends GhidraScript {
  public void run() throws Exception {
    String[] a = getScriptArgs();
    Address s = toAddr(Long.parseLong(a[1], 16)), e = toAddr(Long.parseLong(a[2], 16));
    new DisassembleCommand(new AddressSet(s, e), null, true).applyTo(currentProgram, monitor);
    try (PrintWriter pw = new PrintWriter(new FileWriter(a[0]))) {
      for (Instruction ins : currentProgram.getListing().getInstructions(new AddressSet(s, e), true))
        pw.printf("%s  %s%n", ins.getAddress(), ins);
    }
  }
}
