import sys, struct
d=open(sys.argv[1],'rb').read(); off=0; n=0
while off+16<=len(d):
    code,addr,cnt,arg=struct.unpack_from('<IIII',d,off)
    if (code>>24)!=0xAD: print('bad sig at',hex(off),hex(code)); break
    flags=code&0xffff00
    fill = bool(code & 0x100)
    nb = 0 if fill else cnt
    if n<60 or nb>4096: print(f'{off:06x} code={code:08x} addr={addr:08x} cnt={cnt:6d} arg={arg:08x} fill={fill}')
    off+=16+nb; n+=1
print('blocks',n,'end',hex(off),'len',hex(len(d)))
