# Deployment

Use the repository root as the build context. The root Dockerfile produces three runtime images. Turbine builds from its own directory and usually runs beside the antenna.

| Target | What runs | Build command |
| --- | --- | --- |
| `home` (default) | UI, API, tuner and ingester together | `docker build -t scanner .` |
| `backend` | One Rust process selected by `APP_MODE` | `docker build --target backend -t scanner-service .` |
| `web` | Static Svelte build served by nginx | `docker build --target web --build-arg VITE_API_URL=https://api.example.org -t scanner-web .` |
| Receiver | Turbine with SDR libraries and FFmpeg | `docker build -t receiver turbine` |

The server needs Redis and PostgreSQL with the [migrations](../migrations/) applied. The Dockerfile packages application code. Compose supplies the data services and runs Flyway. A fresh container without those services will fail its startup checks.

## Compose

Use `./setup` for an installation on one computer. It creates `local/home.env`, uses the `norasector-home` project and checks the region before replacing the scanner. The volume `db17` stores the PostgreSQL 17 cluster and `recordings` holds local media. Back up both. Keep old PostgreSQL data directories separate when switching major versions. To restore content use a database dump or connect the Rust API directly to the existing migrated database.

To inspect the running services or start an optional worker with the same catalog, run these commands from the root after setup.

```sh
export REGION_DIR="$(python3 -c 'import json; print(json.load(open("local/setup.json"))["region"])')"
docker compose --env-file local/home.env -p norasector-home ps
docker compose --env-file local/home.env -p norasector-home logs -f scanner
# Only after configuring aircraft in region.json
docker compose --env-file local/home.env -p norasector-home --profile adsb up -d --no-deps adsb
```

The default host ports are HTTP 8090, receiver UDP 8642 and browser UDP 8181. Use `HTTP_PORT`, `AUDIO_PORT` and `ICE_PORT` to change them. The last one must map to the same port inside the container. Set `BIND_IP` and `ADVERTISE_IP` to the computer's reachable IPv4 address for a trusted LAN. Set them in `local/home.env` to persist them. Changes require a restart with `./setup`. Use HTTPS for a public site. Keep ingest private, limit listener access as appropriate, and do not expose the database or Redis. A reverse proxy for HTTP cannot carry WebRTC UDP by itself.

## A private site on top of the base

Keep a separate backup or private repository of `site/`. Git ignores that directory, the generated Fly files and `local/`. A first run prefers `site/catalog/` when present. The active selection then persists until you choose a different region. `./setup --region config/example` always selects the example.

```text
site/
  catalog/          region.json, systems.json, layers and optional worker prompts
  web/              optional replacement index.html, public/ and src/ files
  fly/              one complete Fly configuration per service, e.g. api.toml
  turbine/          radio YAML files for this installation
```

Build a site catalog with `python3 tools/region.py local/my-area/project.json site/catalog`. For a remote deployment add `CATALOG = "site/catalog"` under `[build.args]` in the Fly configuration. The backend target copies just the selected catalog into the image. For a web or home target, set `WEB_OVERLAY = "site/web"` to copy overrides onto the frontend before Vite builds it. Set `VITE_API_URL` for a separate API origin. Leave it empty for same-origin operation. Optional `VITE_CARTO_KEY` selects the CARTO basemap. `VITE_RECORDING_HOST` and `VITE_PLAYBACK_HOST` redirect unsigned clip downloads to a CORS-enabled host. All Vite settings are public to the browser.

The Docker context allows only the code, example, site catalog and specified frontend files. Keep private keys, raw exports, receiver YAML and deployment credentials outside image inputs. The catalog and browser configuration selected for a build travel to its builder. Anyone who can access the service can read its catalog.

## Fly.io

### One app

Start with [fly/home.toml](../fly/home.toml) in `site/fly/home.toml`. Add your `app` at the top, set the region, and select the catalog under `[build.args]`. In `[env]` set `EXTERNALIP` to the app's dedicated public IPv4. Use `EXTERNALIPV6` only with a working IPv6 path. Keep one running machine for this setup. The template exposes HTTP, UDP 50000 for WebRTC and UDP 51820 for a WireGuard receiver. It leaves raw UDP 8642 private.

Create or select the app, database, Redis and persistent recording store. Set secrets through Fly. Run Flyway against that database from a host with access before starting the app. The following uses Flyway CLI with `FLYWAY_URL`, `FLYWAY_USER` and `FLYWAY_PASSWORD` set in its environment.

```sh
flyway -locations=filesystem:migrations migrate
tools/install-site
fly config validate --strict -c fly/home/fly.toml
fly deploy -c fly/home/fly.toml
```

Use object storage or mount a persistent volume on `/data` that is writable by UID 10001. The machine's root filesystem is unsuitable for durable recordings. For remote receivers the optional WireGuard entrypoint uses `WG_PRIVATE_KEY`, `WG_PEER_PUBKEY` and optionally `WG_PEER2_PUBKEY`. Its server address is `10.100.0.1/24` and peers use `.2` and `.3`. The container needs WireGuard support and network administration privileges for that mode.

### Separate apps with the same tooling

Keep full per-service TOML files in `site/fly/`. Set `[build] build-target = "backend"` for Rust services and `"web"` for the nginx app. Use the default Dockerfile at the repository root. An API example follows.

```toml
app = "my-scanner-api"
primary_region = "ord"

[build]
  build-target = "backend"
  [build.args]
    CATALOG = "site/catalog"

[env]
  APP_MODE = "api"
  HTTPPORT = "8090"
  RECORDINGCDNURL = "https://media.example.org"

[http_service]
  internal_port = 8090
  force_https = true
  min_machines_running = 1
```

`tools/install-site` copies the TOMLs to `fly/<service>/fly.toml`. Edit the originals in `site/fly/` because reinstalling replaces those generated files. Deploy from the repository root with `fly deploy -c fly/api/fly.toml`, the `deploy` skill or `./fly/deploy.sh api web`. The script with no arguments retains the legacy sequence of Redis, API, web, ingester, tuner and ADS-B. Use explicit service names to leave working infrastructure alone.

Give the API and tuner the same catalog, and all services the same Redis. Assign UDP 50000 and the public addresses to the tuner, UDP 51820 and WireGuard to the ingester, HTTP 8090 to the API and HTTP 80 to nginx. Use a single tuner per public UDP endpoint. An independent preview needs separate Redis, PostgreSQL, application names, recording prefix and receiver destinations. Sharing the live Redis queue can send real listeners to a preview tuner.

## Runtime configuration

| Component | Settings |
| --- | --- |
| Rust modes | `APP_MODE` selects `home`, `api`, `tuner`, `ingester`, `stats`, `adsb`, `scraper`, `summarizer`, `analyzer` or `check`. An explicit command argument takes precedence. `CONFIG_DIR` locates the catalog. |
| Redis | `REDISHOST` as `host:port` or a Redis URL. Optional `REDISUSERNAME`, `REDISPASSWORD`, `LOCALREDISHOST` for a read replica. |
| API | `DATABASE_URL` or `POSTGRESCONNSTRING`, `HTTPPORT`, optional `WEB_DIR`, `RECORDING_DIR`, `ADMIN_KEY`, `RECORDING_KEY` and `READ_KEY`. |
| S3-compatible storage | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_ENDPOINT_URL_S3`, `AWS_REGION`, `BUCKET_NAME`, `RECORDINGPREFIX` and `RECORDINGCDNURL`. Legacy `SPACESKEY`, `SPACESSECRET`, `SPACESENDPOINT` and `RECORDINGBUCKET` are accepted. Allow browser downloads from the UI origin. |
| WebRTC | Tuner `UDPMUXPORT`, `EXTERNALIP` and optional `EXTERNALIPV6`. `MAXCONNECTIONS` defaults to 50, `MAXTUNEDCHANNELS` to 12. `SYSTEMIDS` defaults to the catalog. On the API set both `CF_TURN_KEY_ID` and `CF_TURN_API_TOKEN` for temporary TURN credentials. |
| Receiver | Ingester `PORT` defaults to UDP 8642. Use a private network. Turbine's native YAML can also send directly to a remote ingester and recording endpoint. |

Clients send keys in `X-Api-Key`. An unset write key disables its corresponding writes. Use distinct random keys. Uploads and transcription delivery use `RECORDING_KEY`. Talker review, alias changes and transcription backfill use `ADMIN_KEY`. A summary writer can use either. Reads are public by default. `READ_KEY` provides compatibility with a deployed client using `VITE_API_KEY`. Such a key is visible in a public bundle. The catalog, health, static media, ice servers and several map endpoints remain public. Put a private installation behind access controls if needed.

## Optional workers

- `adsb` uses `region.aircraft` keyed by uppercase six-digit ICAO hex codes, with `label` and `type` for each. It polls adsb.lol and stores expiring positions and trails. The `seattle` profile starts the Seattle Fire incident adapter. The scraper is specific to Seattle.
- `stats` exports tuner counts to InfluxDB with `INFLUXDBHOST`, `INFLUXDBORG`, `INFLUXDBBUCKET` and optional `INFLUXDBAUTHTOKEN`.
- Profiles `summarizer` and `analyzer` consume transcripts from the API. Supply transcripts through `POST /api/transcriptions` using a matching correlation UUID or recording timestamp. The receiver's separate transcriber integration is described in [Turbine](../turbine/README.md). Home mode only targets the local scanner.
- Use `API_URL`, `API_KEY` and optionally `SYSTEM_ID` for standalone workers. Set `region.summary_groups` to group names mapped to lists of department names, and `region.analyzer_tgids` to an optional list of TGIDs. Override prompts with `summarizer.md` or `analyzer.md` inside the catalog. Ollama is the default. Set `OLLAMA_URL` and `OLLAMA_MODEL` to a running model. Explicitly selecting `LLM_PROVIDER=claude` with `CLAUDE_API_KEY` sends transcript evidence to that service. Review proposed aliases manually before accepting them.
