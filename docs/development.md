# Development

## Components

```text
Turbine or another receiver
  ├─ UDP Opus ──> ingester ──> Redis pub/sub ──> tuner ──> WebRTC listeners
  └─ HTTP calls ─────────────> API ──> PostgreSQL + local disk or S3
                               ↕
                 Svelte UI and optional workers
```

The API pushes SDP offers to `tuner:sdp-requests` on Redis and waits on a request-specific reply list. The tuner owns the peer connection. It decodes each Redis message once and broadcasts it over a bounded queue. Each listener tracks its own tuned set, priority, active speaker and 300 ms channel hold. A lagging listener skips stale frames. Source ID zero explicitly clears an earlier speaker. The dedicated `tune-and-now-playing` data channel carries immediate identity changes. Bulk activity and site updates use the server data channel.

Live audio uses one UDP datagram per Opus frame. The first two bytes are the little-endian length of the remaining [TaggedOpusFrame](../protocol/opus_frame.proto) Protobuf payload. [Frame](../backend/src/ingester.rs) has wire tags 1–7 for system ID, TGID, source ID, duration in microseconds, Protobuf timestamp, frame number and Opus bytes. Within each ingest shard, FIFO processing preserves call order. The ingester publishes `sysid:<system>:tgid:<tgid>` and `sysid:<system>:active_channel`. The activity event and frame are different messages.

The [compatibility fixture](../tests/fixtures/opus-frame.bin) is a full UDP payload produced with the pinned turbine-common Go binding and deterministic Protobuf encoding. It includes a nonzero timestamp, a frame number of 2³² and a three-byte Opus silence packet. Turbine must reproduce it byte for byte and the backend must decode all seven fields. Run both test suites when changing the wire format. Keep existing field numbers stable. No Go or Protobuf compiler is needed for normal builds.

Uploads are multipart requests to `POST /recordings` containing JSON metadata and an M4A audio part. The API stores UTC call metadata in PostgreSQL and the media in a separate store. Recordings and transcription updates travel on Redis. History queries read PostgreSQL directly. A transcriber posting before its matching upload receives HTTP 409 and should retry. [tests/api.py](../tests/api.py) exercises the request and response formats with local fixtures.

## Web and native Rust

Use Rust 1.95 or newer for the scanner with the checked-in lockfile.

For normal UI work run `./setup`, then `cd web && npm ci && npm run dev`. Vite proxies the API and media paths to 127.0.0.1 port 8090. Use a current Node 22+ release. For standalone native development, start only the data services. The commands below assume default ports are free and use a separate project.

```sh
docker compose -p nora-dev -f docker-compose.yml -f compose.dev.yml up -d postgres redis flyway
docker compose -p nora-dev -f docker-compose.yml -f compose.dev.yml wait flyway
export REDISHOST=127.0.0.1:16379
export DATABASE_URL='postgres://norasector:localdev@127.0.0.1:15432/norasector?sslmode=disable'
export CONFIG_DIR=config/example
make build
backend/target/debug/norasector home
```

Run Vite in another terminal. Native mode discovers ICE candidates by default. Leave `EXTERNALIP` and `UDPMUXPORT` unset for native local development. Docker Desktop needs the explicit port mapping and loopback address provided by the home stack. To run separately, start `api`, `tuner` and `ingester` in different terminals with the same environment. Stop the native processes before starting the home stack. To stop the development infrastructure use `docker compose -p nora-dev -f docker-compose.yml -f compose.dev.yml down`.

## Checks

```sh
make test
make -C turbine test
cd web
npm ci
npm run check
npx playwright install chromium webkit
npm test -- --workers=4
cd ..
tools/integration
```

`make test` checks formatting, Clippy, the sample catalog, Rust unit tests and importer tests. Receiver tests require [native libraries](../turbine/README.md#build-and-run) and a recording encoder. The UI suite simulates network events and media. `tools/integration` uses Docker, the native Rust toolchain, receiver dependencies and Chromium. It runs an isolated Compose stack, writes test calls, runs the optional workers against HTTP fixtures, checks two real browser peer connections using silent Opus packets, and replays a synthetic receiver capture through recording delivery. It repeats the browser test with a second network interface and a local `fly-global-services` alias to catch duplicate ICE candidates. No Fly account is needed. It requires free TCP ports 18090, 15432 and 16379 and UDP ports 18642 and 18181.

For a real installation inspect `/healthz`, `/api/region` and `/systems/<id>`. Health checks PostgreSQL and Redis. Check SDR signal quality separately. If the UI connects without activity, verify the receiver logs, radio system ID, control channel lock and UDP destination. If SDP succeeds but the UI stays disconnected, check the advertised IP, UDP mapping and client network. A missing transmitter ID appears as an unknown speaker.
