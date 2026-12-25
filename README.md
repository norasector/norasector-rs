# NoraSector

Run a radio scanner on your own computer. Listen in a browser, pin a priority channel, explore dispatch areas on a map, and replay recent calls. One Rust process handles the API, audio ingestion and WebRTC. The same binary runs those services separately on a server.

## Start on this computer

Install Docker with Compose v2 and Python 3.10 or newer. Start Docker, open a terminal in this directory and run the following command. On Windows use a WSL2 shell with Docker integration.

```sh
./setup
```

Open [the scanner](http://127.0.0.1:8090) and select **Start listening**. First launch builds the Svelte frontend and Rust backend, generates local credentials, migrates PostgreSQL and checks connectivity to Redis. The first compile can take several minutes. You can close the terminal after the address appears.

A new checkout opens **River County**, a fictional catalog with four channels and two map areas. You can explore it immediately. **Live audio requires a receiver** within range of the system. The example contains no live feed or prerecorded calls.

| Task | Command |
| --- | --- |
| Start or update, keeping your catalog and data | `./setup` |
| Restart without rebuilding the image | `./setup --no-build` |
| Check a CSV and map project | `./setup --project examples/river/project.json --check` |
| Import and start your project | `./setup --project local/my-area/project.json` |
| Use a previously built catalog | `./setup --region local/my-catalog` |
| Check readiness | `curl http://127.0.0.1:8090/healthz` |
| Stop, keeping Postgres and recordings | `./setup --stop` |

The scanner binds to loopback by default. Keep `local/home.env` private and back it up with your database and recordings. It contains the generated PostgreSQL password, upload key and admin key. `local/setup.json` remembers the active catalog. Use a separate Compose project and ports for an independent installation.

## Add your own channels and map

```sh
mkdir -p local
cp -R examples/river local/my-area
# Edit project.json, channels.csv, and the optional boundary files.
./setup --project local/my-area/project.json
```

You can type the channel rows yourself or import an export from [RadioReference](https://www.radioreference.com/). The maintainer has paid about **$15** for access when refreshing the data. Check current pricing before buying. There is no RadioReference login or subscription requirement in NoraSector.

[Build a region](docs/regions.md) walks through talkgroup IDs, starter packs, exporting a precinct layer from QGIS, matching beats to dispatch channels, and checking the result. With Codex you can also use `$norasector-channels` and `$norasector-maps` with your local source files. Both use the same importer as the command line.

## Receive radio traffic

The optional [Rust Turbine receiver](turbine/README.md) follows clear P25 Phase I and II group calls. Connect a supported HackRF or RTL-SDR and an appropriate antenna. Edit `local/my-area/radio.yaml` for your device, sample rate, center frequency and control frequencies in Hz. Its system ID must match `project.json`. Frequencies must fit the capture bandwidth. A list of talkgroups alone cannot tune an SDR.

On macOS or Linux with the [native dependencies](turbine/README.md#build-and-run) installed, start the whole system with one command.

```sh
./setup --project local/my-area/project.json --receiver local/my-area/radio.yaml
```

Turbine runs in the foreground. Ctrl-C stops the radio and leaves the scanner running. Subsequent starts only need `./setup --receiver local/my-area/radio.yaml`. Home mode directs audio and recording uploads to this scanner and stores pending calls under `local/spool`. Use absolute paths for file replay. Only one process can open a radio.

On Linux, `lsusb` shows the bus and device numbers. To run the receiver in Docker, pass the exact device node. This example uses bus 001 and device 005.

```sh
./setup --receiver local/my-area/radio.yaml --usb-device /dev/bus/usb/001/005
```

Already have a receiver? It can send framed Opus to UDP 8642 and upload calls to `POST /recordings` with `X-Api-Key` set to the recording key. See the [wire format and development guide](docs/development.md).

## Deployment and licenses

[Deploy with Compose or Fly](docs/deployment.md) explains storage, private site overlays, single-machine and split deployments, TURN and worker modes. The optional workers start separately. Speech transcription requires an external transcriber.

The scanner, web UI, setup tools and examples use the [MIT license](LICENSE). [Turbine](turbine/LICENSE) is a separate GPL-3.0-or-later program. The shared [audio message schema](protocol/opus_frame.proto) retains its [Apache-2.0 license](protocol/LICENSE). See [notices and provenance](NOTICES.md).
