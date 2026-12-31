# Turbine in Rust

Turbine uses **one wideband SDR per process** to receive simultaneous
unencrypted P25 Phase I and II group calls on CQPSK simulcast systems.
It follows call assignments on the control channel and decodes the voice
carriers from the same continuous I/Q stream.

**HackRF is the recommended receiver.** We’ve [tested it on air](PERFORMANCE.md#live-check).
The RTL-SDR input is experimental. The tests load its configuration, but
we haven’t verified live P25 reception with an RTL-SDR.

This copy is based on Rust Turbine revision `17ea22ec458c7a4a24b02ce8fd30f0742fc4d9c5` with NoraSector home integration. See [LICENSE](LICENSE).

This port follows [Go Turbine at 0695486](https://github.com/norasector/turbine/tree/0695486032985b27cea064b2e71c1f654abe150f).
[Receiver replay results](PERFORMANCE.md) include a comparison of the Opus
payloads and talkgroup metadata.

For the experimental Apple Silicon receiver, assembly modem and shared
12 MS/s channelizer, see [Turbine on the M1](m1/README.md).

## Planning one capture

Look up the primary control, alternate control and voice frequencies for
one site. Subtract the lowest frequency from the highest and leave room
at both edges. Choose a center frequency and sample rate that cover that
span. If you set a narrower analog filter, the signals must fit inside
that filter too.

For example, a site using **851.25 to 854.25 MHz** spans 3 MHz. The
[HackRF example](../examples/river/hackrf.yaml) centers on 852 MHz and
uses a 6 MHz filter at 12 MS/s. Its nominal filter range is 849 to
855 MHz. Turbine’s 2 MS/s limit for the [RTL-SDR input](../examples/river/radio.yaml)
can’t cover that whole site, even if the control channel comes in clearly.

List only control frequencies in `control_freqs`. Turbine learns the
voice frequencies as calls are assigned. It skips assignments outside
the capture instead of retuning away from other active calls. To cover
separate bands, run a second Turbine process with its own radio and YAML.
Both can send audio to the same NoraSector ingester.

## Build and run

For a home scanner, follow the [Mac mini quick start](../README.md#run-it-all-on-your-mac-mini).
From the repository root, `./setup --init` copies the [examples](../examples/river/)
into [site/](../docs/site.md). Edit the receiver file for your site before starting it.

| Radio | Command from the repository root |
| --- | --- |
| HackRF (recommended) | `./setup --receiver site/turbine/hackrf.yaml` |
| RTL-SDR (experimental) | `./setup --receiver site/turbine/radio.yaml` or `./setup --receiver` |

These commands start the scanner and run Turbine with `--home`, which
overrides UDP and recording destinations and disables external metrics.
Keep raw capture and playback paths out of your live configuration.

To build and test Turbine on its own, run the following from `turbine/`
on macOS with Homebrew. The last command opens the HackRF using your
edited configuration and its configured destinations.

```sh
brew install rust hackrf librtlsdr opus
make build
make test
hackrf_info
./target/release/turbine -config ../site/turbine/hackrf.yaml -debug
```

The build links both SDR libraries, Opus and curl. The tests use loopback
sockets and a recording encoder. Recording uses FFmpeg when available
and falls back to `/usr/bin/afconvert` on macOS. On Linux install the
corresponding development packages and FFmpeg. The tested host is macOS
on Apple Silicon.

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

Go P25 YAML files can be used directly. Use Hz for frequencies and
samples per second for sample rates. Keep control channels at least
25 kHz inside each capture edge.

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
A confirmed three-beep dispatch alert also starts a new recording at the
first beep, even if the speaker stays the same. An incomplete sequence
stays in the original call.
Calls under 400 ms are discarded. Source positions use seconds of recorded
audio. Uploads send metadata and AAC in M4A to `/recordings`. After the
upload succeeds, transcription receives the shared WAV path and correlation
ID. With only a transcription endpoint, the upload step is skipped.

Each job is published by renaming a staging directory to `<uuid>.pending`.
The manifest preserves the Go field names. Failed deliveries retry after
five seconds with backoff up to five minutes. Use a dedicated spool for
each receiver and destination. Pending recordings have no size or age
limit. Monitor disk space, and keep the spool outside cleanup trees.

## Adding an SDR

With a current frontier coding model, an agent should be able to add
another SDR fairly easily if the device already has a documented driver
that streams I/Q samples. The P25 decoder, audio transport and browser
all use the same downstream path regardless of the radio.

1. Register the device and validate its settings and sample rates in
   [`src/config.rs`](src/config.rs).
2. Add a branch to `input::run` in [`src/input.rs`](src/input.rs). Use
   `rtl` as a starting point for a blocking reader or `hackrf` for callbacks.
   Send complete, interleaved signed 8-bit I/Q pairs to `consume` at the
   configured sample rate. Respect `STOP` and release the device on exit.
3. Document any new driver dependencies, update the [Dockerfile](Dockerfile)
   as needed and add a sample configuration and tests.

Run `make test` in `turbine/`. Then verify control lock, simultaneous
voice calls and clean shutdown on the actual radio before calling it
field-tested.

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

## P25 patches and announcements

Turbine tracks talkgroups that a dispatcher temporarily combines into a
supergroup. It reads Motorola regroup adds and deletes (MFID 0x90) and
clear group-addressed Harris regroup commands (MFID 0xA4) from CRC-checked
control blocks and supported Phase II associated signaling. The receiver
keeps separate membership for each system, site and network access code.
Repeated announcements refresh each member independently. A delete or
reassignment takes effect immediately. Members expire after 20 seconds
of input without a refresh, including during file replay.

Turbine decodes the assigned voice carrier once. It sends the audio to
the on-air talkgroup and each announced member, before primary/fallback
site selection. A call on a member alone stays on that member. Each
destination has its own UDP sequence and recording under the existing
single-talkgroup protocol. Patches therefore increase Opus encoding,
recording storage and uploads. A local recording's JSON lists original
talkgroups in `patch_sources` when it includes relayed audio. The optional
`emergency` field records a detected emergency indication. Older servers
can ignore these fields and still receive the call under each talkgroup.

Look for `P25 patch add`, `P25 patch delete`, `P25 patch expired` and
`P25 emergency grant` on stderr. The sample counter follows radio time.
`unix_ms` records processing time, including during replay. A one-way
announcement reaches the member channels when the system signals the
regroup. An alert tone, a radio ID or an emergency flag alone cannot
identify those members. Turbine ignores individual radio regroup commands
and never silences other channels based on an emergency flag.

### Live patch display

With a live radio, a recording server and the recording key in
`NORASECTOR_API_KEY`, add `--publish-patches` to show **Patched with**
on the scanner. File replay cannot publish. This option is independent
of event capture and audio routing.

The receiver posts the full set of talkgroup pairs to `/api/patches`
on each change and every five seconds. A background thread handles HTTP.
Each snapshot contains the system, site role, talkgroup numbers and any
confirmed air-hold timings. Individual radio IDs stay on the receiver.
The API filters the pairs against the playable catalog. Each site's
snapshot expires after 15 seconds without an update. A connected,
visible browser checks for changes every four seconds, including during
silence. Listeners keep their original channels and priority selection.

### Air held

With event history, tone watches and live patch publication enabled, the
receiver can also report a repeated channel marker. Use `--watch-holds`
for channels that should only display holds. Reserve `--watch-tones` for
channels that also need three-beep priority detection and general tone
capture. Each flag accepts a comma-separated list of `SYSTEM:TGID` pairs.
Use separate groups for each list.

Two roughly half-second 687.5 Hz tones on the same on-air group and NAC
from the same source must recur 10 or 20 seconds apart (±750 ms). Speech
can mask an intervening marker. Each 20 ms frame contributes at most once,
using AMBE tone ID 22 when present and the acoustic detector otherwise.
A coded marker can span up to four missing frames. It still requires 18
observed frames of tone and cannot exceed 32 frames including gaps.
The display measures elapsed time from the first detected marker and clears
23 seconds after the last one. It can lag a spoken release or expire during
extended speech. Markers do not trigger broadcasts or alter playback.

When a watched member receives audio through a patch, the receiver watches
the on-air supergroup for holds as well. Both the display and the signaling
journal follow the same one-way links as the audio. A direct member call
cannot set a hold on the other members. Removing a link removes any
inherited hold from the next snapshot. Patch membership never enables
three-beep detection on another group.

The receiver includes optional `air_held` triples of talkgroup, elapsed
milliseconds and remaining milliseconds in its ordinary snapshot. The
scanner requests `GET /api/patches?status=true` for both lists. The existing
`GET /api/patches` response stays a bare array for older clients. Deploy
the compatible API before turning on marker publication.

### Automatic event history

Enable event capture explicitly. For example, with an existing radio
configuration for system 42, monitor two dispatch groups for possible tones.

```sh
./target/release/turbine -config radio.yaml --event-history ./events --watch-tones 42:101,42:102
python3 -B tools/p25_events.py ./events/42-primary --groups 101 102
```

The second command reads the latest finished event. Give it a JSON path
to review a specific event. Omit `--groups` for all talkgroups. The report
shows the serving site and its neighbors, control changes, gaps of at least
one second between valid control messages, grant priority codes, patch
membership and decoded audio activity by second relative to the trigger.
A grant update can repeat an assignment many times. It is not a call count.
The timeline lists on-air groups before redistribution to patch members.
Silence on a receiver cannot establish that dispatch blocked a channel.

With `--event-history DIR`, each site keeps 60 seconds of decoded signaling
in memory. A new patch member, emergency indication or optional tone
candidate saves the preceding and following 60 seconds. Repeated patch
announcements refresh existing members without triggering captures.
Nearby triggers share a file and extend the end of the window. Processing
continues during disk writes. Files are marked `partial` for missing startup
history, early shutdown or history overflow. The sample clock determines
window boundaries. Wall timestamps indicate processing time during replay.

Tone detection runs only on the listed on-air talkgroups. A stable, strong
single frequency between 350 and 3200 Hz lasting at least 300 ms can
trigger a review. Other steady sounds can qualify and short or alternating
alerts can be missed. This general trigger is for review only.

### Continuous signaling history

Add `--signal-history` alongside event capture to keep a rolling history
even when nothing triggered a snapshot. Use a separate private location
outside the recording spool. Each receiver site has its own directory.

```sh
./target/release/turbine -config radio.yaml --event-history ./events \
  --signal-history ./signaling --watch-tones 42:101,42:102
python3 -B tools/p25_signals.py ./signaling/42-primary \
  --recording 42/101/20261227T221500.000000Z.m4a --length-ms 13500
python3 -B tools/p25_signals.py ./signaling/42-primary \
  --at 2026-12-27T14:15:00-08:00 --group 101 --before 60 --after 120
```

The lookup reads a recording file URL or object key locally. It never
downloads audio. The default window starts 30 seconds before the recording
and ends 150 seconds after its start. Adjust it up to 900 seconds total.
The timeline uses seconds relative to the requested time. Activity totals
cover the entire window, including other calls. For a patched member the
report also includes its on-air supergroup. Each status link contains
`[NAC, supergroup, member]`.

`status_at_start` and `status_timeline` show receiver patch and hold
state sampled about once per second and on patch or marker updates.
The live hold indicator needs two aligned markers and has an expiry timer.
It can start after a spoken hold and persist briefly after a release.
Watched groups and their active supergroups have hold detection.
Supply the recording's
`length_ms` as `--length-ms` to match its first audio buffer and count
decoded audio across pauses. `air_held_overlap` reports whether the
receiver indicated a hold for that group during this span. A null value
means the lookup couldn't establish an answer. If the final buffer falls
outside the window, increase `--after`. This lookup leaves the uploaded
recording metadata unchanged.

The journal stores decoded control blocks, grants, patch commands and
transitions, Phase II associated signaling (MAC types 3, 4 and 6) on
followed channels, voice timing, emergency indicators, tone IDs and
detector events. It excludes audio samples, raw IQ and PTT bodies. The
files contain radio IDs and are private. The lookup omits radio IDs.
Coverage depends on what the selected site actually transmitted and the
receiver decoded. Check `partial`, `warnings` and `control_gaps` before
interpreting silence. A session change, dropped records, incomplete file
or gap in reception can leave a window incomplete.

The existing background writer appends complete gzip members about every
three seconds or after 2,048 records. Each contains a JSON line with
session, sequence, sample rate, drop counters and timestamped records.
UTC segments rotate every 15 minutes. Each site keeps up to 30 days or
8 GiB, whichever comes first. Writes pause to preserve 5 GiB of disk
space and resume automatically. The next successful batch reports lost
records. Event snapshots rotate separately. The sample clock is relative
to the session. Wall time during file replay is the processing time.

### Three-beep dispatch broadcasts

On watched groups a separate detector looks for three isolated 1 kHz pulses
lasting 180–340 ms with starts 440–560 ms apart. It buffers the possible
opening, typically for 1.3 seconds, then marks the buffered Opus frames and
the same transmission with `priority_broadcast` (field 8). The mark ends
on a source or frequency change, a gap over 500 ms or after 45 seconds.
A speaker marker identifies the matching recording when the source is known.
The channel identifies where the broadcast was received. A dispatcher can
send the announcement on several channels for an incident in one precinct.
The detector does not infer an emergency flag, patch membership or incident type.

When the third pulse confirms an alert, Turbine also checks the patch table
for that site and NAC. If other dispatch groups watched with `--watch-tones`
are linked to the on-air group, the marked speaker carries a `broadcast_patch`
object with the on-air `origin` and the other watched `members`. The recorder
saves that snapshot on the original and the routed copies. A later patch
change does not change the origin. Older recordings remain valid without it.

To enable cross-channel delivery, set the tuner's `PRIORITY_DISPATCH` to
an explicit system-to-talkgroup map such as `{"42":[101,102]}`. Each system
defines one audience. Only listeners already tuned to a listed channel on
that system receive the relay. The first marked path wins across copies.
Ordinary tuning and pins resume after the call. Omit the setting to disable
cross-channel delivery. Upgrade the ingester and tuner before the receiver.

The event summary includes `priority_within_3s` for each recognized sequence.
Compare the three seconds on either side of confirmation with ordinary traffic.
It reports control manufacturer/opcode counts, grant priorities, emergency
indications, regroup commands, associated channel codes and AMBE tone IDs.
ID 32 maps to 1 kHz in the Phase II decoder. A decoded tone code is separate
from the acoustic test. MAC codes show the channel, PDU type and first
structure opcode. The local event file includes CRC-checked signaling
structures on watched groups for closer inspection.

Each system and site keeps its latest 100 event files under `DIR`.
Treat them as private. They contain control blocks, radio IDs and timing
metadata. Audio and raw IQ stay out of these files. Turbine writes them
locally with owner-only permissions and excludes them from the upload queue.

## Scope and checks

The receiver supports standard and explicit grants and Motorola regroup
grants. It does not need a fixed patch mapping in the YAML.
Phase I requires verified clear signaling. Phase II follows Go's late-entry
behavior and forwards received speech while encryption status is unknown.
Encrypted signaling mutes the call. Damaged or late signaling can therefore
let scrambled noise through. No encrypted voice is decrypted.

SmartNet, the legacy SmartNet visualization server and C4FM are outside
this port. P25 uses fixed on-air rates. Legacy YAML fields such as
`symbol_rate` and `voice_bandwidth` are accepted for compatibility.

`make test` runs formatting checks, Clippy and the test suite. The tests
cover damaged signaling, adjacent clear and encrypted slots, OP25 sample
vectors, transfer boundaries, source changes, every output rate, a
multi-carrier IQ replay through a real UDP socket and Opus decoder,
Phase I and II patched calls through UDP and local recording,
site selection with overlapping and missing calls, local
recording, retry after an HTTP failure, InfluxDB batching and UDP pacing.

## License and attribution

GPL-3.0-or-later. See [LICENSE](LICENSE). This implementation and its
test vectors derive from Go Turbine, OP25, trunk-recorder and mbelib.
The vocoder [tables](src/p25/vocoder/tables.rs) retain the OP25 and
mbelib notices. Phase II burst tables credit Max H. Parke and OP25.

## Patent notice

Turbine includes digital voice decoders derived from OP25 and mbelib.
Some decoding methods may be covered by third-party patents in certain
jurisdictions.

Turbine is distributed under [GPL-3.0-or-later](LICENSE). No additional
patent license is implied. Check whether your intended use requires
separate permission or licensing in your jurisdiction.
