# WSP comparison on aether

Measured on an Apple M1 running macOS 15.6. The Go reference was built
from a clean checkout of `0695486032985b27cea064b2e71c1f654abe150f`.
Rust used Cargo's release profile. Both ran natively on the same host.

## Matched 107.28-second IQ replay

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

## Live check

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
