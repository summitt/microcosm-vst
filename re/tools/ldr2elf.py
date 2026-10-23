# Unpack application 2 of the BF70x LDR stream into a Blackfin ELF (EM_BLACKFIN=106).
import sys,struct
d=open(sys.argv[1],'rb').read(); off=0; app=0; seg=[]
while off+16<=len(d):
    code,addr,cnt,arg=struct.unpack_from('<IIII',d,off)
    if (code>>24)!=0xAD: break
    fl=code&0xfff0; off+=16
    if fl&0x4000: app+=1
    if fl&0x1000: off+=cnt if cnt and not fl&0x4000 else 0; continue
    if fl&0x0100:
        if app==2 and cnt: seg.append([addr,None if arg==0 else bytearray(struct.pack('<I',arg)*(cnt//4)),cnt])
    else:
        if app==2 and cnt: seg.append([addr,bytearray(d[off:off+cnt]),cnt])
        off+=cnt
seg.append([0x04000000,None,0x80000])  # BF70x L2 boot ROM (contents not in update)
seg.sort(key=lambda s:s[0])
m=[]
for a,b,n in seg:
    if b is None and 0x08000000<=a<0x80000000: b=bytearray(n)
    if m and m[-1][1] is not None and b is not None and m[-1][0]+len(m[-1][1])==a: m[-1][1].extend(b); m[-1][2]+=n
    elif m and m[-1][1] is None and b is None and m[-1][0]+m[-1][2]==a: m[-1][2]+=n
    else: m.append([a,b,n])
ph=[];body=b'';base=52+32*len(m)
for a,b,n in m:
    fsz=len(b) if b is not None else 0
    ph.append(struct.pack('<IIIIIIII',1,base+len(body),a,a,fsz,n,7,4)); body+=bytes(b or b'')
eh=b'\x7fELF\x01\x01\x01'+b'\0'*9+struct.pack('<HHIIIIIHHHHHH',2,106,1,0x11a00000,52,0,0,52,32,len(m),40,0,0)
open(sys.argv[2],'wb').write(eh+b''.join(ph)+body); print('segments',len(m))
