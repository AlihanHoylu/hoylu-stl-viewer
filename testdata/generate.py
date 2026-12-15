"""Generates pre-supported-looking test STLs: a torus on support pillars over a raft.

    python3 testdata/generate.py testdata           # small files used by CI
    python3 testdata/generate.py /tmp/big --large   # ~2M triangles for performance checks
"""
import math, struct, sys

def torus(R, r, nu, nv, z0):
    tris = []
    def p(i, j):
        u = 2 * math.pi * (i % nu) / nu
        v = 2 * math.pi * (j % nv) / nv
        return ((R + r * math.cos(v)) * math.cos(u), (R + r * math.cos(v)) * math.sin(u), z0 + r * math.sin(v))
    for i in range(nu):
        for j in range(nv):
            a, b, c, d = p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)
            tris += [(a, b, c), (a, c, d)]
    return tris

def cylinder(x, y, z0, z1, rad, n=8):
    tris = []
    ring = [(x + rad * math.cos(2 * math.pi * k / n), y + rad * math.sin(2 * math.pi * k / n)) for k in range(n)]
    for k in range(n):
        (ax, ay), (bx, by) = ring[k], ring[(k + 1) % n]
        tris += [((ax, ay, z0), (bx, by, z0), (bx, by, z1)), ((ax, ay, z0), (bx, by, z1), (ax, ay, z1))]
        tris += [((x, y, z0), (bx, by, z0), (ax, ay, z0)), ((x, y, z1), (ax, ay, z1), (bx, by, z1))]
    return tris

def box(x0, y0, z0, x1, y1, z1):
    c = lambda i: (x1 if i & 1 else x0, y1 if i & 2 else y0, z1 if i & 4 else z0)
    f = [(0,2,1),(1,2,3),(4,5,6),(5,7,6),(0,1,5),(0,5,4),(2,6,7),(2,7,3),(0,4,6),(0,6,2),(1,3,7),(1,7,5)]
    return [(c(a), c(b), c(d)) for a, b, d in f]

def write(path, tris):
    with open(path, "wb") as fh:
        fh.write(b"sample".ljust(80, b" "))
        fh.write(struct.pack("<I", len(tris)))
        for t in tris:
            fh.write(struct.pack("<3f", 0, 0, 0))
            for v in t:
                fh.write(struct.pack("<3f", *v))
            fh.write(b"\0\0")

def model(nu, nv, hole=False):
    tris = torus(15, 5, nu, nv, 16)
    if hole:
        # Remove a patch on the top of the ring.
        top = [i for i, t in enumerate(tris) if all(v[2] > 20.5 and v[0] > 8 and abs(v[1]) < 3 for v in t)]
        tris = [t for i, t in enumerate(tris) if i not in set(top)]
    tris += box(-24, -24, 0, 24, 24, 1.2)
    for k in range(12):
        a = 2 * math.pi * k / 12
        tris += cylinder(15 * math.cos(a), 15 * math.sin(a), 1.2, 12.5, 0.6)
    return tris

out = sys.argv[1]
if "--large" in sys.argv:
    write(f"{out}/buyuk.stl", model(1400, 700))
else:
    write(f"{out}/destekli.stl", model(48, 24))
    write(f"{out}/destekli-delikli.stl", model(48, 24, hole=True))
