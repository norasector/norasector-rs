# SPDX-License-Identifier: GPL-3.0-or-later
"""Emit only read-only data, sharing Turbine's original OP25/mbelib tables."""
from ast import literal_eval
from itertools import combinations
from math import cos, pi, sin
from pathlib import Path
import re
import struct

source = Path(__file__).resolve().parents[1] / "src/p25"
tdma = (source / "tdma.rs").read_text()
voice = (source / "vocoder/tables.rs").read_text()
print("// P25 Phase II tables, Max H. Parke KA1RBI (2013, 2014), GPL-3.0-or-later.")
for notice in re.findall(r"/\*.*?\*/", voice, re.S):
    if "Copyright" in notice:
        print(notice)
print(".const")


def table(name, fmt, values):
    data = struct.pack("<" + str(len(values)) + fmt, *values)
    print(".p2align 4\n.globl _" + name + "\n_" + name + ":")
    for pos in range(0, len(data), 16):
        print(".byte " + ",".join(map(str, data[pos:pos+16])))


def read(src, name):
    raw = re.search(r"\b" + name + r"\s*:[^=]*=\s*(\[.*?\]);", src, re.S)
    values = literal_eval(raw.group(1))
    if isinstance(values[0], list):
        return [x for row in values for x in row]
    return values


table("isch", "Q", read(tdma, "ISCH"))
table("duid", "b", read(tdma, "DUID"))
for name in ["AMBE_LTABLE", "AMBE_VUV", "AMBE_LMPRBL"]:
    table(name, "B", read(voice, name))
for name in ["AMBE_W0TABLE", "AMBE_DG", "AMBE_PRBA24", "AMBE_PRBA58",
             "AMBE_HOCB5", "AMBE_HOCB6", "AMBE_HOCB7", "AMBE_HOCB8", "WS", "WOAA"]:
    table(name, "d", read(voice, name))

# Golay(23,12) syndrome -> error pattern. The perfect code has one
# pattern of weight <= 3 for each possible 11-bit syndrome.
masks = [None] * 2048
for count in range(4):
    for bits in combinations(range(23), count):
        mask = rem = sum(1 << i for i in bits)
        for i in reversed(range(12)):
            if rem & (1 << (11+i)):
                rem ^= 0xc75 << i
        assert masks[rem] is None
        masks[rem] = mask
table("golay", "I", masks)

# GF(64) multipliers alpha^1..alpha^28 for verifying LDU and ESS signaling.
def times_alpha(x):
    return (x << 1) ^ (0x43 if x & 32 else 0)


row = list(range(64))
rows = []
for _ in range(28):
    row = [times_alpha(x) for x in row]
    rows.extend(row)
table("field", "B", rows)
table("twiddle", "d", [f(pi*i/128) for i in range(128) for f in (cos, sin)])


def multiply(x, y):
    v = 0
    while y:
        if y & 1:
            v ^= x
        x, y = times_alpha(x), y >> 1
    return v


products = [[multiply(x, y) for y in range(64)] for x in range(64)]
table("gfmul", "B", [v for row in products for v in row])
table("gfinv", "B", [0] + [row.index(1) for row in products[1:]])
# Up to 10 coefficients for IMBE and up to 8 for AMBE.
table("idct", "d", [1.0 if k == 0 else 2*cos(pi*k*(j+.5)/n) if k < n else 0.0
                    for n in range(1, 18) for j in range(n) for k in range(10)])
table("interleave", "B", [6*(i % 24) + ((i // 24) ^ (i & 1)) for i in range(144)])
table("BIT_COLUMN", "B", read(voice, "BIT_COLUMN"))
table("BIT_WEIGHT", "H", read(voice, "BIT_WEIGHT"))
table("STEP_SIZE", "d", read(voice, "STEP_SIZE"))
table("BIAS", "d", [0.5 - 2**(n-1) for n in read(voice, "BIT_COUNT")])
table("ANNEX_E", "d", read(voice, "ANNEX_E"))
