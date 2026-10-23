import sys, gzip
data = open(sys.argv[1],'rb').read()
msgs = [m for m in data.split(b'\xf7') if m]
out = bytearray(); hdr=None
for m in msgs:
    assert m[0]==0xf0
    if m[4]==1: hdr=m; continue
    assert m[4]==2
    payload = m[7:-1]  # pkt#, count, data..., checksum
    for i in range(0,len(payload),8):
        g=payload[i:i+8]; hi=g[0]
        for j,b in enumerate(g[1:]):
            out.append(b | (0x80 if hi & (0x40>>j) else 0))
L = hdr[10]|(hdr[11]<<7)|(hdr[12]<<14)
print('hdr', hdr[6:], 'len', L, 'decoded', len(out))
out=bytes(out[:L])
open(sys.argv[2]+'.gz','wb').write(out)
raw=gzip.decompress(out)
open(sys.argv[2],'wb').write(raw); print('raw', len(raw))
