# Deployment

Use the repository root as the build context. The root Dockerfile produces three runtime images. Turbine builds from its own directory and usually runs beside the antenna.

| Target | What runs | Build command |
| --- | --- | --- |
| `home` (default) | UI, API, tuner and ingester together | `docker build -t scanner .` |
| `backend` | One Rust process selected by `APP_MODE` | `docker build --target backend -t scanner-service .` |
| `web` | Static Svelte build served by nginx | `docker build --target web --build-arg VITE_API_URL=https://api.example.org -t scanner-web .` |
| Receiver | Turbine with SDR libraries and FFmpeg | `docker build -t receiver turbine` |

The server needs Redis and PostgreSQL with the [migrations](../migrations/) applied. The Dockerfile packages application code. Compose supplies the data services and runs Flyway. A fresh container without those services will fail its startup checks.

## Broadcast your radio over the internet

Turbine sends one audio stream per active talkgroup to your server. NoraSector follows each listener’s channel choices and streams the selected audio to their browser over WebRTC. As more people tune in, the extra traffic comes from the server. The Mac beside the radio sends the same streams.

```mermaid
flowchart LR
    radio["Mac mini + SDR"] -->|Private audio link| server["NoraSector server"]
    server -->|WebRTC| fire["Listener A · Fire dispatch"]
    server -->|WebRTC| police["Listener B · North precinct"]
```

### Prepare the listener site

1. Test your receiver and channels [on the Mac](../README.md#run-it-all-on-your-mac-mini) first. Keep the same system IDs and talkgroup IDs when you [install the catalog](#a-private-site-on-top-of-the-base) on the server.
2. Run the listener site on [one Fly app](#one-app), [separate Fly apps](#separate-apps-with-the-same-tooling) or a [Compose host](#compose). For a server that also has the radio attached, you can keep the local receiver connection and skip the remote receiver configuration below.
3. Serve the web app over HTTPS and configure WebRTC with the server's reachable address and UDP port. Keep the receiver connection on a private network. For a remote Mac, connect it to the server using WireGuard or an equivalent private link.
4. Decide which calls to share. The catalog controls what appears in the UI. Filter sensitive traffic at the source before sending it to a public server. The scanner allows public listening by default. For a limited audience, put access controls in front of the site and its media.

### Connect a remote Mac mini

Stop the local Turbine process so it releases the radio. Copy your working radio configuration to `site/turbine/broadcast.yaml`. Keep the device, frequencies and systems unchanged. Replace `output_destinations` with the private address of your ingester. This example uses the WireGuard server address in the Fly setup.

```yaml
output_destinations:
  - host: 10.100.0.1
    port: 8642
```

For live audio only, omit the `recording` section. To offer replay, add the following section with your actual HTTPS API origin and set `NORASECTOR_API_KEY` in the receiver's environment to the server's `RECORDING_KEY`. Use a dedicated spool so local pending recordings stay separate.

```yaml
recording:
  server: https://scanner.example.org
  spool_path: local/broadcast-spool
```

Launch Turbine directly from the repository root. The home setup command overrides the configured destinations to send audio and recordings to the local scanner.

```sh
make receiver
./turbine/target/release/turbine --config site/turbine/broadcast.yaml
```

Before sharing the link, open it on a phone with Wi-Fi switched off. Check that you can hear a live call, switch channels and play a recording if enabled. If the page loads but live audio never connects, check the advertised address, WebRTC UDP port and [TURN settings](#runtime-configuration).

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

Keep a separate backup or private repository of `site/`. The [site guide](site.md) describes the layout. Git ignores the entire directory, the generated Fly configurations and `local/`. To use an existing overlay, clone its private repository directly into the empty `site/` path before running setup. Keep runtime credentials outside both repositories. The scanner never fetches an overlay automatically. Run `./setup --init` to populate an empty site. Setup imports `site/project.json` when available. Without a project, a fresh install prefers `site/catalog/` over the example. An explicit selection persists until you choose another with `--project` or `--region`. `./setup --region config/example` always selects the example.

```text
site/
  project.json      your region, systems and map assignments
  channels.csv      talkgroups
  beats.geojson     optional boundaries
  catalog/          region.json, systems.json, layers and optional worker prompts
  web/              optional replacement index.html, public/ and src/ files
  fly/              one complete Fly configuration per service, e.g. api.toml
  turbine/          radio YAML files for this installation
```

Build a site catalog with `python3 tools/region.py site/project.json site/catalog`. For a remote deployment add `CATALOG = "site/catalog"` under `[build.args]` in the Fly configuration. The backend target copies just the selected catalog into the image. For a web or home target, set `WEB_OVERLAY = "site/web"` to copy overrides onto the frontend before Vite builds it. Set `VITE_API_URL` for a separate API origin. Leave it empty for same-origin operation. Optional `VITE_CARTO_KEY` selects the CARTO basemap. `VITE_RECORDING_HOST` and `VITE_PLAYBACK_HOST` redirect unsigned clip downloads to a CORS-enabled host. All Vite settings are public to the browser.

The Docker context allows only the code, example, site catalog and specified frontend files. Keep private keys, raw exports, receiver YAML and deployment credentials outside image inputs. The catalog and browser configuration selected for a build travel to its builder. Anyone who can access the service can read its catalog.

### Customize the listener site

The default UI has no donation prompts. To personalize About, copy `web/src/components/SiteAbout.svelte` to `site/web/src/components/SiteAbout.svelte` and edit the copy. Use the same relative paths to override public icons or `index.html`. Only build overlays you trust. Frontend code runs in every listener’s browser.

Use `site/web/src/site.json` to feature an article or enable the Donate link and support dialog. Use HTTPS links and plain text.

```json
{
  "dispatchPrefix": "RPD",
  "citywideDispatch": { "42": [101, 102, 103, 104] },
  "feature": {
    "title": "How the scanner works",
    "url": "https://example.org/blog/receiver"
  },
  "support": {
    "url": "https://example.org/support",
    "title": "Support River Radio",
    "headline": "Help keep the receiver online.",
    "paragraphs": ["Contributions cover power and hosting."],
    "label": "Visit our support page"
  }
}
```

The featured article opens in a new tab from the welcome screen and the NoraSector menu. Omit `feature` or set it to `null` to remove it.

The optional `dispatchPrefix` turns a speaker labeled `Dispatch` on `RPD North` into `North Dispatch`. Omit the prefix to display aliases unchanged. Set `support` to `null` to leave contributions disabled.

For citywide priority recordings, set `citywideDispatch` to the full list of dispatch talkgroups per system. Include those same groups in Turbine’s `--watch-tones` list. The recording and replay views show the originating channel only when the saved alert patch covers that whole list. An empty map, a partial patch or a recording without that snapshot keeps the ordinary priority label. This setting does not change live routing or the listener’s channel selection.

Run `WEB_OVERLAY=site/web ./setup` to build with those files locally. Set the variable for each rebuild. Plain `./setup` builds the default UI. For Fly use the same build argument described above. The catalog is selected independently.

## Fly.io

### One app

Start with [fly/home.toml](../fly/home.toml) in `site/fly/home.toml`. Add your `app` at the top, set the region, and select the catalog under `[build.args]`. In `[env]` set `EXTERNALIP` to the app's dedicated public IPv4. On Fly, the tuner detects `FLY_APP_NAME`, binds to [fly-global-services](https://docs.fly.io/networking/udp-and-tcp) and advertises only the dedicated IPv4 for public UDP. The website can also serve HTTPS over IPv6. Keep one running machine for this setup. The template exposes HTTP, UDP 50000 for WebRTC and UDP 51820 for a WireGuard receiver. It leaves raw UDP 8642 private.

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

`tools/install-site` copies the TOMLs to `fly/<service>/fly.toml`. Edit the originals in `site/fly/` because reinstalling replaces those generated files. Deploy from the repository root with `fly deploy -c fly/api/fly.toml`, the `deploy` skill or `./fly/deploy.sh api web`. With no arguments, it deploys Redis, API, web, ingester and tuner, then the standalone ADS-B worker if its Fly configuration is installed. Use explicit service names to leave working infrastructure alone.

Give the API and tuner the same catalog, and all services the same Redis. Assign UDP 50000 and the dedicated IPv4 to the tuner, UDP 51820 and WireGuard to the ingester, HTTP 8090 to the API and HTTP 80 to nginx. Use a single tuner per public UDP endpoint. An independent preview needs separate Redis, PostgreSQL, application names, recording prefix and receiver destinations. Sharing the live Redis queue can send real listeners to a preview tuner.

### Switching the live tuner

For one standalone tuner, set `TUNER_HANDOFF = "true"` and `HTTPPORT = "8180"`
in its Fly environment. Use the `bluegreen` deployment strategy and a private
HTTP check on port 8180 at `/healthz`. Keep a single UDP service with the same
base port for `UDPMUXPORT`, `internal_port` and `port`. Allow that port and
the next one through client firewalls.

Run `python3 fly/deploy_tuner.py --check` to preview the port, then
`./fly/deploy.sh tuner` to deploy. The wrapper reads the live Machine's UDP
port and builds a temporary configuration for the other port. A direct
`fly deploy` skips port selection. Fly routes [distinct UDP ports](https://community.fly.io/t/per-port-udp-service-routing-is-now-available/26270)
to distinct Machines during the overlap. The API and browser learn the port
from the WebRTC answer.

The replacement binds UDP and subscribes to Redis before passing its check.
The current tuner keeps taking offers until Fly stops it. On shutdown it
releases the Redis lease and closes peer connections. Browsers reconnect
and retune automatically. A crashed tuner's lease expires after three seconds.
The first switch from a version without a lease waits for its old ten-second
metrics heartbeat to expire. Use a dedicated Redis deployment for this pair.
Exercise the transition locally with `node web/tests/handoff.mjs` from the
repository root with Docker and Playwright installed.

## Runtime configuration

| Component | Settings |
| --- | --- |
| Rust modes | `APP_MODE` selects `home`, `api`, `tuner`, `ingester`, `stats`, `adsb`, `scraper`, `summarizer`, `analyzer` or `check`. An explicit command argument takes precedence. `CONFIG_DIR` locates the catalog. |
| Redis | `REDISHOST` as `host:port` or a Redis URL. Optional `REDISUSERNAME`, `REDISPASSWORD`, `LOCALREDISHOST` for a read replica. |
| API | `DATABASE_URL` or `POSTGRESCONNSTRING`, `HTTPPORT`, optional `WEB_DIR`, `RECORDING_DIR`, `ADMIN_KEY`, `RECORDING_KEY`, `READ_KEY`, `CACHE_KEYS`, `HISTORY_KEYS` and `RECENT_RECORDINGS`. |
| S3-compatible storage | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_ENDPOINT_URL_S3`, `AWS_REGION`, `BUCKET_NAME`, `RECORDINGPREFIX` and `RECORDINGCDNURL`. Legacy `SPACESKEY`, `SPACESSECRET`, `SPACESENDPOINT` and `RECORDINGBUCKET` are accepted. Allow browser downloads from the UI origin. Leave `RECORDINGACL` unset for the bucket default. On stores that support object ACLs, `RECORDINGACL=public-read` makes each new recording public to anyone with the URL. |
| WebRTC | Tuner `UDPMUXPORT`, `EXTERNALIP` and optional `EXTERNALIPV6` outside Fly. `MAXCONNECTIONS` defaults to 50, `MAXTUNEDCHANNELS` to 12. `SYSTEMIDS` defaults to the catalog. On the API set both `CF_TURN_KEY_ID` and `CF_TURN_API_TOKEN` for temporary TURN credentials. |
| Receiver | Ingester `PORT` defaults to UDP 8642. Use a private network. Turbine's native YAML can also send directly to a remote ingester and recording endpoint. |

Clients send keys in `X-Api-Key`. An unset write key disables its corresponding writes. Use distinct random keys. Uploads and transcription delivery use `RECORDING_KEY`. Talker review, alias changes and transcription backfill use `ADMIN_KEY`. A summary writer can use either. Reads are public by default. `READ_KEY` provides compatibility with a deployed client using `VITE_API_KEY`. Such a key is visible in a public bundle. The catalog, health, static media, ice servers and several map endpoints remain public. Put a private installation behind access controls if needed.

For read-only operational checks from Codex, see [Health MCP](health-mcp.md).
The optional `/mcp` endpoint uses its own bearer token, `MCP_HEALTH_TOKEN`.

### Recording retention

By default the API keeps recording history indefinitely. To match a bucket
that expires audio after 90 days, set `RECORDING_RETENTION_DAYS=90` on the
API or home service. Omit the setting or use `0` to disable pruning.

Enabling this permanently deletes older recording rows, including transcripts,
speaker metadata and audio links. Back up PostgreSQL first. The cutoff uses UTC
call time, so delayed uploads can expire before the corresponding object.
Storage lifecycle rules handle audio files separately. Local audio files,
talker aliases and summaries are left alone.

The API checks on startup and hourly after each completed pass. One replica at
a time trims the Redis recording cache and deletes up to 2,000 expired rows
per database statement, pausing between batches. Check the API logs for
`Pruning expired recordings` and `Recording retention complete`. PostgreSQL
can reuse space after vacuuming. The disk volume stays the same size.

### Share recordings

For an internet deployment, set `READ_KEY` for browser clients, `CACHE_KEYS` for integrations and `HISTORY_KEYS` for trusted archive readers. Use a different random value for each key. Generate one with `openssl rand -hex 32`. Both lists accept comma-separated keys. Remove a key and restart the API to revoke it. Only the browser key goes into the web build as `VITE_API_KEY`. Anyone using the website can see that key.

| Credential | Recording access | Other permissions |
| --- | --- | --- |
| `READ_KEY` | Redis only | Browser tuning and alias lookup |
| One entry in `CACHE_KEYS` | Redis only | No additional permissions |
| One entry in `HISTORY_KEYS` | PostgreSQL including time-based history | No additional permissions |

All three honor the channel restrictions. An empty home setup with none of these settings allows public reads on the ordinary listing routes, including older pages. If you configure any of the three, ordinary readers are limited to Redis. Set `READ_KEY` to require a credential for those routes. The separate history endpoint always requires a history or admin key. Keep both private. Anyone with a media URL may still have direct access to that audio.

The API loads up to `RECENT_RECORDINGS` calls per channel (default 1,000) into Redis on startup. It maintains the index on uploads and late transcripts. The cap applies per channel and includes metadata, transcripts and audio URLs. Audio bytes stay in your media store. Quiet channels retain their entries. Set the same cap on each replica and size Redis for the number of channels times the cap. An empty cache or a page beyond its end returns an empty array for that channel. During startup results can be partial. A Redis error returns 503 for cache reads. These requests never refill from PostgreSQL.

Request the latest 20 calls with the key issued to an integration.

```sh
curl -H "X-Api-Key: $CACHE_KEY" \
  'http://127.0.0.1:8090/api/recordings/recent?system_id=42&tgids=101&limit=20'
```

This returns a newest-first array. A comma-separated list in `tgids` merges channels. Each call includes a UTC `timestamp` and `file_url`. The `transcription` may arrive later. Match updates by `correlation_id` when present or by system, channel and timestamp.

For per-channel pages use `/recordings/s42c101?limit=500&offset=500`. Read the array at `["42"]["101"]`. A single channel supports 500 calls per page. Multi-channel requests like `/recordings/s42c101c102` support 10 per channel. New calls can shift offsets. With a history key both listing routes query PostgreSQL directly.

Use the archive endpoint to read one channel over a stable time interval.

```sh
curl -H "X-Api-Key: $HISTORY_KEY" \
  'http://127.0.0.1:8090/api/recordings/history?system_id=42&tgid=101&since=2026-01-01T00:00:00Z&before=2026-01-02T00:00:00Z&limit=100'
```

Both RFC 3339 timestamps are optional. `since` is inclusive and `before` is exclusive. The result contains `recordings` in descending time order, `has_more` and `next_cursor`. When more calls exist, pass the cursor as the next `before` value, keeping the same channel and `since`. The default page size is 100 and the maximum is 500. Archived audio may expire sooner than its transcript.

## Optional workers

### Run map feeds inside the API

Use the existing API process to publish aircraft and Seattle Fire updates. In the Fly API configuration, add either or both settings to the existing `[env]` table.

```toml
API_ADSB_INTERVAL = "180"
API_SFD_INTERVAL = "60"
```

These intervals are in seconds. Omit a setting or use zero to disable that feed. This also works in `home` mode when the variables are passed to the scanner container. Aircraft polling requires a configured watchlist. Set `ADSB_API_KEY` on the API service if using a feeder key. Keep an API replica running while you want scheduled updates.

Replicas using the same Redis share one polling schedule per feed. On a provider rate limit, all replicas honor the delay for that feed. A Redis outage pauses these polls. If a replica stops mid-request, another can take over when its reservation expires. Live audio and recordings use their existing paths.

When switching, stop the corresponding standalone worker and remove its deployment configuration from `site/fly/` and `fly/<service>/fly.toml`. Avoid enabling the matching Compose profile at the same time. The standalone modes below remain available for separate deployments.

### Run standalone workers

- `adsb` uses `region.aircraft` keyed by uppercase six-digit ICAO hex codes, with `label` and `type` for each. It polls [adsb.lol](https://www.adsb.lol/docs/open-data/api) once for the whole list and stores expiring positions and trails. The keyless default is 180 seconds (480 calls per day). Positions expire after 60 seconds to avoid showing stale locations between sparse polls. For a feeder key, set `ADSB_API_KEY` and `ADSB_POLL_INTERVAL=15` in the Compose environment (5,760 requests per day). Standalone workers use `POLL_INTERVAL` in seconds. Choose an interval within your provider's quota. On a 429 the worker waits at least the requested `Retry-After` delay. Keep only one poller for a shared feed. A receiver UUID identifies a station and cannot authenticate HTTP requests.
- The `seattle` profile starts the Seattle Fire incident adapter. The scraper is specific to Seattle.
- `stats` exports tuner counts to InfluxDB with `INFLUXDBHOST`, `INFLUXDBORG`, `INFLUXDBBUCKET` and optional `INFLUXDBAUTHTOKEN`.
- Profiles `summarizer` and `analyzer` consume transcripts from the API. Supply transcripts through `POST /api/transcriptions` using a matching correlation UUID or recording timestamp. The receiver's separate transcriber integration is described in [Turbine](../turbine/README.md). Home mode only targets the local scanner.
- Use `API_URL`, `API_KEY` and optionally `SYSTEM_ID` for standalone workers. Set `region.summary_groups` to group names mapped to lists of department names, and `region.analyzer_tgids` to an optional list of TGIDs. Override prompts with `summarizer.md` or `analyzer.md` inside the catalog. Ollama is the default. Set `OLLAMA_URL` and `OLLAMA_MODEL` to a running model. Explicitly selecting `LLM_PROVIDER=claude` with `CLAUDE_API_KEY` sends transcript evidence to that service. Review proposed aliases manually before accepting them.
