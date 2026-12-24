# NoraSector

Use the root [README](README.md) and [development guide](docs/development.md). Run commands from this repository root.

- `backend/` is the Rust scanner. Keep the Redis queue, UDP wire tags, HTTP paths and browser data channels compatible across independently deployed services.
- `web/` is the Svelte 5 client. Load local details through `/api/region` and the systems API. A clean checkout must run with `config/example`.
- `turbine/` is an independent GPL receiver. Preserve its license and source notices. The scanner and receiver communicate over UDP and HTTP.
- Use `./setup` for home, `make test` for the backend and region tools, `make -C turbine test` for the receiver and `npm run check` plus `npm test` in web for the client.
- Use `docs/regions.md` for data and `docs/deployment.md` for containers. Keep exports, recordings, private geometry, receiver settings, generated secrets and actual Fly apps outside Git. If present, `site/README.md` describes the installation. Deploy only the requested services.
