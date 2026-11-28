"""Build a keyboard/mouse replacement for the title's `input_icons` prompt movie.

The retail movie (GFX v42, 28148 bytes; in this build a zlib stream in `data.rpf` at
293433344) exports one sprite per pad glyph, `platform_xbsx.input_icons.Main_Button_<n>`,
n = 4..39, 58, 59, on a 64x64 px canvas, plus AS3 classes for them (DoABC) and a frame
label. This tool keeps every tag of that movie except the art (DefineShape3 and
DefineSprite), and replaces each exported sprite's layers with keyboard or mouse art
drawn to the geometry of Leonida's approved icon set (its gen_keys.mjs): rounded
keycaps with a 10 px black border, Barlow Condensed SemiBold lettering, 6 px round
strokes. Strokes are SWF line styles, whose caps and joins are round as in the SVGs.

The result is written next to its input and is the user's own derived file; it never
belongs in the repository (it carries the retail movie's AS3 bytecode).

Usage:
    python -I tools/gfx_input_icons.py <data.rpf> <out.gfx> --font <BarlowCondensed-SemiBold.ttf>
                                       [--offset 293433344] [--size 28148]

`--font` is a copy of your own: Barlow Condensed SemiBold (SIL Open Font License), not in
this repository. Any font that has the letters, digits and words used below works; the
keycap sizes are measured against this one.

`--size` pads the movie to the retail length so it fills the title's buffer exactly;
the GFX header declares that length and the padding follows the End tag.
"""
import argparse
import math
import re
import struct
import sys
import zlib

RETAIL_OFFSET = 293433344
RETAIL_SIZE = 28148
CANVAS = 64.0          # px, the retail glyph canvas
SOURCE_H = 192.0       # px, the approved icons' height
K = CANVAS / SOURCE_H  # approved px -> canvas px
TW = 20.0              # twips per px

# Pad glyph number -> icon. Numbers are the retail exports; what each shows was read off
# the retail art (4-11 D-pad, 12-20 left stick, 21-29 right stick, 30-33 A B X Y,
# 34-37 LB LT RB RT, 38 Menu, 39 View, 58/59 stick rotation). Keys follow the stand-in
# pad of victory-hle's gameinput.rs: Y is Tab, View is V, the mouse is the right stick
# (looking around; I/J/K/L too) and drives menus (A, B, D-pad steps).
BUTTONS = {
    4: "up", 5: "down", 6: "left", 7: "right",
    8: "arrows", 9: "arrows", 10: "updown", 11: "leftright",
    12: "w", 13: "s", 14: "a", 15: "d", 16: "f",
    17: "wasd", 18: "ws", 19: "ad", 20: "wasd",
    21: "mouse_up", 22: "mouse_down", 23: "mouse_left", 24: "mouse_right",
    25: "h", 26: "mouse", 27: "mouse_updown", 28: "mouse_leftright", 29: "mouse",
    30: "enter", 31: "backspace", 32: "x", 33: "tab",
    34: "q", 35: "e", 36: "z", 37: "c",
    38: "esc", 39: "v",
    58: "wasd", 59: "mouse",
}

BLACK = (0, 0, 0, 255)
WHITE = (255, 255, 255, 255)


# --- TrueType -----------------------------------------------------------------------

class Font:
    def __init__(self, path):
        d = self.d = open(path, "rb").read()
        n = struct.unpack_from(">H", d, 4)[0]
        self.t = {}
        for i in range(n):
            tag, _, off, ln = struct.unpack_from(">4sIII", d, 12 + i * 16)
            self.t[tag.decode("latin1")] = off
        head = self.t["head"]
        self.upm = struct.unpack_from(">H", d, head + 18)[0]
        self.long_loca = struct.unpack_from(">h", d, head + 50)[0] != 0
        hhea = self.t["hhea"]
        self.ascender, self.descender = struct.unpack_from(">hh", d, hhea + 4)
        self.n_hmetrics = struct.unpack_from(">H", d, hhea + 34)[0]
        self.cmap = self._cmap()

    def _cmap(self):
        d, base = self.d, self.t["cmap"]
        for i in range(struct.unpack_from(">H", d, base + 2)[0]):
            pid, eid, off = struct.unpack_from(">HHI", d, base + 4 + i * 8)
            if (pid, eid) in ((3, 1), (0, 3), (0, 4)) and struct.unpack_from(">H", d, base + off)[0] == 4:
                return base + off
        raise SystemExit("font has no Unicode format-4 cmap")

    def glyph(self, ch):
        d, sub = self.d, self.cmap
        seg2 = struct.unpack_from(">H", d, sub + 6)[0]
        n = seg2 // 2
        ends = struct.unpack_from(">%dH" % n, d, sub + 14)
        starts = struct.unpack_from(">%dH" % n, d, sub + 16 + seg2)
        deltas = struct.unpack_from(">%dh" % n, d, sub + 16 + 2 * seg2)
        ranges = struct.unpack_from(">%dH" % n, d, sub + 16 + 3 * seg2)
        c = ord(ch)
        for i in range(n):
            if c <= ends[i]:
                if c < starts[i]:
                    break
                if ranges[i] == 0:
                    return (c + deltas[i]) & 0xFFFF
                g = struct.unpack_from(">H", d, sub + 16 + 3 * seg2 + 2 * i + ranges[i] + 2 * (c - starts[i]))[0]
                return (g + deltas[i]) & 0xFFFF if g else 0
        raise SystemExit("font lacks %r" % ch)

    def advance(self, gid):
        hm = self.t["hmtx"]
        i = min(gid, self.n_hmetrics - 1)
        return struct.unpack_from(">H", self.d, hm + 4 * i)[0]

    def contours(self, gid):
        """[[(x, y, on_curve)]] in font units, y up."""
        d, loca, glyf = self.d, self.t["loca"], self.t["glyf"]
        if self.long_loca:
            a, b = struct.unpack_from(">II", d, loca + 4 * gid)
        else:
            a, b = (v * 2 for v in struct.unpack_from(">HH", d, loca + 2 * gid))
        if a == b:
            return []
        off = glyf + a
        n = struct.unpack_from(">h", d, off)[0]
        if n < 0:
            raise SystemExit("composite glyph %d is not supported" % gid)
        ends = struct.unpack_from(">%dH" % n, d, off + 10)
        p = off + 10 + 2 * n
        count = ends[-1] + 1
        p += 2 + struct.unpack_from(">H", d, p)[0]
        flags = []
        while len(flags) < count:
            f = d[p]
            p += 1
            flags.append(f)
            if f & 8:
                flags.extend([f] * d[p])
                p += 1
        coords = []
        for short, same in ((2, 16), (4, 32)):
            v, vals = 0, []
            for f in flags[:count]:
                if f & short:
                    v += d[p] if f & same else -d[p]
                    p += 1
                elif not f & same:
                    v += struct.unpack_from(">h", d, p)[0]
                    p += 2
                vals.append(v)
            coords.append(vals)
        out, s = [], 0
        for e in ends:
            out.append([(coords[0][i], coords[1][i], bool(flags[i] & 1)) for i in range(s, e + 1)])
            s = e + 1
        return out


# --- geometry: contours are (start, [("L", p) | ("Q", ctrl, p)]) in canvas px ------------

def arc(cx, cy, r, a0, a1):
    """Quadratic segments for a circular arc, angles in degrees, y down."""
    n = max(1, int(math.ceil(abs(a1 - a0) / 45.0)))
    step = (a1 - a0) / n
    edges = []
    for i in range(n):
        t0 = math.radians(a0 + step * i)
        t1 = math.radians(a0 + step * (i + 1))
        tm = (t0 + t1) / 2
        rc = r / math.cos((t1 - t0) / 2)
        edges.append(("Q", (cx + rc * math.cos(tm), cy + rc * math.sin(tm)),
                      (cx + r * math.cos(t1), cy + r * math.sin(t1))))
    return edges


def rounded_rect(x, y, w, h, r):
    """Clockwise on screen (y down): the retail fill convention for outer contours."""
    r = min(r, w / 2, h / 2)
    start = (x + r, y)
    e = [("L", (x + w - r, y))]
    e += arc(x + w - r, y + r, r, -90, 0)
    e += [("L", (x + w, y + h - r))]
    e += arc(x + w - r, y + h - r, r, 0, 90)
    e += [("L", (x + r, y + h))]
    e += arc(x + r, y + h - r, r, 90, 180)
    e += [("L", (x, y + r))]
    e += arc(x + r, y + r, r, 180, 270)
    return (start, e)


def polyline(points, closed=False):
    pts = list(points)
    if closed:
        pts.append(pts[0])
    return (pts[0], [("L", p) for p in pts[1:]])


def transform(contours, sx, sy, tx, ty):
    """Scale then translate a list of contours."""
    f = lambda p: (p[0] * sx + tx, p[1] * sy + ty)
    out = []
    for start, edges in contours:
        out.append((f(start), [(e[0],) + tuple(f(p) for p in e[1:]) for e in edges]))
    return out


def svg_path(d):
    """The subset gen_keys.mjs uses: M, L, H, V (absolute)."""
    toks = re.findall(r"[MLHV]|-?\d+(?:\.\d+)?", d)
    out, cur, i, last = [], None, 0, "L"
    x = y = 0.0
    while i < len(toks):
        c = toks[i]
        if c in ("M", "L", "H", "V"):
            i += 1
        else:
            c = last
        if c == "M":
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
            cur = [(x, y)]
            out.append(cur)
            last = "L"
            continue
        if c == "L":
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
        elif c == "H":
            x = float(toks[i])
            i += 1
        else:
            y = float(toks[i])
            i += 1
        cur.append((x, y))
        last = c
    return [polyline(p) for p in out]


# --- layers: (fill rgba | None, line (width_px, rgba) | None, contours) ------------------

def text_layer(font, text, x, y, size, spacing, anchor="middle", baseline="central"):
    """Glyph outlines placed as SVG would: text-anchor middle, letter-spacing after
    every glyph, dominant-baseline central = y + (ascender + descender) / 2 em."""
    s = size / font.upm
    gids = [font.glyph(c) for c in text]
    width = sum(font.advance(g) * s + spacing for g in gids)
    pen = x - width / 2 if anchor == "middle" else x
    base = y + (font.ascender + font.descender) / 2 * s if baseline == "central" else y
    contours = []
    for g in gids:
        for c in font.contours(g):
            contours.append(_glyph_contour(c, s, pen, base))
        pen += font.advance(g) * s + spacing
    return (BLACK, None, contours)


def _glyph_contour(pts, s, dx, dy):
    P = [(x * s + dx, -y * s + dy, on) for x, y, on in pts]
    # start on an on-curve point (or the midpoint of the first two off-curve points)
    k = next((i for i, p in enumerate(P) if p[2]), None)
    if k is None:
        a, b = P[0], P[1]
        P = [((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, True)] + P[1:] + [P[0]]
    else:
        P = P[k:] + P[:k]
    start = P[0][:2]
    edges, n, i = [], len(P), 1
    while i <= n:
        p = P[i % n]
        if p[2]:
            edges.append(("L", p[:2]))
            i += 1
            continue
        q = P[(i + 1) % n]
        end = q[:2] if q[2] else ((p[0] + q[0]) / 2, (p[1] + q[1]) / 2)
        edges.append(("Q", p[:2], end))
        i += 2 if q[2] else 1
    if edges and edges[-1][-1] != start:
        edges.append(("L", start))
    return (start, edges)


def keycap(w):
    """gen_keys.mjs keycap(): rect 8,8,(w-16)x176 rx 36, white, 10 px black stroke."""
    return (WHITE, (10.0, BLACK), [rounded_rect(8, 8, w - 16, SOURCE_H - 16, 36)])


def strokes(d_list, width=6.0, tx=0.0, ty=0.0, scale=1.0):
    contours = []
    for d in d_list:
        contours += transform(svg_path(d), scale, scale, tx, ty)
    return (None, (width * scale, BLACK), contours)


ICON = {  # gen_keys.mjs I{} paths, 40x40 boxes
    "up": ["M20 4 V36", "M20 4 L8 16", "M20 4 L32 16"],
    "down": ["M20 36 V4", "M20 36 L8 24", "M20 36 L32 24"],
    "left": ["M4 20 H36", "M4 20 L16 8", "M4 20 L16 32"],
    "right": ["M36 20 H4", "M36 20 L24 8", "M36 20 L24 32"],
    "backspace": ["M36 6 V34", "M30 20 H6", "M6 20 L16 10", "M6 20 L16 30"],
    "tab": ["M4 6 V34", "M10 20 H36", "M36 20 L24 10", "M36 20 L24 30"],
    "caps": ["M20 2 V22", "M20 2 L9 13", "M20 2 L31 13", "M8 32 H32"],
    "del": ["M4 20 H26", "M26 20 L16 10", "M26 20 L16 30", "M32 6 V34"],
    "space": ["M0 6 V34 H40 V6"],
    "enter": ["M4 4 H34 V28 H2", "M2 28 L14 18", "M2 28 L14 38"],
}


def glyph_key(font, text, w=192.0, size=108.0, dy=0.0):
    spacing = 0.6 if len(text) > 1 else 0.0
    return w, [keycap(w), text_layer(font, text, w / 2, 96 + dy, size, spacing)]


# Word keys (ENTER, TAB, ESC): the approved set used 68-78 px text, which reads small
# next to the 108 px letters once the title draws a prompt at ~27 px. They use this
# size, and the key is as wide as its text and mark need.
WORD_SIZE = 88.0
WORD_SPACING = 1.0
WORD_MARGIN = 28.0   # inside the 10 px border, each side
WORD_GAP = 14.0      # text to mark
MARK_SCALE = 1.1     # the 40 px stroke marks, grown with the text


def text_width(font, text, size, spacing):
    s = size / font.upm
    return sum(font.advance(font.glyph(c)) * s for c in text) + spacing * (len(text) - 1)


def word_key(font, text, icon=None, square=False):
    """A key as wide as its text and mark; `square` keeps it to the 64 px slot and
    sets the text smaller instead (stick keys, which also sit in list prompts where
    the label follows the slot closely)."""
    size = WORD_SIZE
    tw = text_width(font, text, size, WORD_SPACING)
    mark = 40 * MARK_SCALE if icon else 0.0
    room = SOURCE_H - 2 * WORD_MARGIN - 20
    if square and tw > room:
        size *= room / tw
        tw = text_width(font, text, size, WORD_SPACING)
    inner = tw + (WORD_GAP + mark if icon else 0.0)
    w = SOURCE_H if square else max(SOURCE_H, inner + 2 * WORD_MARGIN + 20)
    left = (w - inner) / 2
    layers = [keycap(w), text_layer(font, text, left, 96, size, WORD_SPACING, anchor="start")]
    if icon:
        layers.append(strokes(ICON[icon], tx=left + tw + WORD_GAP, ty=(SOURCE_H - mark) / 2, scale=MARK_SCALE))
    return w, layers


def symbol_key(icon, w=192.0, scale=1.35):
    box = 40 * scale
    return w, [keycap(w), strokes(ICON[icon], tx=(w - box) / 2, ty=(SOURCE_H - box) / 2, scale=scale)]


def pair_key(a, b, w=192.0, scale=1.0):
    """Two arrow strokes side by side (composites for the D-pad and stick pairs)."""
    box = 40 * scale
    gap = 12
    x0 = (w - 2 * box - gap) / 2
    y0 = (SOURCE_H - box) / 2
    return w, [keycap(w), strokes(ICON[a], tx=x0, ty=y0, scale=scale),
               strokes(ICON[b], tx=x0 + box + gap, ty=y0, scale=scale)]


def arrows_key(w=192.0):
    """Four arrows in a cross: the whole D-pad."""
    s = 0.8
    box = 40 * s
    cx, cy = w / 2, SOURCE_H / 2
    at = {"up": (cx - box / 2, cy - box - 2), "down": (cx - box / 2, cy + 2),
          "left": (cx - box - 6 - box / 2, cy - box / 2), "right": (cx + box / 2 + 6, cy - box / 2)}
    layers = [keycap(w)]
    for name, (x, y) in at.items():
        layers.append(strokes(ICON[name], tx=x, ty=y, scale=s))
    return w, layers


def mouse_key(mode):
    """gen_keys.mjs mouseKey(): body 60x108 rx 28 at the key centre (shifted for arrows)."""
    w = 192.0
    shift = {"up": (0, 16), "down": (0, -16), "left": (18, 0), "right": (-18, 0),
             "updown": (0, 0), "leftright": (0, 0)}.get(mode, (0, 0))
    cx, cy = 96 + shift[0], 98 + shift[1]
    layers = [keycap(w)]
    if mode in ("lclick", "rclick"):
        sgn = -1 if mode == "lclick" else 1
        # quadrant x in [0, sgn*30], y in [-54, -18] clipped by the body's corner (r 28)
        # clockwise on screen, as the retail fills are
        if sgn < 0:
            start = (0, -18)
            e = [("L", (-30, -18)), ("L", (-30, -26))] + arc(-2, -26, 28, 180, 270) + [("L", (0, -54)), ("L", (0, -18))]
        else:
            start = (0, -54)
            e = [("L", (2, -54))] + arc(2, -26, 28, 270, 360) + [("L", (30, -18)), ("L", (0, -18)), ("L", (0, -54))]
        layers.append((BLACK, None, transform([(start, e)], 1, 1, cx, cy)))
    layers.append((None, (5.0, BLACK), transform([rounded_rect(-30, -54, 60, 108, 28)], 1, 1, cx, cy)))
    layers.append((None, (4.0, BLACK), transform(svg_path("M0 -54 V-18") + svg_path("M-30 -18 H30"), 1, 1, cx, cy)))
    if mode == "middle":
        layers.append((BLACK, None, transform([rounded_rect(-8, -46, 16, 24, 5)], 1, 1, cx, cy)))
    elif mode == "scrollup":
        layers.append((None, (5.0, BLACK), transform(svg_path("M0 -50 V-28") + svg_path("M0 -50 L-8 -40") + svg_path("M0 -50 L8 -40"), 1, 1, cx, cy)))
    elif mode == "scrolldown":
        layers.append((None, (5.0, BLACK), transform(svg_path("M0 -24 V-46") + svg_path("M0 -24 L-8 -34") + svg_path("M0 -24 L8 -34"), 1, 1, cx, cy)))
    else:
        layers.append((WHITE, (4.0, BLACK), transform([rounded_rect(-7, -44, 14, 20, 5)], 1, 1, cx, cy)))
    arrow = {
        "up": (96, 30, ["M0 22 V0", "M0 0 L-10 12", "M0 0 L10 12"]),
        "down": (96, 162, ["M0 -22 V0", "M0 0 L-10 -12", "M0 0 L10 -12"]),
        "left": (30, 96, ["M22 0 H0", "M0 0 L12 -10", "M0 0 L12 10"]),
        "right": (162, 96, ["M-22 0 H0", "M0 0 L-12 -10", "M0 0 L-12 10"]),
    }
    for part in {"updown": ("up", "down"), "leftright": ("left", "right")}.get(mode, (mode,)):
        if part in arrow:
            x, y, ds = arrow[part]
            if mode in ("updown", "leftright"):
                # composites keep the body centred and use the outer margins
                x, y = {"up": (96, 20), "down": (96, 172), "left": (26, 96), "right": (166, 96)}[part]
                if part == "up":
                    ds = ["M0 14 V0", "M0 0 L-8 9", "M0 0 L8 9"]
                elif part == "down":
                    ds = ["M0 -14 V0", "M0 0 L-8 -9", "M0 0 L8 -9"]
            contours = []
            for d in ds:
                contours += transform(svg_path(d), 1, 1, x, y)
            layers.append((None, (6.0, BLACK), contours))
    return w, layers


def icon_layers(font, name):
    letters = {c: c.upper() for c in "abcdefghijklmnopqrstuvwxyz"}
    if name in letters:
        return glyph_key(font, letters[name])
    if name == "enter":
        return word_key(font, "ENTER", "enter")
    if name == "backspace":
        return word_key(font, "BACK", "backspace")
    if name == "tab":
        return word_key(font, "TAB", "tab")
    if name == "esc":
        return word_key(font, "ESC")
    if name in ("up", "down", "left", "right"):
        return symbol_key(name)
    if name == "arrows":
        return arrows_key()
    if name == "updown":
        return pair_key("up", "down")
    if name == "leftright":
        return pair_key("left", "right")
    if name == "wasd":
        return word_key(font, "WASD", square=True)
    if name == "ws":
        return word_key(font, "W/S", square=True)
    if name == "ad":
        return word_key(font, "A/D", square=True)
    if name == "ijkl":
        return word_key(font, "IJKL", square=True)
    if name == "ik":
        return word_key(font, "I/K", square=True)
    if name == "jl":
        return word_key(font, "J/L", square=True)
    if name.startswith("mouse"):
        mode = {"mouse": "plain", "mouse_up": "up", "mouse_down": "down", "mouse_left": "left",
                "mouse_right": "right", "mouse_updown": "updown", "mouse_leftright": "leftright",
                "mouse_left_click": "lclick", "mouse_right_click": "rclick", "mouse_middle": "middle",
                "mouse_scroll_up": "scrollup", "mouse_scroll_down": "scrolldown"}[name]
        return mouse_key(mode)
    raise SystemExit("no art for %r" % name)


# --- SWF encoding ---------------------------------------------------------------------

class BitWriter:
    def __init__(self):
        self.bits = []

    def u(self, v, n):
        self.bits.append(format(v & ((1 << n) - 1), "0%db" % n) if n else "")

    def s(self, v, n):
        self.u(v, n)

    def bytes(self):
        s = "".join(self.bits)
        s += "0" * (-len(s) % 8)
        return bytes(int(s[i:i + 8], 2) for i in range(0, len(s), 8))


def sbits(*values):
    """Bits for a signed value set (at least 2)."""
    return max(2, max((abs(int(v)) if v >= 0 else abs(int(v)) - 1).bit_length() + 1 for v in values))


def rect_bytes(xmin, xmax, ymin, ymax):
    vals = [int(round(v)) for v in (xmin, xmax, ymin, ymax)]
    nb = sbits(*vals)
    w = BitWriter()
    w.u(nb, 5)
    for v in vals:
        w.s(v, nb)
    return w.bytes()


def ubits(v):
    return max(1, int(v).bit_length())


def shape_tag(shape_id, layer, sx, tx):
    """DefineShape3 for one layer, coordinates mapped canvas px = (approved px * sx + tx)."""
    fill, line, contours = layer
    to_tw = lambda p: (int(round((p[0] * sx + tx) * TW)), int(round(p[1] * K * TW)))
    pts = [to_tw(start) for start, _ in contours] + [to_tw(p) for _, e in contours for edge in e for p in edge[1:]]
    pad = int(math.ceil(line[0] * K * TW / 2)) + 1 if line else 1
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    out = struct.pack("<H", shape_id) + rect_bytes(min(xs) - pad, max(xs) + pad, min(ys) - pad, max(ys) + pad)
    fills = [fill] if fill else []
    lines = [(max(1, int(round(line[0] * K * TW))), line[1])] if line else []
    out += struct.pack("<B", len(fills)) + b"".join(b"\x00" + bytes(c) for c in fills)
    out += struct.pack("<B", len(lines)) + b"".join(struct.pack("<H", wd) + bytes(c) for wd, c in lines)
    nfb, nlb = ubits(len(fills)), ubits(len(lines))
    w = BitWriter()
    w.u(nfb, 4)
    w.u(nlb, 4)
    first = True
    for start, edges in contours:
        x, y = to_tw(start)
        # StyleChange: move (+ the styles on the first record)
        w.u(0, 1)
        w.u(0, 1)                         # new styles
        w.u(1 if first and lines else 0, 1)  # line style
        w.u(0, 1)                         # fill1
        w.u(1 if first and fills else 0, 1)  # fill0 (retail convention)
        w.u(1, 1)                         # move
        nb = sbits(x, y)
        w.u(nb, 5)
        w.s(x, nb)
        w.s(y, nb)
        if first and fills:
            w.u(1, nfb)
        if first and lines:
            w.u(1, nlb)
        first = False
        cx, cy = x, y
        for e in edges:
            if e[0] == "L":
                ax, ay = to_tw(e[1])
                dx, dy = ax - cx, ay - cy
                if dx == 0 and dy == 0:
                    continue
                nb = sbits(dx, dy)
                w.u(1, 1)
                w.u(1, 1)
                w.u(nb - 2, 4)
                if dx != 0 and dy != 0:
                    w.u(1, 1)
                    w.s(dx, nb)
                    w.s(dy, nb)
                else:
                    w.u(0, 1)
                    w.u(1 if dx == 0 else 0, 1)
                    w.s(dy if dx == 0 else dx, nb)
                cx, cy = ax, ay
            else:
                qx, qy = to_tw(e[1])
                ax, ay = to_tw(e[2])
                v = (qx - cx, qy - cy, ax - qx, ay - qy)
                if v[0] == v[1] == v[2] == v[3] == 0:
                    continue
                nb = sbits(*v)
                w.u(1, 1)
                w.u(0, 1)
                w.u(nb - 2, 4)
                for c in v:
                    w.s(c, nb)
                cx, cy = ax, ay
    w.u(0, 6)  # EndShapeRecord
    return tag(32, out + w.bytes())


def tag(code, payload):
    if len(payload) < 0x3F and code not in (39,):
        return struct.pack("<H", (code << 6) | len(payload)) + payload
    return struct.pack("<HI", (code << 6) | 0x3F, len(payload)) + payload


def tags(b, pos):
    while pos + 2 <= len(b):
        h = struct.unpack_from("<H", b, pos)[0]
        code, ln = h >> 6, h & 0x3F
        start = pos
        pos += 2
        if ln == 0x3F:
            ln = struct.unpack_from("<I", b, pos)[0]
            pos += 4
        yield code, b[pos:pos + ln], b[start:pos + ln]
        pos += ln
        if code == 0:
            return


def exports_of(payload):
    n = struct.unpack_from("<H", payload, 0)[0]
    p, out = 2, {}
    for _ in range(n):
        cid = struct.unpack_from("<H", payload, p)[0]
        p += 2
        e = payload.index(b"\0", p)
        out[cid] = payload[p:e].decode("latin1")
        p = e + 1
    return out


# The title lays a prompt row out with a fixed 64x64 slot per glyph, whatever its art
# (measured: a 27 px pad glyph and a 64 px key put every label at the same x). Around a
# slot there are 33 canvas units to the label before it and 50 to the label after it
# (14 px and 21 px at the 0.42 scale the title draws prompts). A key wider than the
# slot is centred in that span, so its clearance is equal on both sides.
SLOT_BEFORE = 33.0
SLOT_AFTER = 50.0


def slot_offset(width):
    """Canvas x where a glyph `width` units wide starts; 0 for the slot's own width."""
    centre = (CANVAS + SLOT_AFTER - SLOT_BEFORE) / 2
    return min(0.0, centre - width / 2)


def build(retail, font, size):
    head_len = 8 + ((5 + (retail[8] >> 3) * 4 + 7) // 8) + 4
    all_tags = list(tags(retail, head_len))
    exports = {}
    for code, pl, _ in all_tags:
        if code == 56:
            exports = exports_of(pl)
    sprite_header = {}
    max_id = 0
    for code, pl, _ in all_tags:
        if code in (32, 39):
            cid = struct.unpack_from("<H", pl, 0)[0]
            max_id = max(max_id, cid)
            if code == 39:
                sprite_header[cid] = struct.unpack_from("<H", pl, 2)[0]
    missing = [cid for cid in exports if cid not in sprite_header]
    if missing:
        raise SystemExit("exports that are not sprites: %r" % missing)
    next_id = max_id + 1
    art = {}
    for cid, name in exports.items():
        n = int(name.rsplit("_", 1)[1])
        if n not in BUTTONS:
            raise SystemExit("no keyboard icon for %s" % name)
        w, layers = icon_layers(font, BUTTONS[n])
        sx, tx = K, slot_offset(w * K)
        shapes, places = [], []
        for depth, layer in enumerate(layers, 1):
            shapes.append(shape_tag(next_id, layer, sx, tx))
            places.append(tag(26, struct.pack("<BHH", 0x02 | 0x04, depth, next_id) + b"\x00"))
            next_id += 1
        sprite = tag(39, struct.pack("<HH", cid, sprite_header[cid]) + b"".join(places) + tag(0, b""))
        art[cid] = b"".join(shapes) + sprite
    body = []
    placed = False
    for code, pl, raw in all_tags:
        if code in (32, 39):
            if not placed:
                body.extend(art[cid] for cid in exports)
                placed = True
            continue
        body.append(raw)
    stage = retail[8:head_len]
    movie = b"".join(body)
    total = 8 + len(stage) + len(movie)
    if size is not None:
        if total > size:
            raise SystemExit("movie is %d bytes, more than the %d the title reads" % (total, size))
        movie += b"\0" * (size - total)
        total = size
    return b"GFX" + retail[3:4] + struct.pack("<I", total) + stage + movie


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("rpf", help="data.rpf from the user's package (or a carved .gfx with --carved)")
    ap.add_argument("out")
    ap.add_argument("--font", required=True)
    ap.add_argument("--offset", type=int, default=RETAIL_OFFSET)
    ap.add_argument("--size", type=int, default=RETAIL_SIZE)
    ap.add_argument("--carved", action="store_true", help="the input is the inflated movie itself")
    a = ap.parse_args(argv)
    if a.carved:
        retail = open(a.rpf, "rb").read()
    else:
        with open(a.rpf, "rb") as f:
            f.seek(a.offset)
            retail = zlib.decompressobj().decompress(f.read(1 << 18), 1 << 20)
    if retail[:3] != b"GFX" or struct.unpack_from("<I", retail, 4)[0] != len(retail):
        raise SystemExit("no GFX movie at that offset")
    movie = build(retail, Font(a.font), a.size)
    open(a.out, "wb").write(movie)
    print("wrote %s: %d bytes (zlib %d)" % (a.out, len(movie), len(zlib.compress(movie, 9))))


if __name__ == "__main__":
    main(sys.argv[1:])
