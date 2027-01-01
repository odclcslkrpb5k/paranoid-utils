#!/usr/bin/env python3
"""Makes para-test.ttf, the font of the tests: one letter, A, which is a whole square of the letters' size, standing on
the line. Needs fontTools (made with 4.69.1). The font is this project's own, and no other's shapes are in it."""

import pathlib

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

SIZE = 1000  # units of a letter's size: a round number

pen = TTGlyphPen(None)
pen.moveTo((0, 0))
for corner in [(0, SIZE), (SIZE, SIZE), (SIZE, 0)]:
    pen.lineTo(corner)
pen.closePath()
empty = TTGlyphPen(None).glyph()

font = FontBuilder(SIZE, isTTF=True)
font.setupGlyphOrder([".notdef", "A"])
font.setupCharacterMap({ord("A"): "A"})
font.setupGlyf({".notdef": empty, "A": pen.glyph()})
font.setupHorizontalMetrics({".notdef": (SIZE, 0), "A": (SIZE, 0)})
font.setupHorizontalHeader(ascent=SIZE, descent=0)
font.setupNameTable({"familyName": "Para Test", "styleName": "Regular"})
font.setupOS2(sTypoAscender=SIZE, usWinAscent=SIZE)
font.setupPost()
font.font["head"].created = font.font["head"].modified = 0  # the same file each time
font.font.recalcTimestamp = False
font.save(pathlib.Path(__file__).with_name("para-test.ttf"))
