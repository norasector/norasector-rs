# Turbine on the M1

The standalone monitor and three opt-in full receiver builds share
handwritten AArch64 signal processing and control-channel error correction.

* **`turbine-m1`** follows one talkgroup from raw signed I/Q to 8 kHz mono
  audio. The entire receiver is assembly. Its only dynamic dependency is
  macOS libSystem for file I/O, memory operations and math functions.
* **`cargo build --features m1`** uses that modem, BCH decoder and Viterbi/CRC
  decoder in the full Rust receiver. It keeps Turbine's radio drivers, YAML,
  multi-carrier management, voice decoding, site selection, recording,
  metrics, Opus encoder and network transport. Ordinary builds keep Rust's
  original NEON implementation.
* **`cargo build --features channelizer`** adds a shared filter bank to the
  full receiver. At 12 MS/s, carriers offset by multiples of 6,250 Hz from
  the configured center use the bank. Other carriers use the paired
  assembly modem, including when both kinds occur on the same site.
* **`cargo build --features m1-vocoder`** includes the shared bank and
  an experimental IMBE/AMBE synthesizer. The `channelizer` build keeps
  the original vocoder.

## Run without hardware

From the repository root on Apple Silicon, with Xcode Command Line Tools
and Python 3.8 or newer installed, run

```sh
make -C turbine m1
make -C turbine/m1 test
```

The second command synthesizes two wideband captures in memory. In the
Phase I case it checks that the first six voice frames match the decoded
IMBE codeword. In the Phase II case it checks that one slot produces
the expected AMBE audio and the protected slot produces zero bytes.
It also checks OP25 sample vectors, rotated sync, damaged signaling,
arbitrary input boundaries, Reed–Solomon correction and argument errors.
The C test driver is a separate executable.

For real input, supply the **sample rate, center frequency, control
frequency and optionally the decimal talkgroup**. Frequencies are in Hz.
Here is an example with the Phase I test frequencies.

```sh
turbine/target/m1/turbine-m1 1000000 851337500 851537500 4660 \
  < capture.cs8 > group.s16le
ffplay -nodisp -autoexit -f s16le -ar 8000 -ac 1 group.s16le
```

Input is a file or pipe of signed, interleaved 8-bit I,Q pairs. Match
the capture settings, keep the control at least 25 kHz inside the passband
and use 200,000 to 20,000,000 samples/s. Omitting the talkgroup prints
grants and counters to stderr and leaves stdout empty. With a group,
stdout receives headerless signed 16-bit little-endian PCM. It concatenates
speech, omitting idle time. The decoder processes 262,144-byte transfers
as fast as input arrives. It does not access USB devices or the network.

### Full receiver

Install the [standard receiver dependencies](../README.md#build-and-run).
The following commands keep the experimental binary in its own target directory.

```sh
make -C turbine m1-test
make -C turbine m1-bench
cargo build --manifest-path turbine/Cargo.toml --release --locked \
  --features m1 --target-dir turbine/target/hybrid
turbine/target/hybrid/release/turbine --help
```

The Rust tests compare the assembly modem directly against the stock
implementation on deterministic noise, with split windows, ordinary and
irregular offsets, both symbol rates and oscillator drift. The integration
suite replays synthetic Phase I through Opus, UDP, and recording.

### Shared channelizer

Use a separate target directory for this experiment. The two Cargo builds
below and in the previous section produce the binaries for the voice test.

```sh
make -C turbine channelizer-test
make -C turbine channelizer-bench
cargo build --manifest-path turbine/Cargo.toml --release --locked \
  --features channelizer --target-dir turbine/target/bank
python3 -B turbine/m1/tests/voice.py --seconds 8 \
  turbine/target/hybrid/release/turbine turbine/target/bank/release/turbine
```

The test generates a second of signed IQ from the checked-in dibits,
repeats it for the requested duration and compares signaling, source IDs,
duration and Opus payloads per talkgroup over loopback. Use `--phase fdma`
or `--phase tdma` to run one case. The streamer flushes partial packets on
a timer, so the strict encoded-byte check can flag differences between
runs of the same build. File replay uses the normal sample clock.

The modem has **five stages** from signed IQ to dibits. The first three
select a channel. Framing, error correction and speech decoding follow.

| Stage | Operation | Output per carrier |
| --- | --- | --- |
| 1 | Mix, triangular filter, decimate by 60 and correct phase | 200 kS/s |
| 2 | Combine three five-sample moving sums in one 13-tap FIR, decimate by five | 40 kS/s |
| 3 | Symmetric 81-tap channel filter | 40 kS/s |
| 4 | Gardner timing recovery | Two interpolated samples per symbol |
| 5 | Differential phase and dibit decisions | 4,800 symbols/s for Phase I or 6,000 for Phase II |

[channelizer.rs](channelizer.rs) precomputes modulated triangular taps
at each selected frequency. [channelizer.S](channelizer.S) loads a
120-pair window once into NEON registers, applies each active filter with
signed byte dot products, then advances 60 pairs. Work still grows with
the number of carriers. The bank skips unused frequencies. Each site
retains its own clock, partial window and overlap across transfers. A new
voice grant joins that clock and uses the available IQ history. Each
carrier retains independent downstream filter, timing and decoder state.

The triangular weights are 0 through 59 followed by 60 down to 1.
Each complex coefficient component uses two signed bytes in base 255.
The largest possible sum is bounded by 120 × 2 × 128 × 32,385, well
inside a signed 32-bit lane. The assembly combines the sums before
converting to float and applying the 32-step phase table. The second
stage computes only the samples that survive decimation. The third
uses independent vector accumulators. These changes alter rounding.
The bank aims for accurate decoding, and can make different decisions
on marginal symbols. The paired build preserves the stock arithmetic.

### Experimental voice synthesis

In voiced audio, many harmonics follow the same pitch curve. Instead of
calling cosine once per harmonic per sample, [harmonics.rs](harmonics.rs)
groups the amplitudes by pitch curve and computes the fundamental.
[harmonics.S](harmonics.S) evaluates the resulting cosine series with
Clenshaw's recurrence for 16 time samples at once. The two overlap
windows use constant pitch. Smooth transitions of low harmonics use a
changing frequency and interpolate the amplitudes over the 20 ms frame.
Oscillators restart each frame to bound numerical drift. The inverse
cosine transform also reuses weights for each block length.

[noise.rs](noise.rs) packs even and odd samples into a 128-point complex
FFT to compute a real 256-point transform. It preserves the original
frequency bands, scaling and overlap. Fully voiced frames can skip the
transforms while the noise generator and window history still advance.

Build the `channelizer` binary above first to compare both versions.

```sh
make -C turbine vocoder-test
make -C turbine vocoder-bench
cargo build --manifest-path turbine/Cargo.toml --release --locked \
  --features m1-vocoder --target-dir turbine/target/vocoder
python3 -B turbine/m1/tests/voice.py --seconds 8 --pcm \
  turbine/target/bank/release/turbine turbine/target/vocoder/release/turbine
```

**M1 time in microseconds per 20 ms frame.** Each number is the mean
of two run medians. Each run took three measurements of 4,096 frames
after warmup, on one thread. These tests start with decoded parameters
or codewords and exclude the radio, framing, error correction and Opus.

| Workload | Original | Experimental | Speedup |
| --- | ---: | ---: | ---: |
| IMBE | 17.36 | 4.62 | 3.75× |
| AMBE | 15.17 | 4.19 | 3.62× |
| AMBE with varying pitch and voicing | 15.65 | 3.48 | 4.50× |
| Voiced synthesis alone | 8.91 | 1.32 | 6.76× |
| Noise synthesis alone | 3.06 | 2.45 | 1.25× |

The original OP25 speech tests passed. Relative RMS error against
the scalar implementation was below 3 × 10⁻¹³ on 768 voiced spectra
and below 10⁻¹⁵ on 192 noise frames. The two synthetic calls produced
identical 8 kHz recordings in both builds, including 56,160 Phase I
samples and 58,880 Phase II samples. Phase II also matched across
184 Opus packets. In one Phase I repeat a 20 ms packet moved from
position 109 to 91 (zero-based), changing the encoded bytes. Runs
with the same packet boundaries matched. The `--pcm` comparison
isolates recording output from the streamer's timed packet flushes.

## How it works

| Source | Function |
| --- | --- |
| [main.S](main.S) and [layout.h](layout.h) | CLI, transfer clock and receiver state |
| [modem.S](modem.S) | Phase accumulator, cached NEON rotations, triangular decimation, three moving sums, 81-tap FIR, Gardner timing, differential phase decisions |
| [control.S](control.S) and [fec.S](fec.S) | Four rotations, NID BCH search, Viterbi traceback, CRC-16, band plans and grants |
| [fdma.S](fdma.S) | LDU1/LDU2 signaling, Hamming and Golay recovery, IMBE unpacking |
| [tdma.S](tdma.S), [rs.S](rs.S) and [ambe.S](ambe.S) | Slot sync, public downlink whitening, MAC CRC-12, ESS, Reed–Solomon, Golay and AMBE unpacking |
| [synth.S](synth.S) and [render.S](render.S) | Spectrum prediction and enhancement, 256-point complex FFT, noise shaping, voiced harmonics and overlap-add |
| [tables.py](tables.py) | Build-time extraction of original constant arrays and generation of numerical lookup tables |
| [bridge.rs](bridge.rs) | Rust bindings, equivalence tests and microbenchmark |

The first assembly loop processed four adjacent pairs per iteration.
Each output depended on the previous two running sums. Reordering
floating-point additions changes marginal symbol decisions. The final
`Lpair` loop takes advantage of a different property. Both sums reset
at the start of each decimation window. A NEON register can hold both
components of **two independent windows**. The loop mixes eight pairs
in four steps, preserving the exact order within each window. It passes
the first window's carry to the second before updating the shared filters.
Short transfers, oscillator cycle ends, awkward decimation factors and
filter boundaries use the single-window or scalar path.

## Scope

The standalone binary is a one-control, one-talkgroup experiment. It
follows standard, explicit and Motorola regroup grants, with a three-second
Phase I or two-second Phase II expiry. It cannot scan alternate controls,
merge sites, follow multiple calls at once, export source timelines or
replace the complete service.

Phase I requires verified clear signaling. Phase II waits for a clear
matching push-to-talk message or verified clear encryption synchronization
signaling for the next superframe. The full Rust receiver permits late entry
while status is unknown. The standalone decoder checks MAC CRC without
repairing punctured MAC messages, can recover a missing ESS fragment within
the Reed–Solomon error budget, silences rejected speech and tone codewords,
and skips missed bursts. Expect gaps on weak signals. Neither build decrypts
encrypted voice.

## Shared channelizer measurements

An Apple M1 running macOS 15.6 replayed **478,412,800 IQ pairs** from
WSP at 12 MS/s (39.87 seconds). The normal receivers were running during
replay. The same three builds also processed two synthetic eight-second
voice fixtures on the M1. Each row gives mean process CPU seconds from
two real-time runs per build. The order was stock, paired, bank, bank,
paired, stock. These runs used [measure.py](../tools/measure.py) with
debug logging and loopback UDP, with recording and metrics disabled.

| Workload | Rust NEON | Paired assembly | Shared bank | CPU saved vs paired |
| --- | ---: | ---: | ---: | ---: |
| WSP, no decoded speech | 4.143 | 3.349 | 1.243 | 62.9% |
| Synthetic Phase I | 1.605 | 1.423 | 0.612 | 57.0% |
| Synthetic Phase II | 1.669 | 1.506 | 0.703 | 53.3% |

* WSP used about **3.1% of one core**, down from 8.4% paired and 10.4%
  stock. Both bank runs decoded 533 CRC-valid control blocks versus 530
  in both baselines. The debug log gained three control blocks and the
  same two grants were observed. This capture cannot establish voice
  performance on air or an improvement in sensitivity.
* Both paired and bank runs matched on 179 Phase I packets (7.02 seconds)
  and 184 Phase II packets (7.36 seconds), including source, duration and
  Opus payloads. One stock Phase I repeat had different encoded bytes with
  the same duration and packet count. All runs had zero sequence errors,
  timestamp reversals and backlog drops. Packet timing showed no clear gain.
* An experimental single-byte coefficient version reached 5.75 billion
  IQ pairs/s on one carrier but used 1.278 CPU seconds on WSP. At the WSP
  control offset, its largest calculated response to a tone aliasing onto
  channel center was about −57 dB versus −106 dB with two bytes. The
  checked-in version keeps the extra precision. These figures describe
  the filter coefficients at exact alias frequencies.

**Modem throughput** in millions of wideband IQ pairs per second on one
thread, including all listed carriers through dibit decisions. Each entry
is the median of three runs on deterministic noise, with 131,072 pairs
per buffer and 1,024 buffers divided by the carrier count. Each buffer
is counted once even when several carriers process it. This benchmark
excludes I/O, framing and speech decoding.

| Active carriers | Paired assembly | Shared bank | Speedup |
| ---: | ---: | ---: | ---: |
| 1 | 1,156 | 4,306 | 3.73× |
| 2 | 576 | 2,270 | 3.94× |
| 4 | 297 | 1,223 | 4.11× |
| 8 | 149 | 615 | 4.13× |
| 16 | 73.7 | 304 | 4.13× |

## Earlier paired-window measurements on a separate capture

An Apple M1 running macOS 15.6 captured **480,378,880 IQ pairs** from
the WSP receiver, about 40.03 seconds at 12 MS/s. Subsequent measurements
used that same local file while the normal receivers ran. No capture,
radio settings, speech or logs are included here.

**Full receiver.** The paired-window build used **16.4% less CPU time**
than stock Rust NEON on this capture. This is a reduction from about
12.7% to 10.6% of one core. The first single-window assembly version
saved 9.8% in a separate run of the same experiment.

| Release build | CPU seconds per run | Mean CPU seconds | Peak RSS, MiB | p95 packet interval error, ms |
| --- | --- | ---: | --- | --- |
| Rust NEON | 5.070, 5.093 | 5.082 | 7.50–7.53 | 9.33–9.46 |
| Rust with paired-window assembly | 4.346, 4.147 | 4.247 | 7.69–7.73 | 9.47–9.54 |

[measure.py](../tools/measure.py) measured user plus system CPU time
for the receiver process. The order was assembly, Rust, Rust, assembly.
All four real-time replays logged debug output and sent 24 kHz Opus
over loopback with recording, uploads and metrics disabled. All 179 packets
matched by source ID, duration and Opus payload per talkgroup. There were
no sequence errors, timestamp reversals or UDP backlog drops. Pacing and
memory showed no improvement. This is one short capture with one active
talkgroup. CPU scheduling, signal quality and simultaneous calls will
affect the result on other workloads.

**Standalone.** The native M1 build was 151,927 bytes. Three unpaced
runs took 0.60, 0.59 and 0.58 seconds of wall time, with peak RSS about
1.86 MiB. Every run recovered the same 471 CRC-valid blocks and 19 grants.
It emitted 93 speech bursts (53,760 samples, 6.72 seconds). The full
receiver reported 98 speech bursts plus a concealed burst (7.16 seconds).
The difference corresponds to the first five bursts before clear status
and 80 ms of concealment. The standalone test omitted network I/O, pacing
and recording. Its wall time is a measure of offline capacity.

**Modem only.** Median of three timed runs per implementation from
`make -C turbine m1-bench`. Each run processed 768 buffers of 131,072
pairs on one thread. The rate column is the original signal rate.
Throughput is in millions of input pairs per second.

| Rate | Offset in Hz | Rust NEON | Assembly | Throughput gain |
| --- | ---: | ---: | ---: | ---: |
| 12 MS/s | +2,056,250 | 896 | 1,153 | 29% |
| 12 MS/s | −2,781,250 | 945 | 1,223 | 29% |
| 12 MS/s | −1,921,250 | 728 | 827 | 14% |
| 1 MS/s | +200,000 | 280 | 338 | 21% |

## Attribution

GPL-3.0-or-later. See [LICENSE](../LICENSE) and the receiver's
[attribution and patent notice](../README.md#license-and-attribution).
Derived from Rust and Go Turbine, OP25 and mbelib. The original Steve
Glass and mbelib notices accompany the [vocoder data](../src/p25/vocoder/tables.rs)
and the generated tables. Phase II burst tables are based on OP25 work
by Max H. Parke KA1RBI, 2013–2014.
