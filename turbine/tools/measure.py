#!/usr/bin/env python3
"""Time one loopback receiver. Run once per binary with the same IQ file."""
import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time


def varint(data, offset):
    result = 0
    for shift in range(0, 70, 7):
        byte = data[offset]
        offset += 1
        result |= (byte & 127) << shift
        if byte < 128:
            return result, offset
    raise ValueError("invalid varint")


def fields(data):
    pos, result = 0, {}
    while pos < len(data):
        tag, pos = varint(data, pos)
        val, pos = varint(data, pos)
        if tag & 7 == 2:
            result[tag >> 3] = data[pos:pos+val]
            pos += val
        elif tag & 7 == 0:
            result[tag >> 3] = val
        else:
            raise ValueError("unexpected protobuf field")
    if pos != len(data):
        raise ValueError("truncated protobuf")
    return result


class Pacing:
    """Measure arrivals at the UDP socket, independently of sender timestamps."""

    def __init__(self):
        self.last = {}
        self.errors_us = []
        self.gaps = 0

    def observe(self, key, arrival_us, duration_us):
        previous = self.last.get(key)
        self.last[key] = (arrival_us, duration_us)
        if previous is None:
            return
        when, expected = previous
        interval = arrival_us - when
        # Exclude gaps between calls from the pacing distribution. A long
        # stall also crosses this threshold, so report these separately.
        if interval >= 230_000:
            self.gaps += 1
        else:
            self.errors_us.append(abs(interval - expected))

    def summary(self):
        errors = sorted(self.errors_us)
        result = {"intervals": len(errors), "gaps_ge_230ms": self.gaps}
        for pct in (50, 95, 99):
            result[f"abs_error_p{pct}_ms"] = (
                errors[(len(errors) - 1) * pct // 100] / 1000 if errors else None
            )
        return result


def run(args):
    os.umask(0o077)
    config = Path(args.radio).read_text()
    for key in ["recording:", "output_destinations:", "playback_location:", "record_location:", "influxdb:"]:
        if key in config:
            sys.exit("supply a radio-only configuration without " + key)
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.bind(("127.0.0.1", 0))
    sock.settimeout(0.05)
    config += "\noutput_destinations:\n  - host: 127.0.0.1\n    port: %d\n" % sock.getsockname()[1]
    if not args.live:
        config += "playback_location: " + json.dumps(str(Path(args.iq).resolve())) + "\n"
    last, seq, counts = {}, {}, collections.Counter()
    pacing = Pacing()
    payloads = {}
    with tempfile.TemporaryDirectory() as tmp, open(args.label+".log", "wb") as log:
        path = Path(tmp) / "test.yaml"
        path.write_text(config)
        command = [args.binary, "-debug", "-config", str(path)]
        if args.live:
            command += ["--capture", args.iq]
        start = time.monotonic()
        proc = subprocess.Popen(command, stdout=log, stderr=log)
        deadline = start + args.live if args.live else None
        try:
            while True:
                if deadline and time.monotonic() >= deadline:
                    os.kill(proc.pid, signal.SIGTERM)
                    deadline = None
                try:
                    data = sock.recv(65535)
                    arrival_us = time.monotonic_ns() // 1000
                except socket.timeout:
                    pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
                    if pid:
                        proc.returncode = status
                        break
                    continue
                if int.from_bytes(data[:2], "little") != len(data)-2:
                    raise ValueError("bad framing")
                p = fields(data[2:])
                key = p[1], p[2]
                pacing.observe(key, arrival_us, p[4])
                ts = fields(p[5])
                timestamp = ts[1]*10**9 + ts.get(2, 0)
                if timestamp <= last.get(key, 0):
                    counts["timestamp_errors"] += 1
                if p.get(6, 0) != seq.get(key, 0):
                    counts["sequence_errors"] += 1
                last[key] = timestamp
                seq[key] = p.get(6, 0)+1
                counts["packets"] += 1
                counts["audio_us"] += p[4]
                counts["opus_bytes"] += len(p[7])
                h = payloads.setdefault(key, hashlib.sha256())
                h.update(p.get(3, 0).to_bytes(4,"little"))
                h.update(p[4].to_bytes(4,"little"))
                h.update(p[7])
        finally:
            if proc.returncode is None:
                proc.terminate()
                proc.wait(timeout=10)
    elapsed = time.monotonic()-start
    raw = Path(args.label+".log").read_bytes()
    cpu = usage.ru_utime+usage.ru_stime
    summary = dict(label=args.label, exit_status=status, seconds=round(elapsed,3),
                   cpu_seconds=round(cpu,3), cpu_percent=round(100*cpu/elapsed,2),
                   peak_mib=round(usage.ru_maxrss/(1048576 if sys.platform=="darwin" else 1024),2),
                   blocks=raw.count(b"P25 TSBK decoded"), grants=raw.count(b"group voice channel grant"),
                   pacing=pacing.summary(),
                   udp_backlog_drops=raw.count(b"UDP backlog, dropping audio"),
                   tdma=raw.count(b"TDMA speech"), groups=len(seq), **counts)
    summary["audio_digest"] = hashlib.sha256(b"".join(str(k).encode()+payloads[k].digest()
                                                       for k in sorted(seq))).hexdigest()
    print(json.dumps(summary),flush=True)
    if status:
        sys.exit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("radio")
    parser.add_argument("iq")
    parser.add_argument("label")
    parser.add_argument("--live", type=int, help="capture for N seconds on Rust")
    run(parser.parse_args())
