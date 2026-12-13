#!/usr/bin/env python3
"""Writes the strings of crates/blaze_protos/tests/data/json_parse_errors/doubles.txt (one per
line, to stdout): random decimal forms, the exact midpoints between adjacent doubles and between
adjacent floats (and strings just above and below them), subnormal and overflow edges, and long
digit strings; then the same kinds in hexadecimal (`0x...p...`), and a few forms with a suffix
or surrounding whitespace. Seeded, so the same list every time. `record` runs it and has the
oracle's JDK convert each string.
Usage: scripts/json-parse-errors/gen-doubles.py [help]"""
import math, random, struct, sys
from decimal import Decimal, getcontext

if len(sys.argv) > 1:
    print(__doc__)
    sys.exit(0)
getcontext().prec = 1200
rng = random.Random(20261213)
out = []

def sci(d):
    return format(d, "e") if d != 0 else "0"

def digits(n):
    return "".join(rng.choice("0123456789") for _ in range(n))

# Random decimal forms: digit strings with or without a point and an exponent.
for _ in range(900):
    s = digits(rng.randint(1, 25))
    if rng.random() < 0.6:
        at = rng.randint(0, len(s))
        s = s[:at] + "." + s[at:]
        if s == ".":
            s = "0."
    if rng.random() < 0.7:
        s += rng.choice("eE") + rng.choice(["", "+", "-"]) + str(rng.randint(0, 345))
    if rng.random() < 0.3:
        s = rng.choice("+-") + s
    out.append(s)

def double_from_bits(b):
    return struct.unpack("<d", struct.pack("<Q", b))[0]

def float_from_bits(b):
    return struct.unpack("<f", struct.pack("<I", b))[0]

def around(lo, hi):
    mid = (Decimal(lo) + Decimal(hi)) / 2
    tiny = (Decimal(hi) - Decimal(lo)) / Decimal(10) ** 30
    return [sci(mid), sci(mid + tiny), sci(mid - tiny)]

# Midpoints between adjacent doubles (normal and subnormal), and just off them.
for _ in range(400):
    b = rng.choice([rng.getrandbits(63) & 0x7FEFFFFFFFFFFFFF, rng.getrandbits(52), rng.randint(1, 2000)])
    d = double_from_bits(b)
    out += around(d, math.nextafter(d, math.inf))
# Midpoints between adjacent floats (the float path converts the double to float).
for _ in range(200):
    b = rng.getrandbits(31) & 0x7F7FFFFF
    f = float_from_bits(b)
    g = float_from_bits(b + 1)
    out += around(f, g)
# Edges: the smallest subnormal and half of it, the largest double and the overflow midpoint.
mx = double_from_bits(0x7FEFFFFFFFFFFFFF)
out += around(0.0, double_from_bits(1))
out += around(mx, Decimal(mx) + (Decimal(mx) - Decimal(math.nextafter(mx, 0))))
out += ["4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623157e308",
        "1.7976931348623158e308", "1.7976931348623159e308", "1e-400", "1e400", "0", "0.0", "-0", "00000",
        "1.", ".5", "-.5", "+1", "1e0", "1E+0", "0e999999", "1e-999999", "1e999999"]
# Long digit strings.
for n in (100, 400, 800):
    out.append(digits(n))
    out.append("0." + digits(n) + "e-300")
    out.append(digits(n) + "e-" + str(n + 300))

# Hexadecimal forms (FloatingDecimal's hexadecimal conversion).
def hexdigits(n):
    return "".join(rng.choice("0123456789abcdefABCDEF") for _ in range(n))

def hexlit(m, e, sign=""):
    """m * 2^e as 0x<hex m>p<e>, with a random case of x and p."""
    return sign + "0" + rng.choice("xX") + format(m, "x") + rng.choice("pP") + str(e)

for _ in range(500):
    whole = hexdigits(rng.randint(0, 20))
    frac = hexdigits(rng.randint(0, 20)) if rng.random() < 0.6 else None
    if not whole and not frac:
        whole = hexdigits(1)
    sig = whole + ("." + frac if frac is not None else (rng.choice(["", "."]) if whole else ""))
    exp = rng.choice(["", "+", "-"]) + str(rng.choice([rng.randint(0, 40), rng.randint(0, 1200)]))
    s = rng.choice(["", "+", "-"]) + "0" + rng.choice("xX") + sig + rng.choice("pP") + exp
    out.append(s)
# Exact midpoints between adjacent doubles (normal and subnormal) and just off them, with long
# digit strings for the sticky bit.
for _ in range(300):
    b = rng.choice([rng.getrandbits(63) & 0x7FEFFFFFFFFFFFFF, rng.getrandbits(52), rng.randint(1, 2000)])
    ex = (b >> 52) & 0x7FF
    m = (b & ((1 << 52) - 1)) | ((1 << 52) if ex else 0)
    e = (ex if ex else 1) - 1075
    mid = 2 * m + 1  # (m + 1/2) 2^e = (2m + 1) 2^(e - 1)
    out.append(hexlit(mid, e - 1))
    k = rng.randint(4, 80)
    out.append(hexlit((mid << k) + 1, e - 1 - k))
    out.append(hexlit((mid << k) - 1, e - 1 - k))
# Midpoints between adjacent floats (the float path converts the double to float).
for _ in range(100):
    b = rng.getrandbits(31) & 0x7F7FFFFF
    ex = (b >> 23) & 0xFF
    m = (b & ((1 << 23) - 1)) | ((1 << 23) if ex else 0)
    e = (ex if ex else 1) - 150
    out.append(hexlit(2 * m + 1, e - 1))
# Edges: subnormal, overflow, ties to even, zeros, huge exponents, the point in every place.
out += ["0x1p-1074", "0x1p-1075", "0x1.0000000000001p-1075", "0x1.8p-1075", "0x1p-1076",
        "0x0.8p-1073", "0x1.fffffffffffffp-1023", "0x1.ffffffffffffe8p-1023", "0x1.ffffffffffffe8000001p-1023",
        "0x1p-1022", "0x0.fffffffffffff8p-1022", "0x1.fffffffffffffp1023", "0x1.fffffffffffff7ffp1023",
        "0x1.fffffffffffff8p1023", "0x1p1024", "0x1p1023", "-0x1p1024",
        "0x1.00000000000008p0", "0x1.00000000000008000000001p0", "0x1.00000000000018p0",
        "0x1.00000000000028p0", "0x1.0000000000000800000000000000000000000000000000001p0",
        "0x0p0", "-0x0.0p999", "0x0p99999999999", "0x000.000p-5", "0x1p2147483647", "0x1p2147483648",
        "0x1p-2147483648", "0x1p99999999999", "0x1p-99999999999", "0x1p+10000000000", "0x0.0001p-1060",
        "0x1000000000000000000000000000000p-1200", "0x.1p0", "0x1.p0", "0x10.p0", "0x10.8p-1",
        "0x00001.8p1", "0x0.00000000000000000000000000001p116", "0xFFFFFFFFFFFFFFFFp0",
        "0x1.fffffffffffff7p0", "0x1.fffffffffffff8p0", "0x1.fffffffffffff9p0",
        "0x1p3f", "0x1p3D", "0x1P+3d", "-0x1.8p1F"]
for n in (40, 200, 900):
    out.append("0x" + hexdigits(n) + "p-" + str(4 * n))
    out.append("0x0." + hexdigits(n) + "p" + str(rng.randint(-1100, 1100)))
# Suffixes and surrounding whitespace on decimal and hexadecimal forms.
out += ["1.5d", "1.5D", "2.5f", "2.5F", " 1.5", "1.5 ", "\u001f3e2\u001f", " 0x1p3 ", "\u000b7\u0000",
        "  -Infinity  ", " NaN", "+NaN", "-NaN"]
for s in out:
    print(s)
