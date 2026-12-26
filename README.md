# NoraSector

**Capture it all. Listen your way.**

NoraSector captures simultaneous, unencrypted P25 calls across the slice of spectrum your radio covers. It keeps each talkgroup separate, so everyone gets their own scanner in a browser.

Say fire dispatch and the north precinct start talking at the same time. You follow the fire call. Your neighbor hears the precinct. With recording enabled, either of you can go back and hear the other call, even if you weren’t tuned to that channel.

**[Run it all on your Mac mini](#run-it-all-on-your-mac-mini)**

Plug in an antenna and a supported software-defined radio (SDR). Your Mac decodes local P25 radio traffic, runs the web app and stores the recordings. You can listen privately without renting a server or setting up a cloud account.

**[Broadcast your radio over the internet](docs/deployment.md#broadcast-your-radio-over-the-internet)**

Keep the radio and antenna where reception is best. Send the audio to a server you control, then share a link. Listeners can tune in from a phone or laptop without installing an app or buying a radio.

## Try the scanner without a radio

Install Docker with Compose v2 and Python 3.10 or newer. Start Docker. For a fresh checkout, run the following commands. If you already have the source, run `./setup` from its root. On Windows use a WSL2 shell with Docker integration.

```sh
git clone https://github.com/norasector/norasector-rs.git
cd norasector-rs
./setup
```

Open [the scanner](http://127.0.0.1:8090) and select **Start listening**. The first build can take several minutes. A fresh install opens **River County**, a fictional catalog with four channels and two map areas. You can explore the controls and map immediately. The scanner stays silent until you connect a receiver.

## Run it all on your Mac mini

You'll need a HackRF or RTL-SDR, an antenna, and a compatible radio system within range. [Turbine](turbine/README.md), the included receiver, follows unencrypted P25 Phase I and II group calls on CQPSK simulcast systems. Listeners can choose among the channels your radio can receive within its capture bandwidth.

On macOS, Turbine runs directly on the Mac for USB access. Docker runs the scanner, PostgreSQL and Redis. Live audio and recordings stay on your machine by default. The map downloads background tiles from OpenStreetMap.

### 1. Set up the receiver

Install Docker with Compose v2 and Python 3.10 or newer if you skipped the demo. From the repository root, use Homebrew to install the receiver dependencies, then copy the starter files.

```sh
brew install rust hackrf librtlsdr opus
./setup --init
```

### 2. Add your channels and map

Edit your private [site folder](docs/site.md). Git ignores the entire folder. You can also clone a private deployment repository into `site/` instead of running `./setup --init`. The starter frequencies and channel numbers are fictional. The initialization step runs offline and leaves an existing site alone.

| File | What to change |
| --- | --- |
| `turbine/radio.yaml` or `turbine/hackrf.yaml` | Choose the RTL-SDR or HackRF file. Set its sample rate, center frequency and local site's control frequencies in Hz. |
| `channels.csv` | Enter the talkgroup IDs, names and departments you want to list. |
| `project.json` | Match the system ID in your receiver file, choose starter channels and set the map center. |
| `beats.geojson` | Replace the sample boundaries with your own. You can omit `maps` from `project.json` to start without boundaries. |

You can enter the channels yourself or import a CSV from [RadioReference](https://www.radioreference.com/). The maintainer has paid about **$15** for access when refreshing the data. Check current pricing before buying. There is no RadioReference login or subscription requirement in NoraSector.

[Build a region](docs/regions.md) walks through talkgroup IDs, starter packs, exporting a precinct layer from QGIS, matching beats to dispatch channels, and checking the result. With Codex you can also use `$norasector-channels` and `$norasector-maps` with your local source files. Both use the same importer as the command line.

### 3. Start listening

Connect the radio, start Docker and run the following command. It builds the scanner, creates local credentials, prepares the database, imports your region and starts Turbine.

```sh
./setup --receiver
```

The command above uses `site/turbine/radio.yaml`. For a HackRF run `./setup --receiver site/turbine/hackrf.yaml` instead.

Open [the scanner](http://127.0.0.1:8090), pick a starter pack and select **Start listening**. When a call comes in, the scanner shows which channel you’re hearing.

Turbine runs in the foreground. Ctrl-C stops the radio and leaves the scanner running. Use the same command after editing your channels or map. Use the [home network settings](docs/deployment.md#compose) to listen from other devices on your Wi-Fi.

## Manage your scanner

| Task | Command |
| --- | --- |
| Start or refresh the active site | `./setup` |
| Restart without rebuilding the image | `./setup --no-build` |
| Validate your site catalog | `./setup --check` |
| Switch back to your own project | `./setup --project site/project.json` |
| Use a previously built catalog | `./setup --region local/my-catalog` |
| Check readiness | `curl http://127.0.0.1:8090/healthz` |
| Stop, keeping Postgres and recordings | `./setup --stop` |

The scanner binds to loopback by default. Keep `local/home.env` private and back it up with your database and recordings. It contains the generated PostgreSQL password, upload key and admin key. `local/setup.json` remembers the active catalog. Use a separate Compose project and ports for an independent installation.

## Linux and other receivers

On Linux, use the [native receiver dependencies](turbine/README.md#build-and-run) with the same setup commands. Only one process can open a radio at a time.

`lsusb` shows the bus and device numbers. To run the receiver in Docker, pass the exact device node. This example uses bus 001 and device 005.

```sh
./setup --receiver --usb-device /dev/bus/usb/001/005
```

Already have a receiver? It can send framed Opus to UDP 8642 and upload calls to `POST /recordings` with `X-Api-Key` set to the recording key. See the [wire format and development guide](docs/development.md).

## Deployment and licenses

One Rust process handles the API, audio ingestion and WebRTC on a home installation. The same binary can run those services separately. See [Deploy with Compose or Fly](docs/deployment.md) for storage, custom site settings, TURN and optional workers. Speech transcription requires an external transcriber.

The scanner, web UI, setup tools and examples use the [MIT license](LICENSE). [Turbine](turbine/LICENSE) is a separate GPL-3.0-or-later program. The shared [audio message schema](protocol/opus_frame.proto) retains its [Apache-2.0 license](protocol/LICENSE). See [notices and provenance](NOTICES.md).

Want to help? See [contributing](CONTRIBUTING.md) for local tests, example data and release checks.
