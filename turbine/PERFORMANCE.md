# Receiver performance

## Four generations of the P25 receiver on the M1

On December 27, 2026, the Rust and assembly hybrid used **85.8% less CPU
time than production Go** on the same busy 20 seconds of archived PSERN
traffic. The initial port to Rust saved 2.6%. Adaptive scheduling and the
NEON mixer together saved 60.5% of the first port's cost. The hybrid
saved another 63.1% relative to optimized Rust. That final comparison
includes the [shared channelizer and vocoder redesigns](m1/README.md).
It measures the combined changes in the full receiver.

| Build | CPU seconds, both runs | Mean CPU seconds | Mean CPU, one core | Peak RSS, MiB | p95 packet spacing error, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Production Go P25 | 19.780, 19.507 | 19.644 | 97.2% | 27.50–27.61 | 12.97–13.04 |
| First Rust P25, `b7bb636` | 19.267, 19.002 | 19.135 | 95.3% | 8.34–8.42 | 9.32–9.84 |
| Optimized Rust, `623b110` | 7.490, 7.624 | 7.557 | 37.7% | 8.14–8.17 | 9.62–9.89 |
| Rust with ARM64 assembly, `m1-vocoder` | 2.774, 2.802 | 2.788 | 13.9% | 8.80–9.06 | 9.71–9.80 |

Each of the eight runs decoded 796 valid control blocks, 308 grants and
532 TDMA speech bursts. Seven talkgroups produced 38.60 seconds of audio
including overlapping calls. All 965 packets matched on source, duration
and Opus payload in order within each talkgroup. The observer found no
sequence errors, reversed timestamps or logged UDP backlog drops.
The audio digest was
`9f601e39b199d3c00fafdcf662be31e2a2b9782a27f2ee9cdaf6800100c493bc`.

The first run went down the table and the second went in reverse. Both
live receivers remained in service. [measure.py](tools/measure.py) replayed
239,992,832 signed IQ pairs at 12 MS/s with four configured control
frequencies, debug logs and 24 kHz Opus streamed to loopback. Recording,
uploads and metrics were disabled. Each process was paced in real time.
CPU seconds sum user and system time across all receiver threads. The
one-core column averages each run's CPU time divided by elapsed time.
Speed ratios use mean CPU seconds. Call load and signal quality affect
these measurements, so this short comparison does not predict the
maximum number of live systems a host can support.

| Archived receiver | Binary SHA-256 |
| --- | --- |
| Production Go, locally modified `11e83be` | `efaca259da2466af2da2fde69c6e4cedb6edc0414945714ba3cf770e4089561d` |
| First Rust | `e220e7cbdb04de7c2ed9338e742025eaaf8b6051b6add427ad0a6a83cbec6ecd` |
| Optimized Rust | `ba7782047b51f378c86e3b61a77fa8ab21c80b83d34ea62e9fd4fc5e77aafa3e` |
| Hybrid | `939f7d145a7a854e7b400fa04b5578d3c35c563745e43dfa135e0eebee14856a` |

### Single-call checks

Each receiver also ran one eight-second replay per phase, using the
12 MS/s fixtures from [voice.py](m1/tests/voice.py). These are separate
workloads with one voice carrier and one control carrier.

| Receiver | Phase I CPU seconds | Phase II CPU seconds | Phase I streamed seconds | Phase II streamed seconds |
| --- | ---: | ---: | ---: | ---: |
| Go P25 | 4.203 | 4.228 | 6.96 | 7.32 |
| First Rust | 3.456 | 3.527 | 7.02 | 7.36 |
| Optimized Rust | 1.585 | 1.633 | 7.02 | 7.36 |
| Hybrid | 0.539 | 0.661 | 7.02 | 7.36 |

All four decoded 262 control blocks and 127 grants for Phase I and
309 blocks and 206 grants for Phase II. The Go stream was shorter by
60 ms and 40 ms respectively. In Phase I, the hybrid and earlier Rust
streams also differed in encoded bytes despite matching duration and
packet count. In a separate recording pass, **all four produced identical
8 kHz PCM** for each phase, with 56,160 samples for Phase I and 58,880
for Phase II. The stream differences did not appear in the recordings.

## ARM64 mixer benchmark

On an Apple M1, NoraSector `623b110` used **32.5% less receiver CPU time**
than the preceding Rust release and **64.5% less** than the former production
Go binary. Each replay processed the same 39.99 seconds of 12 MS/s P25 input.
Both live receivers kept running while one replay at a time sent 24 kHz audio
over loopback.

| Build | Runs | Mean CPU seconds | Peak MiB | p95 packet interval error, ms |
| --- | ---: | ---: | ---: | ---: |
| Former production Go | 2 | 31.14 | 27.80 | 3.02–3.71 |
| Rust before scheduling changes (`b7bb636`) | 1 | 28.29 | 8.25 | 8.26 |
| Scalar mixer in `b6a9d8b` | 4 | 16.38 | 8.09 | 8.75–9.05 |
| NEON with one coefficient per sample | 2 | 11.93 | 8.06 | 8.19–8.64 |
| NEON with both rotations precomputed (`623b110`) | 3 | 11.06 | 8.41 | 8.36–9.07 |

The deployed Rust binary took 10.42, 11.16 and 11.59 CPU seconds. The
previous Rust release took 15.39 to 17.22 seconds. The Go executable
reported local changes on top of `11e83be` and had SHA-256
`efaca259da2466af2da2fde69c6e4cedb6edc0414945714ba3cf770e4089561d`.
Go had lower packet spacing error at p95. At p99, Go measured
17.04–17.75 ms and the deployed Rust build measured 13.38–14.36 ms.

Every run decoded 1,598 control blocks, 514 grants and 721 speech bursts.
All 1,306 packets matched across seven talkgroups, including the source
IDs, durations and Opus bytes. The observer counted no sequence errors,
reversed timestamps or backlog drops. We used `tools/measure.py` with
debug logging enabled and recording, transcription and uploads disabled.
The 52.24 seconds of output include concurrent calls.

The mixer caches at most 2,048 rotations per carrier. It measures how
far each sample's phase can drift before it selects a different entry in
the original oscillator table. It recomputes the rotations before the first
such change. This preserves the reference rounding and accumulation order.
A rate sweep on the M1 also showed gains for 1, 1.6, 2 and 8 MS/s in the
isolated modem. Actual CPU use depends on carrier count and sample rate.

In a separate M4 Max stress test, eight logical systems decoded the same
3.06-second sample repeated six times. All 7,112 packets matched. The
extra tables increased peak memory from 12.56 to 14.14 MiB. Timing varied,
including one optimized run with a 39.88 ms p99 interval error. The next
two runs measured 4.46 and 4.66 ms.

## P25 scheduling and mixer benchmark

An Apple M1 replayed the same 54.98 seconds of wideband IQ at 12 MS/s
with 24 kHz audio. The reported replays ran one at a time over SSH
while both live receivers continued running. The harness measured user plus
system CPU time with `wait4` and received Opus on loopback. Debug logging
was on. Recording, uploads and telemetry were off. Ranges show both runs
where repeated. The installed build was tested between the two optimized
runs. The pre-change Rust source was NoraSector revision `af19490`.

| Receiver | CPU seconds | Peak MiB | p95 interval error, ms | Packets |
| --- | ---: | ---: | ---: | ---: |
| Go `0695486` | 34.30–36.19 | 26.77–27.72 | 5.33–5.83 | 1389 |
| Installed Rust `b7bb636` | 31.18 | 8.31 | 8.52 | 1390 |
| Rust before changes | 31.32 | 8.23 | 8.26 | 1390 |
| Rust with adaptive scheduling | 21.73 | 8.31 | 8.32 | 1390 |
| Rust with both changes | 19.34–19.78 | 8.36–8.44 | 8.25–8.34 | 1390 |

The optimized build averaged 19.56 CPU seconds. That saved
37.3% against the installed Rust build, 37.5% against the pre-change
source build and 44.5% against the Go mean on this capture.
All decoded 2,194 valid control blocks, 528 grants and 767 speech bursts
across eight talkgroups. Every Rust run delivered 55.60 seconds of audio
with the same per-group Opus digest, no sequence or timestamp errors
and no UDP backlog drops. Audio duration includes simultaneous calls.
The Go runs matched each other and emitted one fewer 40 ms packet each.

Sampling on an M4 Max showed frequent Rayon worker yields. Most of the
decoding work was in the CQPSK mixer. The input thread now decodes
transfers inline when it can keep up. The mixer widens the reference
oscillator values to double precision once when it builds the table.
This removes conversions from the sample loop and adds 128 KiB to the
shared table. See the [receiver architecture](README.md) for thresholds.

In a separate stress test on an M4 Max, eight logical systems decoded
the same 3.06-second input repeated six times. CPU time fell from 24.49
to 9.43 seconds. All 7,112 packets matched, but the p95 absolute error
in packet spacing rose from 3.32 to 7.55 ms. These measurements cover
specific workloads. They do not predict live utilization at every call rate.

## Earlier WSP comparison on aether

Measured on an Apple M1 running macOS 15.6. The Go reference was built
from a clean checkout of `0695486032985b27cea064b2e71c1f654abe150f`.
Rust used Cargo's release profile. Both ran natively on the same host.

### Matched 107.28-second IQ replay

| Measurement | Go | Rust |
| --- | ---: | ---: |
| Wall seconds | 107.606 | 107.333 |
| User plus system CPU seconds | 24.996 | 14.572 |
| Mean CPU as a fraction of one core | 23.23% | 13.58% |
| Peak resident memory, MiB | 21.70 | 6.69 |
| CRC-valid control blocks | 1,031 | 1,031 |
| Grants | 39 | 39 |
| Talkgroups | 2 | 2 |
| TDMA speech bursts | 218 | 218 |
| Received UDP packets | 419 | 419 |
| Decoded audio seconds | 16.76 | 16.76 |
| Opus payload bytes | 43,578 | 43,578 |
| Sequence gaps or timestamp reversals | 0 | 0 |

Rust used **41.7% less CPU time** and **69.2% less peak resident memory**
on the matched pair. Both receivers pace playback in real time. CPU
seconds measure the receiver process, excluding the Python UDP observer.
The PSERN service and restored production WSP receiver continued running
during the comparison. Debug logging was enabled for both builds.
Recording, remote uploads and InfluxDB were disabled.

The digest for both streams was
`9b5cd0754aae0243d620471ea112e90de3115faa449a8c737e0defaf2339e37b`.
The observer hashes source ID, frame duration and Opus bytes in arrival
order per system and talkgroup, then combines the per-group hashes in
sorted key order. It checks frame numbers and increasing timestamps
separately. Wall-clock timestamps and cross-talkgroup arrival order
are excluded from the digest.

An earlier Go replay used 25.139 CPU seconds and 23.34 MiB peak RSS.
It produced 417 packets totaling 16.68 seconds. One 80 ms burst landed
1.152 ms before grant expiry in sample time. Go uses wall time for voice
grant expiry, so scheduling can affect that boundary. An additional Rust
run with the same mixer precision used 14.884 CPU seconds and 6.61 MiB
peak RSS and matched the 419-packet digest. These figures describe one
capture and its carrier load. They do not establish maximum capacity.

### Live check

A Rust development build drove only the WSP HackRF at 772 MHz and
12 MS/s, with RF amp on, LNA 24 dB, VGA 42 dB and 24 kHz output. The
receiver locked to 774.03125 MHz. It saved 1,287,389,184 IQ pairs while
sending 419 packets to loopback. The production Go service was restored
after capture. Subsequent mixer and resampler rounding changes were
validated by replay. The IQ files and logs were removed after testing.

## Repeat with a new capture

Create a radio-only YAML file by copying your receiver YAML and removing
`output_destinations`. Set the correct `hackrf_serial` for your device.
The receiver must have exclusive access during capture. The comparison
script uses a private temporary YAML and an ephemeral loopback UDP port.
It writes a per-run debug log and prints JSON.

```sh
cargo build --locked --release
python3 tools/measure.py ./target/release/turbine radio.yaml test.cs8 live --live 110
python3 tools/measure.py ../turbine/bin/turbine radio.yaml test.cs8 go
python3 tools/measure.py ./target/release/turbine radio.yaml test.cs8 rust
```

Build the Go binary from the desired checkout before comparing.
Use a fresh capture path and enough free disk space. The capture above
needs roughly 2.64 GB for 110 seconds. The helper uses Python 3 and
`wait4` on macOS or Linux. Logs may contain radio identifiers.
