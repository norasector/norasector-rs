"""Summarize P25 event history without disclosing individual radio IDs."""
import argparse
from collections import Counter, defaultdict
from datetime import datetime, timezone
import json
from pathlib import Path


def summarize(doc, focus=()):
    rate, first = doc["sample_rate"], doc["trigger_sample"]
    controls, network, sites, neighbors, secondary = set(), set(), set(), set(), set()
    plans, traffic, priority = {}, defaultdict(Counter), defaultdict(Counter)
    tones, mac = defaultdict(Counter), defaultdict(Counter)
    # Anchor to the actual cadence, even in files opened by earlier triggers.
    alerts = [r for r in doc["records"] if r.get("trigger") == "priority_broadcast"]
    evidence = [dict(group=a["group"], seconds=round((a["sample"]-first)/rate, 3),
                     control_codes=Counter(), grants=Counter(), mac_codes=Counter(),
                     tone_ids=Counter(), emergency=Counter(), regroup=Counter()) for a in alerts]
    active, timeline = defaultdict(set), defaultdict(set)
    triggers, changes, gaps, control_changes = [], [], [], []
    slots, channels = set(), set()
    previous = None
    counts = Counter()
    for r in doc["records"]:
        t = (r["sample"] - first) / rate
        kind = r["kind"]
        counts[kind] += 1
        when = {"seconds": round(t, 3)}
        nearby = [summary for a, summary in zip(alerts, evidence)
                  if abs(r["sample"] - a["sample"]) <= 3 * rate]
        if kind in ("voice", "grant") and r.get("emergency"):
            traffic[r["group"]][kind + "_emergency"] += 1
            for summary in nearby:
                summary["emergency"][f'{r["group"]}/{kind}'] += 1
        if kind == "control":
            freq, nac = r["freq"], r["nac"]
            controls.add((nac, freq))
            if previous:
                gap = t - previous[0]
                if gap >= 1:
                    gaps.append(dict(when, gap_seconds=round(gap, 3)))
                if previous[1:] != (nac, freq):
                    control_changes.append(dict(when, nac=nac, hz=freq))
            previous = t, nac, freq
            b = bytes(r["block"])
            if b[0] & 0x40:
                continue
            op, mf = b[0] & 63, b[1]
            for summary in nearby:
                summary["control_codes"][f"{mf:02x}/{op:02x}"] += 1
            d = b[2:10]

            def word(i):
                return int.from_bytes(d[i:i + 2], "big")

            if mf == 0 and op in (0x33, 0x34, 0x3d):
                tdma = op == 0x33 and d[0] & 15 in (3, 5)
                plans[d[0] >> 4] = dict(base_hz=int.from_bytes(d[4:], "big") * 5,
                                        spacing_hz=(word(2) & 1023) * 125, slots=2 if tdma else 1)
            elif mf == 0 and op == 0x3b:
                code = int.from_bytes(d[1:5], "big")
                network.add((code >> 12, code & 4095))
            elif mf == 0 and op in (0x3a, 0x3c):
                table = sites if op == 0x3a else neighbors
                table.add((d[3], d[4], word(5)))
            elif mf == 0 and op == 0x39:
                for pos in (2, 5):
                    if d[pos+2] and word(pos) != 0xffff:
                        secondary.add((d[0], d[1], word(pos)))
            if (mf, op) in ((0, 0), (0, 3), (0x90, 2)):
                tg = word(6 if op == 3 else 3)
                when.update(group=tg)
                if mf == 0:
                    priority[tg][d[0] & 7] += 1
                    traffic[tg]["protected_indications"] += int(bool(d[0] & 64))
                    traffic[tg]["control_emergency"] += int(bool(d[0] & 128))
                    for summary in nearby:
                        summary["grants"][f"{tg}/priority-{d[0] & 7}"] += 1
                        if d[0] & 128:
                            summary["emergency"][f"{tg}/control"] += 1
        elif kind == "mac":
            data, tg = r["data"], r["group"]
            # Only the first structure opcode is known without a full parse.
            code = f'{"FACCH" if r["fast"] else "SACCH"}/{data[0] >> 5}/{data[1]:02x}'
            mac[tg][code] += 1
            for summary in nearby:
                summary["mac_codes"][f"{tg}/{code}"] += 1
        elif kind == "patch":
            changes.append(dict(when, **{k: r[k] for k in ("action", "supergroup", "member")}))
        elif kind == "regroup":
            c = r["command"]
            sg = c["supergroup"]
            for summary in nearby:
                summary["regroup"][f'{sg}/{r["via"]}/{"add" if c["add"] else "delete"}'] += 1
            if c["add"]:
                active[sg].update(x for x in c["members"] if x not in (0, sg, 65535))
        elif kind in ("voice", "grant"):
            tg = r["group"]
            if kind == "voice":
                traffic[tg]["decoded_ms"] += r["ms"]
                for code in r.get("tone_ids", ()):
                    if code:
                        tones[tg][code] += 1
                        for summary in nearby:
                            summary["tone_ids"][f"{tg}/{code}"] += 1
                if not focus or tg in focus:
                    timeline[int(t // 1)].add(tg)
            else:
                traffic[tg]["grant_observations"] += 1
                channels.add(r["freq"])
                if r["network"]:
                    slots.add((r["freq"], r["slot"]))
        if r.get("trigger"):
            when.update(trigger=r["trigger"], utc=datetime.fromtimestamp(
                r["unix_ms"] / 1000, timezone.utc).isoformat(timespec="milliseconds"))
            for key in ("group", "supergroup", "member", "hz"):
                if key in r:
                    when[key] = r[key]
            triggers.append(when)

    def describe(table):
        result = []
        for rfss, site, ch in sorted(table):
            row = dict(rfss=rfss, site=site, channel=ch)
            plan = plans.get(ch >> 12)
            if plan:
                row["hz"] = plan["base_hz"] + (ch & 4095) // plan["slots"] * plan["spacing_hz"]
            result.append(row)
        return result

    for tg, levels in priority.items():
        traffic[tg]["priority_codes"] = dict(levels)
    for tg, codes in tones.items():
        traffic[tg]["ambe_tone_ids"] = dict(codes)
    for tg, codes in mac.items():
        traffic[tg]["mac_codes"] = dict(codes)
    return dict(system=doc["system"], site=doc["site"], partial=doc["partial"],
                seconds_before=(first-doc["start_sample"])/rate,
                seconds_after=(doc["end_sample"]-first)/rate,
                counts=dict(counts), triggers=triggers, priority_within_3s=evidence,
                control_channels=[dict(nac=nac, hz=f) for nac, f in sorted(controls)],
                networks=[dict(wacn=w, system_id=s) for w, s in sorted(network)],
                serving=describe(sites), neighbors=describe(neighbors), alternates=describe(secondary),
                control_changes=control_changes, control_gaps=gaps, band_plans=plans,
                voice_frequencies=len(channels), tdma_frequency_slots=len(slots),
                announced_members={g:sorted(m) for g,m in active.items() if m},
                membership_changes=changes,
                activity={g:dict(v) for g,v in sorted(traffic.items()) if not focus or g in focus},
                decoded_groups_by_second={s:sorted(gs) for s,gs in timeline.items()})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("event", type=Path, help="Event JSON or site directory for the latest event")
    parser.add_argument("--groups", nargs="+", type=int, help="Talkgroups to include in activity and timeline")
    args = parser.parse_args()
    path = args.event
    if path.is_dir():
        path = max(path.glob("p25-*.json"), default=None)
    if not path:
        parser.error("No finished events yet")
    print(json.dumps(summarize(json.loads(path.read_text()), args.groups), indent=2))
