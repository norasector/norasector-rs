#!/usr/bin/env python3
"""Build a region from local CSV and GeoJSON files. Uses only the standard library."""
import argparse
import csv
import json
import re
from pathlib import Path


def require(ok, message):
    if not ok:
        raise ValueError(message)


def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def write(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, indent=2) + "\n", encoding="utf8")


def read_channels(path):
    departments, known = {}, set()
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = csv.DictReader(stream)
        header = {field.strip().lower(): field for field in rows.fieldnames or []}
        decimal = header.get("decimal") or header.get("dec")
        require(decimal and all(k in header for k in ("category", "description", "mode")),
                f"{path} needs Decimal, Category, Description and Mode columns")
        for row in rows:
            def field(name):
                return (row.get(header.get(name, "")) or "").strip()

            where = f"{path}:{rows.line_num}"
            raw = (row.get(decimal) or "").strip()
            require(raw.isdecimal() and 0 < int(raw) < 2**31, f"{where} invalid Decimal {raw!r}")
            tgid = int(raw)
            require(tgid not in known, f"{where} duplicate TGID {tgid}")
            known.add(tgid)
            dept, name, mode = field("category"), field("description"), field("mode").upper()
            require(dept and name and mode, f"{where} empty Category, Description or Mode")
            encrypted = "E" in mode
            channels = departments.setdefault(dept, {"name": dept, "channels": []})["channels"]
            channels.append(dict(tgid=tgid, name=name, short_name=field("alpha tag") or name,
                                 channel_type="encrypted" if encrypted else "analog" if mode == "A" else "digital",
                                 analog=mode == "A", tag=field("tag"), encrypted=encrypted))
    require(known, f"{path} has no talkgroups")
    return departments, known


def validate_geometry(geometry, where):
    kind = geometry.get("type")
    require(kind in ("Polygon", "MultiPolygon"), f"{where} expected Polygon or MultiPolygon")
    coords = geometry.get("coordinates")
    require(coords, f"{where} missing coordinates")
    for polygon in [coords] if kind == "Polygon" else coords:
        require(polygon, f"{where} empty polygon")
        for ring in polygon:
            require(len(ring) >= 4 and ring[0] == ring[-1], f"{where} open or short ring")
            for point in ring:
                require(len(point) >= 2 and -180 <= point[0] <= 180 and -90 <= point[1] <= 90,
                        f"{where} expected WGS84 [longitude, latitude], got {point}")


def add_zones(source, path, dept, known):
    data = load(path)
    require(data["type"] == "FeatureCollection" and data["features"], f"{path} needs features")
    for i, feature in enumerate(data["features"]):
        where = f"{path} feature {i}"
        props = feature.get("properties") or {}
        geometry = feature.get("geometry") or {}
        validate_geometry(geometry, where)
        label = str(props.get(source["name"]) or "").strip()
        require(label, f"{where} missing label field {source['name']}")
        mapping = source["tgids"]
        if isinstance(mapping, dict):
            field = source["match"]
            key = str(props.get(field, "")).strip()
            require(key in mapping, f"{where} unmapped {field}={key!r}. Use [] for an unassigned area")
            mapping = mapping[key]
        require(isinstance(mapping, list) and all(t in known for t in mapping),
                f"{where} unknown TGIDs {mapping} on system {source['system']}")
        zone = dict(name=label, system_id=source["system"], tgids=mapping, geometry=geometry)
        for field in ("beat", "sector", "precinct"):
            val = props.get(source.get(field, field))
            if val is not None:
                zone[field] = str(val)
        dept["zones"].append(zone)


def build(project, destination):
    cfg, base = load(project), project.parent
    region = cfg["region"]
    region["layers"] = {}
    systems, known, layers = [], {}, {}
    for spec in cfg["systems"]:
        sid = spec["id"]
        require(type(sid) is int and 0 < sid < 2**31 and sid not in known, f"bad system {sid}")
        departments, known[sid] = read_channels(base / spec["csv"])
        systems.append(dict(id=sid, name=spec["name"], departments=departments))
    require(systems and region["presets"], "provide systems and starter packs")
    for preset in region["presets"]:
        for sid, tgids in preset["tgids"].items():
            require(int(sid) in known and set(tgids) <= known[int(sid)], f"unknown preset channel in {preset['name']}")
    for source in cfg.get("maps", []):
        sid, layer, name = source["system"], source["layer"], source["department"]
        require(sid in known and re.fullmatch(r"[a-zA-Z0-9_-]+", layer), f"invalid layer {sid}/{layer}")
        if (sid, layer) not in layers:
            region["layers"].setdefault(str(sid), []).append(layer)
            layers[sid, layer] = dict(name=region["name"], type=layer, departments={})
        dept = layers[sid, layer]["departments"].setdefault(name, dict(name=name, zones=[]))
        add_zones(source, base / source["file"], dept, known[sid])
    destination.mkdir(parents=True, exist_ok=False)
    write(destination / "systems.json", systems)
    write(destination / "region.json", region)
    for (sid, layer), data in layers.items():
        write(destination / f"{sid}-{layer}.json", data)
    print(f"Built {len(systems)} systems, {sum(map(len, known.values()))} channels and {len(layers)} layers in {destination}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("destination", type=Path, help="A new directory, never an existing catalog")
    args = parser.parse_args()
    try:
        build(args.project, args.destination)
    except (ValueError, TypeError, KeyError, OSError, csv.Error) as e:
        parser.error(str(e))
