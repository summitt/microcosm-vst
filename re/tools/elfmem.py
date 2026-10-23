import struct
class Mem:
    def __init__(s,p):
        d=open(p,'rb').read(); s.segs=[]
        n=struct.unpack_from('<H',d,44)[0]
        for i in range(n):
            t,o,va,pa,fs,ms,fl,al=struct.unpack_from('<8I',d,52+32*i)
            s.segs.append((va,d[o:o+fs],ms))
    def read(s,a,n):
        for va,b,ms in s.segs:
            if va<=a<va+ms:
                o=a-va; r=b[o:o+n]; return r+bytes(n-len(r))
        return None
