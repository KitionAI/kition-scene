"""Splits each Kenney tile into parts: triangles joined by shared corners, coloured by the
palette pixel their UVs point at; prints each part's colour and bounding box (Y up, as glTF)."""
import json, struct, sys, zlib
from collections import defaultdict

def png(path):
    b = open(path, "rb").read(); p = 8; idat = b""; w = h = 0; ct = 0; plte = None
    while p < len(b):
        n = struct.unpack(">I", b[p:p+4])[0]; t = b[p+4:p+8]; d = b[p+8:p+8+n]; p += 12 + n
        if t == b"IHDR": w, h, bd, ct = struct.unpack(">IIBB", d[:10])
        elif t == b"PLTE": plte = [tuple(d[i:i+3]) for i in range(0, len(d), 3)]
        elif t == b"IDAT": idat += d
    raw = zlib.decompress(idat); bpp = {2: 3, 6: 4, 3: 1}[ct]; stride = w * bpp; rows = []; prev = bytearray(stride); i = 0
    for _ in range(h):
        f = raw[i]; line = bytearray(raw[i+1:i+1+stride]); i += 1 + stride
        for x in range(stride):
            a = line[x-bpp] if x >= bpp else 0; c = prev[x-bpp] if x >= bpp else 0; up = prev[x]
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + up) & 255
            elif f == 3: line[x] = (line[x] + (a + up) // 2) & 255
            elif f == 4:
                pa, pb, pc = abs(up - c), abs(a - c), abs(a + up - 2 * c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        rows.append(line); prev = line
    def px(u, v):
        x = min(w - 1, max(0, int(u * w))); y = min(h - 1, max(0, int(v * h)))
        if ct == 3: return plte[rows[y][x]]
        return tuple(rows[y][x*bpp:x*bpp+3])
    return px, (w, h)

def accessor(g, b, idx):
    a = g["accessors"][idx]; v = g["bufferViews"][a["bufferView"]]
    comps = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}[a["type"]]; fmt = {5126: "f", 5123: "H", 5125: "I", 5121: "B"}[a["componentType"]]
    size = struct.calcsize(fmt); stride = v.get("byteStride", size * comps); base = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    return [struct.unpack_from("<" + fmt * comps, b, base + i * stride) for i in range(a["count"])]

px, size = png(sys.argv[1])
print("palette image", size)
for path in sys.argv[2:]:
    raw = open(path, "rb").read(); n = struct.unpack_from("<I", raw, 12)[0]; g = json.loads(raw[20:20+n]); b = raw[20+n+8:]
    prim = g["meshes"][0]["primitives"][0]
    pos = accessor(g, b, prim["attributes"]["POSITION"]); uv = accessor(g, b, prim["attributes"]["TEXCOORD_0"])
    idx = [i[0] for i in accessor(g, b, prim["indices"])]
    tris = [idx[i:i+3] for i in range(0, len(idx), 3)]
    # Join triangles sharing a position (welded by rounded position) and colour.
    key = lambda i: tuple(round(c, 4) for c in pos[i])
    colour = lambda t: px(*uv[t[0]])
    parent = list(range(len(tris)))
    def find(a):
        while parent[a] != a: parent[a] = parent[parent[a]]; a = parent[a]
        return a
    owner = {}
    for ti, t in enumerate(tris):
        c = colour(t)
        for i in t:
            k = (key(i), c)
            if k in owner: parent[find(ti)] = find(owner[k])
            else: owner[k] = ti
    parts = defaultdict(list)
    for ti in range(len(tris)): parts[find(ti)].append(ti)
    print("==", path.split("/")[-1][:-4], len(parts), "parts")
    rows = []
    for ts in parts.values():
        pts = [pos[i] for t in ts for i in tris[t]]
        lo = [min(p[k] for p in pts) for k in range(3)]; hi = [max(p[k] for p in pts) for k in range(3)]
        c = colour(tris[ts[0]])
        rows.append((lo[1], "#%02x%02x%02x" % c, [round(v, 3) for v in lo], [round(v, 3) for v in hi], len(ts)))
    for r in sorted(rows): print("   ", r[1], "min", r[2], "max", r[3], "tris", r[4])
