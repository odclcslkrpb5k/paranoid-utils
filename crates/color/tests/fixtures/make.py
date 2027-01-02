#!/usr/bin/env python3
"""Makes the profiles with tables, and judged.txt: what Little CMS makes of some pixels by each profile here. Needs Pillow
(made with 13.0.0, which has Little CMS 2.19). The tables are smooth colours of this project's own, and no printer's."""

import itertools
import pathlib
import random
import struct

from PIL import Image, ImageCms

HERE = pathlib.Path(__file__).parent
WHITE = (0.9642, 1, 0.8249)  # D50, as every profile has it
PIXELS = 48  # for each profile: enough to meet every part of a table
NO_SHORTCUTS = 0x0140  # cmsFLAGS_NOCACHE and cmsFLAGS_NOOPTIMIZE: each pixel worked out as the profile says

BLACK = 0x2000  # cmsFLAGS_BLACKPOINTCOMPENSATION


def fixed(value):
    return struct.pack(">i", round(value * 65536))


def whole(data):
    """Everything in a profile begins at a multiple of four."""
    return data + bytes(-len(data) % 4)


# sRGB's curve, of the kind with a straight beginning.
SRGB = (2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)


def parametric(kind=3, values=SRGB):
    return b"para" + bytes(4) + struct.pack(">HH", kind, 0) + b"".join(map(fixed, values))


def xyz(values):
    return b"XYZ " + bytes(4) + b"".join(map(fixed, values))


def matrix(*curves):
    """Curves, and sRGB's colours under D50 as its profiles have them."""
    colours = ((0.43607, 0.22249, 0.01392), (0.38515, 0.71687, 0.09708), (0.14307, 0.06061, 0.7141))
    names = [(b"rXYZ", b"rTRC"), (b"gXYZ", b"gTRC"), (b"bXYZ", b"bTRC")]
    tags = [((name, xyz(colour)), (own, curve)) for (name, own), colour, curve in zip(names, colours, curves)]
    return list(itertools.chain(*tags))


def sampled(power, count):
    values = [round((i / (count - 1)) ** power * 65535) for i in range(count)]
    return whole(b"curv" + bytes(4) + struct.pack(f">I{count}H", count, *values))


def grid(sides, most, darkest=0):
    """Lightness, and how red and how yellow, for each crossing: less light with more ink, or more with more colour."""
    for place in itertools.product(*[[i / (side - 1) for i in range(side)] for side in sides]):
        light = 1 - sum(place) / 4 if len(sides) == 4 else 0.3 * place[0] + 0.6 * place[1] + 0.1 * place[2]
        red, yellow = 0.5 + 0.2 * (place[1] - place[0]), 0.5 + 0.25 * (place[2] - place[1])
        yield from (round(value * most) for value in (darkest + light * (1 - darkest), red, yellow))


def newer(sides, width):
    """lutAToBType with everything that it can have."""
    count = len(sides)
    last = sampled(1, 17) * 3
    matrix = b"".join(map(fixed, (0.9, 0.05, 0.05, 0.1, 0.8, 0.1, 0, 0.1, 0.9, 0.01, 0.02, -0.01)))
    middle = parametric() * 3
    values = list(grid(sides, 256**width - 1))
    table = bytes(sides) + bytes(16 - count) + bytes([width, 0, 0, 0])
    table = whole(table + struct.pack(f">{len(values)}{'H' if width == 2 else 'B'}", *values))
    parts = [last, matrix, middle, table, sampled(1.3, 33) * count]
    places = [32 + sum(map(len, parts[:i])) for i in range(len(parts))]
    return b"mAB " + bytes(4) + bytes([count, 3, 0, 0]) + struct.pack(">5I", *places) + b"".join(parts)


def older(side, count, width, darkest=0):
    """lut8Type and lut16Type."""
    most, form = 256**width - 1, "H" if width == 2 else "B"
    first = [round((i / 255) ** 1.2 * most) for i in range(256)] * count
    values = first + list(grid((side,) * count, most, darkest)) + [round(i / 255 * most) for i in range(256)] * 3
    head = (b"mft2" if width == 2 else b"mft1") + bytes(4) + bytes([count, 3, side, 0])
    head += b"".join(map(fixed, (1, 0, 0, 0, 1, 0, 0, 0, 1)))
    head += struct.pack(">HH", 256, 256) if width == 2 else b""
    return head + struct.pack(f">{len(values)}{form}", *values)


def profile(space, version, own, under=b"Lab "):
    text = b"mluc" + bytes(4) + struct.pack(">II", 1, 12) + b"enUS" + struct.pack(">II", 2, 28) + b"\0x"
    tags = [(b"desc", text), *own, (b"wtpt", xyz(WHITE)), (b"cprt", text)]
    listed, data = b"", b""
    for name, tag in tags:
        listed += name + struct.pack(">II", 128 + 4 + 12 * len(tags) + len(data), len(tag))
        data += whole(tag)
    body = struct.pack(">I", len(tags)) + listed + data
    kind = b"prtr" if space == b"CMYK" else b"scnr"
    head = struct.pack(">I", 128 + len(body)) + bytes(4) + bytes([version, 0, 0, 0]) + kind + space + under
    head += struct.pack(">6H", 2027, 1, 1, 0, 0, 0) + b"acsp"
    return (head + bytes(68 - len(head)) + b"".join(map(fixed, WHITE))).ljust(128, b"\0") + body


def judged(path):
    """Lines of a profile's name, a pixel, and its colour in sRGB."""
    space = path.read_bytes()[16:20]
    mode = {b"GRAY": "L", b"RGB ": "RGB", b"CMYK": "CMYK"}[space]
    own = random.Random(path.name)
    count = len(Image.new(mode, (1, 1)).getbands())
    pixels = [[value] * count for value in (0, 255)]
    pixels += [[own.randrange(256) for _ in range(count)] for _ in range(PIXELS - len(pixels))]
    picture = Image.frombytes(mode, (PIXELS, 1), bytes(itertools.chain(*pixels)))
    # By how things are to look; or, where a profile has no table for that, by how they measure, black made black.
    intent, flags = (1, NO_SHORTCUTS | BLACK) if "measured" in path.name else (0, NO_SHORTCUTS)
    way = ImageCms.buildTransform(str(path), ImageCms.createProfile("sRGB"), mode, "RGB", intent, flags)
    colours = ImageCms.applyTransform(picture, way).tobytes()
    for i, pixel in enumerate(pixels):
        yield " ".join(map(str, [path.name, *pixel, "=", *colours[3 * i : 3 * i + 3]]))


POWER = b"curv" + bytes(4) + struct.pack(">IHH", 1, 0x0233, 0)  # Adobe RGB's 2.2, in 256ths
for name, data in {
    "table-newer-rgb": profile(b"RGB ", 4, [(b"A2B0", newer((9, 7, 5), 2))]),
    "table-newer-inks": profile(b"CMYK", 4, [(b"A2B0", newer((5, 6, 7, 4), 1))]),
    "table-older-rgb": profile(b"RGB ", 2, [(b"A2B0", older(5, 3, 1))]),
    "table-older-inks": profile(b"CMYK", 2, [(b"A2B0", older(4, 4, 2))]),
    # Darker than a lightness of 50 nothing is in this one.
    "table-pale": profile(b"RGB ", 2, [(b"A2B0", older(5, 3, 1, 0.6))]),
    # Its black is none at all, which is darker than the black that newer tables are to have.
    "table-dark": profile(b"CMYK", 4, [(b"A2B0", older(4, 4, 2))]),
    "table-measured": profile(b"RGB ", 4, [(b"A2B1", newer((5, 5, 5), 2))]),
    "table-xyz": profile(b"RGB ", 4, [(b"A2B0", newer((5, 5, 5), 1))], b"XYZ "),
    "both": profile(b"RGB ", 4, [(b"A2B0", newer((5, 5, 5), 2)), *matrix(*[parametric()] * 3)], b"XYZ "),
    "power": profile(b"RGB ", 2, matrix(POWER, POWER, POWER), b"XYZ "),
    # The other kinds of parametric curves, one for each colour, with numbers that all count.
    "curves": profile(
        b"RGB ",
        4,
        matrix(
            parametric(1, (2, 1.25, -0.25)),
            parametric(2, (1.8, 0.7, 0.2, 0.1)),
            parametric(4, (2.2, 0.9, 0.05, 0.4, 0.2, 0.03, 0.02)),
        ),
        b"XYZ ",
    ),
    "grey-lab": profile(b"GRAY", 2, [(b"kTRC", sampled(1.5, 64))]),
}.items():
    (HERE / f"{name}.icc").write_bytes(data)
lines = [line for path in sorted(HERE.glob("*.icc")) for line in judged(path)]
(HERE / "judged.txt").write_text("\n".join(lines) + "\n")
