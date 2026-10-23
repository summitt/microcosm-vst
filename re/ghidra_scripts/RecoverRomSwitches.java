// Recover jump tables for the BF70x ROM sparse-switch helper (JUMP.A 0x04022A84).
// The table pointer is the nearest preceding "P0 = imm32"; layout {n, key[n], default, target[n]}.
import ghidra.app.script.GhidraScript;
import ghidra.app.cmd.disassemble.DisassembleCommand;
import ghidra.app.cmd.function.CreateFunctionCmd;
import ghidra.program.model.address.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.pcode.JumpTable;
import ghidra.program.model.symbol.RefType;
import ghidra.program.model.symbol.SourceType;
import java.util.*;
import java.util.regex.*;
public class RecoverRomSwitches extends GhidraScript {
  public void run() throws Exception {
    Pattern p0 = Pattern.compile("^P0 = 0x([0-9a-f]+)$");
    List<Instruction> sites = new ArrayList<>();
    for (Instruction ins : currentProgram.getListing().getInstructions(true))
      if (ins.toString().startsWith("JUMP.A 0x4022a84")) sites.add(ins);
    int done = 0;
    for (Instruction ins : sites) {
      Instruction prev = ins; Long table = null;
      for (int k = 0; k < 24 && prev != null; k++) {
        prev = prev.getPrevious();
        if (prev == null) break;
        Matcher m = p0.matcher(prev.toString());
        if (m.matches()) { table = Long.parseLong(m.group(1), 16); break; }
      }
      if (table == null) { println("no table for " + ins.getAddress()); continue; }
      Address t = toAddr(table);
      int n = getInt(t);
      if (n <= 0 || n > 512) { println("bad n at " + ins.getAddress()); continue; }
      ArrayList<Address> dests = new ArrayList<>();
      for (int i = 0; i <= n; i++) {
        Address d = toAddr(getInt(t.add(4L + 4L * n + 4L * i)) & 0xffffffffL);
        if (!dests.contains(d)) dests.add(d);
      }
      for (Address d : dests) {
        ins.addOperandReference(0, d, RefType.COMPUTED_JUMP, SourceType.ANALYSIS);
        if (getInstructionAt(d) == null) new DisassembleCommand(d, null, true).applyTo(currentProgram, monitor);
      }
      Function f = getFunctionContaining(ins.getAddress());
      if (f != null) {
        CreateFunctionCmd.fixupFunctionBody(currentProgram, f, monitor);
        new JumpTable(ins.getAddress(), dests, true, 0).writeOverride(f);
      }
      done++;
      println(String.format("switch %s table %s n=%d func=%s", ins.getAddress(), t, n, f == null ? "-" : f.getName()));
    }
    println("recovered " + done + " of " + sites.size());
  }
}
