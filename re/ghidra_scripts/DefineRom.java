// Name and type the BF70x ROM runtime routines the firmware calls (identified from call-site usage;
// see re/findings/rom_helpers.md). Float compares return their result in CC.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.*;
import ghidra.program.model.data.*;
import ghidra.program.model.listing.*;
import ghidra.program.model.listing.Function.FunctionUpdateType;
import ghidra.program.model.symbol.SourceType;
import java.util.*;
public class DefineRom extends GhidraScript {
  DataType F = FloatDataType.dataType, I = IntegerDataType.dataType, U = UnsignedIntegerDataType.dataType,
           B = BooleanDataType.dataType, V = VoidDataType.dataType, P = new PointerDataType(VoidDataType.dataType);
  Function fn(long a, String name) throws Exception {
    Address ad = toAddr(a);
    Function f = getFunctionAt(ad);
    if (f == null) f = currentProgram.getFunctionManager().createFunction(name, ad, new AddressSet(ad), SourceType.USER_DEFINED);
    else f.setName(name, SourceType.USER_DEFINED);
    f.setNoReturn(false);
    return f;
  }
  void sig(long a, String name, DataType ret, DataType... ps) throws Exception {
    Function f = fn(a, name);
    List<Variable> pl = new ArrayList<>();
    for (int i = 0; i < ps.length; i++) pl.add(new ParameterImpl("p" + i, ps[i], currentProgram));
    f.updateFunction("__bfin_gnu", new ReturnParameterImpl(ret, currentProgram), pl,
        FunctionUpdateType.DYNAMIC_STORAGE_ALL_PARAMS, true, SourceType.USER_DEFINED);
  }
  void cmp(long a, String name) throws Exception {
    Function f = fn(a, name);
    var prog = currentProgram;
    List<Variable> pl = new ArrayList<>();
    pl.add(new ParameterImpl("a", F, new VariableStorage(prog, prog.getRegister("R0")), prog));
    pl.add(new ParameterImpl("b", F, new VariableStorage(prog, prog.getRegister("R1")), prog));
    f.updateFunction("__bfin_gnu", new ReturnParameterImpl(B, new VariableStorage(prog, prog.getRegister("CC")), prog), pl,
        FunctionUpdateType.CUSTOM_STORAGE, true, SourceType.USER_DEFINED);
  }
  public void run() throws Exception {
    // ROM bodies are not loaded, so discovery would wrongly mark them non-returning.
    setAnalysisOption(currentProgram, "Non-Returning Functions - Discovered", "false");
    sig(0x04021ac0L, "f_mul", F, F, F);
    sig(0x040218e2L, "f_add", F, F, F);
    sig(0x040218e0L, "f_sub", F, F, F);
    sig(0x040219e4L, "f_div", F, F, F);
    cmp(0x040217fcL, "f_lt");
    cmp(0x040217d0L, "f_gt");
    cmp(0x04021788L, "f_eq");
    sig(0x040218a0L, "i2f", F, I);
    sig(0x04021854L, "u2f", F, U);
    sig(0x04020fd8L, "f2i", I, F);
    sig(0x0402101cL, "f2i_b", I, F);
    sig(0x0402051cL, "fr32_to_f", F, I);
    sig(0x0402279cL, "i_mod", I, I, I);
    sig(0x04020610L, "u_div", U, U, U);
    sig(0x0402058cL, "i_div", I, I, I);
    sig(0x0401cfb8L, "sinf", F, F);
    sig(0x040201c4L, "memcpy", P, P, P, I);
    sig(0x04022ea8L, "memset", P, P, I, I);
    sig(0x040212ccL, "f_to_fr32", I, F);
    fn(0x04018634L, "rom_gen_window");
    fn(0x0401730cL, "rom_vec_0401730c");
    fn(0x0401acfcL, "rom_vec_0401acfc");
    fn(0x0401ed14L, "rom_vec_0401ed14");
    fn(0x0401eb70L, "rom_vec_0401eb70");
    fn(0x0401ec90L, "rom_vec_0401ec90");
    fn(0x0401cca4L, "rom_0401cca4");
    fn(0x0401d7e0L, "rom_math_0401d7e0");
    fn(0x04015188L, "rom_math_04015188");
    fn(0x040213d4L, "f_to_40bit");
    fn(0x040216d8L, "f_from_40bit");
    for (Function f : currentProgram.getFunctionManager().getFunctions(toAddr(0x04000000L), true)) {
      if (f.getEntryPoint().getOffset() >= 0x04080000L) break;
      f.setNoReturn(false);
    }
    println("ROM helpers defined");
  }
}
