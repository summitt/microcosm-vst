#!/bin/sh
# usage: ghq.sh asm|dec OUTFILE ADDR...  -- read-only query of re/ghidra_project
R="$(cd "$(dirname "$0")/.." && pwd)"; m=$1; shift
s=AsmList.java; [ "$m" = dec ] && s=DecompileList.java; [ "$m" = range ] && s=AsmRange.java; [ "$m" = all ] && s=AsmAll.java
JAVA_HOME=/Library/Java/JavaVirtualMachines/openjdk.jdk/Contents/Home \
  /Volumes/extended/Code/ghidra_12.1.4_PUBLIC/support/analyzeHeadless "$R/ghidra_project" microcosm \
  -process mc_app.elf -noanalysis -readOnly -scriptPath "$R/ghidra_scripts" -postScript $s "$@" >/dev/null 2>&1
