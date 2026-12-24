---
name: norasector-channels
description: Build or refresh a NoraSector channel catalog and starter packs from local RadioReference talkgroup CSV exports or manually supplied radio data.
---

Read docs/regions.md and inspect examples/river/project.json from the repository root. Find the active catalog path in local/setup.json when present. Preserve existing system IDs, presets, encryption flags, curated names and map links when updating a region. Keep source exports and personal configuration in local/.

Use the same numeric system ID in Turbine, the project and each preset. Use decimal talkgroup IDs. Check for duplicate IDs, missing labels, and partially or fully encrypted modes. For a manual list create a UTF-8 CSV with the example headers. If there are no boundary files, the project can omit maps.

Run `python3 tools/region.py PROJECT NEW_DIRECTORY` and `./setup --region NEW_DIRECTORY --check` before switching a live catalog. Compare channel counts by department and report any removed or newly encrypted channels, unresolved map links and the output directory. When asked to activate the result, run `./setup --region NEW_DIRECTORY` and verify /api/region and /systems/{ids}. A receiver is needed for actual transmissions.
