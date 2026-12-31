# Radio context for the Blotter

The standalone Rust summarizer uses the priority broadcast flag saved with a
recording's speakers. For historical air holds and patch membership, point the
worker at the local journal written by Turbine's `--signal-history` option.
Set this variable in the **summarizer** environment when it runs on the
receiver host or has a read-only mount of that directory.

```sh
SUMMARIZER_SIGNALS=/path/to/signaling/42-primary
```

Use the actual `SYSTEM_ID` and site (`primary` or `fallback`). Keep the private
journal outside the web root. The worker needs read access only. It reads
complete gzip batches once per cycle, before asking the model for any
summaries. It uses at most the last 15 minutes of radio evidence. The normal
transcript window is five minutes.

## What reaches the model

Each transcript may have a `radio` object containing positive observations.

| Flag | Evidence |
| --- | --- |
| `air_held` | A matching voice buffer overlapped an unexpired hold in a recent receiver snapshot at the time of the call. |
| `priority_broadcast` | The recording carries the dispatch alert flag, or the receiver identified the three-beep cadence on a matching voice buffer. |
| `emergency_bit` | The receiver indicated an emergency on the voice traffic, or a speaker entry carried an emergency flag. |
| `patched` | The on-air group was carrying audio for an active patch on the same network access code. |

The worker sends no raw signaling, radio IDs or patch identifiers with
these flags. They help the model weigh spoken evidence. No signal alone
identifies the type of incident. A single priority broadcast with a
transcript can start a summary. Other groups still need two independent
transcripts. This does not change the audio heard by listeners.

## Matching and verification

Turbine timestamps a call from the beginning of the first audio buffer.
The worker allows 25 ms of queue jitter there and matches the entire
recorded duration by counting audio across short pauses. When the first
beep divides a voice buffer, the journal's `tone_onset_ms` offset lets the
worker match the end of one recording and the start of the next. It follows only
the original group's one-way links. Within each area, two channels must
carry the same sequence of buffers to count once. The original channel's
transcript takes precedence. A partial patch, a repeated phrase or a shared
speaker alone never merges calls.

Missing history, unsupported data, a dropped batch or a recording that
cannot be matched leaves the transcript available with its recording
metadata. An incomplete append can be read on the next cycle. Current
patches are never applied retroactively to past recordings.

Run `cargo test --locked --manifest-path backend/Cargo.toml workers::llm`
with synthetic fixtures. At runtime, look for `Blotter radio context` in
the worker log. It reports how many calls carried flags in the group.
To disable local journal access, unset `SUMMARIZER_SIGNALS` on the
summarizer and restart only that worker.
