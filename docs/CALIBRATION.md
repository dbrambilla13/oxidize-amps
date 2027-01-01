# Calibrating against a reference

How to compare an archetype with a reference (a NAM profile, a real amp captured through a
load box) and fit it. It applies to the Crunch as to every new model. NAM profiles, DIs and
amp recordings do not enter the repository: they stay on the disk of whoever calibrates.

## 1. The artificial profile

```sh
amp-cli probe probe.wav
```

`probe.wav` is a fixed test signal at 48 kHz, about 76 s (`amp-cli/src/probe.rs`):

| Part | What it measures |
| --- | --- |
| Sweeps at −80 and −60 dBFS, 30 Hz–16 kHz | small-signal frequency response; −60 counts, −80 stands in for it in older renders |
| Tones at 82, 220, 880, 2640 Hz, from −72 to 0 dBFS in 3 dB steps | compression, 2nd to 7th harmonic (under 16 kHz) at every level |
| 1 kHz pilot with a loud hit at 110 Hz | how much and for how long the pilot drops after a loud note (blocking, bias shift) |
| Short tones on each band at −24 dBFS | frequency response while the amp distorts |
| Two tones, 196 + 247 Hz, at three levels | intermodulation: difference and sum tones (muddy or clear chords) |
| Three synthetic picks (110 Hz with harmonics) at −24, −12, −6 dBFS | envelope: attack and how much the sustain is squashed |
| Low E at −6 dBFS for 2.5 s | how much the level drops with sag |
| Four palm mutes (low E, 60 ms decay) at −18 and −6 dBFS | whether the hit stays short and tight or swells (sag, fast blocking) |
| Full E chord, 40 ms pick, at −18 and −6 dBFS | 1.5 s envelope and third-octave tone of a real chord |

The palm mutes, the chord and the −60 dBFS sweep were added later: a reference recorded with a shorter
signal still reads, and what it lacks stays out of the distance. Regenerating the references with the new
signal is still worth it.

1.0 in the file is 1 V at the amp's input with Input at 0 dB: the same reference as the
plugin. Record the reference at 48 kHz, without normalizing and without trimming the start
(a few samples of latency do not matter).

With a NAM: `render <profile.nam> probe.wav nam.wav` (the NeuralAmpModelerCore tool; it reads
only plain PCM WAVs, which is what `amp-cli` writes).

Limits of a NAM as a reference: the network sees only a few tens of milliseconds of the
past, so it knows nothing of sag and long recovery (its sag is always 0 dB). Read those rows
only against a real amp.

## 2. The comparison

```sh
amp-cli render --archetype crunch --master 9 ... probe.wav ours.wav
amp-cli compare nam.wav ours.wav
```

It prints the distances per part (in dB, means of absolute values) and side-by-side tables:
reference and ours for every band, level, harmonic, intermodulation product, instant. The
reference's absolute level is arbitrary: the measurements are relative (to 1 kHz, to the
fundamental, to the first instant) and the compression curve loses its mean offset.

To find the stage responsible for a difference, a temporary test in `amp-core` that reads
each stage's output with the same signal helps (that is how the Crunch's V2 blocking was
found, see DESIGN.md).

## 3. The automatic fit

```sh
amp-cli fit --archetype crunch \
  --di di/user.wav --reference nam-di.wav \
  --probe-reference nam.wav \
  --free gain,bass,mid,treble,presence,master,input,drive \
  --start gain=8 --start master=9
```

It moves the free parameters (knobs, Input and also circuit values: `drive`, `feedback` (the transformer tap it comes from, Ω),
`depth` (the Resonance knob), `resonance` (the speaker's peak), `coil`, `taper` (Gain pot curve), `mismatch` (weaker second output pair), `idle`
(idle mA, fixed bias), `screen` (screen grid resistor, Ω), `pi-leak` (inverter grid leak,
kΩ), `sag` (supply resistance, Ω)) with a coordinate search, in parallel on the cores. The
score adds up:

- on the DI: tone (12 bands), envelope in three bands at 20 ms, crest factor;
- on the profile: the `compare` distance (`Distance::total`).

At the end it prints the values as `amp-cli render` options; circuit values must be copied
by hand into `amp-core/src/chain.rs`. `Amp::set_tuning` is the hook: it tries a different
`Chain` without recompiling.

## 4. Several captures together

A circuit value fitted to one capture can only move the problem onto the others. `fit-set`
fits an archetype to all the captures of the same amp together: circuit values are shared,
knobs and Input belong to each capture.

```sh
amp-cli fit-set jcm.set --rounds 60
```

```text
# JCM800 2203 at three Gain positions
archetype lead
speaker-load off
free drive mismatch
capture g1  jcm1.probe.wav  gain=1  master=6 input=-1.5 free=input
capture g5  jcm5.probe.wav  gain=5  master=6 input=-1.5 free=input
capture g10 jcm10.probe.wav gain=10 master=6 input=-1.5 free=input
```

`free` alone lists the shared circuit values; `free=` on a capture what only that capture
moves (the Input, a knob whose position is unknown). Paths are relative to the manifest. The
score is the worst distance plus 0.3 times the mean: a better mean cannot be bought by
sacrificing one capture. The search runs at 2× (fast, same distance), then re-measures
everything at 4×. It prints the distances and, for each capture, the `render` options with
the changed circuit values.

With a `di <guitar.wav>` line and `di-ref=<render of the reference>` on each capture, the DI
counts too (tone, envelopes, crest factor, with the same weights as `fit`).

## 5. The validation loop

Before and after every change to the model: a score for each amp against all its NAM
captures, without listening to everything.

```sh
amp-cli score sets/*.set --save base.tsv          # before the change
amp-cli score sets/*.set --baseline base.tsv      # after
```

Each `fit-set` manifest is one amp (the file name); `score` fits nothing, it measures each
capture with its knobs and its Input at 4× (probe plus DI) and prints each one's distance,
the mean per amp and, with `--baseline`, the change. The `overall` row is the mean over the
amps of ±√(% change) of each, with regressions counted twice: an improvement on every amp is
worth more than the same gain on one alone, and a change that makes one worse pays dearly.
Negative is better.

For every capture with a `di-ref`, `score` also prints a second opinion (`amp-cli/src/spectral.rs`),
which is not part of the distance and not in `--save`, so old baselines stay comparable: the
render and the reference are put on the same delay and RMS, then `EQ` (RMS of the 1/3-octave
level difference in dB, 50 Hz–14 kHz, bands 60 dB under the reference's loudest left out) with its
worst band and sign (+ = ours is too loud there), and `dynamics` (how far the 20 ms level moves,
95th minus 10th percentile in dB, the reference's and ours, then the mean distance between the
two envelopes). A spread of 1 dB against 20 dB is an amp that sits at its ceiling. Plain ESR is
not printed (a 0.25 ms delay alone makes it read above 1), nor an STFT distance (it agrees with
the score) nor the envelope correlation (it falls by itself when ours barely moves).

Each capture's Input (the level it was made at, usually not written down) is fitted once
with `fit-set` and `free=input` on the starting model, then stays fixed in the manifests:
refitting it at every change would hide regressions.

### The benchmark

`score` compares two versions of the engine; `benchmark` says how good an amp is, from 0 to 100, in
itself and against the original:

```sh
amp-cli benchmark DI.wav sets/*.set --save base.tsv          # before the change
amp-cli benchmark DI.wav sets/*.set --baseline base.tsv      # after: the votes that moved
```

**The worst case makes every vote** (Daniele, December 2026): of a channel's captures, of the three
votes of a channel, of an amp's channels. A channel with no capture has no vote against the original.

- **Against the original**: each measure of `score` is divided by its median distance between two
  captures of the same channel at different settings (`scale` in `amp-cli/src/benchmark.rs`, from 48
  captures). The mean `r` of a vote's ratios gives `100 · 2^-r`: 100 is identical, **50 is as near as
  the same amp at another setting**, 25 twice as far. Tone is the response, quiet and loud, and the DI's
  bands; distortion is the harmonics and the intermodulation; dynamics is the compression, plucks, palm
  mutes, chord and the DI's envelopes. Sag and recovery are left out: a NAM capture has no memory of them.
- **In itself**: aliasing is 50 at the Standard limit of `amp-core/tests/aliasing.rs` and 100 at 40 dB
  under it; level loses a point for every 0.01 dB off the loudness rule; CPU is what the worst block
  leaves free at 48 kHz / 128 samples with Gain and Master at 10.

The scale is frozen: with other values the votes would not compare with the old ones. It moved twice, and votes
saved before each move do not compare with those after it:

- 28 December 2026, tone: the quiet response is read at −60 dBFS and no longer at −80. Many of the 102 captures have the
  same gain at both levels, so the amp is still linear there, yet lose highs at −80 (5 to 22 dB at 8 kHz on the 6505's
  clean, up to 18 on the 1971 Twin's): the capture fails, not the amp. At −60 two captures of one channel are told from
  two amps 80 % of the time, against 76; on the first 48, mostly pairs by one author, it is 80 against 86. Older
  `.probe.wav` files must be rendered again; `score` still reads them.
- 31 December 2026, distortion: harmonics up to the 7th and no longer the 3rd, the nth weighing 1/n. What is more than
  40 dB under an amp's loudest output (1 %) counts as none, on both sides: it was 60 dB, the reference's only, so a
  harmonic nobody hears weighed as much as a loud one, and distortion of ours that the capture lacks was not seen.
  Same channel against another amp: 82 % of the time against 79 on the 102 captures, 78 against 71 when the two
  captures of the channel have different authors, 77 against 73 on the first 48. `score`'s distance uses the same
  measure: baselines saved before do not compare either.

A knob the amp lacks stays where the app holds it, whatever the manifest says (`Controls::without_absent_knobs`): until
January 2027 the sets of the four amps without a Master had it at 10 and judged amps nobody plays. A capture made into a
load box that answers like a resistor (Fryette Power Load, PS-2A) takes `speaker-load off`, or our loudspeaker's rise
counts as an error.

Every vote but CPU repeats exactly; CPU moves by about 2 points from run to run and depends on the machine, so take
both runs on the same one, with the same DI: level votes depend on it, and the saved ones use
`nam/di/DI-30s-48k.wav` of the project files. Use the manifests in `nam/sets-2027-01-01/` there:
every channel but the British Crunch's normal one; `modern.set`, a 5150 II and so not the circuit of
the Lead 6160, is already left out. A full run takes about 13 minutes on 4 cores.

How far to trust it: given two captures of one amp and two of different amps, tone votes the first
pair higher 83 % of the time, distortion 77 %, dynamics 67 % (chance is 50 %), on the first 48 captures. An Input
wrong by 3 dB moves a distortion vote by 2 points (median of 72 trials on 36 captures; 9 in 10 stay under 7), but
by 11 to 21 on some clean channels, which only start to distort there. Whether 50 is a difference one can hear is
not known until the blind tests (DBR-211).

#### The effects benchmark

`benchmark-effects` gives each pedal and effect the same kind of votes on fewer measures, in less than a minute:

```sh
amp-cli benchmark-effects DI.wav captures.txt --save base.tsv
amp-cli benchmark-effects DI.wav captures.txt --baseline base.tsv
```

- **Tone, dist, dyn**: the pedal against NAM captures, with the amps' formula and scale but only the test
  signal, no DI. A line of `captures.txt` is `yellow drive=0.5 tone=0.5 : file.nam` (the types of `render --od-type`). A
  capture that does not state its input level is taken at 12 dBu.
- **Facts**: numbers published for the original against the same measure on ours (`amp-cli/src/effects.rs`). 50 is 3 dB
  off, or 1.5 times longer or shorter. For Room, Plate and Hall, which copy no unit, it is how even the longest tail's
  spectrum is: 5.57 dB when no single resonance can be heard, more when it rings.
- **Alias, cpu**: as for the amps, at 48 kHz, on the limits of `tests/aliasing.rs`.

A dash means that nothing measures it, not that it is right: Scream 808, Clean Lift, Mid Booster, Phaser, Detune,
Tremolo, Vibe, Rotary, Analog and Digital have no vote against an original yet. The captures' list and the votes are in
`benchmark/effetti/` of the project files.

Last step, after every change: `amp-cli level DI.wav` (Daniele's DI, the whole one) checks
that every amp with the knobs at 5 sounds at the same loudness, within 0.5 dB of −27 LUFS
(see DESIGN.md, "Settings per style"). If it fails, it prints how many dB to add to each
archetype's `level_db` in `chain.rs`. It must also pass on the 30 s excerpt that `benchmark` plays: up to 0.6 dB apart, so set
`level_db` in the middle of the two.

A **calibrated** capture (in the `.nam` metadata, `input_level_dbu`) gives the Input: 0 dBFS
is a sine of that level (RMS), so Input = `20·log10(0.775 · 10^(dBu/20) · √2)` dB
(18.18 dBu → +18.93 dB). There leave the gain free if unknown, and the Input stays fixed.

December 2026, American Lead and Boutique Lead (`americanlead.set`, `boutiquelead.set`): two
calibrated captures of an SLO-100 (estimated gain 5.25 and 5.5) and five of a Small Box's
channel 2 (Gain 2–10, estimated Input). With `free drive feedback idle sag` both want more
feedback, 22 dB (14 and 8 from the schematic); the rest hardly matters. Score 22.5 → 21.2
and 27.2 → 23.8; `level_db` realigned. **Undone on 31 December**: nobody had published the tone knobs of these
captures, they were left at 5, and feedback flattens the response as the right knobs would. With the knobs fitted
the same way on both sides the drawing's amount is as near or nearer (DESIGN.md, "Presence and Resonance").
Fit the unknown knobs before a circuit value.

December 2026, California Lead (`californialead.set`): three calibrated lead captures of a 1984
Mark IIC+ head (13 dBu → Input +13.79 dB; knobs unknown). With the schematic's values and
only the knobs, equalizer and `drive_db` free, `amp-cli fit` brings tone within 0.6–1.3 dB
and envelopes within 1.2–1.8 dB. All three want both gain pots at 10 (more input beyond that
changes nothing) and the same `drive_db`, about −6.5; feedback stays at 10 dB. Score 24.1. With the
6L6GC fitted to its datasheet it is −4: the same push on a tube with less gain.

December 2026, Rectified Lead (`rectifiedlead-modern.set`, `rectifiedlead-vintage.set`: the `vintage`
keyword closes the feedback): three calibrated captures of a Rev G head (18.995 dBu → Input
+19.8 dB; knobs unknown, Treble and Bass fitted) and a Gain series (2, 5, 8) of a 1998 one with its knobs
published. With the drawing's values only `drive_db` was fitted: Vintage wants about −13, Modern
−23, set to −20. Scores 14.4 (Modern) and 12.6 (Vintage). The Gain series has about 9 dB
less low end than the drawing gives at its Bass 6, while the three others agree with the
drawing: it is scored at Bass 1.3 (0 to 2 since January 2027, when the unpublished tone knobs were fitted again with the
Vintage 30 load). The drawing has 1M for both channels' Bass, and no taper makes 6 that little: it is that series. A NAM capture cannot show supply sag, so Diodes / Tubes is unchecked.

December 2026, Bavarian Lead (`bavarianlead-blue.set`, `bavarianlead-red.set`; the keywords `bright`,
`structure` and `boost` set its switches): one capture per channel of a 1990s 101B head, every dial
at noon, switches and input level unpublished. With no circuit value fitted, a scan of the switches
puts both on Pre EQ 2 with Boost or Structure H (the two are too alike to tell apart); scored with Boost
and Input +12 dB: 13.5 (blue) and 17.5 (red). `drive_db` and feedback gain 0.3 on blue and 1.6 on red,
in opposite directions, so the drawing's values and the assumed ones stay. Open: on small signals blue
has 4 to 6 dB too much from 80 to 125 Hz; on a guitar red is 5 dB too bright at 12.8 kHz. The
clean channel had no capture then.

The same amp's orange channel (`rectifiedlead-orange-vintage.set`, `rectifiedlead-orange-clean.set`: the
`channel second` and `channel second-clean` keywords): one calibrated capture of each mode, knobs
unknown and fitted, the circuit and `drive_db` left as the red channel's. Scores 9.5 (Vintage) and
14.0 (Clean). A Gain series of its Modern mode, which the model leaves out, with its published knobs
(Bass 1.3 again) and that mode's switching put in by hand, scores 12.3 with nothing fitted: tone within
0.8–1.2 dB. Only `level_db` was set, by `amp-cli level`.

December 2026, the other added channels. Boutique Lead's channel 1 (`boutiquelead-ch1.set`): five
uncalibrated captures (Gain 2 to 10, other knobs unknown, Input 9 dB for all), the circuit fitted by
hand on small-signal level and response: mean 21.5 at Gain 2, 6 and 10, with 5 to 8 dB too much at
50 Hz. California Lead's rhythm channel (`californialead-rhythm.set`): three calibrated captures of the
1984 head, two clean and one at the edge, knobs and equalizer partly fitted: mean 20.0. Its `drive_db`
hardly matters there (within 0.4 over 3 dB), so it stays the lead channel's. American Lead's normal
channel had no captures then: it is the drawing's values.

Modern High Gain's rhythm channel: two block letter captures without knobs (`grnHG`, `grnLG`, taken
as Crunch and Clean) made through something that cuts the highs, so not a set to score. The difference
between them cancels that, and is the drawing's Crunch against Clean within 0.6 dB from 80 Hz to 2 kHz
(Bright off), at 10 dB less because of the unknown Pre Gains. British Crunch's and British
Chime's normal channels had no captures then: the drawings' values, unchecked.

December 2026, Modern High Gain from the factory drawing (`modern-block.set`): one calibrated capture
of a 1993 5150 with its knobs published (9.5 dBu → Input +10.29 dB; its Post 2 is our Master 4.2).
Nothing fitted. `compare` distance on the test signal, before → after: 17.9 → 17.0 at its Resonance
6, 17.2 → 11.7 at 3 (`docs/DESIGN.md`, "Presence and Resonance"). Harmonics gain the most (11 → 5 dB);
our small-signal highs above 2.5 kHz stay 6–13 dB too strong. `modern.set` is a 5150 II, another
circuit, with inputs tuned on the old model: its score goes from 18.8 to 22.3.

28 December 2026, 61 more captures (`sets-2026-12-28/`, where each manifest says its author, amp, load and what is
estimated). No circuit value was fitted to them; where the knobs are not published they were fitted once and
frozen, so those tone votes are generous. An input level that is not declared is taken as 12 dBu (Input +12.8 dB), as the NAM
block does. Votes against the original, on c983fed:

| Channel | Captures added | Vote |
| --- | --- | --- |
| Chime, normal | AC30CH, a modern circuit: Volume 2, five Cut positions | 16 |
| Clean | 1992 Twin reissue at Volume 5 and 8, declared level | 30 and 37 |
| Crunch | JCM 800 1959, whole amp, Volume 1 to 6; the four older ones, of a preamp only, are out | 12 |
| Boutique | clone of the Express at Volume 1 and 7, declared level | 38 |
| Modern High Gain, lead / crunch / clean | 6505 1992 Original (declared level) and a 1992 5150 | 19 / 15 / 5 |
| American Lead, overdrive / crunch / clean | SLO-100 reissue, declared level, knobs fitted | 42 / 33 / 61 |
| California Lead, lead / rhythm | two more Mark IIC+ heads, knobs fitted | 23 / 53 |
| Bavarian Lead, blue / clean / red | a second 101B | 23 / 17 / 37 |

On Modern High Gain's lead channel the two authors agree with each other within 1 to 2 dB from 315 Hz to 6.3 kHz, and
the model is off from both the same way: about 10 dB too much at 125 to 250 Hz and too bright above 2.5 kHz.

Where those two came from (roadmap step 13, the cascaded stages):

- **The lows are the power amp's**: with `--no-speaker-load` the 10 to 14 dB at 125 Hz fall to about 2, on all three
  channels. In the preamp the shape now stays the capture's from Gain 2 to 10.
- **The highs are the captures'**: at the sweep's −80 dBFS some NAM captures no longer play like their amp. The 6505's
  clean one loses 20 to 28 dB at 8 kHz against its own −60 and −45 dBFS, a Mark IIC+ one 4 to 5 dB. Against the 1992
  captures, linear down there, ours are within 3 dB. Read small-signal highs on a capture that passes that check.
- **The 1992 5150's input is not 12 dBu.** Over its Gain series our stages clip 10 to 20 dB before the captures at Input
  +12.8 dB, on every channel, and within a few dB at 0: scored there since (`sets-1992-input0/`). It is an estimate made
  with the model; the 6505, whose level is declared, is not touched. Checked with the 6505 as the ruler: at its declared
  level our stages start to clip within 0 to 6 dB of it (about 2), while at 12.8 the 1992 clips 9 to 24 dB later than
  ours on its crunch and clean. The three channels do not agree on one number (about 4 on the crunch, −2.5 on the clean,
  up to 10 on the lead), so 0 is a rounded estimate, good to about 5 dB, not a measure.
- **California Lead's `dark` capture** seemed to distort much later than the model. Its knobs were fitted on an older
  Gain network with the 240 Hz slider at zero: refitted (Drive 8.5, Bass 3, 240 Hz +4.5 dB), the harmonics' distance
  over level goes from 7.2 to 2.5 dB with the circuit as it is.

The Modern High Gain's preamp then got the drawing's 5%A Gain pots and the load on two plates (DESIGN.md, "Preamp
chain"). `score` against main (e3d13bd), no value fitted: 1992 clean 31.9 → 21.3, crunch 22.1 → 20.4, lead 19.8 →
19.3; 6505 clean 39.3 → 26.0, lead 31.7 → 29.8, crunch 28.4 → 28.8; 1993 lead 19.7 → 17.5. The gain does not
hang on the 1992 input: four of those captures at the old +12.8 dB improve too, by 10 to 17% a channel (its lead alone
scores better there than at 0). Above Gain 5 the crunch and lead captures still squeeze a guitar's dynamics
by 5 to 8 dB more than the model. Vote against the original,
worst case, main → now with the 1992 inputs at 0 in both: 9 → 18.

The captures, their renders, the DI and the manifests live in the project files (`nam/`),
outside the repository. Alongside the numbers, a few renders to listen to always help.

## 6. Real amps from public datasets

A NAM is already a model; a real amp recorded with the same DI at input and output is the
truth. Since 2026-12 we use these too, with the same method as Fractal: our modules
(triodes, grid, power amp, sag) configured on the dataset amp's circuit must get close to
the original. Fixes made in the shared modules apply to every archetype, so each change also
goes through point 5 (`score`) and `amp-cli level`.

1. Check the dataset before using it: DI and output aligned (correlation, a few samples of
   latency), no clipping, direct output or through a cabinet (above 5 kHz a cabinet cuts
   30–40 dB against the mids), knobs documented.
2. Write the circuit with the schematic's values and compare our amp's output without an IR
   (`--no-speaker-load` or not, depending on where the dataset takes the signal) with the
   real one.
3. Measure: tone in bands, envelopes, crest factor, harmonics; where the dataset varies the
   knobs, how much the real sound changes against ours (knob response).
4. For listening: a file that alternates original and ours every 5 s on the same passage,
   with the same IR on top (usually the Crunch's 4x12) and matched loudness.

First case, the JVM410H OD1 (December 2026). `Chain::JVM_OD1` is the channel with the
schematic's values (orange mode), for comparisons only:
`amp-cli render --archetype lead --circuit jvm-od1`. The dataset has the same DI for every
setting and absolute levels, so it measures the knob response too. Results with Input
−12 dB, Master 5 and `--no-speaker-load`:

- the dataset's output is on a resistive load: with our simulated speaker the treble came
  out 3–6 dB higher;
- over 26 settings the tone is on average within 0.7–1.2 dB and the loudness within ±1 dB as
  Gain, Bass, Mid and Treble change, with no circuit fitting at all;
- remaining: 2 dB less bass at 100–200 Hz (the real one has Resonance in the power amp:
  +3 dB at 80 Hz between the preamp output and the speaker), more treble at high gain and
  less at gain 1, the tone stack all at 0 almost silent (real pots have about 1% residual
  resistance: given to all, it worsened the NAM score by 1.8, discarded);
- a softer 12AX7 cutoff (`kp` 450 or 300 instead of 600) does not improve.

Second round, with Input −3 dB:

- the dataset is recorded in orange mode, not red: the 1 µF capacitor grounds half of V7b's
  plate load (22k instead of 104k). With it the envelope error, that is the attack dynamics,
  halves (from 1.3 to 0.65);
- `PowerValues::resonance` removes part of the feedback below a frequency, like the real
  power amp's Resonance; 0.5 at 150 Hz works best (the panel value is unknown). For the
  existing styles it is 0: the NAM score does not change (+0.00);
- over 25 settings the tone is on average within 0.75 dB (before 0.96) and the loudness
  within ±0.6 dB;
- remaining: 1.5–2.5 dB less at 125–200 Hz; from 8 to 12.8 kHz 2–4 dB more at gain 5 and up
  (not aliasing: it is the same at 8x; more likely the shape of the 12AX7 cutoff, step
  DBR-177); ours is less dynamic on the peaks (crest 1–2 dB lower).

The datasets, sources and licences are in REFERENCES.md. The files stay in the project files
(`datasets/`), outside the repository.

## Procedure for a new model

1. Write the circuit in `chain.rs` with the schematic's values.
2. Generate the profile, run it through the reference, compare.
3. Fix topology first (a wrong stage, a missing load: the harmonics and the response tell),
   then fit the knobs and the power amp's push (`drive_db`) with `fit`. Keep a margin:
   Master at 10 must push harder than the reference.
4. Listen: the numbers pick the direction, the ear decides.

## The simulated cabinet

The same loop as section 5, for the Cab block against measured IRs:

```sh
amp-cli score-cab first.set --fit                      # once per IR: where was the microphone?
amp-cli score-cab sets/*.set --save base.tsv           # before the change
amp-cli score-cab sets/*.set --baseline base.tsv       # after
amp-cli score-cab first.set --bands                    # where it is wrong, per third octave
```

```text
capture v30-57 lead.wav box=6 back=0 speaker=1 mic=0 free=distance,position,angle
```

A manifest is one cabinet, a line per IR: what its maker wrote down as the block's controls (a
menu's choices count from 0), and in `free=` what is not known. `--fit` looks for those once and
prints the lines to keep; later runs do not refit, which would hide regressions. The distance is
the RMS difference in dB over 23 third-octave bands from 63 Hz to 10 kHz, level taken out. Phase
and the room are not in it.

The sets, all outside the repository, are four free TONE3000 packs that say where the microphone
was (45023, 45022, 5645, 5827: 160 IRs of four cabinets) and four IRs from another source, which
do not. The speakers, microphones and the cone's geometry were fitted together on the packs, with
few numbers for many IRs; the four others were left out of the fit and are the check.

| Set | Speaker | Before the fit | After |
| --- | --- | --- | --- |
| `mesa` | Vintage 30, closed 4x12 | 3.1 | 1.3 |
| `tv` | Green 25, closed 4x12 | 4.3 | 1.7 |
| `sunn` | British 75, closed 4x12, three microphones | 3.6 | 2.1 |
| `deluxe` | American 50, open 1x12, four microphones | 3.7 | 1.6 |
| `first` | the check, microphone refitted for each model | 2.7 | 2.6 |

For scale: the four speakers of one box are 0.8 to 1.3 dB from their own average, and the four
cabinets of `first` 3.7 to 5.5 dB from each other. In the check only the Vintage 30 gained (3.1 to
1.9); the two open 2x12s lost 0.3 dB. Off the packs the model is a plausible cabinet, not a copy.

Giving each speaker the ripple its measured cones share then took `mesa` to 1.2, `tv` to 1.6 and `sunn`
to 2.0, with `first` unchanged. Above 5 kHz, in 1/36-octave detail, the model is 4.5 to 6.1 dB from an
IR, and one cone 4.4 to 5.7 dB from another in the same box: little is left to gain there. One
correction by place for every speaker fitted the packs but not the ones kept out (each model has its own: see
**Dips**).

Two more packs followed: 6046 (`twin`, an open 2x12 with places) and 79881 (`blue`, an Alnico 15 with
neither box nor places written down).

| Set | Speaker | Before | After |
| --- | --- | --- | --- |
| `twin` | Silver 50, open 2x12 | 3.3 with the American 50 | 1.9 |
| `blue` | Alnico 15, places fitted | 2.1 to 3.1 | 1.9 |
| `first` chime | Alnico 15, open 2x12 | 3.1 | 1.7 |

The open back itself needed no change: freeing the rear wave gained nothing, the error was the speaker's.
Fitted on one of the `twin`'s cones the Silver 50 is 2.2 dB from the other. The Alnico 15 fitted on `blue`
alone did not come closer to the chime IR (3.2 to 3.3), so both went into the fit and the chime is no longer
a check. The `first` clean stays at 3.1, and the Silver 50 is not nearer to it (3.5).

The Cream 65 came from 5004 (`cream`, a 2x12 with one microphone at 2.5 to 60 cm) and one IR of 95971, a
4x12. It first stood at 2.9 dB, the loosest of all, for two reasons, both ours. The 45 degree IRs had been read as
turned towards the cone's centre: at the middle and the edge of the cone the error by tilt has its minimum at 45
degrees *away* from it, in all six, 0.7 to 1.7 dB under the other side. The Cab cannot turn that way, so they are in the
fit (the scripts can) but not in the set. And the lows had been left out, though the 2x12 and the 4x12 both have a
stronger resonance than the model had. With both put right, and the places fitted once more, the set went from 2.8
to 2.1: 2.2 on the axis, 2.2 on the tilted ones, 2.1 on the 4x12.

| Kept out of the fit | Before | After |
| --- | --- | --- |
| centre / middle / edge of the cone | 3.2 / 2.7 / 2.9 | 2.6 / 2.1 / 2.3 |
| 2.5 / 5 / 15 / 30 cm | 3.1 / 2.9 / 2.8 / 3.0 | 2.4 / 2.2 / 2.2 / 2.4 |
| every tilted IR | 3.0 | 2.4 |
| the 4x12 | 2.4 | 2.4 |

So the 2x12 is known better, and nothing was gained on a cabinet the fit has not seen. The 2x12 still falls faster
below 80 Hz than any closed box should; `qts` is held at 1.25 so that the speaker does not take that on.

The Neo 100 (called Neo 50 while it was an estimate) came from the IR Capture Project (GhostNoteAudio on GitHub, no licence
written: reference only): a Jensen Tornado Special Edition in a ported closed 1x12, places and distances set with a
fixture (`neo`). The same box, places and microphones were used on a Vintage 30, which the model knows: untouched, it is at
2.3 (`neov30`, a cone, a box and a laboratory never fitted). Its error below 950 Hz is that box and room, not the
speaker, so it was taken out of the Tornado's IRs, as were its places. Against the raw IRs the Neo 100 is at 2.9, most
of it the port and the box's dip at 640 Hz. 45 degrees there also means away from the centre: left out.

| `neo` | Before | After |
| --- | --- | --- |
| dynamic microphone, fitted | 3.2 | 2.0 |
| two condensers, never fitted | 3.2, 3.4 | 2.1, 2.2 |
| each distance kept out | 3.0 to 3.2 | 2.0 to 2.1 |
| each place kept out | 2.7 to 3.5 | 1.5 to 2.3, the cone's edge 3.3 |

The Shadow 90 came from 5735 and 5737 (`c90`): a C90 and a Vintage 30 in the same closed 4x12, 56 numbered
places each and none written down. The same number is the same place on both (their differences from place to
place correlate by 0.86), so the places were fitted on the Vintage 30, which is known (1.5 dB, a cabinet it had
never seen), and frozen for the C90: 1.7 dB as a Vintage 30, 1.2 as itself, and 1.3 on places kept out of the fit.

The Black 200 came from 5646 (`evm`, a closed 2x12 of the 300 W EVM12L Black Label) and 45237 (`evm80`, five IRs
of the 1980s one the old combos had, with neither boxes nor places). On `evm` alone it was at 1.9 there, 2.2 on
the cone kept out and 1.8 on the microphones kept out, but 3.4 on `evm80`, which has 4 to 14 dB more at 5 to 6.3 kHz.
Both went into the fit with the same weight: 2.2 and 2.6. The British 75, the nearest before, is at 2.3 on `evm`,
the Cream 65 at 2.6 on `evm80`. No measured cabinet is left to check it on.

The `4x12 OS` box against a real one (32550, `os`, four IRs, places fitted): 2.7 dB, 2.8 as the usual 4x12. The IRs
are 15 ms long, too short to judge the lows it changes.

**Dips.** Between 300 Hz and 6 kHz (1/12 octave against a half-octave average) these 224 IRs have 4.2 dips
deeper than 3 dB each, and the Cab had 2.3. Three causes, each now in the model:
- the box's standing wave was 3 dB deep in `mesa` and `tv` against 7 to 9, and 20 Hz low;
- each speaker's ripple was the average of its cones. It is now one cone's; on the other cones of the box
  that costs about 0.1 dB of fine detail;
- the ripple did not change with the microphone's place. What moves is alike from cone to cone of a model
  (correlation 0.55 to 0.85) but not from model to model: learned without a cone, it lowers that cone's moving
  part from 1.25 to 0.90 dB in `mesa`, 2.0 to 1.7 in `sunn`, 1.9 to 1.75 in `twin`.

The Cab now has 3.0 dips, and its error in fine detail falls in every set with known places (`mesa` 1.4 to 1.2,
`deluxe` 1.7 to 1.3). In third octaves `first` loses 1 % and the 4x12 of `cream` goes from 2.1 to 2.4. The box
volume of `sunn` was raised to 6.6 to put its standing wave where it was measured.
