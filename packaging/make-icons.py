#!/usr/bin/env python3
"""Make Nemu's icon files from the source SVGs.

Run from anywhere: python3 packaging/make-icons.py

packaging/icon.svg is the square artwork: Android's adaptive layers (whose launcher
crops the middle 72 of 108 units), the apple-touch-icon and the maskable web icons.
site/public/icon.svg is the rounded icon with the brown edge: desktop, Windows, Linux,
macOS with margins, favicons, the "any" web icons and the picture in About.

Nightly builds have the same drawing at night, with a moon over stripes, in
packaging/nightly, packaging/flatpak/icons-nightly and app/android/src/nightly.

Needs rsvg-convert. The Android monochrome layer is checked in; it was cut once
with Inkscape from the same shapes. Run this after changing either source.
"""
import math
import re
import struct
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACK = ROOT / "packaging"
ICON = PACK / "icon.svg"
ROUNDED = ROOT / "site/public/icon.svg"
RES = ROOT / "app/android/src/main/res"
NIGHTLY_RES = ROOT / "app/android/src/nightly/res"
TMP = Path(tempfile.mkdtemp(prefix="nemu-icons-"))

# What nightly builds have behind the hands, in the 108 units of the artwork.
NIGHT = [
    ("#3b2d63", "M0 0h108v108H0z"),
    ("#5a4792", "".join(f"M{x} 0h9L{x - 99} 108h-9Z" for x in range(0, 216, 18))),
]
MOON = ("#ffe9a8", "M37.93 27.00A5.5 5.5 0 1 0 41.50 34.42A4.68 4.68 0 0 1 37.93 27.00Z")

# --- SVG paths, for the Android foreground vector ------------------------------

def parse_path(d):
    toks = re.findall(r"[MmLlCcZzHhVv]|[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?", d)
    i = 0
    cmd = None
    cur = (0.0, 0.0)
    start = cur
    out = []

    def nums(n):
        nonlocal i
        vals = [float(toks[i + j]) for j in range(n)]
        i += n
        return vals

    while i < len(toks):
        t = toks[i]
        if re.match(r"[A-Za-z]", t):
            cmd = t
            i += 1
            if cmd in "Zz":
                out.append(("Z", []))
                cur = start
                continue
        if cmd is None:
            raise ValueError(d[:60])
        if cmd in "Mm":
            x, y = nums(2)
            if cmd == "m":
                x, y = cur[0] + x, cur[1] + y
            cur = (x, y)
            start = cur
            out.append(("M", [x, y]))
            cmd = "l" if cmd == "m" else "L"
        elif cmd in "Ll":
            x, y = nums(2)
            if cmd == "l":
                x, y = cur[0] + x, cur[1] + y
            cur = (x, y)
            out.append(("L", [x, y]))
        elif cmd in "Cc":
            v = nums(6)
            if cmd == "c":
                pts = [(cur[0] + v[j], cur[1] + v[j + 1]) for j in (0, 2, 4)]
            else:
                pts = [(v[j], v[j + 1]) for j in (0, 2, 4)]
            cur = pts[2]
            out.append(("C", [c for p in pts for c in p]))
        elif cmd in "Hh":
            x = nums(1)[0]
            if cmd == "h":
                x = cur[0] + x
            cur = (x, cur[1])
            out.append(("L", [x, cur[1]]))
        elif cmd in "Vv":
            y = nums(1)[0]
            if cmd == "v":
                y = cur[1] + y
            cur = (cur[0], y)
            out.append(("L", [cur[0], y]))
        else:
            raise ValueError(cmd)
    return out


def apply(m, x, y):
    a, b, c, d, e, f = m
    return (a * x + c * y + e, b * x + d * y + f)


def path_transform(d, m):
    out = []
    for kind, vals in parse_path(d):
        if kind == "Z":
            out.append("Z")
            continue
        pts = [apply(m, vals[i], vals[i + 1]) for i in range(0, len(vals), 2)]
        out.append(kind + " " + " ".join(f"{v:.2f}" for p in pts for v in p))
    return " ".join(out)


def scale_of(m):
    a, b, c, d, _, _ = m
    return math.sqrt(abs(a * d - b * c))


def flatten_icon(svg_text):
    """The square artwork in its 108-unit Android canvas, with transforms in the paths."""
    raw = {}
    for match in re.finditer(r"<path\s+([^>]*?)/>", svg_text, re.S):
        attrs = dict(re.findall(r'([\w-]+)="([^"]*)"', match.group(1), re.S))
        raw[attrs["id"]] = attrs
    outer = (0.4, 0, 0, 0.4, -14.8, 23)
    a1, b1, c1, d1, e1, f1 = outer
    a2, b2, c2, d2, e2, f2 = (1.1581901, 0.08218036, -0.08271625, 1.1657426, -13.235881, -8.3864949)
    inner = (
        a1 * a2 + c1 * b2, b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2, b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1, b1 * e2 + d1 * f2 + f1,
    )
    elements = []

    def add(name, m):
        a = raw[name]
        elements.append({
            "d": path_transform(a["d"], m),
            "fill": a.get("fill"),
            "stroke": a.get("stroke"),
            "width": float(a["stroke-width"]) * scale_of(m) if "stroke-width" in a else None,
            "cap": a.get("stroke-linecap"),
            "join": a.get("stroke-linejoin"),
            "paint": a.get("paint-order"),
        })

    for name in ("mitten", "cuff-line", "pad"):
        add(name, outer)
    for name in ("hand", "finger-line-1", "finger-line-2", "finger-line-3"):
        add(name, inner)
    for name in ("mitten-thumb-line", "mitten-thumb"):
        add(name, outer)
    cx, cy = apply(outer, 219.85, 65.57)
    r = 1.60 * scale_of(outer)
    elements.append({
        "d": f"M {cx - r:.2f} {cy:.2f} A {r:.2f} {r:.2f} 0 1 0 {cx + r:.2f} {cy:.2f} "
             f"A {r:.2f} {r:.2f} 0 1 0 {cx - r:.2f} {cy:.2f} Z",
        "fill": "#0f7a4d",
        "stroke": None,
        "width": None,
        "cap": None,
        "join": None,
        "paint": None,
    })
    return elements


# --- bitmap outputs ------------------------------------------------------------

def render(svg_file, size, out):
    out.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), str(svg_file), "-o", str(out)], check=True)


def png_bytes(svg_file, size):
    out = TMP / f"render-{svg_file.stem}-{size}.png"
    render(svg_file, size, out)
    return out.read_bytes()


def write_ico(path, entries):
    """entries: list of (size, png_bytes)."""
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = b""
    data = b""
    for size, png in entries:
        dim = 0 if size >= 256 else size
        directory += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
        data += png
    path.write_bytes(header + directory + data)


def mac_svg(svg_text):
    """The rounded icon with the usual macOS margins and transparent outside."""
    inner = re.sub(r"^.*?<svg[^>]*>", "", svg_text, count=1, flags=re.S).rsplit("</svg>", 1)[0]
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
        '<svg x="100" y="100" width="824" height="824" viewBox="18 18 72 72">'
        f"{inner}</svg></svg>"
    )


def nightly_svg():
    """The rounded icon of nightly builds."""
    paths = "".join(f'<path fill="{fill}" d="{d}"/>' for fill, d in [*NIGHT, MOON])
    text, n = re.subn(r'<path fill="#f5b8d2" [^>]*/>', paths, ROUNDED.read_text())
    assert n == 1, "the background of the icon"
    out = TMP / "nightly.svg"
    out.write_text(text)
    return out


def make_desktop(icon, folder):
    render(icon, 512, folder / "icon.png")

    write_ico(folder / "icon.ico", [(s, png_bytes(icon, s)) for s in (16, 24, 32, 48, 64, 128, 256)])

    macfile = TMP / f"{icon.stem}-mac.svg"
    macfile.write_text(mac_svg(icon.read_text()))
    mac_sizes = {size: png_bytes(macfile, size) for size in (16, 32, 64, 128, 256, 512, 1024)}
    chunks = [
        ("icp4", mac_sizes[16]),
        ("icp5", mac_sizes[32]),
        ("icp6", mac_sizes[64]),
        ("ic07", mac_sizes[128]),
        ("ic08", mac_sizes[256]),
        ("ic09", mac_sizes[512]),
        ("ic10", mac_sizes[1024]),
        ("ic11", mac_sizes[32]),
        ("ic12", mac_sizes[64]),
        ("ic13", mac_sizes[256]),
        ("ic14", mac_sizes[512]),
    ]
    body = b"".join(kind.encode() + struct.pack(">I", 8 + len(png)) + png for kind, png in chunks)
    (folder / "icon.icns").write_bytes(b"icns" + struct.pack(">I", 8 + len(body)) + body)


def make_flatpak(icon, folder):
    for size in (64, 128, 256, 512):
        render(icon, size, folder / f"{size}x{size}.png")


def make_web():
    web = PACK / "web"
    web.mkdir(parents=True, exist_ok=True)
    for size in (192, 512):
        render(ROUNDED, size, web / f"icon-{size}.png")
        render(ICON, size, web / f"icon-maskable-{size}.png")
    render(ICON, 180, web / "apple-touch-icon.png")
    write_ico(web / "favicon.ico", [(s, png_bytes(ROUNDED, s)) for s in (16, 32, 48)])


def make_apps():
    render(ROUNDED, 256, ROOT / "app/shared/src/commonMain/composeResources/drawable/icon.png")


# --- Android foreground vector drawable ----------------------------------------

def argb(colour):
    if colour is None or colour == "none":
        return None
    c = colour.lstrip("#")
    if len(c) == 3:
        c = "".join(ch * 2 for ch in c)
    return "#FF" + c.upper()


def android_path(attrs, d):
    parts = []
    if attrs.get("fill"):
        parts.append(f'android:fillColor="{attrs["fill"]}"')
    if attrs.get("stroke"):
        parts.append(f'android:strokeColor="{attrs["stroke"]}"')
        parts.append(f'android:strokeWidth="{attrs["width"]:.2f}"')
        if attrs.get("cap"):
            parts.append(f'android:strokeLineCap="{attrs["cap"]}"')
        if attrs.get("join"):
            parts.append(f'android:strokeLineJoin="{attrs["join"]}"')
    parts.append(f'android:pathData="{d}"')
    return "    <path " + "\n        ".join(parts) + " />"


def android_vector(paths):
    return (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '    android:width="108dp"\n'
        '    android:height="108dp"\n'
        '    android:viewportWidth="108"\n'
        '    android:viewportHeight="108">\n'
        + "\n".join(paths)
        + "\n</vector>\n"
    )


def make_android_nightly():
    """Its background has the moon; the layer for themed icons has one in the free corner."""
    drawable, mipmap = NIGHTLY_RES / "drawable", NIGHTLY_RES / "mipmap-anydpi-v26"
    drawable.mkdir(parents=True, exist_ok=True)
    mipmap.mkdir(parents=True, exist_ok=True)
    (drawable / "ic_launcher_nightly_background.xml").write_text(
        android_vector([android_path({"fill": argb(fill)}, d) for fill, d in [*NIGHT, MOON]]))
    plain = (RES / "drawable/ic_launcher_monochrome.xml").read_text()
    moon = android_path({"fill": "#FF000000"}, MOON[1])
    (drawable / "ic_launcher_nightly_monochrome.xml").write_text(plain.replace("</vector>", f"{moon}\n</vector>"))
    for name in ("ic_launcher", "ic_launcher_round"):
        text = (RES / f"mipmap-anydpi-v26/{name}.xml").read_text()
        for old, new in (("@color/ic_launcher_background", "@drawable/ic_launcher_nightly_background"),
                         ("@drawable/ic_launcher_monochrome", "@drawable/ic_launcher_nightly_monochrome")):
            assert old in text, old
            text = text.replace(old, new)
        (mipmap / f"{name.replace('launcher', 'launcher_nightly')}.xml").write_text(text)


def make_android_foreground(elements):
    out = []
    for el in elements:
        fill, stroke = argb(el["fill"]), argb(el["stroke"])
        d = el["d"]
        if el["paint"] == "stroke" and fill and stroke:
            out.append(android_path({"stroke": stroke, "width": el["width"], "cap": el["cap"], "join": el["join"]}, d))
            out.append(android_path({"fill": fill}, d))
        else:
            attrs = {"fill": fill, "stroke": stroke, "width": el["width"], "cap": el["cap"], "join": el["join"]}
            out.append(android_path(attrs, d))
    (RES / "drawable/ic_launcher_foreground.xml").write_text(android_vector(out))


def main():
    if not ICON.exists() or not ROUNDED.exists():
        raise SystemExit("packaging/icon.svg and site/public/icon.svg must exist")
    nightly = nightly_svg()
    make_desktop(ROUNDED, PACK)
    make_desktop(nightly, PACK / "nightly")
    make_flatpak(ROUNDED, PACK / "flatpak/icons")
    make_flatpak(nightly, PACK / "flatpak/icons-nightly")
    make_web()
    make_apps()
    make_android_foreground(flatten_icon(ICON.read_text()))
    make_android_nightly()
    print("icons written")


if __name__ == "__main__":
    main()
