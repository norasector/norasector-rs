# Turbine in Rust

Turbine receives clear P25 Phase I and Phase II group calls on CQPSK
simulcast systems. It follows the broadcast band plan and can receive
several voice carriers within one SDR capture. The receiver, modem, error
correction, and IMBE and AMBE-2250 decoders are written in Rust.

This copy is based on Rust Turbine revision `b7bb63610e66a036bf60f1b270ae6e91036c22d6` with NoraSector home integration. See [LICENSE](LICENSE).

This port follows [Go Turbine at 0695486](https://github.com/norasector/turbine/tree/0695486032985b27cea064b2e71c1f654abe150f).
[WSP replay results](PERFORMANCE.md) include a comparison of the Opus
payloads and talkgroup metadata.

## Build and run

On macOS with Homebrew, install Rust and the native drivers and codecs.

```sh
brew install rust hackrf librtlsdr opus
make build
make test
hackrf_info
./target/release/turbine -config ../local/radio.yaml -debug
```

The build uses Cargo and the system libraries for HackRF, RTL-SDR, Opus
and curl. The tests use loopback sockets and a recording encoder. Recording
uses FFmpeg when available and falls back to `/usr/bin/afconvert` on macOS.
On Linux install the corresponding development packages and FFmpeg. The
tested host is macOS on Apple Silicon.

Copy [the sample](../examples/river/radio.yaml) to `../local/radio.yaml` and set the frequencies and device first. From the repository root, `./setup --receiver local/radio.yaml` starts the scanner and runs Turbine with `--home`. This overrides UDP and recording destinations and disables external metrics. Keep raw capture and playback paths out of your live configuration.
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
| `sample_rate`, `center_freq` | One wideband input, 200 kS/s minimum, up to 20 MS/s for HackRF or file, 2 MS/s for RTL-SDR |
| `systems` | Unique positive `id`, `system_type: p25` and one or more `control_freqs` per system |
| `output_rate` | Mono PCM at 8000, 12000, 16000, 24000 or 48000 Hz |
| `output_destinations` | List of UDP `host` and `port` pairs |
| `record_location` | Capture raw HackRF IQ only, replacing the specified file |
| `playback_location` | Replay signed, interleaved 8-bit HackRF IQ in real time, overriding `device` |
| `recording` | Optional call recording and delivery, described below |
| `influxdb` | Optional `host`, `organization` and `bucket` for InfluxDB v2 receiver metrics |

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

1. The HackRF USB callback copies valid bytes into a bounded 16-transfer
   queue. File and RTL-SDR reads feed the same signed IQ interface.
2. Each `RadioSystem` receives the IQ buffer by shared reference and
   produces tagged PCM. P25 keeps control lock, band plans, grants,
   demodulators and vocoders in `src/p25`. To add a system, implement
   `RadioSystem` and register its YAML type in `src/main.rs`.
3. A persistent Rayon pool runs independent carriers in parallel. A
   single locked control channel can run inline. Each worker owns its
   carrier state for the duration of the transfer. Both Phase II slots
   share a 6000-symbol/s modem, with independent signaling, speech
   predictors and resamplers. Phase I uses 4800 symbols/s.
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
Physical RTL-SDR reception has not been validated on aether.

`make test` runs formatting checks, Clippy and the test suite. The tests
cover damaged signaling, adjacent clear and encrypted slots, OP25 sample
vectors, transfer boundaries, source changes, every output rate, a
two-carrier IQ replay through a real UDP socket and Opus decoder, local
recording, retry after an HTTP failure and InfluxDB batching.

## License and attribution

GPL-3.0-or-later. See [LICENSE](LICENSE). This implementation and its
test vectors derive from Go Turbine, OP25, trunk-recorder and mbelib.
The vocoder [tables](src/p25/vocoder/tables.rs) retain the OP25 and
mbelib notices. Phase II burst tables credit Max H. Parke and OP25.
