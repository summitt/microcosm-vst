#!/bin/sh
# usage: fn.sh ADDR...  -- print decompiled function(s) at address
D="$(dirname "$0")/../ghidra_export/decomp.c"
for a in "$@"; do awk -v a="@ $a ====" 'index($0,"// ====")==1{p=(index($0,a)>0)} p' "$D"; done
