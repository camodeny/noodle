#!/usr/bin/env python3
"""Makes every picture and model the gallery uses, with nothing but Python (and macOS's `sips` for the one JPG).

    python3 games/noodle_gallery/art/make.py
"""
import json, math, os, random, struct, subprocess, zlib

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets")
TAU = math.tau


def png(name, w, h, pixel):
    """`pixel(x, y)` gives red, green, blue and alpha, 0 to 1. Three samples a side smooth the edges."""
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            r = g = b = a = 0.0
            for i in range(9):
                p = pixel(x + (i % 3 + 0.5) / 3, y + (i // 3 + 0.5) / 3)
                r, g, b, a = r + p[0] * p[3], g + p[1] * p[3], b + p[2] * p[3], a + p[3]
            k = 1 / a if a else 0
            rows += bytes(max(0, min(255, round(v * 255))) for v in (r * k, g * k, b * k, a / 9))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    path = os.path.join(OUT, "textures", name)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))
    return path


def mix(a, b, k):
    k = max(0.0, min(1.0, k))
    return tuple(x + (y - x) * k for x, y in zip(a, b))


CLEAR = (0, 0, 0, 0)


def grass(seed):
    rng = random.Random(seed)
    blades = [(rng.uniform(0.2, 0.8), rng.uniform(-0.45, 0.45), rng.uniform(0.55, 0.97), rng.uniform(0.7, 1.0)) for _ in range(9)]

    def pixel(x, y, w=128, h=128):
        u, v = x / w, 1 - y / h
        for root, lean, tall, light in blades:
            if v < tall and abs(u - (root + lean * (v / tall) ** 2 * 0.7)) < 0.035 * (1 - v / tall) + 0.004:
                return tuple(c * light * (0.6 + 0.4 * v) for c in (0.95, 1.0, 0.8)) + (1,)
        return CLEAR
    return pixel


def flower(petals, petal, heart):
    def pixel(x, y):
        u, v = x / 64 - 1, y / 64 - 0.55
        r, a = math.hypot(u, v), math.atan2(v, u)
        if r < 0.12:
            return heart + (1,)
        if r < 0.24 + 0.2 * abs(math.cos(a * petals / 2)):
            return mix(heart, petal, r * 4 - 0.4) + (1,)
        return (0.35, 0.5, 0.2, 1) if v > 0 and abs(u - 0.06 * math.sin(v * 3)) < 0.025 else CLEAR
    return pixel


def sky(x, y):
    u, v = x / 512, 1 - y / 256
    far = 0.36 + 0.05 * math.sin(u * 9) + 0.03 * math.sin(u * 23 + 1)
    near = 0.29 + 0.03 * math.sin(u * 6 + 2) + 0.012 * math.sin(u * 41)
    if v < near:
        return mix((0.45, 0.62, 0.42), (0.62, 0.74, 0.66), v / near) + (1,)
    if v < far:
        return mix((0.55, 0.68, 0.74), (0.5, 0.62, 0.76), (v - near) / (far - near)) + (1,)
    c = mix((0.93, 0.9, 0.82), (0.36, 0.62, 0.86), (v - far) / 0.5)
    puff = sum(math.sin(u * k * TAU + k) * math.sin(v * k * 5 + k * 2) / k for k in (2, 3, 5, 8, 13))
    return mix(c, (1, 0.98, 0.94), (puff - 0.35) * 3) + (1,)


# ---- models: triangles with their own corners, shaded by hand in the vertex colours

class Model:
    def __init__(self):
        self.v = []

    def tri(self, a, b, c, color):
        u, w = [q - p for p, q in zip(a, b)], [q - p for p, q in zip(a, c)]
        n = (u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0])
        l = math.sqrt(sum(k * k for k in n))
        if l < 1e-9:
            return
        n = tuple(k / l for k in n)
        for p in (a, b, c):
            light = 0.72 + 0.2 * n[1] + 0.08 * n[2] + 0.06 * p[1]
            self.v.append((p, n, tuple(min(1, k * light) for k in color)))

    def quad(self, a, b, c, d, color):
        self.tri(a, b, c, color); self.tri(a, c, d, color)

    def box(self, x, y, z, w, h, d, color):
        X, Y, Z = (x - w / 2, x + w / 2), (y, y + h), (z - d / 2, z + d / 2)
        p = lambda i, j, k: (X[i], Y[j], Z[k])
        for q in [(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)), (p(1, 0, 0), p(0, 0, 0), p(0, 1, 0), p(1, 1, 0)),
                  (p(1, 0, 1), p(1, 0, 0), p(1, 1, 0), p(1, 1, 1)), (p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)),
                  (p(0, 1, 1), p(1, 1, 1), p(1, 1, 0), p(0, 1, 0)), (p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1))]:
            self.quad(*q, color)

    def lathe(self, outline, color, sides=20, x=0.0, z=0.0):
        """Turn (radius, height) pairs, bottom to top, about the vertical. `color` may depend on the pair's number."""
        at = lambda r, y, i: (x + r * math.sin(i / sides * TAU), y, z + r * math.cos(i / sides * TAU))
        for k, ((r0, y0), (r1, y1)) in enumerate(zip(outline, outline[1:])):
            c = color(k) if callable(color) else color
            for i in range(sides):
                self.quad(at(r0, y0, i), at(r0, y0, i + 1), at(r1, y1, i + 1), at(r1, y1, i), c)


def models():
    house = Model()
    house.box(0, 0, 0, 1.6, 1.2, 1.3, (0.96, 0.88, 0.74))
    house.box(0, 0, 0.66, 0.36, 0.75, 0.04, (0.5, 0.3, 0.2))
    for x in (-0.52, 0.52):
        house.box(x, 0.5, 0.66, 0.3, 0.3, 0.04, (1.0, 0.8, 0.4))
    a, b, red = [(-1, 1.2, 0.85), (1, 1.2, 0.85), (0, 2.1, 0.85)], [(-1, 1.2, -0.85), (1, 1.2, -0.85), (0, 2.1, -0.85)], (0.75, 0.36, 0.25)
    house.tri(*a, (0.96, 0.88, 0.74)); house.tri(b[1], b[0], b[2], (0.96, 0.88, 0.74))
    house.quad(a[1], b[1], b[2], a[2], red); house.quad(b[0], a[0], a[2], b[2], red); house.quad(a[1], a[0], b[0], b[1], red)
    house.box(0.5, 1.6, 0, 0.22, 0.7, 0.22, (0.6, 0.5, 0.45))
    tree = Model()
    tree.lathe([(0.16, 0), (0.1, 0.6)], (0.5, 0.36, 0.25), 10)
    for y, r in ((0.5, 0.75), (1.0, 0.58), (1.5, 0.4)):
        tree.lathe([(0, y), (r, y), (0, y + 0.85)], (0.36, 0.56, 0.3), 12)
    skittle = Model()
    skittle.lathe([(0, 0), (0.2, 0), (0.33, 0.25), (0.34, 0.45), (0.22, 0.8), (0.14, 1.0), (0.2, 1.12), (0.21, 1.25), (0.13, 1.4), (0, 1.45)],
                  lambda k: (0.86, 0.3, 0.26) if k in (3, 5) else (0.97, 0.94, 0.86), 24)
    crate = Model()
    crate.box(0, 0, 0, 0.8, 0.8, 0.8, (0.78, 0.58, 0.36))
    for x in (-0.4, 0.4):
        for z in (-0.4, 0.4):
            crate.box(x, -0.01, z, 0.12, 0.82, 0.12, (0.55, 0.38, 0.24))
    toadstool = Model()
    toadstool.lathe([(0, 0), (0.16, 0), (0.12, 0.5)], (0.95, 0.9, 0.8), 14)
    toadstool.lathe([(0, 0.45), (0.5, 0.42), (0.46, 0.62), (0.28, 0.8), (0, 0.88)], (0.85, 0.33, 0.24), 18)
    gem = Model()
    gem.lathe([(0, 0), (0.42, 0.55), (0, 1.3)], (0.5, 0.75, 0.95), 6)
    return {"House": house, "Tree": tree, "Skittle": skittle, "Crate": crate, "Toadstool": toadstool, "Gem": gem}


def glb(name, models):
    data, views, accessors, meshes = bytearray(), [], [], []

    def add(raw, kind, count, shape, **more):
        while len(data) % 4:
            data.append(0)
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
        accessors.append({"bufferView": len(views) - 1, "componentType": kind, "count": count, "type": shape, **more})
        data.extend(raw)
        return len(accessors) - 1

    for label, m in models.items():
        corners = {}
        order = [corners.setdefault(v, len(corners)) for v in m.v]
        v, n = list(corners), len(corners)
        lo, hi = [[f(p[0][k] for p in v) for k in range(3)] for f in (min, max)]
        attributes = {
            "POSITION": add(b"".join(struct.pack("<3f", *p[0]) for p in v), 5126, n, "VEC3", min=lo, max=hi),
            "NORMAL": add(b"".join(struct.pack("<3f", *p[1]) for p in v), 5126, n, "VEC3"),
            "COLOR_0": add(b"".join(struct.pack("<4H", *(round(c * 65535) for c in p[2]), 65535) for p in v), 5123, n, "VEC4", normalized=True),
        }
        meshes.append({"name": label, "primitives": [{"attributes": attributes, "indices": add(struct.pack(f"<{len(order)}H", *order), 5123, len(order), "SCALAR")}]})
    nodes = [{"name": m["name"], "mesh": i, "translation": [i * 2.0, 0, 0]} for i, m in enumerate(meshes)]
    text = json.dumps({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": list(range(len(nodes)))}], "nodes": nodes, "meshes": meshes,
                       "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(data)}]}, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    data += b"\0" * (-len(data) % 4)
    with open(os.path.join(OUT, "models", name), "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)) + struct.pack("<II", len(text), 0x4E4F534A) + text
                + struct.pack("<II", len(data), 0x004E4942) + data)


for d in ("textures", "models"):
    os.makedirs(os.path.join(OUT, d), exist_ok=True)
png("clump.png", 128, 128, grass(5))
png("reeds.png", 128, 128, grass(11))
png("poppy.png", 128, 128, flower(5, (0.95, 0.35, 0.2), (0.3, 0.1, 0.1)))
png("daisy.png", 128, 128, flower(9, (1.0, 0.98, 0.95), (1.0, 0.75, 0.2)))
big = png("sky.png", 512, 256, sky)
subprocess.run(["sips", "-s", "format", "jpeg", "-s", "formatOptions", "90", big, "--out", big.replace(".png", ".jpg")], check=True, stdout=subprocess.DEVNULL)
os.remove(big)
glb("toys.glb", models())
