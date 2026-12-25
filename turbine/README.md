# Turbine in Rust

Turbine receives clear P25 Phase I and Phase II group calls on CQPSK
simulcast systems. It follows the broadcast band plan and can receive
several voice carriers within one SDR capture. The receiver, modem, error
correction, and IMBE and AMBE-2250 decoders are written in Rust.

This copy is based on Rust Turbine revision `17ea22ec458c7a4a24b02ce8fd30f0742fc4d9c5` with NoraSector home integration. See [LICENSE](LICENSE).

This port follows [Go Turbine at 0695486](https://github.com/norasector/turbine/tree/0695486032985b27cea064b2e71c1f654abe150f).
[Receiver replay results](PERFORMANCE.md) include a comparison of the Opus
payloads and talkgroup metadata.

## Build and run

On macOS with Homebrew, install Rust and the native drivers and codecs.

```sh
brew install rust hackrf librtlsdr opus
make build
make test
hackrf_info
./target/release/turbine -config ../site/turbine/hackrf.yaml -debug
```

The build uses Cargo and the system libraries for HackRF, RTL-SDR, Opus
and curl. The tests use loopback sockets and a recording encoder. Recording
uses FFmpeg when available and falls back to `/usr/bin/afconvert` on macOS.
On Linux install the corresponding development packages and FFmpeg. The
tested host is macOS on Apple Silicon.

From the repository root, run `./setup --init` to copy [the samples](../examples/river/) into [site/](../site/START_HERE.md). Edit the frequencies and device in `site/turbine/radio.yaml` for RTL-SDR or `site/turbine/hackrf.yaml` for HackRF. Run `./setup --receiver` for RTL-SDR or `./setup --receiver site/turbine/hackrf.yaml` for HackRF. This starts the scanner and runs Turbine with `--home`. This overrides UDP and recording destinations and disables external metrics. Keep raw capture and playback paths out of your live configuration.
The default config path is `turbine.yaml`. On a multi-radio host, set
`hackrf_serial` to the intended radio's full 32 hexadecimal digits in
quotes. With no serial the receiver opens the first HackRF. Only one
process can own a radio at a time.

A valid control channel produces `P25 TSBK decoded`, followed by identifier
updates and grants. Phase II traffic produces `TDMA PTT`, `TDMA ESS` and
`TDMA speech` logs. SIGINT and SIGTERM stop capture and flush queued
audio. A five-second HackRF stall or a USB queue overrun exits with an
error so a supervisor can restart the receiver.

## Configuration

Go P25 YAML files can be used directly. Frequencies and sample rates are
in Hz. Keep control channels at least 25 kHz inside each capture edge.

| Setting | Behavior |
| --- | --- |
| `device` | `hackrf` by default, `rtlsdr` with `rtlsdr_device_index`, or `file` |
| `lna_gain`, `vga_gain`, `rf_amp_enabled` | HackRF defaults to 32 dB LNA for a zero or omitted value, device VGA default, and RF amp on |
| `hackrf_filter_bandwidth` | Optional analog filter width in Hz. Defaults to `sample_rate`. Choose a supported width that covers the control and voice channels, with room at both edges. |
| `sample_rate`, `center_freq` | One wideband input, 200 kS/s minimum, up to 20 MS/s for HackRF or file, 2 MS/s for RTL-SDR |
| `systems` | Unique positive `id`, `system_type: p25` and one or more `control_freqs` per system |
| `output_rate` | Mono PCM at 8000, 12000, 16000, 24000 or 48000 Hz |
| `output_destinations` | List of UDP `host` and `port` pairs |
| `record_location` | Capture raw HackRF IQ only, replacing the specified file |
| `playback_location` | Replay signed, interleaved 8-bit HackRF IQ in real time, overriding `device` |
| `recording` | Optional call recording and delivery, described below |
| `influxdb` | Optional `host`, `organization` and `bucket` for InfluxDB v2 receiver metrics |

### Two P25 sites on one receiver

Each `control_freqs` list describes the primary and alternate controls
for one site. To add a second site for the same system, set
`fallback_control_freqs` as shown in the [HackRF example](../examples/river/hackrf.yaml).
Use the second site's control channels and keep the two lists distinct.
All control and voice carriers must fit in the same capture. Each site
tracks its own control lock, channel assignments and voice decoders.
Both sites decode every transfer, so budget CPU for both sets of carriers.

The first decoded audio on a talkgroup starts a selection window.
Primary audio passes immediately. Fallback audio waits 250 ms, giving
the primary time to start the same call. Once a site supplies audio,
the receiver sticks with it until that site goes quiet on the talkgroup
for 600 ms. Different groups can use different sites simultaneously.
Both the streamer and recorder receive the same selected PCM, with
the original system and talkgroup IDs. Omit the fallback list to run
only one site without buffering.

This is a fixed preference. A weak primary can still win if it produces
audio, and switching sites after a long gap can omit part of a call.
The receiver does not align or combine individual speech frames across
sites. Use `--debug` to see `P25 fallback selected` messages. The
site-specific decode logs include bursts discarded during selection.

### Checking reception

Start with the control and voice carriers inside the analog filter.
Use `--debug` to compare Phase II voice errors across carriers. In debug logs,
`ambe_rejected` counts frames rejected before concealment out of
`ambe_frames` in each decoded speech burst. A burst lost before framing
contributes to neither count.

Use `--capture new.cs8` to save IQ while decoding. It requires a new path.
At 12 MS/s a capture consumes 24 MB per second. Stop with Ctrl-C. For
replay, keep the original center and sample rate, point outputs to
loopback, and omit recording and InfluxDB unless using isolated test
destinations. A replay with live destinations can duplicate traffic.

### Streaming

Each UDP datagram contains a two-byte little-endian payload length and
one [TaggedOpusFrame](../protocol/opus_frame.proto) protobuf from
[turbine-common](https://github.com/norasector/turbine-common). It identifies the system, talkgroup, source,
duration in microseconds, UTC timestamp, frame number and Opus data.

Each system and talkgroup pair has its own mono Opus VOIP encoder,
sequence counter and pacing deadline. Speech originates at 8 kHz.
The encoder uses narrowband and 5% expected packet loss. Normal packets
are 40 ms. A source change, idle flush or end of input can also produce
a 20 ms packet.

### macOS live streaming

For live audio under a macOS LaunchAgent, put this setting at the top
level of its plist. It helped the receiver meet 40 ms packet deadlines
on Apple Silicon. A foreground run from Terminal needs no plist.

```xml
<key>ProcessType</key>
<string>Interactive</string>
```

Watch for `UDP backlog, dropping audio` in stderr. The shutdown line
`stream dropped=0` covers a separate queue. The [replay tool](PERFORMANCE.md#repeat-with-a-new-capture)
reports packet timing errors per talkgroup, gaps of at least 230 ms
and UDP backlog drops. Compare the same IQ capture across runs.

### Recording

For local recording, use only `local_path`. Turbine writes an 8 kHz mono
WAV and a JSON speaker timeline under `<local_path>/<system>/YYYY/MM/DD`.
To also deliver to NoraSector, configure the endpoints and set
`NORASECTOR_API_KEY` in the environment.

```yaml
recording:
  local_path: /absolute/path/shared/with/transcriber
  spool_path: /absolute/path/private/to/this/receiver
  server: https://example.invalid
  transcribe_url: http://127.0.0.1:8091/transcribe
```

Each call closes after two seconds of inactivity or 120 seconds of audio.
Calls under 400 ms are discarded. Source positions use seconds of recorded
audio. Uploads send metadata and AAC in M4A to `/recordings`. After the
upload succeeds, transcription receives the shared WAV path and correlation
ID. With only a transcription endpoint, the upload step is skipped.

Each job is published by renaming a staging directory to `<uuid>.pending`.
The manifest preserves the Go field names. Failed deliveries retry after
five seconds with backoff up to five minutes. Use a dedicated spool for
each receiver and destination. Pending recordings have no size or age
limit. Monitor disk space, and keep the spool outside cleanup trees.

## Threading and architecture

On little-endian ARM64 with NEON the P25 mixer reuses short oscillator
cycles and processes four IQ pairs per iteration. The receiver selects
the scalar path automatically on other platforms and for offsets that
lack a short cycle. No configuration changes are required. See the
[mixer benchmark](PERFORMANCE.md#arm64-mixer-benchmark) for CPU,
memory and packet timing measurements.

1. The HackRF USB callback copies valid bytes into a bounded 16-transfer
   queue. File and RTL-SDR reads feed the same signed IQ interface.
2. Each `RadioSystem` receives the IQ buffer by shared reference and
   produces tagged PCM. P25 keeps control lock, band plans, grants,
   demodulators and vocoders in `src/p25`. To add a system, implement
   `RadioSystem` and register its YAML type in `src/main.rs`.
3. The receiver normally decodes each transfer on the input thread.
   If decoding takes at least 75% of two consecutive transfer intervals
   or twice the interval for a single transfer, it enables the Rayon pool
   for 250 ms of signal time. Independent carriers and sites can then run
   in parallel. Each carrier keeps its decoder state across switches.
   Both Phase II slots share a 6000-symbol/s modem, with independent
   signaling, speech predictors and resamplers. Phase I uses 4800 symbols/s.
4. The receiver applies grant changes between transfers. One second
   without a CRC-valid block restarts control scanning. Phase I and
   Phase II grants expire after three and two seconds respectively.
   These clocks use the input sample count.
5. Bounded queues carry shared PCM to the UDP and recording threads.
   UDP uses one scheduler with independent per-talkgroup deadlines.
   Two encoding workers and a separate delivery thread handle calls.
   An output that falls behind can drop its own segments. Shutdown
   logs queue drops and receiver totals.

## Scope and checks

The receiver supports standard and explicit grants and Motorola regroup
grants. It follows the granted talkgroup without expanding patch membership.
Phase I requires verified clear signaling. Phase II follows Go's late-entry
behavior and forwards received speech while encryption status is unknown.
Encrypted signaling mutes the call. Damaged or late signaling can therefore
let scrambled noise through. No encrypted voice is decrypted.

SmartNet, the legacy SmartNet visualization server and C4FM are outside
this port. P25 uses fixed on-air rates. Legacy YAML fields such as
`symbol_rate` and `voice_bandwidth` are accepted for compatibility.
Physical RTL-SDR reception has not been validated on the test Mac.

`make test` runs formatting checks, Clippy and the test suite. The tests
cover damaged signaling, adjacent clear and encrypted slots, OP25 sample
vectors, transfer boundaries, source changes, every output rate, a
multi-carrier IQ replay through a real UDP socket and Opus decoder,
site selection with overlapping and missing calls, local
recording, retry after an HTTP failure, InfluxDB batching and UDP pacing.

## License and attribution

GPL-3.0-or-later. See [LICENSE](LICENSE). This implementation and its
test vectors derive from Go Turbine, OP25, trunk-recorder and mbelib.
The vocoder [tables](src/p25/vocoder/tables.rs) retain the OP25 and
mbelib notices. Phase II burst tables credit Max H. Parke and OP25.
