#!/usr/bin/env python3
"""Draws the pictures of the handbook: docs/os/*/img/*.svg. Change a picture here, and run this again.

    docs/os/drawings.py          needs fonttools and brotli

All pictures are 480 wide and have text of 18 or more, so that it is at least 13 high where a picture is only 350 wide.
Letters are outlines, as a picture in a page cannot load the fonts. Each picture has a light ground of its own, so it
also works on a dark page. What a picture says is in the chapter that shows it, with the source.
"""
from html import escape
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

here = Path(__file__).resolve().parent
fonts = here.parent / "site" / "fonts"
PINK, MINT, FOREST, BARK, INK, WHITE, PAPER, THIN = "#f5b8d2", "#c9f2d5", "#0f7a4d", "#6d3620", "#17191f", "#ffffff", "#f6fbf7", "#d9cfc9"
WIDTH, TEXT, LINE = 480, 18, 23


class Font:
    def __init__(self, file, weight=None):
        font = TTFont(fonts / file)
        if weight:
            font = instantiateVariableFont(font, {axis.axisTag: weight if axis.axisTag == "wght" else axis.defaultValue for axis in font["fvar"].axes})
        self.glyphs, self.names, self.units = font.getGlyphSet(), font.getBestCmap(), font["head"].unitsPerEm

    def width(self, text, size):
        return sum(self.glyphs[self.names[ord(c)]].width for c in text) * size / self.units

    def outline(self, letter):
        pen = SVGPathPen(self.glyphs, lambda n: str(round(n)))
        self.glyphs[self.names[ord(letter)]].draw(pen)
        return pen.getCommands()


FONTS = {"r": Font("fira-sans-400.woff2"), "b": Font("fira-sans-500.woff2"), "t": Font("fredoka.woff2", 600)}


class Picture:
    def __init__(self, file, title, height):
        self.file, self.title, self.height, self.out, self.letters = file, title, height, [], {}
        self.rect(1.5, 1.5, WIDTH - 3, height - 3, PAPER, THIN, 18)
        self.text(20, 37, title, "t", 23)

    def rect(self, x, y, w, h, fill=WHITE, stroke=INK, radius=10, dash=False):
        self.out.append(f'<rect x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" rx="{radius}" fill="{fill}" stroke="{stroke}" stroke-width="2.5"{" stroke-dasharray=" + chr(34) + "7 6" + chr(34) if dash else ""}/>')

    def text(self, x, y, text, font="r", size=TEXT, fill=INK, anchor="start"):
        face = FONTS[font]
        wide = face.width(text, size)
        x -= {"start": 0, "middle": wide / 2, "end": wide}[anchor]
        if x < 6 or x + wide > WIDTH - 6:
            raise ValueError(f"{self.file}: out of the picture: {text}")
        at, uses = 0, []
        for c in text:
            if c != " ":
                name = self.letters.setdefault((font, c), f"{font}{len(self.letters)}")
                uses.append(f'<use href="#{name}" x="{at:g}"/>')
            at += face.glyphs[face.names[ord(c)]].width
        scale = size / face.units
        self.out.append(f'<g transform="translate({x:.1f} {y:.1f}) scale({scale:.5f} {-scale:.5f})" fill="{fill}">{"".join(uses)}</g>')
        return wide

    def wrap(self, text, wide, font="r", size=TEXT):
        lines = []
        for part in text.split("\n"):
            line = ""
            for word in part.split(" "):
                longer = f"{line} {word}".strip()
                if line and FONTS[font].width(longer, size) > wide:
                    lines.append(line)
                    line = word
                else:
                    line = longer
            lines.append(line)
        return lines

    def note(self, x, y, text, wide, font="r", fill=INK, anchor="start", over=False):
        """Text in lines, the first one at `y`. With `over` it hides what is under it. Returns where the next one would be."""
        lines = self.wrap(text, wide, font)
        if over:
            widest = max(FONTS[font].width(line, TEXT) for line in lines) + 12
            self.rect(x - (widest / 2 if anchor == "middle" else 6), y - 18, widest, len(lines) * LINE + 2, PAPER, PAPER, 0)
        for line in lines:
            self.text(x, y, line, font, TEXT, fill, anchor)
            y += LINE
        return y

    def box(self, x, y, w, h, title, text="", fill=WHITE, stroke=INK, dash=False):
        """A box with its words in the middle."""
        self.rect(x, y, w, h, fill, stroke, dash=dash)
        lines = [(line, "b") for line in self.wrap(title, w - 14, "b")] if title else []
        lines += [(line, "r") for line in self.wrap(text, w - 14)] if text else []
        if len(lines) * LINE > h - 4 or any(FONTS[font].width(line, TEXT) > w - 8 for line, font in lines):
            raise ValueError(f"{self.file}: too much for its box: {title} {text}")
        top = y + h / 2 - len(lines) * LINE / 2 + 17
        for i, (line, font) in enumerate(lines):
            self.text(x + w / 2, top + i * LINE, line, font, TEXT, INK, "middle")

    def arrow(self, *points, both=False, color=BARK, dash=False):
        """A line through the points with a head at its end."""
        def head(a, b):
            (ax, ay), (bx, by) = a, b
            far = ((bx - ax) ** 2 + (by - ay) ** 2) ** .5
            ux, uy = (bx - ax) / far, (by - ay) / far
            px, py = bx - 11 * ux, by - 11 * uy
            self.out.append(f'<path d="M{bx:.1f} {by:.1f}L{px - 6.5 * uy:.1f} {py + 6.5 * ux:.1f}L{px + 6.5 * uy:.1f} {py - 6.5 * ux:.1f}Z" fill="{color}"/>')
            return px, py
        line = list(points)
        line[-1] = head(points[-2], points[-1])
        if both:
            line[0] = head(points[1], points[0])
        self.line(*line, color=color, dash=dash)

    def line(self, *points, color=BARK, dash=False, wide=3):
        path = "L".join(f"{x:.1f} {y:.1f}" for x, y in points)
        self.out.append(f'<path d="M{path}" fill="none" stroke="{color}" stroke-width="{wide}" stroke-linejoin="round"{" stroke-dasharray=" + chr(34) + "7 6" + chr(34) if dash else ""}/>')

    def step(self, x, y, number):
        self.out.append(f'<circle cx="{x}" cy="{y}" r="14" fill="{BARK}"/>')
        self.text(x, y + 6.5, str(number), "b", TEXT, WHITE, "middle")

    def save(self):
        defs = "".join(f'<path id="{name}" d="{FONTS[font].outline(c)}"/>' for (font, c), name in self.letters.items())
        path = here / self.file
        path.parent.mkdir(exist_ok=True)
        path.write_text(f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{self.height}" viewBox="0 0 {WIDTH} {self.height}" role="img">'
            f"<title>{escape(self.title)}</title><defs>{defs}</defs>\n" + "\n".join(self.out) + "\n</svg>\n")


# ---- BB5 ----

p = Picture("bb5/img/system.svg", "The parts of a BB5 phone", 640)
p.box(20, 60, 205, 74, "NOR flash", "the program, the files")
p.box(255, 60, 205, 74, "SDRAM", "the working memory")
p.rect(20, 168, 440, 196, PINK)
p.text(36, 196, "RAP chip", "t", 20)
p.box(36, 212, 128, 96, "CPU, ARM9", "runs the whole phone")
p.box(186, 212, 108, 96, "IRAM", "two rings of messages", MINT)
p.box(316, 212, 128, 96, "DSP", "radio and sound")
p.arrow((166, 260), (184, 260), both=True)
p.arrow((296, 260), (314, 260), both=True)
p.arrow((122, 166), (122, 136), both=True)
p.arrow((357, 166), (357, 136), both=True)
for x, name in ((90, "CBUS"), (240, "I²C"), (390, "pins")):
    p.text(x, 344, name, "b", TEXT, INK, "middle")
    p.arrow((x, 366), (x, 402), both=True)
p.box(20, 404, 140, 104, "AVILMA", "clock, watchdog, power key")
p.box(20, 520, 140, 100, "BETTY", "lights, USB detection")
p.box(170, 404, 140, 62, "LED controller")
p.box(170, 478, 140, 62, "Camera sensor")
p.box(170, 552, 140, 68, "Headphone amplifier")
p.box(320, 404, 140, 104, "Display")
p.box(320, 520, 140, 100, "Keypad")
for x, y, to in ((90, 508, 520), (240, 466, 478), (240, 540, 552), (390, 508, 520)):
    p.line((x, y), (x, to))
p.save()

p = Picture("bb5/img/board.svg", "What hangs on which part of the chip", 860)
p.text(20, 66, "In the RAP chip, with its PA", "b")
p.text(460, 66, "Outside", "b", anchor="end")
rows = [("Flash interface", "0x00000000", "NOR flash", "64 or 32 MB"), ("SDRAM controller", "0x18000000", "SDRAM", "32 MB"),
    ("CBUS", "0x20030700", "AVILMA, BETTY", "the power chips"), ("I²C", "0x20032200", "Lights, sound, camera", "0x32, 0x60, 0x10"),
    ("LCD interface", "0x20022200", "Display", "240 by 320"), ("GPIO, two banks", "0x20031CC4, …D80", "Keypad, card switch,", "radio, tearing signal"),
    ("Card controller", "0x20032700", "Memory card", ""), ("USB controller", "0x20036600", "USB socket", ""), ("SIM reader", "0x20036000", "SIM card", ""),
    ("Serial port", "0x20020000", "Bluetooth chip", ""), ("Link to the DSP", "0x20040280", "DSP", "in the same chip")]
for i, (inside, address, outside, more) in enumerate(rows):
    y = 80 + i * 70
    p.box(20, y, 190, 60, inside, address, PINK)
    p.arrow((212, y + 30), (252, y + 30), both=True)
    p.box(254, y, 206, 60, outside, more, MINT if outside == "DSP" else WHITE)
p.save()

p = Picture("bb5/img/start.svg", "From the power key to the home screen", 760)
steps = [("Boot ROM", "in the chip. It asks the flash which one it is", MINT), ("NOLO, first stage", "the boot loader in the flash", PINK), ("NOLO, second stage", "writes the list of what the phone has", PINK),
    ("Kernel", "in MCUSW: tasks, timers and queues begin", WHITE), ("Self-tests", "an important one fails: mode 8, no home screen", WHITE), ("Service groups", "0 to 15, 17 and 19 to 25, one after the other", WHITE), ("Home screen", "about 20 s after the start", MINT)]
for i, (name, text, fill) in enumerate(steps):
    y = 62 + i * 98
    p.box(20, y, 290, 74, name, text, fill)
    if i:
        p.arrow((165, y - 24), (165, y - 2))
p.box(350, 160, 110, 172, "ROM services", "check the signature of each part", MINT)
for y in (197, 295):
    p.arrow((312, y), (348, y), both=True)
p.save()

p = Picture("bb5/img/timeline.svg", "The reference start, in seconds", 690)
x = lambda s: 30 + s * 420 / 21
p.rect(30, 96, 420, 30, WHITE)
p.rect(30, 96, x(2.2) - 30, 30, PINK)
for s, name, anchor in ((0, "0 s", "start"), (14, "14 s", "middle"), (20.4, "20.4 s", "end")):
    p.line((x(s), 90), (x(s), 132), color=INK)
    p.text(x(s) if anchor != "end" else 455, 84, name, "b", anchor=anchor)
p.note(x(14), 156, "date and time", 150, anchor="middle")
p.text(460, 156, "home", anchor="end")
p.text(150, 212, "The first 2.2 s", "t", 20)
p.line((30, 128), (88, 228), dash=True, wide=2)
p.line((x(2.2), 128), (112, 228), dash=True, wide=2)
top, each = 232, 196
p.rect(88, top, 24, 2.2 * each, PINK)
events = [(.17, "0.17 s", "first calls to the ROM's services", .17), (.52, "0.52 s", "result of the self-tests, and right after it the LED controller", .46), (.67, "0.67 s", "timer 36 begins", .72),
    (.70, "0.70 s", "the power key is looked at, once", .88), (1.54, "1.5 to 1.7 s", "the Bluetooth chip is set up", 1.5), (2.04, "2.0 s", "the DSP sends its first message", 1.98)]
p.rect(88, top + 1.54 * each, 24, .18 * each, FOREST, radius=3)
for s, when, what, label in events:
    y = top + s * each
    at = top + label * each
    if s != 1.54:
        p.line((84, y), (116, y), color=INK)
    p.line((118, y), (136, at - 6), color=INK, wide=1.5)
    wide = p.text(142, at, when, "b")
    first = p.wrap(what, 462 - 142 - wide - 8)
    p.text(142 + wide + 8, at, first[0])
    if len(first) > 1:
        p.note(142, at + LINE, " ".join(first[1:]), 320)
p.save()

p = Picture("bb5/img/addresses.svg", "One place, three numbers", 430)
for i, (name, program, pack) in enumerate((("In the chip", "0x0140000", "0x1520000"), ("In the tags", "0x30100000", "0x314E0000"), ("For the program", "0xF0100000", "0xF14E0000"))):
    left = 20 + i * 152
    p.text(left + 68, 72, name, "b", anchor="middle")
    p.rect(left, 86, 136, 220, WHITE)
    p.box(left, 86, 136, 116, program, "the program, MCUSW", PINK)
    p.box(left, 226, 136, 80, pack, "texts, PPM", MINT)
p.arrow((88, 310), (88, 346), (392, 346), (392, 310))
p.text(210, 372, "+ 0xEFFC0000", "b", anchor="middle")
p.arrow((240, 310), (240, 330), (376, 330), (376, 310), color=FOREST)
p.text(20, 408, "Tags to program: + 0xC0000000", "b", fill=FOREST)
p.save()

p = Picture("bb5/img/wake.svg", "Two ways to a task that waits", 530)
p.box(20, 64, 200, 74, "By the list", "a handler posts it", MINT)
p.box(260, 64, 200, 74, "By the ring", "an ordinary message", PINK)
p.box(260, 190, 200, 74, "Is the skip flag set?", "")
p.arrow((360, 140), (360, 188))
p.box(260, 330, 200, 100, "Yes: it parks again", "the message stays in the ring", WHITE)
p.arrow((360, 266), (360, 328))
p.box(20, 190, 200, 74, "The flag is cleared", "")
p.arrow((120, 140), (120, 188))
p.box(20, 330, 200, 100, "The task runs", "and empties the ring too")
p.arrow((120, 266), (120, 328))
p.arrow((258, 227), (238, 227), (238, 380), (222, 380), color=FOREST)
p.text(243, 306, "No", "b", fill=FOREST)
p.note(20, 466, "The flag is set when a task goes to sleep and the messages in its ring have been seen. Only a message by the list clears it.", 440)
p.save()

p = Picture("bb5/img/nap.svg", "The nap of the 5300", 826)
lanes = ((95, "The pump"), (255, "The rings"), (400, "The DSP"))
for at, name in lanes:
    p.box(at - 72 if at != 400 else 335, 60, 144 if at != 400 else 130, 40, name, fill={95: PINK, 255: WHITE, 400: MINT}[at])
    p.line((at, 102), (at, 700), color=THIN)
def told(number, y, text, wide=400):
    p.step(36, y, number)
    return p.note(60, y + 6, text, wide, over=True)
for i in range(3):
    p.arrow((398, 126 + i * 18), (97, 126 + i * 18), color=FOREST)
told(1, 190, "Three long messages come in buffers. The pump counts them.")
told(2, 252, "It posts the sleep sentinel to itself.")
p.arrow((97, 300), (398, 300))
told(3, 328, "It gives the three buffers back, with one cell, and rings the doorbell.")
p.rect(83, 398, 24, 236, PINK)
p.step(138, 412, 4)
p.note(162, 418, "It sets its skip flag and parks.", 290, over=True)
p.arrow((257, 470), (398, 470), color=FOREST)
p.step(138, 500, 5)
p.note(162, 506, "The DSP takes the cell and raises line 21: room again.", 290, over=True)
p.arrow((398, 562), (109, 562), color=FOREST)
p.note(130, 590, "A handler posts to the pump by the list.", 330, over=True)
told(6, 668, "The flag is cleared, and the pump runs again.")
p.rect(20, 714, 440, 92, WHITE, BARK, dash=True)
p.note(36, 740, "If line 21 never comes, the pump stays parked, and the phone restarts at 6490 M instructions, about 28 s after the start.", 410)
p.save()

p = Picture("bb5/img/rings.svg", "The link between CPU and DSP", 640)
p.box(20, 64, 90, 400, "CPU", "", PINK)
p.box(370, 64, 90, 400, "DSP", "", MINT)
def ring(y, name, address, right):
    p.text(240, y, name, "b", anchor="middle")
    for i in range(16):
        p.rect(128 + i * 14, y + 12, 14, 26, WHITE if i > 2 else BARK, INK, 0)
    p.text(240, y + 62, f"16 cells at {address}", anchor="middle")
    p.arrow(*(((112, y + 76), (368, y + 76)) if right else ((368, y + 76), (112, y + 76))))
ring(88, "Ring to the DSP", "0x08003800", True)
ring(196, "Ring from the DSP", "0x08003C00", False)
p.arrow((112, 318), (368, 318))
p.text(240, 308, "doorbell, 0x20040284", anchor="middle")
for i, (number, what) in enumerate(((19, "a message is there"), (21, "room again"), (23, "the link is set up"))):
    y = 362 + i * 42
    p.text(240, y - 8, f"line {number}: {what}", anchor="middle")
    p.arrow((368, y), (112, y), color=FOREST)
p.box(20, 496, 440, 124, "Shared memory, in the SDRAM", "buffers for messages of more than 14 bytes, and for sound. The DSP sees each address 0x10000000 lower than the CPU.", WHITE)
p.arrow((65, 466), (65, 494), both=True)
p.arrow((415, 466), (415, 494), both=True)
p.save()

p = Picture("bb5/img/message.svg", "The header of a message", 430)
for i, (byte, name, what, fill) in enumerate((("12", "Medium", "the link to the DSP", PINK), ("7C", "Receiver", "the DSP", WHITE), ("00", "Sender", "the CPU", WHITE), ("DA", "Resource", "is the DSP alive?", MINT),
        ("00 04", "Length", "4 more bytes follow", WHITE), ("…", "Objects", "of receiver and sender, 1 byte each, then the contents", WHITE))):
    y = 60 + i * 60
    p.box(96, y, 76, 52, byte, fill=fill)
    p.text(84, y + 32, ("byte " + ("4-5" if i == 4 else "6-7" if i == 5 else str(i))), anchor="end")
    wide = p.text(188, y + (22 if i == 5 else 32), name, "b")
    if i == 5:
        p.note(188 + wide + 8, y + 22, "two, 1 byte each,", 220)
        p.text(188, y + 22 + LINE, "then the contents")
    else:
        p.text(188 + wide + 8, y + 32, what)
p.save()

p = Picture("bb5/img/flash.svg", "The 64 MB of the 2700c, to scale", 800)
top, per = 70, 10.8
areas = [(0, 0x140000, "Start area, next picture", MINT), (0x140000, 0x1292000, "MCUSW, the program", PINK), (0x1380000, 0x150B480, "DSP0, the DSP's program", MINT), (0x1520000, 0x1DC0000, "PPM, the texts", PINK),
    (0x1DC0000, 0x2160000, "Settings", FOREST), (0x2160000, 0x3FC0000, "Content: folders and files", WHITE), (0x3FC0000, 0x4000000, "A second settings area", FOREST)]
MB = 1 << 20
p.rect(20, top, 100, 64 * per, PAPER, radius=4)
for start, end, name, fill in areas:
    y, h = top + start / MB * per, (end - start) / MB * per
    p.rect(20, y, 100, h, fill, INK, 2)
    at = {0x0: y + 12, 0x140000: y + 90, 0x1380000: y + 6, 0x1520000: y + 52, 0x1DC0000: y + 26, 0x2160000: y + 170, 0x3FC0000: y + 2}[start]
    p.line((122, y + h / 2), (134, at - 6), color=INK, wide=1.5)
    p.text(140, at, f"0x{start:07X}", "b")
    p.text(140 + 104, at, name) if FONTS["r"].width(name, TEXT) < 226 else p.note(244, at, name, 222)
p.save()

p = Picture("bb5/img/flash-start.svg", "The first 1.25 MB of the flash", 570)
top, per = 66, 340
rows = [(0x400, 0xA0, "Boot marker", MINT), (0x20000, 0x10000 + 0x10000, "This phone's certificates", FOREST), (0x40000, 0x2C0, "Table of contents", PINK), (0x402C0, 0x20000 - 0x2C0, "NOLO, the boot loaders", PINK), (0x60000, 0x5F000, "UPDAPP", WHITE), (0xBF000, 0x1000, "SUSD", FOREST), (0x140000, 0, "MCUSW begins", PINK)]
p.rect(20, top, 100, 1.25 * per, PAPER, radius=4)
labels = [76, 128, 160, 192, 244, 330, 490]
for (start, size, name, fill), at in zip(rows, labels):
    y = top + start / MB * per
    p.rect(20, y, 100, max(size / MB * per, 3), fill, INK, 1)
    p.line((122, y + size / MB * per / 2), (138, at - 6), color=INK, wide=1.5)
    p.text(144, at, f"0x{start:07X}", "b")
    p.text(248, at, name) if FONTS["r"].width(name, TEXT) < 222 else p.note(248, at, name, 222)
p.note(20, 528, "Where UPDAPP ends is not known. It is drawn up to SUSD.", 440, fill=BARK)
p.save()

p = Picture("bb5/img/mms.svg", "The way of a multimedia message", 560)
for at, name, fill in ((20, "Phone A", PINK), (175, "Message centre", MINT), (330, "Phone B", PINK)):
    p.box(at, 60, 130, 62, name, fill=fill)
    p.line((at + 65, 124), (at + 65, 540), color=THIN)
def go(number, y, a, b, text):
    p.arrow((a, y), (b, y))
    p.step((a + b) / 2, y, number)
    p.note((a + b) / 2 if FONTS["r"].width(text, TEXT) < 260 else 240, y + 38, text, 430, anchor="middle", over=True)
go(1, 156, 87, 238, "A sends it over http. Its limit is 300 KB.")
go(2, 262, 242, 393, "A short notice, as a text message to port 2948")
go(3, 368, 393, 242, "B asks for it, over http")
go(4, 474, 242, 393, "B gets it")
p.save()

# ---- DCT3 ----

p = Picture("dct3/img/system.svg", "The chips of the 3310", 690)
p.box(20, 60, 205, 62, "NOR flash, 2 MB")
p.box(255, 60, 205, 62, "RAM, 128 KB")
p.rect(20, 156, 440, 156, PINK)
p.text(36, 184, "MAD2", "t", 20)
p.box(36, 198, 190, 98, "CPU, ARM7TDMI", "13 MHz, runs the phone's program")
p.box(254, 198, 190, 98, "DSP, C54x", "radio and speech, program in a ROM", MINT)
p.arrow((228, 247), (252, 247), both=True)
p.arrow((122, 154), (122, 124), both=True)
p.arrow((357, 154), (357, 124), both=True)
p.box(20, 352, 136, 104, "CCONT", "power, clock, watchdog, measuring")
p.arrow((90, 314), (90, 350), both=True)
p.box(171, 352, 71, 104, "Display")
p.arrow((207, 314), (207, 350))
p.box(246, 352, 70, 104, "Keypad")
p.arrow((281, 314), (281, 350), both=True)
p.box(320, 352, 140, 104, "COBBA", "sound and radio signals", MINT)
p.arrow((390, 314), (390, 350), both=True)
p.box(20, 496, 64, 62, "SIM card")
p.box(94, 496, 92, 62, "CHAPS", "charging")
p.arrow((52, 458), (52, 494), both=True)
p.arrow((140, 458), (140, 494))
p.box(206, 496, 120, 62, "Microphone, earpiece")
p.box(340, 496, 120, 62, "HAGAR", "radio")
p.arrow((345, 458), (290, 494), both=True)
p.arrow((420, 458), (420, 494), both=True)
p.arrow((163.5, 314), (163.5, 476), (196, 476), (196, 596))
p.box(20, 598, 440, 74, "Switch chip", "for the buzzer, the vibration motor and the lights", WHITE)
p.save()

p = Picture("dct3/img/memory.svg", "What the CPU of the 3310 sees", 610)
rows = [("0x000000", "Boot ROM at reset, later the first 64 KB of the RAM", MINT), ("0x010000", "4 KB shared with the DSP, 16 times", PINK), ("0x020000", "256 bytes of MAD2 registers, 256 times", WHITE), ("0x030000", "One word: interface to the DSP", WHITE),
    ("0x040000", "One word: what is where in memory", WHITE), ("0x100000", "RAM, 128 KB", MINT), ("0x200000", "Flash, 2 MB", PINK), ("0x400000", "The same flash again", PINK)]
for i, (address, text, fill) in enumerate(rows):
    y = 58 + i * 66
    p.text(112, y + 24, address, "b", anchor="end")
    p.box(124, y, 336, 58, "", text, fill)
p.save()

p = Picture("dct3/img/flash.svg", "The flash of the 3310 and the 3410", 620)
top, per = 104, 120
def chip(x, name, size, parts):
    p.text(x, 70, name, "b")
    p.text(x, 92, f"{size} MB", "r")
    for start, end, fill in parts:
        p.rect(x, top + start / MB * per, 62, (end - start) / MB * per, fill, INK, 2)
chip(20, "3310", 2, [(0, 0x140000, PINK), (0x140000, 0x1D0000, MINT), (0x1D0000, 0x200000, FOREST)])
chip(250, "3410", 4, [(0, 0x370000, PINK), (0x370000, 0x3FC000, FOREST), (0x3FC000, 0x400000, BARK)])
for x, at, address, text in ((90, 122, "0x000000", "the program"), (90, 270, "0x140000", "language pack"), (90, 332, "0x1D0000", "settings"), (320, 122, "0x000000", "the program and the language pack"), (320, 512, "0x370000", "settings"), (320, 582, "0x3FC000", "the journal")):
    p.text(x, at, address, "b")
    p.note(x, at + LINE, text, 142)
p.note(20, 420, "3310: firmware 5.47 and later. Both to the same scale.", 190, fill=BARK)
p.save()

p = Picture("dct3/img/dsp-answer.svg", "The gate: the DSP must answer", 480)
p.box(20, 60, 440, 54, "The CPU releases the DSP from reset", fill=PINK)
p.arrow((240, 116), (240, 138))
p.box(20, 140, 440, 54, "It uploads code and asks for a self-test", fill=PINK)
p.arrow((240, 196), (240, 218))
p.box(110, 220, 260, 54, "Does an answer come?", fill=MINT)
p.arrow((170, 276), (120, 328))
p.arrow((310, 276), (360, 328))
p.text(112, 306, "Yes", "b", anchor="end")
p.text(370, 306, "No", "b")
p.box(20, 330, 205, 120, "The start goes on", "self-tests, then the logo")
p.box(255, 330, 205, 120, "The screen stays blank", "and nothing else happens")
p.save()
