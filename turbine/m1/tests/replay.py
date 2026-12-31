# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a two-carrier IQ fixture entirely from the checked-in radio vectors."""
from array import array
from cmath import exp
from math import pi, sqrt
from pathlib import Path
import re
import subprocess
import sys


def dibits(bits, count):
    return [(bits >> (2 * i)) & 3 for i in reversed(range(count))]


def tsbk(data):
    crc = 0
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = ((crc << 1) ^ (0x1021 if crc & 0x8000 else 0)) & 65535
    states = [d for byte in data for d in dibits(byte, 4)]
    states.extend(dibits(crc ^ 65535, 8))
    states.append(0)
    trellis = [2, 12, 1, 15, 14, 0, 13, 3, 9, 7, 10, 4, 5, 11, 6, 8]
    out = [0] * 98
    prev = 0
    for i, state in enumerate(states):
        j = 2 * (i // 4 + [0, 13, 25, 37][i % 4])
        out[j:j+2] = dibits(trellis[4 * prev + state], 2)
        prev = state
    return out


def grants():
    # Network, TDMA band plan and adjacent grants from control.rs.
    word = 0x3a77 << 47
    rem = word
    for i in reversed(range(16)):
        if rem & (1 << (47+i)):
            rem ^= 0xcd930bdd3b2b << i
    frame = dibits(0x5575f5ff77ff, 24) + dibits((word | rem) << 1, 32)
    frame += tsbk([0x3b, 0, 0, 0xbe, 0xe0, 3, 0xab, 0, 0, 0])
    frame += tsbk([0x33, 0, 0x23, 0, 0, 100, 10, 37, 21, 132])
    frame += tsbk([0x82, 0, 32, 64, 0, 100, 32, 65, 0, 101])
    for i in range(35, 360, 36):
        frame.insert(i, 0)
    return frame


def carrier(frame, freq, baud, rate):
    period = rate // 12500
    osc = [exp(2j * pi * freq * i / rate) for i in range(period)]
    symbol = -1
    phase = 1
    for i in range(rate):
        k = i * baud // rate
        if symbol != k:
            symbol = k
            d = frame[k % len(frame)]
            phase *= complex(1 - 2 * (d & 1), 1 - (d & 2)) / sqrt(2)
        yield phase * osc[i % period]


def iq(fdma=False, rate=1_000_000):
    data = Path(__file__).resolve().parents[2] / "tests/data"
    voice = [int(x) for x in (data / "tdma.dibits").read_text() if x.isdigit()]
    control_frame, offset, baud = grants(), 75000, 6000
    if fdma:
        control_frame, voice = [list(map(int, line)) for line in
                                (data / "p25.dibits").read_text().splitlines()]
        offset, baud = -212500, 4800
    raw = bytearray()
    for control, speech in zip(carrier(control_frame, 200000, 4800, rate),
                               carrier(voice, offset, baud, rate)):
        s = (control + speech) * 45
        raw.extend([int(s.real) & 255, int(s.imag) & 255])
    return bytes(raw)


def check(monitor, vectors):
    raw = subprocess.check_output([vectors])
    assert len(raw) == (15 + 6 + 18) * 320
    assert raw[:320] == raw[3200:3520]  # corrected AMBE frame
    pcm = array("h", raw)
    refs = Path("../src/p25/vocoder/refs.rs").read_text()
    for name, start, count, tolerance in [("AMBE", 0, 144, .01), ("IMBE", 2400, 96, .001)]:
        body = refs.split(f"const {name}_REF:")[1].split("= &[")[1].split("]")[0]
        expected = list(map(int, re.findall(r"-?\d+", body)))
        assert len(expected) == count
        actual = pcm[start:start + 10 * count:10]
        error = sqrt(sum((a-b)**2 for a, b in zip(actual, expected)) /
                     sum(x*x for x in expected))
        assert error < tolerance, error
        print(f"OP25 {name} relative RMS error {error:.4%}")
    data = iq()
    args = [monitor, "1000000", "851337500", "851537500"]
    for group in ["100", "101"]:
        result = subprocess.run(args + [group], input=data, capture_output=True, check=True)
        summary = result.stderr.decode().splitlines()[-1]
        print(f"Group {group}  {summary}")
        assert "group=100 slot=0 tdma=1" in result.stderr.decode()
        assert "group=101 slot=1 tdma=1" in result.stderr.decode()
        if group == "100":
            assert len(result.stdout) >= 3 * 1280
            assert result.stdout[:1280] == raw[3520:4800]
        else:
            assert not result.stdout
    result = subprocess.run(args + ["4660"], input=iq(fdma=True), capture_output=True, check=True)
    print("Phase I ", result.stderr.decode().splitlines()[-1])
    assert len(result.stdout) >= 3 * 9 * 320
    assert result.stdout[:1920] == raw[4800:6720]
    for invalid in [[], ["0", "1", "1"], args[1:] + ["65536"], ["200000", "1", "90000"]]:
        assert subprocess.run([monitor, *invalid], input=b"", capture_output=True).returncode == 1
    assert subprocess.run(args, input=b"x", capture_output=True).returncode == 1
    assert not subprocess.run(args, input=data, capture_output=True, check=True).stdout


if __name__ == "__main__":
    check(*sys.argv[1:])
