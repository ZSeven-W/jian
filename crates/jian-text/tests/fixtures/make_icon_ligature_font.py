#!/usr/bin/env python3
"""Generate `icon_ligature_test.ttf`, a tiny icon font for jian-text tests.

It mimics how Material Symbols is built: a 960-unit em square with the
baseline at the bottom (ascent 960, descent 0), a GSUB `liga` lookup that
collapses the letters of an icon name (`home`, `add_circle`) into one icon
glyph, private-use code points for the same icons, and `post` glyph names.
`star` is reachable only by its glyph name and `U+E838`, not by a ligature.

Usage: python3 make_icon_ligature_font.py   (needs fontTools)
"""

from pathlib import Path

from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

UPM = 960
FAMILY = "Jian Icon Test"
LETTERS = sorted(set("homeadd_circle"))
LETTER_NAMES = {ch: ("underscore" if ch == "_" else ch) for ch in LETTERS}


def rect(pen, x0, y0, x1, y1):
    # Clockwise in y-up font space (TrueType outer contour direction).
    pen.moveTo((x0, y0))
    pen.lineTo((x0, y1))
    pen.lineTo((x1, y1))
    pen.lineTo((x1, y0))
    pen.closePath()


def glyph(draw):
    pen = TTGlyphPen(None)
    draw(pen)
    return pen.glyph()


def draw_home(pen):
    # Roof triangle + body square, filling the em box bottom-up.
    pen.moveTo((80, 480))
    pen.lineTo((480, 880))
    pen.lineTo((880, 480))
    pen.closePath()
    rect(pen, 200, 80, 760, 480)


def draw_add_circle(pen):
    # A plus sign; enough to tell it apart from `home` in tests.
    rect(pen, 420, 160, 540, 800)
    rect(pen, 160, 420, 800, 540)


def draw_star(pen):
    pen.moveTo((480, 880))
    pen.lineTo((600, 560))
    pen.lineTo((880, 560))
    pen.lineTo((480, 80))
    pen.lineTo((80, 560))
    pen.lineTo((360, 560))
    pen.closePath()


def draw_letter(pen):
    rect(pen, 100, 0, 300, 600)


def main():
    glyph_order = [".notdef"] + [LETTER_NAMES[c] for c in LETTERS] + ["home", "add_circle", "star"]
    glyphs = {".notdef": glyph(lambda p: rect(p, 100, 0, 500, 700))}
    for ch in LETTERS:
        glyphs[LETTER_NAMES[ch]] = glyph(draw_letter)
    glyphs["home"] = glyph(draw_home)
    glyphs["add_circle"] = glyph(draw_add_circle)
    glyphs["star"] = glyph(draw_star)

    cmap = {ord(ch): LETTER_NAMES[ch] for ch in LETTERS}
    cmap[0xE88A] = "home"
    cmap[0xE147] = "add_circle"
    cmap[0xE838] = "star"

    fb = FontBuilder(UPM, isTTF=True)
    fb.setupGlyphOrder(glyph_order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    # The left side bearing must equal each outline's xMin, or TrueType
    # renderers shift the outline to make them agree.
    glyf = fb.font["glyf"]
    metrics = {}
    for name in glyph_order:
        advance = 400 if name in LETTER_NAMES.values() else UPM
        metrics[name] = (advance, getattr(glyf[name], "xMin", 0))
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=UPM, descent=0)
    fb.setupNameTable({"familyName": FAMILY, "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=UPM, sTypoDescender=0, usWinAscent=UPM, usWinDescent=0)
    fb.setupPost(keepGlyphNames=True)

    home = " ".join(LETTER_NAMES[c] for c in "home")
    add_circle = " ".join(LETTER_NAMES[c] for c in "add_circle")
    addOpenTypeFeaturesFromString(
        fb.font,
        f"""
        languagesystem DFLT dflt;
        languagesystem latn dflt;
        feature liga {{
            sub {add_circle} by add_circle;
            sub {home} by home;
        }} liga;
        """,
    )

    out = Path(__file__).with_name("icon_ligature_test.ttf")
    fb.save(str(out))
    print(f"wrote {out} ({out.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
