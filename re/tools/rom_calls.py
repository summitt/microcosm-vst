#!/usr/bin/env python3
"""List every boot-ROM (0x04000000..0x0407FFFF) branch target used by the firmware.

Sources: re/ghidra_export/xrefs.tsv (CALL xrefs) plus re/ghidra_export/asm.tsv for
branches Ghidra does not record as xrefs (the sparse-switch helper 0x04022A84 is
entered with JUMP.A and is modelled inline in the Ghidra SLEIGH, so it has no xref).

Output: a Markdown table (target, ROM symbol, kind, call sites, distinct calling
functions, three sample sites as `site (function)`).

Usage: python3 -I re/tools/rom_calls.py [re/ghidra_export]
"""
import collections
import os
import re
import sys

ROM_LO, ROM_HI = 0x04000000, 0x04080000


def main():
    exp = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        os.path.dirname(os.path.abspath(__file__)), "..", "ghidra_export")
    names = {}
    with open(os.path.join(exp, "functions.tsv")) as f:
        for line in f:
            a, n, *_ = line.rstrip("\n").split("\t")
            names[int(a, 16)] = n

    sites = collections.defaultdict(dict)  # target -> {site: (func, kind)}
    with open(os.path.join(exp, "xrefs.tsv")) as f:
        for line in f:
            frm, func, to, kind = line.rstrip("\n").split("\t")
            try:
                t = int(to, 16)
            except ValueError:  # stack/register references
                continue
            if ROM_LO <= t < ROM_HI and ("CALL" in kind or "JUMP" in kind):
                sites[t][int(frm, 16)] = (func, kind)

    branch = re.compile(r"^(CALL(?:\.A)?|JUMP(?:\.A|\.L)?)\s+0x([0-9a-fA-F]+)")
    with open(os.path.join(exp, "asm.tsv")) as f:
        for line in f:
            a, func, text = line.rstrip("\n").split("\t", 2)
            m = branch.match(text)
            if not m:
                continue
            t = int(m.group(2), 16)
            if ROM_LO <= t < ROM_HI:
                s = int(a, 16)
                kind = "UNCONDITIONAL_CALL" if m.group(1).startswith("CALL") else "JUMP"
                sites[t].setdefault(s, (func, kind))

    print("| Target | ROM symbol | Kind | Sites | Functions | Sample sites |")
    print("|---|---|---|---:|---:|---|")
    for t in sorted(sites):
        ss = sites[t]
        kinds = sorted({k for _, k in ss.values()})
        funcs = {fn for fn, _ in ss.values()}
        sample = ", ".join(f"0x{s:08X} ({ss[s][0]})" for s in sorted(ss)[:3])
        print(f"| 0x{t:08X} | {names.get(t, '-')} | {'/'.join(kinds)} | {len(ss)} | "
              f"{len(funcs)} | {sample} |")


if __name__ == "__main__":
    main()
