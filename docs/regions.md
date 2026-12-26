# Build a local radio catalog

Run `./setup --init` once to copy [River County](../examples/river/project.json) into [site/](site.md). Keep a copy of source files, dates, attributions and field mapping decisions with your site. A project points at files relative to its own directory. You can rebuild the catalog when a dispatch channel or precinct changes.

## 1. Identify the radio system

Use a stable positive integer ID per radio network. A talkgroup ID (TGID) identifies a channel **within** that network. The example pairs system 42 with TGID 101 for North dispatch. The receiver, catalog, presets, map links and recordings must agree on both numbers. Reusing a system ID for a different network will mix history.

Set the region name, initial Leaflet center in **latitude, longitude** order and zoom. Add a `systems` entry with `id`, `name` and `csv` for each network. The first system is the default for queries that omit the ID. To start without a map, omit `maps`.

## 2. Create the channel list

Export a talkgroup CSV for the chosen trunked system from [RadioReference](https://www.radioreference.com/) using your own access, or create UTF-8 CSV in a spreadsheet. Use the site frequency list to [plan the receiver bandwidth](../turbine/README.md#planning-one-capture). Put only control frequencies in `control_freqs`. Turbine learns each call’s voice frequency from the control channel. Normalize the column names to match the [sample CSV](../examples/river/channels.csv). Headers are case-insensitive.

```csv
Decimal,Alpha Tag,Mode,Description,Tag,Category
101,RV North,D,North dispatch,Law Dispatch,River Police
102,RV South,D,South dispatch,Law Dispatch,River Police
103,RV Fire,T,Fire dispatch,Fire Dispatch,River Fire
104,RV Secure,DE,Encrypted tactical,Law Tac,River Police
```

- `Decimal` or `DEC` is a positive decimal TGID. Use one row per TGID per network. Resolve duplicates when combining exports.
- `Category` groups channels into departments. `Description` is the full display name. `Alpha Tag` and `Tag` are optional.
- `Mode` is required. The importer treats `A` as analog, `D` and `T` as digital, and any mode containing `E` or `e` as encrypted, including partially encrypted channels. The example receiver only decodes supported clear P25 transmissions.
- Set at least one starter pack in `region.presets`. Give it a unique `name`, a short `label`, a `description`, an optional `note` and `tgids` grouped by system, such as `{"42":[101,103]}`. The first is the default. Include at least one playable channel and at most 12 per pack by default.
- Optional `region.aliases` maps keys such as `"42:101"` to short scanner labels. `region.summary_labels` maps summary group names to display labels. `region.incident_channels` can associate `default`, `fire` and `medical` categories with lists grouped by system, just like a preset.

## 3. Prepare precincts and beats

1. Find the dispatch boundary dataset from your city, county or agency. Check the data date and usage terms. A precinct may contain many beats. Confirm which radio channel serves each precinct with your channel list.
2. Open the vector layer in QGIS. Inspect its attribute table. Choose a unique display label such as `beat` and a dispatch lookup field such as `precinct`. If you only have a paper reference, draw polygons in a new layer with those two properties. Check adjacent edges and holes.
3. Repair invalid geometry if necessary. Export the layer with **Export → Save Features As**, format **GeoJSON**, CRS **EPSG:4326 – WGS 84**. Choose 2D coordinates. Keep a GeoJSON FeatureCollection with Polygon or MultiPolygon features. Rings must close, with at least four points including the repeated first point. GeoJSON coordinates are **longitude, latitude**, the reverse of the map center.
4. Inspect [the sample boundaries](../examples/river/beats.geojson). Check a known location on a base map. GIS field names and values are case-sensitive. List all lookup values before assigning channels.

```sh
python3 - <<'PY'
import json
with open('site/beats.geojson') as source:
    features = json.load(source)['features']
print(len(features), sorted({str(f['properties']['precinct']) for f in features}))
PY
```

## 4. Link the geometry to radio traffic

Add an entry like this one to the project's `maps` array for each source file and department.

```json
{
  "system": 42,
  "layer": "police",
  "department": "River Police",
  "file": "beats.geojson",
  "name": "beat",
  "match": "precinct",
  "tgids": {"North": [101, 103], "South": [102, 103]}
}
```

A feature with properties `{"beat":"N1","precinct":"North"}` is labeled **N1**. The North lookup links it to North dispatch and shared fire dispatch. A second beat in North shares those links. If the map uses `first_precinct`, set `"match":"first_precinct"` and `"precinct":"first_precinct"` to choose the lookup and popup fields. You can also remap `sector` and `beat`.

Use a plain list such as `"tgids":[103]` when every polygon uses one channel. An explicit `[]` marks a display-only area. An unmatched value or missing TGID is an error. Split a source or add a derived lookup column in QGIS for exceptions such as a harbor beat using a different dispatch channel. Several entries can share the same layer. Each layer name uses letters, digits, underscores and hyphens.

## 5. Validate and switch

```sh
python3 tools/region.py site/project.json local/catalog-v1
./setup --region local/catalog-v1 --check
./setup --region local/catalog-v1
curl http://127.0.0.1:8090/api/region
curl http://127.0.0.1:8090/systems/42/layers/police
```

The importer writes `region.json`, `systems.json` and one `<system>-<layer>.json` per map. It refuses to overwrite a directory. Compare source feature counts to the combined zone counts. Click a polygon in the scanner, check its channel links, and tune one. Green marks tuned areas, blue shows activity, orange means both and pink shows playback.

For a one-command refresh use `./setup --project site/project.json`. It writes changed catalogs under `local/import-*/region` and remembers the selection after startup. Subsequent `./setup` runs automatically import edits to the site project. Switch back with `./setup --region local/catalog-v1`. Keep edits in source files so the next refresh reproduces them.

## With a coding agent

- `$norasector-channels Import site/channels.csv for system 42, keep my starter packs and report any newly encrypted or missing channels.`
- `$norasector-maps Inspect site/beats.geojson. Label by beat and match precinct using my dispatch table. Report unmapped values before activating.`

The skills use local files. No API key for the data provider is required. Keep unlicensed exports, your receiver configuration and private deployment files out of pull requests.
