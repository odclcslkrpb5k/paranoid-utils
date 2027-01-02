"""A second calculator, to judge ours: it shares no code and no author with it.

  judge.py make SEED COUNT      writes random formulas, one a line
  judge.py check SEED COUNT     makes the same again, reads what para-calc said of each (formula, mark and text, with tabs
                                between), and tells where the two differ

Fractions are Python's own, and so are roots, powers, logarithms and exponentials, from its decimal module. Its manual's recipes give
the sine and pi; the inverse tangent is found from the sine by Newton's method.
"""

import random
import sys
from decimal import ROUND_HALF_UP, Context, Decimal, localcontext
from decimal import DecimalException
from fractions import Fraction

# Six times what is shown: what a difference of two near numbers loses is still there.
PLACES = 120
# Closer to each other than this, two numbers are taken for the same.
NEAR = Decimal(10) ** -70
# para-calc's own: crates/number/src/decimal.rs.
DIGITS = 20
EXACT_DIGITS = 30
# Beyond this an exponent or an angle takes this judge too long, or tells it nothing.
LARGE = 10000
# Python's fractions take too long beyond this.
MOST_BITS = 20000


class Skip(Exception):
    """This judge can't tell."""


class Wrong(Exception):
    """There is no such number."""


def real(value):
    return value if isinstance(value, Decimal) else Decimal(value.numerator) / Decimal(value.denominator)


def find_pi():
    last, t, total, n, na, d, da = 0, Decimal(3), Decimal(3), 1, 0, 0, 24
    while total != last:
        last = total
        n, na, d, da = n + na, na + 8, d + da, da + 32
        t = (t * n) / d
        total += t
    return +total


def waves(angle):
    """The sine and cosine of radians."""
    # The series ends at a fixed place, and a tiny sine is all behind it.
    if abs(angle) > LARGE or 0 < abs(angle) < Decimal(10) ** -40:
        raise Skip
    sine, cosine, term, n = Decimal(0), Decimal(0), Decimal(1), 0
    angle = angle.remainder_near(2 * PI)
    while abs(term) > Decimal(10) ** -(PLACES + 10):
        if n % 2:
            sine += term if n % 4 == 1 else -term
        else:
            cosine += term if n % 4 == 0 else -term
        n += 1
        term = term * angle / n
    return sine, cosine


def arc(tangent):
    """The angle in radians: a first guess from the machine's own arithmetic, and each step triples its digits."""
    import math

    if abs(tangent) > 10**12:
        raise Skip
    angle = Decimal(math.atan(float(tangent)))
    for _ in range(5):
        sine, cosine = waves(angle)
        angle += (tangent * cosine - sine) / (cosine + tangent * sine)
    return angle


def power(base, exponent):
    if isinstance(exponent, Fraction) and exponent.denominator == 1:
        if abs(exponent) > LARGE:
            raise Skip
        if base == 0 and exponent < 0:
            # Of the decimal module a zero may be something too small for it.
            raise Skip if isinstance(base, Decimal) else Wrong
        if exponent == 0:
            return Fraction(1)
        if isinstance(base, Fraction) and abs(exponent) * max(base.numerator.bit_length(), base.denominator.bit_length()) > MOST_BITS:
            raise Skip
        return base ** int(exponent)
    if isinstance(exponent, Decimal) and abs(exponent - exponent.to_integral_value()) < NEAR:
        # Perhaps a whole number, which these digits can't say.
        raise Skip
    if isinstance(base, Decimal) and abs(base) < NEAR:
        raise Skip
    if base < 0:
        raise Wrong
    if base == 0:
        if exponent < 0:
            raise Wrong
        return Fraction(0)
    return (real(base).ln() * real(exponent)).exp()


def whole(value):
    """The whole number below it."""
    if isinstance(value, Fraction):
        return value.numerator // value.denominator
    near = value.to_integral_value()
    if abs(near - value) < NEAR or abs(value) > 10**60:
        raise Skip
    return int(value.to_integral_value(rounding="ROUND_FLOOR"))


def both(a, b, do):
    if isinstance(a, Fraction) and isinstance(b, Fraction):
        return do(a, b)
    return do(real(a), real(b))


def divide(a, b):
    if b == 0:
        raise Wrong
    if abs(b) < NEAR:
        raise Skip
    return both(a, b, lambda a, b: a / b)


def add(a, b):
    total = both(a, b, lambda a, b: a + b)
    if isinstance(total, Decimal) and abs(total) < NEAR * max(1, abs(real(a))):
        # Nothing, or too little to tell.
        raise Skip
    return total


def logarithm(value, base):
    if isinstance(value, Decimal) and (abs(value) < NEAR or abs(value - 1) < NEAR):
        raise Skip
    if value <= 0:
        raise Wrong
    return real(value).ln() / real(base).ln() if base else real(value).ln()


def root(value, degree):
    if value < 0 and degree == 2:
        raise Wrong
    if value == 0:
        return Fraction(0)
    size = (real(abs(value)).ln() / degree).exp()
    return -size if value < 0 else size


def rounded(value):
    half = Fraction(1, 2) if isinstance(value, Fraction) else Decimal("0.5")
    size = whole(abs(value) + half)
    return Fraction(-size if value < 0 else size)


def exponential(value):
    if abs(value) > LARGE:
        raise Skip
    return real(value).exp()


def arc_sine(value):
    if isinstance(value, Decimal) and abs(abs(value) - 1) < NEAR:
        raise Skip
    if abs(value) > 1:
        raise Wrong
    if abs(value) == 1:
        return Fraction(90 * value)
    value = real(value)
    return arc(value / (1 - value * value).sqrt()) * 180 / PI


def tangent(value):
    sine, cosine = waves(real(value) * PI / 180)
    if abs(cosine) < NEAR:
        raise Wrong
    return sine / cosine


CALLS = {
    "sqrt": lambda x: root(x, 2),
    "cbrt": lambda x: root(x, 3),
    "abs": abs,
    "round": rounded,
    "floor": lambda x: Fraction(whole(x)),
    "ceil": lambda x: Fraction(-whole(-x)),
    "ln": lambda x: logarithm(x, None),
    "log": lambda x: logarithm(x, 10),
    "log2": lambda x: logarithm(x, 2),
    "exp": exponential,
    "sin": lambda x: waves(real(x) * PI / 180)[0],
    "cos": lambda x: waves(real(x) * PI / 180)[1],
    "tan": tangent,
    "asin": arc_sine,
    "acos": lambda x: 90 - real(arc_sine(x)),
    "atan": lambda x: arc(real(x)) * 180 / PI,
}


def number(chance):
    kind = chance.randrange(10)
    if kind < 4:
        text = str(chance.randrange(0, 13))
    elif kind < 7:
        text = f"{chance.randrange(0, 1000)}.{chance.randrange(0, 1000):03}"
    elif kind < 8:
        text = str(chance.randrange(10**12, 10**25))
    elif kind < 9:
        text = f"{chance.randrange(1, 100)}e{chance.randrange(-30, 30)}"
    else:
        name = chance.choice(["pi", "e"])
        return name, lambda: PI if name == "pi" else Decimal(1).exp()
    return text, lambda: Fraction(text)


def formula(chance, depth):
    """Its text, and what works it out. Every part is in parentheses: who binds tighter is tested elsewhere."""
    if depth == 0 or chance.randrange(6) == 0:
        return number(chance)
    kind = chance.randrange(12)
    first, a = formula(chance, depth - 1)
    if kind < 5:
        name = chance.choice(list(CALLS))
        return f"{name}({first})", lambda: CALLS[name](a())
    if kind == 5:
        text = chance.choice(["2", "3", "-1", "-3", "0", "0.5", "(1/3)", "(-2/3)", "17"])
        exponent = Fraction(text.strip("()"))
        return f"({first})^{text}", lambda: power(a(), exponent)
    if kind == 6:
        share, b = number(chance)
        return f"({first}) + {share}%", lambda: add(a(), both(a(), b(), lambda a, b: a * b / 100))
    second, b = formula(chance, depth - 1)
    sign = chance.choice("+-*/") if kind < 11 else "^"
    do = {
        "+": add,
        "-": lambda a, b: add(a, -b),
        "*": lambda a, b: both(a, b, lambda a, b: a * b),
        "/": divide,
        "^": power,
    }[sign]
    return f"({first}) {sign} ({second})", lambda: do(a(), b())


def judge(work, mark, text):
    """What is wrong with an answer, if anything."""
    try:
        value = work()
    except Skip:
        return "skipped"
    except Wrong:
        return "" if mark == "!" else "there is no answer"
    except DecimalException:
        return "skipped"
    if mark == "!":
        if "too" in text:
            # Too large, too small, or too near a limit: this judge has others.
            return "skipped"
        return f"should be {value}"
    said = Decimal(text.rstrip("°"))
    if abs(said.adjusted()) > LARGE or (isinstance(value, Decimal) and abs(value.adjusted()) > LARGE):
        return "skipped"
    if mark == "=":
        said = Fraction(said)
        if isinstance(value, Fraction):
            return "" if said == value else f"should be {value}"
        return "" if abs(real(said) - value) <= NEAR * max(1, abs(value)) else f"should be {value}"
    if value == 0:
        return "" if said == 0 and isinstance(value, Decimal) else f"should be {value}"
    nearest = Context(prec=DIGITS, rounding=ROUND_HALF_UP, Emax=10**9, Emin=-(10**9))
    should = nearest.divide(*map(Decimal, value.as_integer_ratio())) if isinstance(value, Fraction) else nearest.plus(value)
    if said != should:
        return f"should be {should}"
    if isinstance(value, Fraction):
        # What ends within so many digits is exact, and has to be shown so.
        digits = Context(prec=EXACT_DIGITS).divide(*map(Decimal, value.as_integer_ratio()))
        if Fraction(digits) == value:
            return "is exact"
    return ""


def main():
    global PI
    what, seed, count = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    chance = random.Random(seed)
    formulas = [formula(chance, 1 + at % 4) for at in range(count)]
    if what == "make":
        print("\n".join(text for text, _ in formulas))
        return 0
    bad = skipped = 0
    with localcontext(Context(prec=PLACES, Emax=10**9, Emin=-(10**9))):
        PI = find_pi()
        for text, work in formulas:
            read, mark, said = sys.stdin.readline().rstrip("\n").split("\t")
            if read != text:
                sys.exit(f"this is not about {text}: {read}")
            wrong = judge(work, mark, said)
            if wrong == "skipped":
                skipped += 1
            elif wrong:
                bad += 1
                print(f"{text} {mark} {said}: {wrong}")
    print(f"{count - skipped} judged, {bad} wrong")
    # A judge that tells nothing is no judge.
    return 1 if bad or skipped > count // 2 else 0


if __name__ == "__main__":
    sys.exit(main())
