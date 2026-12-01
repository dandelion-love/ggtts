"""Sum tensor bytes per name prefix from a GGUF header (no dependencies). usage: ggufbytes.py HEADER_BYTES_FILE"""
import struct, sys, collections

f = open(sys.argv[1], 'rb')
def rd(fmt):
    n = struct.calcsize(fmt); return struct.unpack(fmt, f.read(n))
def rstr():
    (n,) = rd('<Q'); return f.read(n).decode('utf8', 'replace')
def rval(t):
    sizes = {0:'B',1:'b',2:'H',3:'h',4:'I',5:'i',6:'f',7:'?',10:'Q',11:'q',12:'d'}
    if t in sizes: return rd('<'+sizes[t])[0]
    if t == 8: return rstr()
    if t == 9:
        (et,) = rd('<I'); (n,) = rd('<Q'); return [rval(et) for _ in range(n)]
    raise ValueError(t)
magic = f.read(4); assert magic == b'GGUF', magic
(ver,) = rd('<I'); (nt,) = rd('<Q'); (nkv,) = rd('<Q')
for _ in range(nkv):
    k = rstr(); (t,) = rd('<I'); v = rval(t)
# ggml type -> (block elems, block bytes)
TY = {0:(1,4),1:(1,2),2:(32,18),3:(32,20),6:(32,22),7:(32,24),8:(32,34),9:(32,36),10:(256,84),11:(256,110),12:(256,144),13:(256,176),14:(256,210),15:(256,292),30:(1,2)}
tot = collections.OrderedDict()
rows = []
for _ in range(nt):
    name = rstr(); (nd,) = rd('<I'); dims = rd('<'+'Q'*nd); (ty,) = rd('<I'); (off,) = rd('<Q')
    n = 1
    for d in dims: n *= d
    be, bb = TY[ty]
    rows.append((name, dims, ty, n // be * bb))
print('tensors', nt)
agg = collections.Counter()
for name, dims, ty, nb in rows:
    parts = name.split('.')
    key = '.'.join(parts[:2]) if parts[0] in ('talker', 'code_pred', 'cp', 'codec') else parts[0]
    agg[key] += nb
for k, v in sorted(agg.items(), key=lambda kv: -kv[1])[:30]:
    print(f'{v/1e6:10.1f} MB  {k}')
print('total MB', sum(r[3] for r in rows) / 1e6)
if len(sys.argv) > 2:
    for name, dims, ty, nb in rows[:int(sys.argv[2])]:
        print(name, dims, ty, nb)
