// Differential self-check of bfin-emu (Task 8): runs one firmware call in Ghidra's PcodeEmulator
// from a bfin-emu snapshot and writes the resulting state in the same snapshot format.
//
// Args: <snapshot dir> <output dir> [stop address, hex; default: RETS of the snapshot]
//
// The snapshot format (registers.json, memory.json + raw region files) is defined by
// crates/bfin-emu/src/snapshot.rs. The program this script runs on only hosts it: the emulator
// uses currentProgram's language, which must be the emulator's own SLEIGH spec
// (crates/bfin-emu/sleigh) compiled as a temporary language; crates/bfin-emu/tests/differential.rs
// builds it and runs this script.
//
// Semantics kept identical to bfin-emu (Machine::run_until):
// - before each instruction, if PC is a ROM routine the firmware reaches, the Java port of its
//   HLE handler (crates/bfin-emu/src/rom/) runs instead and execution continues at RETS;
//   any other boot-ROM address (0x04000000..0x04080000) is an error, as in bfin-emu;
// - hardware loops: the spec marks loop bottoms with the decode context bits lbot0/lbot1, which
//   LSETUP sets with globalset. Ghidra's emulator only carries globalset context inside one
//   pseudo-disassembled block, so the decode context of every instruction is set here from the
//   loop registers as the hardware defines it: lbot0 = (PC == LB0), lbot1 = (PC == LB1), par = 0.
// - output: every register of the snapshot, and every page that was in the snapshot or that the
//   run stored to (p-code STOREs and HLE writes).
import java.io.*;
import java.math.BigInteger;
import java.nio.file.*;
import java.util.*;

import com.google.gson.*;

import ghidra.app.script.GhidraScript;
import ghidra.pcode.emu.*;
import ghidra.pcode.exec.*;
import ghidra.pcode.exec.PcodeArithmetic.Purpose;
import ghidra.pcode.exec.PcodeExecutorStatePiece.Reason;
import ghidra.program.model.address.*;
import ghidra.program.model.lang.*;
import ghidra.program.model.pcode.PcodeOp;

public class RunBlockPcodeEmu extends GhidraScript {

	static final long ROM_START = 0x04000000L, ROM_END = 0x04080000L;
	static final long MAX_INSNS = 50_000_000L;

	interface Hle {
		void run(RunBlockPcodeEmu e) throws Exception;
	}

	PcodeEmulator emu;
	PcodeThread<byte[]> thread;
	AddressSpace ram, regs;
	long pageSize;
	final TreeSet<Long> written = new TreeSet<>();
	final Map<String, long[]> regInfo = new LinkedHashMap<>(); // name -> {offset, size}
	final Map<Long, Hle> hle = new HashMap<>();
	final Map<String, Integer> hleHits = new TreeMap<>();
	final Map<Long, String> hleNames = new HashMap<>();

	@Override
	public void run() throws Exception {
		String[] args = getScriptArgs();
		if (args.length < 2) {
			throw new IllegalArgumentException("usage: RunBlockPcodeEmu <snapshot dir> <out dir> [stop]");
		}
		Path in = Paths.get(args[0]), out = Paths.get(args[1]);
		Language lang = currentProgram.getLanguage();
		ram = lang.getAddressFactory().getDefaultAddressSpace();
		regs = lang.getAddressFactory().getRegisterSpace();

		emu = new PcodeEmulator(lang, new PcodeEmulationCallbacks<byte[]>() {
			@Override
			public void afterStore(PcodeThread<byte[]> t, PcodeOp op, AddressSpace space,
					byte[] offset, int size, byte[] value) {
				if (space.equals(ram)) {
					markWritten(t.getArithmetic().toLong(offset, Purpose.STORE), size);
				}
			}
		});
		thread = emu.newThread();

		// ---- load the snapshot ----
		JsonObject mem = JsonParser.parseString(Files.readString(in.resolve("memory.json"))).getAsJsonObject();
		pageSize = mem.get("page_size").getAsLong();
		TreeSet<Long> snapshotPages = new TreeSet<>();
		for (JsonElement el : mem.getAsJsonArray("regions")) {
			JsonObject r = el.getAsJsonObject();
			long start = hex(r.get("start").getAsString());
			byte[] bytes = Files.readAllBytes(in.resolve(r.get("file").getAsString()));
			if (bytes.length != r.get("len").getAsLong()) {
				throw new IOException(r.get("file") + ": size mismatch");
			}
			for (int off = 0; off < bytes.length; off += (int) pageSize) {
				int n = (int) Math.min(pageSize, bytes.length - off);
				thread.getState().setVar(ram, start + off, n, false, Arrays.copyOfRange(bytes, off, off + n));
			}
			for (long p = start / pageSize * pageSize; p < start + bytes.length; p += pageSize) {
				snapshotPages.add(p);
			}
		}
		JsonObject rj = JsonParser.parseString(Files.readString(in.resolve("registers.json"))).getAsJsonObject();
		for (JsonElement el : rj.getAsJsonArray("registers")) {
			JsonObject r = el.getAsJsonObject();
			String name = r.get("name").getAsString();
			long off = r.get("offset").getAsLong(), size = r.get("size").getAsLong();
			Register spec = lang.getRegister(name);
			if (spec == null || spec.getOffset() != off || spec.getMinimumByteSize() != size) {
				throw new IllegalStateException("register " + name + " differs from the snapshot");
			}
			regInfo.put(name, new long[] { off, size });
			setReg(name, hex(r.get("value").getAsString()));
		}
		long pc = hex(rj.get("pc").getAsString());
		long stop = args.length > 2 ? hex(args[2]) : reg("RETS");
		thread.overrideCounter(ram.getAddress(pc));

		installHle();

		// ---- run ----
		Register ctxReg = lang.getContextBaseRegister();
		Register lbot0 = lang.getRegister("lbot0"), lbot1 = lang.getRegister("lbot1");
		long insns = 0;
		while (true) {
			pc = thread.getCounter().getOffset();
			if (pc == stop) {
				break;
			}
			Hle h = hle.get(pc);
			if (h != null) {
				hleHits.merge(hleNames.get(pc), 1, Integer::sum);
				h.run(this);
				if (thread.getCounter().getOffset() == pc) {
					thread.overrideCounter(ram.getAddress(reg("RETS")));
				}
				continue;
			}
			if (pc >= ROM_START && pc < ROM_END) {
				throw new IllegalStateException(String.format(
					"unported ROM routine 0x%08x (called from 0x%08x)", pc, reg("RETS")));
			}
			if (insns >= MAX_INSNS) {
				throw new IllegalStateException(String.format("budget exhausted at 0x%08x", pc));
			}
			RegisterValue ctx = new RegisterValue(ctxReg, BigInteger.ZERO)
					.assign(lbot0, BigInteger.valueOf(pc == reg("LB0") ? 1 : 0))
					.assign(lbot1, BigInteger.valueOf(pc == reg("LB1") ? 1 : 0));
			thread.overrideContext(ctx);
			thread.stepInstruction();
			insns++;
		}
		println(String.format("RunBlockPcodeEmu: %d instructions, stopped at 0x%08x; HLE calls %s; %d pages written",
			insns, pc, hleHits, written.size()));

		// ---- write the result ----
		Files.createDirectories(out);
		JsonObject ro = new JsonObject();
		ro.addProperty("pc", String.format("0x%x", thread.getCounter().getOffset()));
		JsonArray ra = new JsonArray();
		for (Map.Entry<String, long[]> e : regInfo.entrySet()) {
			JsonObject r = new JsonObject();
			r.addProperty("name", e.getKey());
			r.addProperty("offset", e.getValue()[0]);
			r.addProperty("size", e.getValue()[1]);
			r.addProperty("value", String.format("0x%x", reg(e.getKey())));
			ra.add(r);
		}
		ro.add("registers", ra);
		Files.writeString(out.resolve("registers.json"), new GsonBuilder().setPrettyPrinting().create().toJson(ro));

		TreeSet<Long> pages = new TreeSet<>(snapshotPages);
		pages.addAll(written);
		JsonArray regions = new JsonArray();
		Long runStart = null;
		ByteArrayOutputStream run = new ByteArrayOutputStream();
		long prev = -1;
		for (long p : pages) {
			if (runStart != null && p != prev + pageSize) {
				regions.add(writeRegion(out, runStart, run.toByteArray()));
				run.reset();
				runStart = null;
			}
			if (runStart == null) {
				runStart = p;
			}
			run.write(thread.getState().getVar(ram, p, (int) pageSize, false, Reason.INSPECT));
			prev = p;
		}
		if (runStart != null) {
			regions.add(writeRegion(out, runStart, run.toByteArray()));
		}
		JsonObject mo = new JsonObject();
		mo.addProperty("page_size", pageSize);
		mo.add("regions", regions);
		Files.writeString(out.resolve("memory.json"), new GsonBuilder().setPrettyPrinting().create().toJson(mo));
		JsonObject stats = new JsonObject();
		stats.addProperty("instructions", insns);
		JsonObject hits = new JsonObject();
		hleHits.forEach(hits::addProperty);
		stats.add("hle_calls", hits);
		Files.writeString(out.resolve("stats.json"), new GsonBuilder().setPrettyPrinting().create().toJson(stats));
	}

	JsonObject writeRegion(Path out, long start, byte[] bytes) throws IOException {
		String file = String.format("mem_%08x.bin", start);
		Files.write(out.resolve(file), bytes);
		JsonObject r = new JsonObject();
		r.addProperty("start", String.format("0x%x", start));
		r.addProperty("len", bytes.length);
		r.addProperty("file", file);
		return r;
	}

	static long hex(String s) {
		if (!s.startsWith("0x")) {
			throw new NumberFormatException("expected 0x..., got " + s);
		}
		return Long.parseUnsignedLong(s.substring(2), 16);
	}

	void markWritten(long addr, long size) {
		for (long p = addr / pageSize * pageSize; p < addr + size; p += pageSize) {
			written.add(p & 0xFFFFFFFFL);
		}
	}

	// ---- machine access (little-endian byte arrays, as the bytes emulator stores them) ----

	long reg(String name) {
		long[] i = regInfo.get(name);
		byte[] b = thread.getState().getVar(regs, i[0], (int) i[1], false, Reason.INSPECT);
		long v = 0;
		for (int k = b.length - 1; k >= 0; k--) {
			v = (v << 8) | (b[k] & 0xFF);
		}
		return v;
	}

	void setReg(String name, long v) {
		long[] i = regInfo.get(name);
		byte[] b = new byte[(int) i[1]];
		for (int k = 0; k < b.length; k++) {
			b[k] = (byte) (v >>> (8 * k));
		}
		thread.getState().setVar(regs, i[0], b.length, false, b);
	}

	byte[] read(long addr, int n) {
		return thread.getState().getVar(ram, addr, n, false, Reason.INSPECT);
	}

	void write(long addr, byte[] b) {
		if (b.length == 0) {
			return;
		}
		thread.getState().setVar(ram, addr, b.length, false, b);
		markWritten(addr, b.length);
	}

	int readU32(long addr) {
		byte[] b = read(addr, 4);
		return (b[0] & 0xFF) | (b[1] & 0xFF) << 8 | (b[2] & 0xFF) << 16 | (b[3] & 0xFF) << 24;
	}

	void writeU32(long addr, int v) {
		write(addr, new byte[] { (byte) v, (byte) (v >>> 8), (byte) (v >>> 16), (byte) (v >>> 24) });
	}

	int[] readWords(long addr, int n) {
		int[] w = new int[n];
		for (int i = 0; i < n; i++) {
			w[i] = readU32(addr + 4L * i);
		}
		return w;
	}

	void writeWords(long addr, int[] w) {
		byte[] b = new byte[4 * w.length];
		for (int i = 0; i < w.length; i++) {
			for (int k = 0; k < 4; k++) {
				b[4 * i + k] = (byte) (w[i] >>> (8 * k));
			}
		}
		write(addr, b);
	}

	int r(int n) {
		return (int) reg("R" + n);
	}

	void setR0(int v) {
		setReg("R0", v & 0xFFFFFFFFL);
	}

	/** Argument i at routine entry: R0-R2, then [SP + 12 + 4(i-3)] (rom/mod.rs `arg`). */
	int arg(int i) {
		return i <= 2 ? r(i) : readU32((reg("SP") + 12 + 4L * (i - 3)) & 0xFFFFFFFFL);
	}

	void setCc(boolean v) {
		setReg("CC", v ? 1 : 0);
	}

	// ---- HLE ports (crates/bfin-emu/src/rom/; only the routines the audio callback reaches) ----

	void installHle() {
		hook(0x04021788L, "f_eq", RunBlockPcodeEmu::fEq);
		hook(0x0402051CL, "fr32_to_f", RunBlockPcodeEmu::fr32ToF);
		hook(0x040212CCL, "f_to_fr32", RunBlockPcodeEmu::fToFr32);
		hook(0x040201C4L, "memcpy", RunBlockPcodeEmu::memcpy);
		hook(0x0401CCA4L, "sin_fr32", RunBlockPcodeEmu::sinFr32);
		hook(0x0401ED14L, "vecvmlt_fr32", e -> e.vecOp(false, RunBlockPcodeEmu::mulFr32));
		hook(0x0401EB70L, "vecsmlt_fr32", e -> e.vecOp(true, RunBlockPcodeEmu::mulFr32));
		hook(0x0401EC90L, "vecvadd_fr32", e -> e.vecOp(false, RunBlockPcodeEmu::satAdd));
		hook(0x0401730CL, "fir_fr32", RunBlockPcodeEmu::firFr32);
		hook(0x0401ACFCL, "mean_fr32", RunBlockPcodeEmu::meanFr32);
		hook(0x04020E98L, "accum_div", RunBlockPcodeEmu::accumDiv);
	}

	void hook(long addr, String name, Hle h) {
		hle.put(addr, h);
		hleNames.put(addr, name);
	}

	/** float.rs f_eq: CC = a == b (IEEE: NaN never equal, 0 == -0). */
	static void fEq(RunBlockPcodeEmu e) {
		e.setCc(Float.intBitsToFloat(e.r(0)) == Float.intBitsToFloat(e.r(1)));
	}

	/** float.rs fr32_to_f: (float)(int)x (RNE) / 2^31. */
	static void fr32ToF(RunBlockPcodeEmu e) {
		e.setR0(Float.floatToRawIntBits((float) e.r(0) / 2147483648.0f));
	}

	/** float.rs f_to_fr32: trunc(x * 2^31) in binary64, saturating, NaN -> 0 (Java's (int) cast). */
	static void fToFr32(RunBlockPcodeEmu e) {
		e.setR0((int) ((double) Float.intBitsToFloat(e.r(0)) * 2147483648.0));
	}

	/** mem.rs memcpy: copies through a buffer. */
	static void memcpy(RunBlockPcodeEmu e) {
		long dst = e.r(0) & 0xFFFFFFFFL, src = e.r(1) & 0xFFFFFFFFL;
		int n = e.r(2);
		e.write(dst, e.read(src, n));
	}

	/** Rust f64::round: to nearest, ties away from zero. */
	static double roundHalfAway(double v) {
		double a = Math.abs(v);
		double t = Math.floor(a);
		if (a - t >= 0.5) {
			t += 1.0;
		}
		return Math.copySign(t, v);
	}

	/** fract.rs to_fr32: round(v * 2^31) (ties away), saturating via the (int) cast. */
	static int toFr32(double v) {
		return (int) roundHalfAway(v * 2147483648.0);
	}

	/** fract.rs sin_fr32: sin(pi/2 * x) in binary64. */
	static void sinFr32(RunBlockPcodeEmu e) {
		double x = e.r(0) / 2147483648.0;
		e.setR0(toFr32(StrictMath.sin(Math.PI / 2 * x)));
	}

	interface Op {
		int apply(int a, int b);
	}

	/** fract.rs mul_fr32: (a*b) >> 31, round to nearest even, saturating. */
	static int mulFr32(int a, int b) {
		long p = (long) a * b;
		long q = p >> 31;
		long rem = p & 0x7FFFFFFFL;
		if (rem > 0x40000000L || (rem == 0x40000000L && (q & 1) == 1)) {
			q++;
		}
		return (int) Math.max(Integer.MIN_VALUE, Math.min(Integer.MAX_VALUE, q));
	}

	static int satAdd(int a, int b) {
		long s = (long) a + b;
		return (int) Math.max(Integer.MIN_VALUE, Math.min(Integer.MAX_VALUE, s));
	}

	/** fract.rs vec_op: (a, b, out, n), reads both inputs before writing. */
	void vecOp(boolean bIsScalar, Op f) {
		long a = arg(0) & 0xFFFFFFFFL, out = arg(2) & 0xFFFFFFFFL;
		int b = arg(1);
		int n = arg(3);
		int[] av = readWords(a, n);
		int[] bv;
		if (bIsScalar) {
			bv = new int[n];
			Arrays.fill(bv, b);
		}
		else {
			bv = readWords(b & 0xFFFFFFFFL, n);
		}
		int[] res = new int[n];
		for (int i = 0; i < n; i++) {
			res[i] = f.apply(av[i], bv[i]);
		}
		writeWords(out, res);
	}

	static final BigInteger HALF = BigInteger.valueOf(0x40000000L);
	static final BigInteger LOW31 = BigInteger.valueOf(0x7FFFFFFFL);

	/** fract.rs round_acc: (acc >> 31) to nearest even, saturating. */
	static int roundAcc(BigInteger acc) {
		BigInteger q = acc.shiftRight(31);
		BigInteger rem = acc.and(LOW31);
		int c = rem.compareTo(HALF);
		if (c > 0 || (c == 0 && q.testBit(0))) {
			q = q.add(BigInteger.ONE);
		}
		if (q.compareTo(BigInteger.valueOf(Integer.MAX_VALUE)) > 0) {
			return Integer.MAX_VALUE;
		}
		if (q.compareTo(BigInteger.valueOf(Integer.MIN_VALUE)) < 0) {
			return Integer.MIN_VALUE;
		}
		return q.intValue();
	}

	/** fract.rs fir_fr32(x, y, n, state). */
	static void firFr32(RunBlockPcodeEmu e) {
		long x = e.arg(0) & 0xFFFFFFFFL, y = e.arg(1) & 0xFFFFFFFFL;
		int n = e.arg(2);
		long s = e.arg(3) & 0xFFFFFFFFL;
		long h = e.readU32(s) & 0xFFFFFFFFL;
		int d = e.readU32(s + 4);
		int p = e.readU32(s + 8);
		int k = e.readU32(s + 12);
		if (n <= 0 || k <= 0) {
			return;
		}
		int[] taps = e.readWords(h, k);
		int[] delay = e.readWords(d & 0xFFFFFFFFL, k);
		int[] input = e.readWords(x, n);
		int pos = Integer.remainderUnsigned(Integer.divideUnsigned(p - d, 4), k);
		int[] out = new int[n];
		for (int i = 0; i < n; i++) {
			delay[pos] = input[i];
			BigInteger acc = BigInteger.ZERO;
			for (int j = 0; j < k; j++) {
				acc = acc.add(BigInteger.valueOf((long) taps[j] * delay[(pos + k - j) % k]));
			}
			out[i] = roundAcc(acc);
			pos = (pos + 1) % k;
		}
		p = d + 4 * pos;
		e.writeWords(d & 0xFFFFFFFFL, delay);
		e.writeU32(s + 8, p);
		e.writeWords(y, out);
	}

	/** fract.rs mean_fr32(a, n): exact sum / n, truncated toward zero. */
	static void meanFr32(RunBlockPcodeEmu e) {
		long a = e.arg(0) & 0xFFFFFFFFL;
		int n = e.arg(1);
		if (n <= 0) {
			e.setR0(0);
			return;
		}
		long sum = 0;
		for (int v : e.readWords(a, n)) {
			sum += v;
		}
		e.setR0((int) (sum / n));
	}

	/** fract.rs acc40: 40-bit accum from a low word and a sign-extended high byte. */
	static BigInteger acc40(int lo, int hi) {
		return BigInteger.valueOf(((long) (byte) hi << 32) | (lo & 0xFFFFFFFFL));
	}

	static final BigInteger ACC_MAX = BigInteger.ONE.shiftLeft(39).subtract(BigInteger.ONE);
	static final BigInteger ACC_MIN = BigInteger.ONE.shiftLeft(39).negate();

	/**
	 * fract.rs accum_div: 9.31 accum (R0:R1) / (R2:R3) -> R0:R1 as (a << 31) / b, truncated toward
	 * zero (BigInteger.divide, like Rust's i128 `/`), clamped to the 40-bit range; b = 0 gives MIN for
	 * a < 0, else MAX.
	 */
	static void accumDiv(RunBlockPcodeEmu e) {
		BigInteger a = acc40(e.r(0), e.r(1)), b = acc40(e.r(2), e.r(3));
		BigInteger q;
		if (b.signum() == 0) {
			q = a.signum() < 0 ? ACC_MIN : ACC_MAX;
		} else {
			q = a.shiftLeft(31).divide(b).max(ACC_MIN).min(ACC_MAX);
		}
		long v = q.longValueExact();
		e.setR0((int) v);
		e.setReg("R1", (v >> 32) & 0xFFFFFFFFL);
	}
}
