# Your local site

From the repository root, run `./setup --init` to copy the [fictional starter files](../examples/river/) into `site/`. This works offline with Python 3.10+ and refuses to replace an existing site. Change the sample settings before using a radio.

| Path | Purpose |
| --- | --- |
| `project.json` | Region, map center, system IDs, starter packs and dispatch assignments |
| `channels.csv` | Talkgroups from your own export or a spreadsheet |
| `beats.geojson` | Optional precinct boundaries in WGS84 |
| `turbine/hackrf.yaml` | Recommended HackRF setup for `./setup --receiver site/turbine/hackrf.yaml` |
| `turbine/radio.yaml` | Experimental RTL-SDR setup for `./setup --receiver` |
| `catalog/` | Optional prebuilt catalog for deployment |
| `web/` and `fly/` | Optional branding and Fly service settings |

Run `./setup --check` to validate your scanner catalog with Docker. Run `./setup` to start it. Edits to the active site project are imported on each start. To return to this project after trying another catalog, run `./setup --project site/project.json`.

The main repository ignores the entire `site/` directory. You can keep it in a separate private repository. Keep a private backup of your own files. Generated catalogs, local credentials and runtime state live under `local/`. Git ignores both sets of files. Deployment can make catalog data and frontend files public. Keep credentials out of them.

See [building a region](regions.md), [Turbine](../turbine/README.md) and [deployment](deployment.md).
