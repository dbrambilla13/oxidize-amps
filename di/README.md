# DIs for listening tests

"Clean" guitar recordings, taken directly without an amplifier. The folder is ignored by git,
except this file and `fetch.sh`. Level convention: a sample of 1.0 is 1 V at the amplifier's
input (`amp_core::FULL_SCALE_VOLTS`). If a recording is lower or higher than a real guitar,
correct it with `--input-gain-db`.

## Real recordings

`di/fetch.sh` downloads two files from Alec Wright's dataset (DAFx 2019), which lives in a
GPL-3.0 repository. They are mono, 44.1 kHz, 16 bit, peaking at about −5 dBFS. The guitar
model is not given.

| File | Length | Guitar |
| --- | --- | --- |
| `wright-a.wav` | 60 s | from 35 s to 58 s (a bass comes first) |
| `wright-b.wav` | 51 s | from 0 to 49 s |

```sh
cargo run --release -p amp-cli -- render di/wright-a.wav out.wav --start 35 --end 58 --gain 6 --ir cab.wav
```

## Synthetic guitar

`amp-cli synth` generates a test phrase of about 22 s: single notes from soft to loud, an E
chord from soft to loud, a power chord riff, an arpeggio and a final chord. The two versions
have the same string model and change only the pickup.

| Pickup | Default position | Resonance | Peak |
| --- | --- | --- | --- |
| `--pickup single` (Strat style) | neck | ~4.2 kHz | 0.5 V |
| `--pickup humbucker` (Les Paul style) | bridge | ~3.0 kHz | 1.0 V |

```sh
cargo run --release -p amp-cli -- synth di/strat.wav --pickup single
cargo run --release -p amp-cli -- synth di/lespaul.wav --pickup humbucker
```

## Your DIs

Put them here: `di/*.wav` stays out of git. Note below the guitar, the pickup and the
interface, and the gain if you know it.
