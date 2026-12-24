---
name: deploy
description: Deploy an explicitly requested NoraSector service with Fly CLI and the local site overlay.
---

Read docs/deployment.md and site/README.md when present. Use the service named by the user. Ask which service to deploy if unspecified. Run from the repo root.

1. Check fly/<service>/fly.toml and its target app. If missing and site/fly/<service>.toml exists, run tools/install-site. Verify the selected catalog and required secrets by name. Never print secret values.
2. Run `fly config validate --strict -c fly/<service>/fly.toml`. For web run `make web-build` if dependencies are installed. The Docker web target builds the final site overlay.
3. Run `fly deploy -c fly/<service>/fly.toml` for the requested service only. Do not use the all-services helper for a single service.
4. Check fly status for the configured app and /healthz for a backend HTTP service. Report URL and any failures.
