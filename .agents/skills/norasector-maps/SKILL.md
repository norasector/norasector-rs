---
name: norasector-maps
description: Map NoraSector radio channels to local GIS precincts, beats and dispatch zones, validate GeoJSON, and check the Leaflet overlay.
---

Read docs/regions.md and the River County example from the repository root. Use site/ for private source files and local/ for generated catalogs. Inspect the supplied GeoJSON properties, coordinate ranges, and unique dispatch area values. Preserve data provenance and any attribution requirements alongside the local source files. For projected GIS data, export WGS84 GeoJSON with longitude first.

Use one project maps entry per source and department. Separate the display label field from the dispatch match field. Confirm the mapping from the user's supplied radio data. Distinct beats can share one precinct talkgroup. Never infer frequency or talkgroup from geographical proximity. Report uncertain mappings and use an explicit empty list for an intentionally display-only polygon.

Run tools/region.py with a new output directory, then ./setup --region DIRECTORY --check. Compare source feature counts with output zone counts and verify all IDs against systems.json. When activating a requested change, run ./setup --region DIRECTORY. Inspect the layer endpoint, then verify that a polygon popup links to the expected system and talkgroup and that a tuned shape changes color.
