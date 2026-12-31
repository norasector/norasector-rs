# SPDX-License-Identifier: GPL-3.0-or-later
"""Inspect local P25 signaling around a recording or a timestamp. No network access."""
import argparse
from bisect import bisect_right
from datetime import datetime, timezone
import gzip
import json
from pathlib import Path
import re
from urllib.parse import urlsplit
import zlib

if __package__:
    from .p25_events import summarize
else:
    from p25_events import summarize


BUCKET = 900_000
UTC = timezone.utc


def recording(value):
    path = urlsplit(value).path
    m = re.search(r"(?:^|/)(\d+)/(\d+)/(\d{8}T\d{6}\.\d{1,6}Z)\.m4a$", path)
    if not m:
        raise ValueError("expected the recording file URL or SYSTEM/GROUP/YYYYMMDDTHHMMSS.ffffffZ.m4a")
    stamp = datetime.strptime(m[3], "%Y%m%dT%H%M%S.%fZ").replace(tzinfo=UTC)
    return int(m[1]), int(m[2]), stamp


def at_time(value):
    stamp = datetime.fromisoformat(value.replace("Z", "+00:00"))
    if stamp.tzinfo is None:
        raise ValueError("include a UTC offset or Z in --at")
    return stamp


def utc(ms):
    return datetime.fromtimestamp(ms / 1000, UTC).isoformat(timespec="milliseconds")


def batches(directory, start, end, warnings):
    # Read one extra status interval, including across file boundaries.
    for bucket in range((start - 2000) // BUCKET, end // BUCKET + 1):
        for path in directory.glob(f"signals-{bucket * BUCKET}-*.jsonl.gz"):
            if path.is_symlink() or not path.is_file():
                continue
            try:
                with gzip.open(path, "rb") as stream:
                    for line in stream:
                        doc = json.loads(line)
                        if doc["version"] != 1 or f'{doc["system"]}-{doc["site"]}' != directory.name:
                            raise ValueError("wrong archive version or site")
                        rows = doc["records"]
                        if rows[-1]["unix_ms"] >= start - 2000 and rows[0]["unix_ms"] <= end:
                            yield doc
            except (EOFError, OSError, ValueError, zlib.error, KeyError, IndexError, TypeError):
                warnings.add(f"incomplete or invalid segment {path.name}")


def recording_end(rows, states, at, group, length_ms):
    """Match the recorder's first buffer and count PCM through pauses between transmissions."""
    times = [t for t, _ in states]
    last = None
    remaining = length_ms
    for row in rows:
        if row["kind"] != "voice":
            continue
        t = row["unix_ms"]
        if row["group"] != group:
            i = bisect_right(times, t) - 1
            if i < 0 or times[i] + 1500 < t:
                continue
            if [row["nac"], row["group"], group] not in states[i][1]["links"]:
                continue
        # A confirmed priority sequence can split this batch at its first beep.
        onset = row.get("tone_onset_ms", 0)
        if not 0 < onset < row["ms"]:
            onset = 0
        skip = 0
        if last is None:
            begin = t - row["ms"]
            if abs(begin + onset - at) < abs(begin - at):
                skip = onset
            if abs(begin + skip - at) > 25:
                continue
        elif t - last > 2250:
            return None
        if not skip and remaining == onset and onset:
            return t - row["ms"] + onset
        remaining -= row["ms"] - skip
        if remaining == 0:
            return t
        if remaining < 0:
            return None
        last = t
    return None


def lookup(directory, stamp, group=None, before=30, after=150, length_ms=None):
    if stamp.tzinfo is None:
        raise ValueError("missing timezone")
    if min(before, after) < 0 or not 1 <= before + after <= 900:
        raise ValueError("choose a window of 1 to 900 seconds")
    if length_ms is not None and not 0 < length_ms <= after * 1000:
        raise ValueError("length must be positive and fit within --after")
    at = int(stamp.timestamp() * 1000)
    start, end = at - 1000 * before, at + 1000 * after
    warnings = set()
    parts = sorted(batches(directory, start, end, warnings),
                   key=lambda doc: doc["records"][0]["unix_ms"])
    if not parts:
        raise ValueError("no readable signal history for this window" +
                         (" (" + ", ".join(sorted(warnings)) + ")" if warnings else ""))
    rows = []
    states = []
    prior = None
    lost = queued = 0
    for part in parts:
        if prior:
            if prior["session"] != part["session"]:
                warnings.add("receiver session changed")
            elif prior["sequence"] + 1 != part["sequence"]:
                warnings.add("missing or out-of-order batch")
        prior = part
        queued += part["queue_drops"]
        lost += part["write_drops"]
        for r in part["records"]:
            t = r["unix_ms"]
            if start - 2000 <= t <= end and r["kind"] == "status":
                states.append((t, r))
            if start <= t <= end:
                # Project onto one wall clock across receiver restarts.
                r["sample"] = t
                rows.append(r)
    if not rows:
        raise ValueError("no records in the requested window")
    if queued or lost:
        warnings.add("dropped records")
    if any(x["sample"] > y["sample"] for x, y in zip(rows, rows[1:])):
        warnings.add("clock moved backwards or sessions overlap")
        rows.sort(key=lambda r: r["sample"])
        states.sort(key=lambda pair: pair[0])
    control = [r["sample"] for r in rows if r["kind"] == "control"]
    if not control or control[0] - start >= 1000 or end - control[-1] >= 1000:
        warnings.add("control coverage missing at window edge")
    if not states or states[0][0] > start + 1500 or states[-1][0] < end - 1500 or any(
            b[0] - a[0] > 1500 for a, b in zip(states, states[1:])):
        warnings.add("receiver status gap")

    # The same detector state as the live scanner. Don't turn a retrospective
    # first tone into a claim that the two-tone confirmation was already live.
    focus = {group} if group else set()
    timeline = []
    state_at = None
    previous = None
    held_in_span = set()
    until = recording_end(rows, states, at, group, length_ms) if length_ms else None
    if length_ms and until is None:
        warnings.add("could not match the full recording to decoded audio")
    for i, (t, state) in enumerate(states):
        next_time = states[i + 1][0] if i + 1 < len(states) else end + 1
        stop = min(next_time, t + 1500)
        if stop <= start:
            continue
        links = sorted(state["links"])
        for _, source, member in links:
            if member == group:
                focus.add(source)
        active = sorted(tg for tg, _, remaining in state["held"] if t + remaining > start)
        if until is not None and t <= until and stop > at:
            held_in_span.update(tg for tg, _, remaining in state["held"] if t + remaining > at)
        if t <= at < stop:
            state_at = dict(air_held=sorted(tg for tg, _, left in state["held"] if t + left > at),
                            links=links)
        current = (links, active)
        if current != previous:
            timeline.append(dict(seconds=(max(t, start) - at) / 1000, links=links, air_held=active))
            previous = current

    doc = dict(system=parts[0]["system"], site=parts[0]["site"], partial=False,
               start_sample=rows[0]["sample"], end_sample=rows[-1]["sample"],
               sample_rate=1000, trigger_sample=at, records=rows)
    report = summarize(doc, focus)
    if report["control_gaps"]:
        warnings.add("control gap of at least one second")
    report.update(at_utc=utc(at), group=group, partial=bool(warnings), warnings=sorted(warnings),
                  first_utc=utc(rows[0]["sample"]), last_utc=utc(rows[-1]["sample"]),
                  queue_drops=queued, write_drops=lost, status_at_start=state_at,
                  status_timeline=timeline)
    if group and length_ms is not None:
        report["length_ms"] = length_ms
        report["last_voice_utc"] = utc(until) if until is not None else None
        report["air_held_overlap"] = True if group in held_in_span else (
            None if warnings or state_at is None or until is None or states[-1][0] + 1500 <= until else False)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Site directory, e.g. signaling/939-primary")
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--recording", help="Recording file URL or object key, parsed locally")
    target.add_argument("--at", help="ISO timestamp with UTC offset")
    parser.add_argument("--group", type=int, help="Focus talkgroup for --at")
    parser.add_argument("--length-ms", type=int, help="Check held status over this playback duration")
    parser.add_argument("--before", type=int, default=30, help="Seconds before start")
    parser.add_argument("--after", type=int, default=150, help="Seconds after start")
    args = parser.parse_args()
    try:
        group = args.group
        if args.recording:
            system, tg, stamp = recording(args.recording)
            if not args.directory.name.startswith(f"{system}-") or group not in (None, tg):
                raise ValueError("recording does not match system or group")
            group = tg
        else:
            stamp = at_time(args.at)
        if args.length_ms is not None and not group:
            raise ValueError("--length-ms needs a talkgroup or recording")
        print(json.dumps(lookup(args.directory, stamp, group, args.before, args.after,
                                args.length_ms), indent=2))
    except (OSError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
