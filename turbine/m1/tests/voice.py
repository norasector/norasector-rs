# SPDX-License-Identifier: GPL-3.0-or-later
"""Compare full receiver builds on generated 12 MS/s Phase I and II calls."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import wave

from replay import iq

ROOT = Path(__file__).resolve().parents[2]
RATE = 12_000_000


def recording(binary, config, raw, label):
    # Bypass the streamer's wall-clock flush timer. Compare just the PCM
    # and the stable call metadata, ignoring file names and timestamps.
    directory = config.parent
    test = directory / "rx.yaml"
    test.write_text(config.read_text() + f"""playback_location: {raw.name}
recording:
  local_path: {label}
""")
    command = [str(binary.resolve()), "-config", test.name]
    subprocess.run(command, cwd=directory, check=True)
    path, = (directory / label).rglob("*.wav")
    meta = json.loads(path.with_suffix(".json").read_text())
    with wave.open(str(path), "rb") as wav:
        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth()) != (8000, 1, 2):
            raise RuntimeError("unexpected PCM format")
        pcm = wav.readframes(wav.getnframes())
    if not any(pcm):
        raise RuntimeError("missing or silent recording")
    digest = hashlib.sha256(pcm).hexdigest()
    print(f"{label}  {len(pcm)//2} PCM samples  {digest}", flush=True)
    return meta["tgid"], meta["source_ids"], meta["length_ms"], digest


def compare(binaries, seconds, phase, directory, pcm):
    config = directory / "radio.yaml"
    config.write_text(f"""sample_rate: {RATE}
center_freq: 851337500
output_rate: 24000
systems:
 - id: 939
   system_type: p25
   control_freqs: [851537500]
""")
    raw = directory / "voice.cs8"
    for name, fdma in [("fdma", True), ("tdma", False)]:
        if phase and name != phase:
            continue
        data = iq(fdma=fdma, rate=RATE)
        with raw.open("wb") as f:
            for _ in range(seconds):
                f.write(data)
        expected = None
        for i, binary in enumerate(binaries):
            label = f"{name}-{i}-{binary.name}"
            if pcm:
                signature = recording(binary, config, raw, label)
                if expected is not None and signature != expected:
                    raise RuntimeError(f"{label} recorded audio differs from first build")
                expected = signature
                continue
            command = [sys.executable, str(ROOT / "tools/measure.py"),
                       str(binary.resolve()), str(config), str(raw), label]
            stats = json.loads(subprocess.check_output(command, cwd=directory))
            print(json.dumps(stats), flush=True)
            if not stats.get("packets") or any(stats.get(key) for key in
                    ["timestamp_errors", "sequence_errors", "udp_backlog_drops"]):
                raise RuntimeError(f"{label} missing or invalid audio")
            signature = tuple(stats[key] for key in
                              ["blocks", "grants", "packets", "audio_us", "audio_digest"])
            if expected is not None and signature != expected:
                raise RuntimeError(f"{label} signaling or audio differs from first build")
            expected = signature


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", type=Path, nargs="+")
    parser.add_argument("--seconds", type=int, default=1)
    parser.add_argument("--phase", choices=["fdma", "tdma"])
    parser.add_argument("--pcm", action="store_true", help="compare 8 kHz recordings instead of UDP")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        compare(args.binaries, args.seconds, args.phase, Path(tmp), args.pcm)
