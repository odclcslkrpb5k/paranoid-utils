"""Judges para-json by Python's own json module: a second reading of RFC 8259 by other people.

Each line of standard input is a text in hexadecimal, a space, and what para-json made of it: "refused",
or what it wrote after reading it, in hexadecimal. Each line of output is "same", or what differs.
"""

import json
import sys


def no_constant(name):
    raise ValueError(name)  # NaN and Infinity, which Python reads and JSON does not have


def members(pairs):
    names = [name for name, _ in pairs]
    if len(set(names)) != len(names):
        raise ValueError("repeated member")
    return ("object", pairs)


def read(text):
    """The value, or None. Numbers stay text, so that none is rounded."""
    try:
        decoded = text.decode("utf-8")
        value = json.loads(
            decoded.removeprefix("\ufeff"),
            parse_int=lambda digits: ("number", digits),
            parse_float=lambda digits: ("number", digits),
            parse_constant=no_constant,
            object_pairs_hook=members,
        )
        repr(value).encode("utf-8")
        json.dumps(value, ensure_ascii=False).encode("utf-8")  # fails on half of a surrogate pair
        return (value,)
    except ValueError:
        return None


for line in sys.stdin:
    text, ours = line.split()
    theirs = read(bytes.fromhex(text))
    mine = None if ours == "refused" else read(bytes.fromhex(ours))
    if ours != "refused" and mine is None:
        print("what was written is not JSON")
    elif mine != theirs:
        print(f"differs: {theirs!r} {mine!r}")
    else:
        print("same")
