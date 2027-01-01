# Oxidize Amps: design document

The project's name is **Oxidize Amps** (formerly "Amp Sim"): to oxidize, to rust, a nod to
Rust. The plugin ids (VST3, CLAP, the app's bundle id) and the settings folder keep the
"Amp Sim" ones, so saved projects and settings still open.

An **idealized** guitar amplifier, simulated from the circuit, that processes audio in real
time. Written in Rust.

## Goal

1. **Touch feel comes first.** The model must respond to picking dynamics and to the
   guitar's volume knob like a tube amplifier.
2. **The sound must resemble the reference style**, not copy one specimen. The flaws of
   the original models (hum, noise, tolerances, ageing) are not wanted.
3. **Real time**: low latency and a CPU cost a plugin can afford.

## Out of scope

- **Cabinet model**: the cabinet is not modelled. The plugin has a convolver for a recorded
  IR chosen by the musician (see "Cabinet"), switched off when a real cabinet follows. No IR
  is included: the free ones we found cannot be redistributed.
- **Tremolo and vibrato** (the Twin Reverb's too). There is a reverb: see "Reverb".
- Noise, hum, microphonics.

## The archetypes

Code and docs use descriptive names (the archetypes). Towards the user each style has a
name that evokes the original's nickname or model number without the brand, like the
overdrive pedals (Scream 808, Gold Horse…): Vox, Fender, Marshall and the others are
trademarks and appear only as technical references. The shown name changes only in
`Archetype::display_name` and in the plugin's `#[name]`s: the ids stay.

| Name | Shown name | Reference | Preamp | Tone stack | Power amp | Where it saturates |
| --- | --- | --- | --- | --- | --- | --- |
| British Chime | Top Boost 30 | Vox AC30 Top Boost | ECC83, Top Boost channel | the 1961 Top Boost unit's Treble and Bass | 4× EL84 in class AB, cathode biased, no global feedback | mostly in the power amp; compresses early |
| American Clean | Blackface Twin | Fender Twin Reverb (blackface) | 12AX7, Vibrato channel | FMV with Fender values: low mids | 4× 6L6 with feedback | almost only at high volume; stays clean a long way |
| British Crunch | Plexi 59 | Marshall Plexi (1959 Super Lead) | two cascaded 12AX7 triodes (channels jumped), cathode follower | FMV with Marshall values after the cathode follower: high mids | 4× EL34 with feedback and presence | in the preamp and, at high master, in the power amp |
| British Lead | Brit 800 | Marshall JCM800 2203 | three cascaded 12AX7 triodes, the second a cold clipper; cathode follower | like the Crunch | like the Crunch; Master is the master volume | in the preamp; the power amp joins above Master 5 |
| Boutique Crunch | Wreck Express | Trainwreck Express | three cascaded 12AX7 triodes, tone stack right after the first, no cathode follower | FMV with Marshall capacitors, 250k Bass and 50k Mid, driven by the plate: Treble and Mid decide how hard the later stages are pushed | 2× EL34 into 3.4k, little feedback (4 dB), presence and master | in the preamp; from clean-crunch country rock to lead |
| Modern High Gain | Lead 6160 | Peavey 5150 (lead channel) | seven 12AX7 triodes: five in cascade, the third a 39k cold clipper, a unity buffer, and one more after the Post Gain; no cathode follower | FMV after the buffer, 47k slope | 4× 6L6 with light feedback, presence and resonance; Master is the Post Gain | all in the preamp |
| American Lead | Solo 100 | Soldano SLO-100 (Overdrive channel; Normal as its second) | four cascaded 12AX7 triodes, the third a 39k cold clipper behind a 470k / 1M divider; cathode follower | like the Lead, 47k slope | 4× 6L6 into 2.2k with feedback, presence and depth | all in the preamp |
| Boutique Lead | Little Box | Friedman Small Box (channel 2; channel 1 as its second) | three cascaded 12AX7 triodes, the second biased cold (10k) but bypassed; cathode follower | like the Lead | 2× EL34 into 3.4k with feedback and presence | all in the preamp |
| California Lead | Landmark 2C+ | Mesa/Boogie Mark IIC+ (lead channel; rhythm as its second) | 12AX7: a Fender-like clean pair, then three more triodes in cascade behind a second gain pot; no cathode follower | FMV with Fender values right after the first triode: it shapes what gets distorted | 4× 6L6 with feedback and presence, after the amp's own five-band equalizer | all in the preamp |
| Rectified Lead | Double Recto | Mesa/Boogie Dual Rectifier Rev F (red channel; orange as its second) | the American Lead's cascade with other values: four 12AX7 triodes, the third a 39k cold clipper; cathode follower | 680 pF, 20 nF, 20 nF, 47k slope, with the channel's Presence shunting its output | 4× 6L6; feedback out (Modern) or in (Vintage); diodes or two 5U4s | all in the preamp |
| Bavarian Lead | Euphoria 101 | Bogner Ecstasy 101B (blue channel; clean and red as its others) | three cascaded 12AX7 triodes on blue, four on red (the extra one biased cold), with lossy dividers between them; cathode follower. Clean: a Fender's pair round its stack, then a third triode | like the Lead with a 250k Treble; Fender values on clean | 4× EL34 at 530 V with feedback, presence and Excursion | in the preamp |

An archetype is a **configuration** of shared modules (which ones, in what order, with
what values), not a separate engine. The British Lead was added that way: a new
configuration, plus an optional third stage in the chain and a variant of the Gain network.

## Controls shared by all

| Control | Meaning | Notes per archetype |
| --- | --- | --- |
| Style | archetype | |
| Gain | preamp saturation | |
| Bass, Mid, Treble | the archetype's tone stack | the Top Boost has no Mid: in place of the fixed 10k there is a 20k linear pot, worth 10k at noon |
| Presence | highs in the power amp | on the British Chime it replaces the Cut, inverted; the Twin has none, and it does nothing there |
| Master | how hard the power amp is pushed | the Chime, Clean, Crunch and Boutique Crunch have none: held at noon, the sound they were voiced at (10 would be the original's full power amp; tried and dropped by ear) |
| Output | output level | does not change the sound |
| Speaker load | simulated speaker load | on by default |

Knobs go from 0 to 10. For each archetype the mapping is calibrated so that with everything
at noon it sounds **typical** of that amplifier.

In the plugin every amp keeps all six host parameters, but its panel shows only the original's
controls, with their names and in their order (see "Interface"); the ones the original lacks are
held at noon. The engine is the same for all.

## Touch feel

These are the phenomena the model must reproduce faithfully, even where the rest is
simplified:

1. **Grid current and bias shift** in the triodes: on a hard pick the grid conducts, the
   coupling capacitor charges and the operating point moves. The sound breaks up on the
   attack and "opens up" again as the note decays. This needs a triode model with grid
   current (Koren or Dempwolf) and the coupling capacitors in the circuit, not a static
   waveshaper.
2. **Cathode bypass capacitors**: their charge changes gain and response with the dynamics.
3. **Power-supply sag**: on loud chords the voltage drops and the amp compresses, then
   recovers. Mostly the cathode bias on British Chime, the supply on British Crunch, lighter on American Clean.
4. **Power-amp compression**: depends on the feedback (none on the Chime, about
   5 dB on the Crunch and the Clean).
5. **Guitar volume**: turning it down cleans the sound up without losing sparkle. Points 1–4
   give this if the input has the right impedance; consider a small simulation of the volume
   pot and the cable (optional).
6. **No aliasing**: saturation creates harmonics above Nyquist, so the non-linear parts run
   oversampled (4× by default; 1, 2 and 8 selectable).
7. **Latency**: no lookahead. Oversampling uses polyphase half-band IIR filters (the design
   of Laurent de Soras' HIIR): a delay of a few samples, non-linear phase only near Nyquist,
   no latency to report to the host.

## Speaker load

The power amp works into the impedance of a speaker in its box: a resonance peak in the bass
(about 50–120 Hz with 12-inch speakers) and impedance rising in the treble. It changes the power amp's response
and compression, even when a recorded IR (taken on a resistive load) follows. Model: an
equivalent RLC network seen through the output transformer. It follows the Cab block: every
speaker, box and back has its own curve ("Power supply and speaker"). With a real cabinet
after a neutral power amp, switch it off (`Speaker load` off).

## How it is modelled

| Part | Method |
| --- | --- |
| Triode stages, cathode follower | circuit with a non-linear triode (grid current included), solved per sample: DK method / state space with Newton-Raphson, or WDF with one non-linear root |
| Tone stack (FMV, Top Boost) | linear: third-order IIR filters derived from the transfer functions, coefficients recomputed when a control changes |
| Phase inverter | long-tailed pair solved as a circuit at start-up into a table of two inputs (signal, second grid's capacitor), solved with the power tubes' grids that load it |
| Push-pull power amp | simplified model: push-pull pentode/tetrode with crossover, feedback and presence as a filter in the loop |
| Output transformer | primary inductance that grows with level and then saturates, leakage, winding resistance and capacitance, from measured transformers; no hysteresis |
| Power supply | sag with rectifier (tube or diodes), resistance and filter capacitor, driven by the power amp's mean current |
| Speaker load | equivalent RLC per speaker, box and back, from datasheets and measurements |

Validation: every stage has an ngspice reference simulation of the same circuit. Tests
compare the tone stacks' frequency responses and the non-linear stages' transfer curves and
dynamics within a tolerance.

The Crunch is also checked whole, guitar to loudspeaker, on two hard palm mutes
(`spice/crunch_chain.cir`, `matches_ngspice_on_hard_hits`): the output is 5.2% of its RMS from
ngspice's, all of it from the phase inverter, which the netlist solves with its capacitors and its load
and the engine with a table; with the older, static inverter on both sides it was 0.13%. The rest of the
netlist has the model's own simplifications, so this checks the arithmetic, not the likeness to a
real amp. With those taken out (measured with the static inverter, 0.25 s of a DI):

| Solved as one circuit | Difference at the output | Where |
| --- | --- | --- |
| first plate and the volume network | 14% | under 0.5 dB, all below 1 kHz |
| second plate, follower and tone stack | 23%, since modelled: see "Cathode follower" | 2 dB in the mids after the stack, 0.4 dB after the power amp; 1.2 dB at 80 Hz |
| phase inverter with its capacitors, plates loaded by the power tubes' grids (typical values) | 29%, since modelled: see "Power amp" | 1.7 dB at 80 Hz, 0.9 at 160 Hz |

## Oversampling

`amp-core/src/oversample.rs`: cascaded 2× stages, each with two chains of first-order
all-passes. Coefficients are computed at start-up (de Soras' elliptic design).

| Stage | Coefficients | Transition band |
| --- | --- | --- |
| 1× → 2× | 12 | 0.03 (flat up to ~22.5 kHz at 48 kHz) |
| 2× → 4× | 6 | 0.2 |
| 4× → 8× | 4 | 0.3 |

Measured in the tests, at 48 kHz: response flat within 0.1 dB up to 18 kHz and image
rejection above 130 dB. On a hard-driven 5 kHz sine the worst alias goes from −17 dB
(without) to −87 dB (4×). The last value is the residue at 23 kHz, in the transition band
and inaudible.

**The player's choice** (`Oversampling`, in Settings): 96, 192 (default) or 384 kHz inside, half or
twice `Factor::for_rate`, or Hybrid. `Rig` changes it behind the same fade as a grid change. It is
not in presets, since it depends on the computer, and the plugin's parameter cannot be automated.

**Aliasing and stability** (`amp-core/tests/aliasing.rs`): what a steady note leaves below 20 kHz
away from its harmonics, against the whole signal. Gain and Master at 5, 0.3 V in, 1320 Hz (the top
of the neck), host at 48 kHz:

| Amp | 96 kHz | 192 kHz | 384 kHz | Hybrid | `Chain::fast` |
| --- | --- | --- | --- | --- | --- |
| Top Boost 30 | −44 dB | −50 dB | −58 dB | −50 dB | second triode to power amp |
| Blackface Twin | −86 dB | −102 dB | −111 dB | −101 dB | power amp |
| Plexi 59 | −38 dB | −54 dB | −65 dB | −52 dB | power amp |
| Brit 800 | −46 dB | −61 dB | −76 dB | −61 dB | third triode to power amp |
| Wreck Express | −33 dB | −47 dB | −59 dB | −47 dB | third triode to power amp |
| Lead 6160 | −35 dB | −49 dB | −61 dB | −46 dB | fourth to sixth triode |
| Solo 100 | −36 dB | −48 dB | −59 dB | −48 dB | third triode to tone stack |
| Little Box | −38 dB | −51 dB | −62 dB | −51 dB | third triode to tone stack |
| Landmark 2C+ | −70 dB | −98 dB | −100 dB | −93 dB | third triode to tone stack |
| Double Recto | −45 dB | −57 dB | −67 dB | −57 dB | third triode to tone stack |
| Euphoria 101 (red, Boost and Structure on) | −39 dB | −54 dB | −66 dB | −54 dB | third triode to tone stack (clean: power amp) |

The test holds every amp to limits on three notes, and at 1320 Hz at every host rate from 44.1 to
192 kHz with every choice, also with Gain and Master at 10. The limits are the same for all amps: a
new one that breaks them has a stage to look at. Two causes, told apart by running the stages one
at a time at 96 kHz with the rest at 384:

- **Folding.** The high-gain amps make it in the last triode before the follower, and the stages
  around it; with the Master at 5 their power amp adds nothing. The others make it in the power amp.
- **An unfinished solve**, which leaves the wrong charge in the capacitors: the stage then plays a
  tone of its own. The Lead 6160 did at 96 kHz (−10 dB). See "Triode stage", Solution.

Pedals pass under the same limits with the drive at 10, the worst at 1320 Hz being −44 dB at 96 kHz
and −63 dB at 192 (Blue). Effects are not oversampled and need not be: far from the note they leave
less than −50 dB at every host rate; the worst are the chorus and the detune at 44.1 kHz (−54 dB on a
4190 Hz note), from reading between samples.

`Chain::doubled` runs some stages at twice the rate around them, with every choice, on the amps that were over the
limits:
- The rebuilt Lead 6160 has more gain before its last clippers than any other amp (−28, −40 and −55 dB): its fifth and
  sixth triodes, 23% more CPU for the amp. Its rhythm channel does without.
- The Double Recto's last triode, with the follower and the stack: solved as one circuit it clips harder, and went 1 dB over
  at 96 kHz. Its Clean does without.
- The Wreck Express and the Top Boost clip in the power amp, hard since it gets the original's volts ("Calibration at
  noon"): −24 and −28 dB at 96 kHz. Their power amp, 60 to 70% more CPU for the amp; the worst block goes from 28 to 42% of a
  64-sample buffer at 48 kHz on the first and from 23 to 35% on the second, where the heaviest amps take 43 to 57%.

The test listens after half a second of the note: a power amp in grid current takes that long to find its bias, and the
drift, which is the circuit's own, would count as stray.

**Hybrid** runs each amp at 96 kHz and only the stages that alias, `Chain::fast`, at 192: another 2×
half-band pair around them, sample by sample (`Doubler`), so the power supply's sag still reaches
the preamp as before. The high-gain amps come within 3 dB of 192 kHz on that note, at about a quarter
less CPU. Its price: with the Master at 10 the power amp clips too, and there these amps alias as at
96 kHz (Solo 100: −25 dB against −34). Pedals run at 192.

`Amp` hands each block to the oversampler in 256-sample pieces, and the non-linear stages
run in the high-rate closure.

## Triode stage

`amp-core/src/triode.rs`: common-cathode stage with a 12AX7, solved per sample at the
internal rate. The circuit: input capacitor, grid leak, grid stopper, tube, plate resistor,
cathode with Rk and Ck.

- **Plate current**: Koren model (mu 100, ex 1.4, kg1 1060, kp 600, kvb 300).
- **Grid current**: Dempwolf model. It charges the input capacitor on hard picks and
  shifts the bias (bias shift), then returns to rest.
- **Electrode capacitances**: grid-plate 1.7 pF, grid-cathode 1.6 pF, plate-cathode
  0.46 pF (RCA 12AX7 datasheet, plus a little wiring), as trapezoidal capacitors between
  the nodes. The grid-plate one, multiplied by the gain (Miller effect, about 100 pF), makes
  a low-pass near 20 kHz with the grid stopper that removes the highest harmonics before the
  next stage. At 4× the Lead's worst alias goes from −35 to −44 dB at 1.2 kHz, the Chime's
  from −42 to −51 dB at 2.5 kHz. By ear the difference is small. The follower's own and the
  inverter's are left out; the power tubes' grids do ("Coupling and grid current").
- **Solution**: trapezoidal capacitors, a 3×3 Newton-Raphson on the grid, cathode and plate
  nodes; a cathode follower on the plate is part of it (next section). A step is shortened, all three nodes together, only when it would land the grid more than
  2 V above the cathode or take the plate past the knee (`step_scale`). Limits in volts per node ran
  out of iterations on the 100 V swings between high-gain stages. The operating point is computed at start-up with the
  capacitors open.

- **Source impedance**: in series with the grid stopper is the output impedance of whatever
  drives the grid (`set_source_impedance`). It may be the previous plate,
  `ra ∥ (rp + (mu+1)·rk)` with rk only if unbypassed (38k for a bypassed 100k, like the
  Ampbooks calculator). Or the Gain, tone stack or pot network, recomputed when the knob
  turns. More resistance before the grid means grid current clips the positive side early,
  so the stage clips on both sides and odd harmonics dominate, as in the NAM captures (Valve
  Wizard, ch. 1, §1.14). With this change the distance from the NAMs went down on all 12
  comparison captures (TW 6 from 9.2 to 7.5, JCM800 G10 from 20.1 to 18.5).

Values of `StageValues::ECC83_PREAMP`: B+ 250 V, Ra 100k, Rk 1.5k, Ck 22 µF, Cin 22 nF,
leak 1M, stopper 68k. Operating point: plate 170.10 V, cathode 1.198 V, 0.80 mA.

Validated with ngspice (`spice/triode_stage.cir`, the same circuit with Koren and Dempwolf
as B sources). Plate maximum / minimum:

| Input | ngspice | Rust |
| --- | --- | --- |
| 0.01 V, 1 kHz | 170.70 / 169.50 V | within 0.2% |
| 2 V, 200 Hz | 249.12 / 93.62 V | within 0.2% |
| 8 V, 200 Hz | 250.00 / 83.21 V | within 0.2% |

The `matches_ngspice` test compares these values.

The Crunch's complete preamp, simulated in ngspice with the stages loading each other and
the capacitances, on the test DI's palm mutes: Rust's level is 1 dB higher, the attack is
the same or sharper, and the bands from 1 to 20 kHz match within 1 dB. The attack dip you
hear does not come from the preamp.

**Preamp**: each archetype's chain is in the section "Preamp chain"; power amp, sag and
speaker in the sections that follow.

**Levels**: a sample of 1.0 is 1 V at the amplifier's input (`FULL_SCALE_VOLTS`). A single
coil pickup peaks around 0.5 V, a humbucker around 1 V: DIs must be recorded (or scaled)
that way, because saturation depends on the true level.

**CPU**: 23 s of audio with two stages at 4× is processed in 2.8 s, about 8 times faster
than real time on one core.

## Cathode follower

`amp-core/src/follower.rs`: a 12AX7 with its grid on the last gain stage's plate, its plate on the
same supply and the tone stack on its cathode. There is no resistor between plate and grid in any of
the drawings, so the three are one circuit and are solved as one. When the stage cuts off, its plate
rises, the grid passes the cathode and grid current pulls that plate down: the asymmetric clipping
typical of the Plexi.

- **Solution**: the follower lives inside the stage that drives it (`TriodeStage::set_follower`). The
  tone stack is linear within the sample, so the cathode sees it as a voltage behind a resistance
  (`ToneStack::open_circuit`, `input_node`). The cathode is then taken out of the equations
  and the stage's Newton stays 3×3 (`CathodeFollower::load`). The cathode's current goes back into the
  stack (`ToneStack::drive`). With Hybrid the stage and the stack must run at the same rate (a test in `chain.rs`).
- **Supply**: both halves of the tube hang on the same node, as Marshall's voltage charts and the drawings
  show. Loaded by the follower the last stage needs its real voltage: Brit 800 350 V
  ([Robinette's drawing](https://robrobinette.com/), node B+4), Solo 100 378 V and Top Boost 290 V
  (drawings), Little Box 350 V (assumed: same preamp as the Brit 800). At rest the cathode sits within a volt or so
  of the plate, as on Marshall's charts.
- **What it changed** (December 2026): before, the plate reached the follower through a 270k "stopper" that no drawing
  has, and the follower drove the stack as an ideal 1k source. On loud notes the stack
  takes more current than the follower's 100k can sink and the grid takes the plate's: peaks come out lower (5 dB on the
  Double Recto) and fuller by 1 to 1.5 dB around 100 Hz. Small signals do not change. An
  earlier try (DBR-179) kept the stopper and the old supplies and scored worse on the captures.

Validated with ngspice (`spice/cathode_follower.cir`): the Brit 800's last stage, follower and stack at noon,
on a 40 V hit at 110 Hz over a quiet 1 kHz. Everything within 0.1 V:

| | ngspice |
| --- | --- |
| at rest | plate 202.59 V, cathode 203.01 V |
| plate's top | 298.66 V |
| cathode, top / bottom | 297.77 / 111.75 V |
| after the stack, 0–10 ms | −59.90 / +57.03 V |
| after the stack, 10–20 ms | −60.46 / +52.01 V |

## Preamp chain

`amp-core/src/chain.rs`: an archetype picks the stages, their order and their values.

| | American Clean | British Crunch | British Chime | British Lead | Boutique Crunch | Modern High Gain | American Lead | Boutique Lead |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| First triode | 100k, 1.5k ∥ 25 µF | 100k, 2.7k ∥ 0.68 µF, B+ 282 V | 220k, 1.5k ∥ 25 µF | 100k, 2.7k ∥ 0.68 µF | 100k, 1.5k ∥ 0.68 µF | 220k, 1.82k ∥ 1 µF, B+ 311 V | 220k, 1.8k ∥ 1 µF | 220k, 2.7k ∥ 0.68 µF |
| Then | tone stack, Gain | Gain | Gain | Gain (mixer before the pot) | tone stack (from the plate), Gain | Gain (470k ∥ 2.2 nF mixer before the pot) | Gain (470k ∥ 2 nF mixer before the 500k pot) | Gain (mixer before the pot) |
| Second triode | 100k, 1.5k ∥ 25 µF | 100k, 820 Ω ∥ 0.68 µF, B+ 282 V | 220k, 1.5k ∥ 25 µF, B+ 290 V | 100k, 10k unbypassed (cold clipper) | 100k, 1.5k ∥ 0.68 µF | 100k, 1.82k ∥ 1 µF, 470k grid | 100k, 1.8k ∥ 1 µF, 470k grid | 100k, 10k ∥ 0.68 µF (cold but bypassed) |
| Third triode | — | — | — | 100k, 820 Ω unbypassed, 470k leak, B+ 350 V | 100k, 820 Ω unbypassed, 470k leak | 22 nF into a 470k / 1M divider, 39k unbypassed (cold clipper), 1 nF on the plate | 20 nF into a 470k / 1M divider, 39k unbypassed (cold clipper), 1 nF on the plate | 4.7 nF input, 820 Ω unbypassed, 470k leak, B+ 350 V |
| Fourth triode | — | — | — | — | — | 220k grid, 220k, 1.82k ∥ 1 µF; then two more stages (below) | 20 nF, 220k grid, 220k, 1.8k ∥ 1 µF, B+ 378 V | — |
| Then | — | cathode follower, tone stack | cathode follower, tone stack | cathode follower, tone stack | — | tone stack (from the plate), Master, one more triode | cathode follower, tone stack | cathode follower, tone stack |

The first stage takes the guitar without a coupling capacitor.

- **Crunch**: the 0.68 µF on both cathodes raise the gain only above the bass, so the bass
  stays tight before saturation. Values from the Unicord drawing of July 1970 (rebuilt in
  LiveWDF): the second cathode is 820 Ω ∥ 0.68 µF (it used to be unbypassed), and the gain
  stages sit at 282 V after the 10k resistor (formerly 250 V, the value shared with the
  other archetypes). Compared with a NAM profile of a real 1959 (amp only captured, not
  distributed with the project): with the bypass the harmonics between 2 and 11 kHz rise by
  1–3 dB, towards the profile's.
- **Crunch, the Gain**: not an ideal divider but the 1959's high treble channel network
  (`amp-core/src/volume.rs`): 2.2 nF coupling (the 22 nF belongs to the normal channel; up
  to this version we used 22 nF by mistake), a 1M log pot with the 5 nF bright capacitor on
  its top part, a 470k ∥ 470 pF mixer towards the second triode, loaded by the other
  channel's mixer (volume at zero). Below maximum the bright cap bypasses the pot above the
  bass: at noon treble passes at −10 dB, 1 kHz at −11.7 dB and 120 Hz at −25.7 dB, where
  the ideal divider gave −20 dB at every frequency. At maximum 1–3 kHz pass at −7.5 dB and
  the low E (82 Hz) at −12.7 dB: the 2.2 nF cuts bass even at full volume. Against the NAM
  profile the 22 nF left 3–4 dB too much between 160 and 400 Hz. It is the Plexi's
  "crunch": the bass stays out of the second stage's saturation. Introduced because the
  Crunch sounded rubbery.
  The second stage's grid is attached to the mixer with no capacitor of its own, as on the
  1959 (`cin: 0` in `StageValues`: a DC-coupled stage). The grid is a node of the Volume
  network, solved together with the stage: within the sample the network is an open-circuit
  voltage behind a resistance (`Volume::open_circuit`, `grid_resistance`), the stage uses
  it as its source and its grid current flows back into the network (`Volume::commit`). So
  on loud notes the grid current charges the coupling capacitor and the mixer's, the grid
  drops and the stage runs colder for a few milliseconds, as in ngspice
  (`spice/crunch_v2_volume.cir`: formerly 15 V RMS error on the plate during the hit, now
  under 0.01 V). Before, the network gave only the open-circuit voltage and the grid saw a
  fixed 270k with 940 pF: it limited grid current but had no memory. In the whole amp the
  difference is small (distance 0.17 on the profile). Before that the stage had its own
  22 nF charged through a 68k stopper: on loud notes the grid stayed cut off for half a
  cycle and the second harmonic rose to −3 dB from the fundamental, against the profile's
  −22…−33 dB (measured with `amp-cli probe`, see [CALIBRATION.md](CALIBRATION.md)). Now at
  880 Hz and −18 dBFS it is at −17 dB.
- **The Gain pot after the stack** (Twin, Express, Mark IIC+, Ecstasy clean): the pot is the stack's load,
  with the Bright capacitor round its top and the second grid straight on its wiper, so the three are one
  7-node circuit (`ToneStackValues::gain_pot`). Grid current goes back into it as on the Crunch
  (`ToneStack::open_circuit`, `commit`). It costs no more than the ideal divider it replaced (until December 2026),
  which had no memory, left the stack's impedance out of the Bright and put a 22 nF and 68k of its own before
  the grid, which these amps do not have. The **Chime** has the Vox drawing's 500 pF, 500k and 100 pF
  in a `Volume` network. All five match ngspice within 0.01 dB and 0.3 V on a loud hit (`spice/gain_pots.cir`).
  Against the captures (`score`): Chime 20.8 → 17.9, 2C+ lead 24.2 → 19.3, its rhythm 20.1 → 19.7, Twin
  32.2 → 23.4. The Twin's part comes from the pot's curve: one circuit has one curve, the audio one that a
  reissue's level at Volume 4 to 10 gives, where the divider was linear (fitted to the drive) with an audio one for the
  Bright alone. Volume 10 drives the power amp as before, lower settings less. The Express's captures
  (a clone's, December 2026) came later, and its drawing was not found again: the grid straight on the wiper is assumed (some builders add a stopper).
- **Crunch, jumped inputs** ("Jumped inputs" option, off by default): the guitar also goes
  to the normal channel, as with the jumper between the 1959's inputs. Its triode has an
  820 Ω cathode fully bypassed (250 µF), couples through 22 nF to its 1M volume and the
  wiper reaches the second triode through the 470k ∥ 470 pF mixer that otherwise goes to
  ground. The normal volume follows the Gain knob. Both channels invert, so they add in
  phase. At full volume the slope between 82 Hz and 1 kHz almost disappears and the low E
  gains more than 4 dB. Against the Plexi "Driven" NAM, at Gain 7, Bass 1, Mid 8, the mean
  band distance falls from 0.92 to 0.62 dB. It stays an option because it changes the
  character of the bass: the low E's attack no longer grows with the master as on the high
  treble channel alone.
- **American Lead**: from Rob Robinette's annotated SLO-100 schematic, without audio
  references (DBR-233). The 470k / 1M divider in front of the cold clipper is its Thevenin
  equivalent (`StageValues::divider`: two thirds of the signal through 320k). The effects
  loop between the two cathode followers (about −2 dB net) is left out. Drive −1 dB (the
  Lead's when it was written); the level brings the archetype to the others' loudness at
  noon. To be fitted to the captures.
- **Boutique Lead**: Friedman does not publish the schematic (DBR-234). The topology is the
  one of the tracings around and of the BE-100 schematic: a cascade like the 2203, but the
  second stage keeps the cold bias (10k) with the 0.68 µF bypass, so it saturates hard and
  asymmetrically with all the gain; 4.7 nF in the third stage, where the tracing says
  2.2 nF (Fractal Audio's note on the real amp). Drive −4 dB like the Lead: at −1 the power
  amp already saturated at Master 5 and Treble lost effect. Typical values, to be checked on
  the captures.
- **Lead**: the 2203 schematic. The first plate is 100k, as on Marshall's 1988 drawing (220k until then: too
  dark and too saturated at every Gain of the captures). The Gain has the 470k ∥ 470 pF mixer **before** the 1M pot
  (470 pF bright): at maximum the bass passes about 3.5 dB below the treble, and the pot
  drives the second stage's grid directly. The second stage, with an unbypassed 10k
  cathode, sits near cutoff at rest (plate at 91% of B+) and cleanly cuts the bottom of the
  wave: the cold clipper that gives the 2203 its compression. Where schematics differ
  (third stage leak) there are typical values. The third stage exists only in this chain
  (`Chain::v3`).
- **Boutique Crunch**: inspired by the Trainwreck Express, the country rock and classic rock
  amp. The tone stack with Marshall values (250k Treble pot) sits right after the first
  triode and is driven by the 100k plate, as on a Fender: its loss comes before the gain, so
  Treble and Mid also act as Gain for the two later stages. No cathode follower. The power
  amp has two EL34s into 3.4k and only 4 dB of feedback. Fitted to three NAM captures of a
  real TW Express (TONE3000, outside the repo), at Gain 6.2, 7.5 and 10: with the Crunch's
  power amp (four EL34s, then 8 dB) and the Marshall's pots (Bass 1M, Mid 25k) every fit lowered
  the feedback and the Bass and raised the Mid. With a 250k Bass, 50k Mid and the new power
  amp, at the knobs of the Gain 6.2 capture the distance falls from 14.2 to 11.
- **Modern High Gain**: the 5150's lead channel from the 1992 factory drawing (81501510, sheets 1–3,
  [el34world](https://el34world.com/charts/Schematics/files/Peavey/5150_evh.pdf)); until December
  2026 it had typical values. In order:
  - V1A (220k, 1.82k ∥ 1 µF) through 22 nF and 470k ∥ 2.2 nF into the 1M Pre Gain, with 1 nF and 1M
    from its top to its wiper and 1M to ground (`VolumeValues::r_top_wiper`, `r_top_ground`). The drawing
    says 1M **5%A**, twice as low at noon as the usual audio pot, and so does the rhythm channel's
    (`Taper::Audio`): a 1992 one captured at Gain 2 to 10 follows that curve, not the 10% one used until
    December 2026;
  - V1B (100k) behind 470k; V2A, the cold clipper (39k unbypassed), behind 470k / 1M, its plate
    loaded by 1 nF; V2B (220k) behind 220k;
  - V5B (220k, 2.2k unbypassed) behind **1M / 100k**, a loss of 21 dB between two saturated stages;
  - V5A (100k, 2.2k), with 1M from plate to grid (`StageValues::r_feedback`) and 1M in: a buffer of
    gain about −0.9. There is **no cathode follower**: it drives the stack through 470k into 33k ∥
    (47k + 10 nF) (`ToneStackValues::input_shunt`);
  - the stack: 47k, 570 pF, 22 nF, 22 nF, High 250k and Mid 50k linear, Low 1M audio, 47k from the top
    of Mid to ground. Mid is a three-terminal pot here (`ToneStackValues::mid_top`);
  - Post Gain, then V3A (68k, 3.3k ∥ 4.7 nF), a gain stage before the inverter (`Chain::recovery`).

  A plate that works into a load has the two in parallel as `ra`, with the `b_plus` that keeps its
  operating point: V2A, a 97k source near cutoff, loses 2.2 dB into 330k. The same load is still missing on
  other amps (Rectified Lead's cold clipper 2.2 dB, British Lead's 1.5, Boutique Crunch 1.1, the rest
  under 1): with it the Rectified Lead's Vintage and the Bavarian Lead's red move away from their captures
  by 7 to 9%, so it waits for what it uncovers there. Left out too: V5A's 22 nF in the feedback loop, which
  takes 1.5 dB of its swing on hard notes. The drawing prints no voltages: 456, 328 and 311 V come from its dropping
  resistors (4k, 22k, 10k) and the tubes' own currents. `drive_db` is not fitted: it undoes the
  stack's normalisation (−15.8 dB) and adds the 470k / 33k loss (−23.7 dB), so volts are the
  original's. Our Master curve is steeper than its pot: Master 5 is its Post Gain at about 3.
  Which channel each relay contact belongs to follows from K1 and K2, whose coils are in series:
  in the lead channel V2A's 220k to ground and V1B's 22 µF are out. Left out: the effects loop and V3B, the cathode follower that feeds it.
- **California Lead**: from a public SPICE netlist of the Mark IIC+ (github.com/jamesdunne/mkiicp-experiments,
  `spice/mkiic+-full.net`), which other redraws of the schematic agree with. The first triode and
  a Fender tone stack, Volume 1 with its 180 pF Bright switch and the second triode are the
  clean channel; the lead circuit then runs through 680k into the 1M **Lead Drive**
  (`Chain::lead_drive`, a second volume network solved with the grid it feeds) and three
  more triodes (`Chain::v5` is the fifth) with 1 nF and 170 pF to ground at the last two grids
  (`StageValues::c_grid`), which cut the fizz. No cathode follower: where a plate drives the next
  network through a capacitor, `ra` is the two in parallel, with the `b_plus` that keeps the
  operating point. The fourth cathode has the Lead Bright pull's 0.22 µF in: closer to the
  captures at every gain than without. What the original has after the last triode (Lead Master,
  a recovery stage at millivolts) is linear: the recovery stage is only its cathode's low shelf
  (−3.9 dB), and Lead Master (`Controls::lead_master`) a gain on the Master that is 0 dB at noon.
  Then the **equalizer** (`FiveBand` in `eq.rs`), between Master and the power amp as on
  the original: 80, 240, 750, 2200 and 6600 Hz, ±12 dB. Its band width (Q 1) is an estimate.
  Left out too: the Treble Shift, Bass Shift and Deep pulls, the equalizer's switch
  and Simul-Class (the power amp is the 100 W, four 6L6 version). Calibrated on NAM
  captures of a 1984 head (CALIBRATION.md).
- **Rectified Lead**: from the factory drawing RF-1F (June 1993, Rev F), red channel; the operating
  points come out within a few volts of the ones printed on it. The Presence of this channel is not
  in the feedback loop: 22k, 3 nF and a 25k pot in series from the tone stack's output to ground
  (`ToneStackValues::presence`), so the power amp's own (the orange channel's knob) stays at noon.
  The **Modern / Vintage** switch lifts the 47k feedback resistor (`PowerValues::feedback_switch`):
  in Modern the loop is open, and the speaker's resonance and rising treble come through. The
  **Diodes / Tubes** switch swaps silicon for two 5U4s (`PowerValues::tube_rectifier`,
  from the 5U4-GB's datasheet): from the same transformer, B+ idles lower and sags more.
  Not on the drawing: the output transformer's impedance (2.2k, the SLO's) and the choke (5 H).
  Left out: the effects loop, Bold / Spongy, EL34s. Vintage is about 9 dB quieter than Modern at noon: the
  loudness rule holds for Modern, the default. Calibrated on NAM captures (CALIBRATION.md).
- **Rectified Lead, orange channel** (DBR-294, `Chain::RECTIFIED_ORANGE` and `_CLEAN`): the same
  drawing's switching table says what each mode changes, always from the red channel's values.
  *Vintage*: a stack with 500 pF and a fixed 22k + 3 nF to ground, its own Gain and Master, the
  feedback always in, and its Presence in the power amp. *Clean*, on top of that: no cathode
  bypass on V1a, V2a and V3a, only 2.2M ∥ 82 pF before the Gain pot, 82k round the top of the
  Master (`Chain::master_bypass`) and twice the feedback (`Chain::feedback`). Left out: the switch
  on the back that turns Vintage into Modern.
- **Bavarian Lead** (DBR-277, `Chain::BAVARIAN_BLUE`, `_RED`, `_CLEAN`): no factory drawing is public. The
  values come from a hand-traced set ([guitar-gear.ru](https://guitar-gear.ru/forum/topic/2890-bogner-ecstasy/)); a
  second trace with the supply voltages (el34world), owners' lists of stock values and interior photos
  of a 2002 101B agree with it. *Blue*: V1 (820 Ω ∥ 0.68 µF), 4.7 nF, the 1M Gain pot, 499k ∥ 470 pF into the
  second grid with 499k to ground, then 2.2 nF, 499k into 499k and the last triode (1k). *Red* puts a cold stage
  (10k) before the last one, behind 499k and 499k ∥ 470 pF into 499k: that divider is the
  `Chain::lead_drive` network without a pot. *Clean*: a 220 pF Fender stack on the first plate, a
  1M Gain, 3.3M ∥ 12 pF into 220k, a third triode and, through 10 nF, the 50k volume: with the plate
  that small capacitor cuts the lows below 187 Hz (`Chain::volume_coupling`).
  The switches (`Chain::for_controls`): **Pre EQ** 470 pF or 4.7 nF round the top of Gain (100 or 220 pF on
  clean); **Structure** High halves the second cathode's 4.75k and bypasses it with 2.2 µF; the **Boost** takes away the
  100k ∥ 1 nF that loads the second grid (11 dB in the lows, 10 in the highs), on clean it puts 1M across the 3.3M.
  With the Boost off the lead channels are mild at noon, as the drawing's losses say.
  The traces disagree in two places: the order of the resistors before the cold stage, and a 470 pF across the last
  stage's 499k that only one has; the set that shows the switching is followed. Assumed: the output
  transformer's impedance (2k) and the feedback tap (8 Ω), the supply of the clean stages and the phase inverter (340 V).
  Red is as before about 2004, when the factory gave it more gain (2.7k + 0.22 µF across the 10k).
  Left out: the effects loop (bypassed), Plexi mode, Air, Old / New (triode), Class A and half
  power. No direct captures yet, so nothing is fitted.
- **American Lead, normal channel** (DBR-294, `Chain::AMERICAN_NORMAL` and `_CLEAN`): from the
  drawing of March 1996. V1a is shared; then 470k into a 500k volume of its own, V1b with an unbypassed
  2.2k, a 2.2M ∥ 120 pF / 330k divider (`StageValues::c_divider`) and the last triode, where the
  overdrive channel comes in too. *Clean* puts another 470k in series and 39k to ground
  (`VolumeValues::r_shunt`): about 18 dB quieter, made up in `level_db`. The drawing has Bright on
  two throws of a switch, 470k or 470 pF, which would leave no lows: here the capacitor goes across
  the resistor. Checked later against one capture of each mode (`docs/CALIBRATION.md`).
- **Boutique Lead, channel 1** (DBR-294, `Chain::BOUTIQUE_PLEXI`): no drawing is public. The
  shared first triode, a Gain pot, one hot stage (820 Ω) and the follower: three stages with the
  phase inverter, as the tube count allows. Fitted to five NAM captures (Gain 2 to 10): no
  mixer resistor, the 820 Ω bypassed (12 dB more gain than the first guess), 2.2 nF into the
  pot and a pot flatter than the usual audio curve. Bright's 100 and 500 pF are the Express's.
- **California Lead, rhythm channel** (DBR-294, `Chain::CALIFORNIA_RHYTHM`): the clean pair, then
  3.3M ∥ 20 pF over 680k ∥ 47 pF into the recovery triode, which here can saturate. Every knob is
  shared with the lead channel, as on the original.
- **Modern High Gain, rhythm channel** (`Chain::MODERN_RHYTHM` and `_CLEAN`): the same drawing with
  its relays at rest. V1A goes through two mixers in series (`VolumeValues::pre_mix`) into the 1M
  Clean Pre with 180 pF round its top: 470k ∥ 270 pF (*Clean*) or 2.2M ∥ 470 pF (*Crunch*), then 1M
  with the Bright switch's 470 pF; *Clean* adds 39k from the pot's top to ground. V1B's cathode has 22 µF
  more, and 220k from V2A's grid to ground takes 8 dB before the cold clipper. The rest is the
  lead channel's, with a Post of its own. The 0.1 µF under the 39k is left out (0.9 dB at 82 Hz).
- **Crunch, normal channel** (`Chain::BRITISH_NORMAL`): Volume II with Volume I at zero. The jumped
  channel's triode and 22 nF into the shared second triode, through 470k with no capacitor. The other
  channel's 470k ∥ 470 pF to ground takes the highs down from 1.4 kHz: that is its dark voice.
- **Chime, normal channel** (`Chain::CHIME_NORMAL`): from the Vox drawing AC30/TB
  ([el34world](https://el34world.com/charts/Schematics/files/vox/Vox_ac30.pdf), sheet 2). One triode
  (220k from 275 V, its 1.5k shared with the other channel's), 47 nF, a 500k volume and 220k to the
  phase inverter, loaded by the Top Boost's 220k and tone controls. Nothing else
  (`Chain::direct`): only the Cut acts on it. `drive_db` is not fitted: it undoes the Master held at
  noon, so volts at the phase inverter are the original's.
- **Chime**: the values are typical, not a copy of one schematic. The "bright" capacitor on
  the volume is still missing.

CPU: 23 s of audio on the Crunch in 3.7 s, about 6 times faster than real time.

### Bright switches and low inputs

- **Bright** (`Chain::bright`): a capacitor across the top of the 1M Gain pot. At low volume
  the highs skip the attenuation; at 10 it does nothing. Twin (AB763): 120 pF, on or off. Express:
  off, 100 pF or 500 pF (some drawings say 50 pF for the small one). California Lead: 180 pF, on or off. Bavarian Lead: its Pre EQ. The 2203, 5150 and SLO have
  theirs always in, in the volume network. On
  channels with a `Chain::volume` network the capacitor joins the network
  (`Volume::set_bright`): the Small Box's channel 1 (off, 100 or 500 pF), the SLO's normal channel and the 5150's rhythm one (470 pF).
  On amps whose stack comes before the pot it is part of the stack's circuit
  (`ToneStack::set_bright`). Checked on NAM captures of a Twin reissue, Bright on and off: at Volume 10
  no change, at 8 about +5 dB at 8 kHz, as ours.
- **Low input** (`Chain::low_input`): two 68k resistors halve the guitar (AC30, Twin, 1959, and,
  with 22k, the 5150, whose manual gives the high input twice the gain). It also loads the pickup (136k
  against 1M), which a DI recorded into a high impedance cannot show: left out. The 2203's skips
  the first triode, 24 dB quieter at noon: tried on guitar and dropped, so the Brit 800 has the
  high input only. Express, SLO and Small Box have one input.

### Channels

An amp whose original has a second channel has a **channel switch** (`Controls::channel`,
`Archetype::channels`). Main is the channel the archetype is named after: the default, and what
saved sounds play. `Chain::for_channel` gives each channel, and each mode of it, a chain of its own,
with its own `level_db`: the loudness rule holds for each, and `amp-cli level` and `bench` list them all.
`Controls` carries only the knobs of the channel that plays; the hosts keep both sets. Which knobs a
channel has of its own follows the original: all six on the Rectified Lead, Gain and Master on the
Modern High Gain, American Lead and Boutique Lead, Gain on the British Chime and British Crunch, none on
the California Lead. The Bavarian Lead has a third channel (`Channel::Third`), with its own Gain and
Master; its clean one has all six. Its Structure and Boost switches change values in the chain, through
the same fade.
A preset saved on a channel added after its amp was released marks the style (`boutique_lead/2`), so
an older version shows the block as missing instead of playing the wrong channel.
Output, the rectifier and everything outside the amp are shared.

A change stays inside `Amp`: its output fades down in 5 ms, the preamp is rebuilt at silence and it
fades up in 10 ms. An archetype's channels have the same `PowerValues` (tested), so the power amp
and its supply play on, and the delay and reverb after the amp keep their tails (a change of
amp, instead, clears the whole rig).

## Power amp

`amp-core/src/power.rs`: phase inverter, push-pull pentodes into the output transformer,
feedback and presence. It runs at the oversampled rate, after the Master (an audio pot
steeper than the Gain: about −30 dB at noon).

- **Phase inverter** (`amp-core/src/inverter.rs`): a long-tailed pair (12AX7, on the Clean 12AT7) solved as a
  circuit (Koren for the plates, Dempwolf for the grids): two plates with different loads,
  bias resistor and tail, the first grid driven through what precedes it (where its grid current flows).
  The two outputs have different gains (the second is driven only by the tail) and different
  limits: one plate rises to B+ when its triode cuts off, the other falls only as far as the
  conducting triode and the tail allow.
  - **Memory**: the second grid hangs from the bottom of the tail by 0.1 µF, whose leak returns to the top. Loud
    notes lift the tail and draw grid current, the capacitor wanders and the pair stays
    biased elsewhere until it lets go (up to a second). The first grid's capacitor does the same.
  - **Feedback** comes in under the tail, across a resistor that carries the pair's own current too
    (`r_return`), so the second grid follows the cathodes a little and the pair gains less.
  - **Load**: the plates drive the power grids through their own impedance (Ra in parallel with the
    triode's, about 40k) and a stopper; a load on one plate also moves the other. Each step of
    the output's Newton solves both grids together, a 2×2, with what hangs on them: the small
    capacitors to ground, the one from plate to plate, and the Chime's Cut.
  - **Highs**: what drives the first grid meets the triode's Miller capacitance, one pole in the loop.
  - **Table**: 513 points on an `asinh` grid of the signal by 19 rows, 2 V apart from −14 V, of the second
    grid's voltage (loud held chords take the Clean's to −12 V): plates, the 2×2 of output resistances, cathode and grids. Within 0.6% of direct solves.
    Every amp in the process shares it (`PhaseInverter::shared`), so a style change
    copies nothing. The load acts as linear around the table's point, and the capacitors move one
    sample late.

  Values, from the drawings on [el34world.com](https://el34world.com):

  | | B+ | Plates | Bias / tail / return | In: source, capacitor | Coupling, stopper | Edges |
  | --- | --- | --- | --- | --- | --- | --- |
  | British Crunch, Lead (1959 and 2203, 1988) | 340 V* | 82k / 100k | 470 / 10k / 4.5k | 82k, 22 nF | 22 nF, 5.6k | 47 pF across |
  | American Clean (AB763), 12AT7 | 450 V | 82k / 100k | 470 / 22k / 90 | 120k, 1 nF | 100 nF, 1.5k | |
  | British Chime (AC30/TB) | 275 V | 100k / 100k | 1.2k / 47k / 0 | 120k, 47 nF | 100 nF, 1.5k | Cut: 4.7 nF + 250k |
  | Modern High Gain (5150, 1992) | 456 V | 82k / 100k | 470 / 10k / 4.2k | 140k, 22 nF | 47 nF, 2.2k | 100 pF a side |
  | American Lead (SLO-100, 1996) | 340 V* | 82k / 100k | 470 / 10k / 4.2k | 82k, 20 nF | 47 nF, 2.2k | 47 pF across |
  | California Lead (Mark IIC+) | 397 V | 82k / 91k | 470 / 22k / 4.5k | 1k, 47 nF | 100 nF, 2.2k | |
  | Rectified Lead (RF-1F) | 422 V | 82k / 90k | 470 / 10k / 4.7k | 82k, 20 nF | 47 nF, 1.5k | 120 pF a side, 75 pF across |
  | Bavarian Lead (hand-traced) | 340 V* | as the 1959 | | | 100 nF, 4.7k | 47 pF across |

  \* Estimates: not on the drawing. The Boutique Crunch and the Boutique Lead have no reliable public
  drawing and keep the 1959's values.
  Both grids' leaks are 1M as drawn (100k and 150k on the California Lead). Until January 2027 the four amps without a
  Master had 100k: judged at Master 10, where nobody plays them, they asked the inverter for hundreds of volts, and 1M
  charged the capacitors far too much. With the original's volts that reason is gone. The grid current is still worked
  out for at most ±100 V of source.

  Against the whole power amp in ngspice, each with the values above and the tubes' strays (0.05 s of a DI, Gain and
  Master 5, and Gain 10 on the amps without a Master): **0.2 to 1.5% off on every amp**. The inverter as it was, with one set of
  typical values for most, was 8.7 to 45% off the drawings. At Gain and Master 8 the amps with a Master stay under 2%; the others would be
  up to 8% off (the Clean 43%, driven with 800 V), but their Master does not move from noon.
  Two loud notes held together, the hardest case for the capacitors: under 2% on ten amps, 10% on the Crunch with Gain
  at 10 (4% with its leaks as drawn: the table does not know what 100k draws from the tail).
  `spice/power_amp_6l6.cir` and `power_amp_el84.cir` are two of these as tests (7.3 and 1.2% on hard hits into clipping, on a supply that sags; on the 6L6s the table charges the second grid's capacitor 15% short).
  `spice/phase_inverter.cir` checks the pair alone at rest within 0.01 V, `spice/phase_inverter_sweep.cir` its curve within 0.1 V from
  −40 to +40 V of input.

  Against the 102 captures (`score`, lower is nearer, nothing refitted to them but what this section says): Clean 28.0 → 24.9, Chime 32.8 → 31.0, Bavarian
  22.1 → 21.8, Boutique Crunch 16.1 → 15.7, Crunch 37.7 → 37.4, the others within 0.5% except the Modern High Gain, about 2%
  further on average. The Clean's two sources disagree: the 1971 Twin goes 2% further, the 1992 one 21% nearer.
  All of the Clean's captures lose distortion votes in `benchmark` (25 → 20 on the worst): two notes together make a
  louder difference tone than on the captures, as the drawing's circuit does in ngspice.

  The pair now gains about 1.5 dB less at rest. `drive_db` makes it up where the captures agree or do not care (British,
  American, Boutique, Rectified and Bavarian Lead), `level_db` elsewhere.

  Cost: about 1% more CPU on average, at noon and with Gain and Master at 10 (Modern High Gain 7%).

- **Coupling and grid current**: each side has its coupling capacitor and bias resistor.
  When the output grids pass the cathode they draw current, the capacitor charges and the
  bias shifts (blocking), then recovers. 50 pF a side stand for the grids' own capacitance and the
  Miller effect (`GRID_FARADS`; 33 to 55 pF from the datasheets): with the inverter's impedance
  they round the edges before the tubes clip.
- **Pentodes** (`amp-core/src/pentode.rs`): every tube follows whole plate curves.
  - **EL34**: Ayumi Nakabayashi's generic pentode model (v3.10, 2008) with its published values. The
    plate current stops at a space-charge limit that grows as Va^1.5 (a sharp knee, rounded over 1 mA
    for Newton's sake), and the screen takes the cathode current the plate cannot: about an eighth at
    high plate voltage, almost all of it at low plate voltage. The bias for 35 mA at rest comes out at
    −41.5 V, against −42 V on the 1959 schematic. Compared with the published subcircuit in ngspice on
    36 points (within 1%).
  - **6L6GC and EL84** (`Fitted`): Koren's space-charge law with the plate's own pull on it, then the
    same kind of knee: a low plate sends part of the current back and part to the screen, and collects
    at most a fixed number of milliamperes a volt. The two limits meet in a rounded minimum with no
    hard edge. Fitted (least squares) to curves read from the datasheets' vector drawings: JJ's 6L6GC
    (13 grid voltages at 400 V on the screen, plus the grid curves at 250 to 400 V) and the EL84 of
    Philips 1969 as redrawn by JJ (6 grid voltages at 250 V, plus plate and screen current against the
    grid at 210 and 250 V); the 6L6's screen current is Tung-Sol's 5881.

    | RMS error of the plate curves, of the largest current | Before (Koren) | Now |
    | --- | --- | --- |
    | 6L6GC | 11.5% (48 mA at the knee) | 1.4% (4 mA) |
    | EL84 | 8.5% (19 mA at the knee) | 1.1% (2 mA) |

    Above the knee the median error is 2.6% and 1.1%. Points not used in the fit: the EL84's curves at
    300 V, median 3% (25% to 10% at worst). The JJ 6L6 grid curves read 9 to 15% higher than the
    same sheet's plate curves and table, so only their shape counts. What the model leaves out is the small
    dip of the current at 20 to 40 V with the grid far negative (secondary emission). CPU, mean per
    block: Chime +4% at noon and +11% at Gain and Master 10 (Normal channel +28% there), Clean +3 and +7%.

    Koren's knee was an arctangent, far too early: with the grid at zero and 40 V on the plate the 6L6
    gave 308 mA, against 166 on the datasheet.
  - Derivatives are exact (dual numbers). The models' grid current is left out: the power amp has its own.
  The plates move against the load reflected by an ideal centre-tapped transformer, `Raa/4` per half
  winding. At the knee the current stops growing and the output flattens.

  Against 73 captures in 24 sets (`score`, lower is nearer), with no other circuit value refitted: Clean
  23.4 → 21.6, Double Recto orange Clean 13.0 → 12.0, Modern 22.8 → 21.7 and 32.5 → 31.7, Chime Normal 42.9 → 41.7,
  the others from 2% nearer to 0.3% further. The mean is 1.7% nearer. The real 6L6 has less transconductance at rest,
  so those amps played 2.5 dB lower: `level_db` makes it up. More `drive_db` instead undid the gain on Clean,
  orange Clean and Modern. Only California Lead has it (−6.5 → −4): its lead channel does not care and its
  rhythm channel was 2% further without. The Clean's cold idle and unmatched pair, fitted with the old
  tube, are still the best values.
- **Output transformer**: a core in parallel with the load, and what the windings add around it. The
  loudspeaker, and the feedback taken with it, sit behind the windings' resistance and leakage inductance;
  the plates see the capacitance in parallel.
  - **Core**: the magnetizing current grows with the flux (the integral of the voltage). Iron at rest has a low
    permeability, so a whisper meets a small inductance and a played note 5 to 10 times as much; beyond the
    knee the current goes with the fifth power of the flux. On loud low notes it adds to the load's, the
    plates reach the knee sooner and the output squashes. No DC passes.
  - **Leakage and capacitance**: with the voice coil they round off the top octave, mostly where there is no
    feedback.
  - **Losses**: 0.3 to 0.6 dB, and a slightly softer damping of the cone.

  The core is a trapezoidal companion with the slope taken at the previous sample's flux, so the load stays
  linear within the sample. Leakage and capacitance are backward Euler: they resonate near 50 kHz, and trapezoids
  rang there on every clipped edge, which folded 3 dB more on the Plexi. No hysteresis: it matters little at these frequencies and costs one more state.

  | | 100 W (Marshall and others) | 50 W | American Clean | British Chime |
  | --- | --- | --- | --- | --- |
  | Measured on (Hammond's data sheets) | 1750U | 1750N, 1750P | 1760W | 1750V |
  | Primary inductance, 1 kHz and 1 V | 8.85 H | 18.3 H | 4.55 H | 6.3 H |
  | At playing levels (7 times) | 62 H | 128 H | 32 H | 44 H |
  | Leakage | 7.97 mH | 12 mH | 1.28 mH | 5.14 mH |
  | Windings, seen from the primary | 66 Ω | 236 Ω | 63 Ω | 321 Ω |
  | Capacitance | 1 nF | 1 nF | 1 nF | 0.63 nF |
  | Saturation at full swing below | 45 Hz | 45 Hz | 30 Hz | 55 Hz |

  Hammond winds these as replacements of the originals; they are not the originals. The factor of 7 is from forty
  output transformers measured at both levels, the capacitances from two real amps (`docs/REFERENCES.md`), the
  saturation is typical. The amps without a drawing of their transformer take the 100 W or 50 W one.
  `spice/power_amp_*.cir` and `crunch_chain.cir` have the same transformer.
- **Bias**: fixed (grid set for the idle current) on Clean and Crunch, cathode bias on the
  Chime. There the cathode voltage rises with the mean current and the stage compresses on
  long notes.
- **Feedback**: the output returns to the inverter's input **in the same sample**, solved
  in the output's own Newton ("Real time"). One sample of delay makes the loop unstable: I tried. How much
  there is comes from the drawing ("How much feedback", below). The last
  step's tolerance is 0.1 mV plus 10⁻³ of the output, and the error left is about its square.
- **Presence**: a pot in the feedback's network, below. On the
  Chime, which has no feedback, it is the Cut in reverse: 4.7 nF and a 250k audio pot in series between
  the two power grids, solved with them. Wired so that the Cut's travel starts slowly: the captures of
  both channels are 5 to 11% nearer than the other way round.
- **Modern High Gain**: 4× 6L6GC, 496 V (measured on one, not on the drawing), 400 Ω and 50 µF to the
  screens, 100 Ω on each, 47 nF coupling, 165 µF reservoir. Not on the drawing: Raa (2k), idle (22 mA: owners
  measure 18.5 and 25), the transformer (the 100 W one; with the Twin's the lows fell 4 dB under the captures).

| | American Clean | British Crunch | British Chime |
| --- | --- | --- | --- |
| Tubes | 4× 6L6GC | 4× EL34 | 4× EL84 |
| B+ / screen grid | 460 / 450 V | 470 / 460 V | 330 / 320 V |
| Raa | 2k | 1.7k | 4k |
| Bias | fixed, −52 V as drawn: 30 mA per tube | fixed, 35 mA per tube | cathode, 50 Ω and 500 µF |
| Coupling | 100 nF, 220k | 22 nF, 220k | 100 nF, 220k |
| Feedback | 5.1 dB | 4.9 dB | none |
| Presence | none | on the feedback | opens the Cut |

The Chime's cathode capacitor (500 µF) is chosen for a recovery of about 25 ms, not copied.

Validated with ngspice (`spice/push_pull.cir`): the Crunch's output stage, static, with the
grids at bias ± a. Output at 1, 10, 30 and 60 V of drive: 7.93, 86.56, 333.44 and
449.26 V, equal within 0.01 V. `spice/push_pull_fitted.cir` does the same for the Clean's 6L6GCs and the
Chime's EL84s, within 0.001 V.

Output: half primary at the supply = 0.5 (−6 dBFS).

CPU: 23 s of audio on the Crunch in 6.4 s, about 3.6 times faster than real time on one
core of this machine. The power amp costs about as much as the preamp. With sag and
speaker: 21 s in 6.7 s.

### Presence and Resonance

`amp-core/src/feedback.rs`: each amp's own feedback network, solved as a circuit (two trapezoidal
capacitors), linear within the sample, so it enters the output's Newton at no extra cost. From the output a
resistor, and on some amps a second one with a capacitor across it, lead to N, under the inverter's tail; from
there one resistor goes to ground, and beside it the Presence's capacitor and pot. The knobs change
frequencies as well as amounts, and act on each other. Before, all amps but one had one filter at 2 kHz.

| | To N | N to ground | Presence | Lows |
| --- | --- | --- | --- | --- |
| British Crunch, Lead (1959, 2203, 1988) | 100k | 4.7k | 0.1 µF, 22k linear | |
| American Clean (AB763) | 820 | 100 | none | |
| Boutique Crunch | 100k* | the Presence pot | 5k linear, 0.1 µF from its wiper to ground | |
| Modern High Gain (5150, 1992) | 39k | 4.7k | 0.133 µF, 10k audio | Resonance: 1M, 5% at noon, 6.8 nF |
| American Lead (SLO-100, 1996) | 39k | 4.7k | 0.1 µF, 25k linear | Depth: 1M audio, 4.7 nF |
| Boutique Lead* | 39k | 4.7k | the 2203's | Thump: the SLO's Depth |
| California Lead (Mark IIC+) | 250k audio* pot + 3.3k + (56k, 5 nF* across) | (3.3k, 47 nF across) + 1.5k | that 250k pot | |
| Rectified Lead (RF-1F) | 0.1 µF + 47k | 4.7k | 0.1 µF, 25k linear* | |
| Bavarian Lead (hand-traced) | 100k | 4.75k | 0.1 µF, 25k linear* | Excursion: short, 180k or 1M, 470 pF |

\* Assumed. The Boutique Crunch's pot is on builders' drawings, none of them official; the Boutique Lead has no public
drawing (forum posts give 4.7 nF and 1M for Thump); the Mark IIC+'s 5 nF is the Mark III's, unreadable on the older
sheet; tapers with an asterisk are not on the drawings.

- **The inverter's own current** runs through N as well. Its table has a plain resistor there; what the capacitors
  change is added from the tail's current, one sample late. Without it the Boutique Crunch was 8% off with Presence at 10.
- **Rectified Lead**: Modern lifts the 47k and leaves the Presence's branch on N; the orange Clean puts a second 47k
  beside the first. The red channel's own Presence is on its tone stack.
- **California Lead**: 20.5 dB with everything shorted, but the network lets through only 7 dB in the lows, and at noon
  about 5 in the highs.

Against the whole power amp in ngspice with the network as drawn (a DI at Gain and Master 5; Presence 0, 5 and 10,
Resonance 0 and 6), every octave from 80 Hz to 10 kHz is within 0.2 dB, but a few at Presence 10 or under
heavy clipping (0.7 dB at worst). The waveforms are 0.2 to 3% off; 6% on the Modern High Gain at Presence 10, all of it
above 20 kHz, and 6 to 17% on the British Crunch, whose output is a square wave there with edges a few microseconds apart.
`spice/power_amp_presence.cir` is one of these as a test.

Against the captures (`score`, 102 captures in 36 sets, no knob or circuit value refitted), the mean is 2% nearer:

- **Nearer**: Modern High Gain 2 to 18% on every channel, Boutique Lead 20%, American Lead 11%, Bavarian Lead's
  red up to 23%, Rectified Lead's Vintage 19%.
- **Unknown knobs.** California Lead and the Rectified Lead's orange channel looked up to 53% further, but their captures'
  knobs had been fitted on the old filter. With those knobs refitted the same way on both sides they are level or
  nearer: orange Clean 9.5 → 9.0 and Vintage 6.9 both times, California Lead level on four captures (−8, −1, +4 and +5%),
  its rhythm 7.5 → 6.4.
- **American Clean**: the filter at noon hid 2 to 4 dB of highs that the amp did not have. Its Treble, Bass and Mid then got
  the curve fitted to its Volume (18% at noon, not an ideal 10%) and `drive_db` came down 3 dB, what the pots pass more.
  All five captures are nearer than before the change, by 3 to 17%. The other Fender-style stacks keep 10%: with 18%
  the Bavarian Lead's clean was 34% further.
- **Bavarian Lead's blue and clean** were 7 to 8% further on the captures whose Presence or switches nobody published.
- **What the old filter hid.** Two of the losses were errors of the preamp, found on the drawings: the British Lead's first
  plate (100k, not 220k) and the capacitor into the Bavarian Lead's clean volume (10 nF, missing). With both the
  two channels are nearer than before this change (benchmark, worst capture: tone 49 → 51 and 19 → 31).

#### How much feedback

It comes from the drawing: the volts on the transformer's tap for each one of the half primary,
`2·√(tap / Raa)`, through the network's resistors. The open-loop gain is the model's. On 8 Ω, everything
shorted, that gives (it used to be a number of its own, partly fitted):

| | Tap | Feedback | Before |
| --- | --- | --- | --- |
| British Crunch, Lead | 4 Ω | 4.9 dB | 8 |
| American Clean | 4 Ω | 5.1 dB | 12 |
| Boutique Crunch | 4 Ω | 4.1 dB | 4 |
| Modern High Gain | 8 Ω | about 6 dB | 8.6 |
| American Lead | 4 Ω | 6.5 dB | 22 |
| Boutique Lead | 16 Ω* | 11.4 dB | 22 |
| California Lead | 8 Ω | 20.5 dB | 20.5 |
| Rectified Lead | 8 Ω | 7.3 dB | 8 |
| Bavarian Lead | 16 Ω* | 8.3 dB | 10 |

\* No drawing names the tap: the one the captures are nearest with.

- **On real amps**, Zollner ([Physics of the Electric Guitar, 10.5.7](https://www.gitec-forum-eng.de/wp-content/uploads/2019/02/poteg-10-05-7-output-impedance.pdf))
  measures the output impedance with the loop open and closed: 180 and 17 Ω on a Super Reverb's 8 Ω tap, which is 3 dB of
  feedback on 8 Ω, and 88 and 1.9 Ω on a JTM45, 14 dB with its 27k from the 16 Ω tap (the formula gives 14 to 15). So
  a Fender of this kind cannot have 12 dB.
- **Why the captures asked for 22 dB** on the American and Boutique Lead: nobody had published their tone knobs, which were left
  at 5, and feedback flattens the response as the right knobs would. With the knobs fitted the same way on both sides,
  the drawing's amount is as near or nearer.
- **`drive_db`** comes down by what the closed loop gains (3 dB on the Crunch and the Modern High Gain, 15 and 10.5 on the two
  leads), so that the tubes are pushed as before. Not on the British Lead, whose captures are nearer without.
- **American Clean**: its 1971 captures had asked for 18.5 mA a tube and an Input at the end of its range, because the drive was
  too hot. With the drawing's −52 V (30 mA) and 14 dB less of `drive_db` both go away.
- **Modern High Gain**: 22 mA and not 18.5; the 1992 captures come from a load box that is almost a resistor, so they are
  further with our loudspeaker's load whatever the feedback.

Against the captures (`benchmark`, votes before → after; knobs nobody published fitted the same way on both sides):

- **American Lead**: tone 73 → 78, 70 → 70, 68 → 68 and 62 → 64 on the four lead and crunch captures, 74 → 72 on the clean;
  distortion up to 7 points better, never more than half a point worse. With the knobs left at 5 its tone lost up to 19.
- **Boutique Lead**: level, within 3 points on all ten captures.
- **American Clean**: at the Input that suits each side, distortion 31 → 50, 33 → 48 and 22 → 28 on the 1971 captures, tone
  level, dynamics 6 points lower on two. The 1992 ones lose 1 to 3 points.
- **British Lead**: tone 67 → 73 at Gain 10. **British Crunch, Boutique Crunch, Rectified Lead**: level.
- **Modern High Gain**: dynamics 33 → 39 on the worst capture, but tone 30 → 27 and distortion 34 → 30.
- **Bavarian Lead**: tone 2 to 5 points lower on blue and red captures.

## Power supply and speaker

**Sag**: the rectifier charges the reservoir capacitor from the mains transformer's winding, and the
output tubes (plates and screens) discharge it. It only conducts near the mains' peaks, so what it delivers
grows faster than the volts it is short of. `Rectifier` works that out once per amp as a table: average current
against the reservoir's average volts, through the winding's resistance and the rectifier's own curve, with the
ripple counted there but not in the sound. The winding's voltage is the one that holds B+ at its nominal value at rest;
the screens follow B+ with their idle drop. Tubes follow their datasheets:

| Rectifier, winding | Load | Datasheet | Rust |
| --- | --- | --- | --- |
| 5U4-GB (RCA), 300 V, 21 Ω | 300 mA | 290 V | within 1.5% |
| 5U4-GB, 450 V, 67 Ω | 275 mA | 460 V | within 1.5% |
| 5AR4 / GZ34 (Sylvania), 300 V, 75 Ω | 250 mA | 330 V | 4% low |
| 5AR4 / GZ34, 400 V, 125 Ω | 250 mA | 430 V | within 5% |

Three drawings give the winding, and with it its resistance: Twin 340 V a side (21 Ω), Double Recto 350 V (37 Ω),
Top Boost 280 V (24 Ω). The other 100 W amps have the Twin's 21 Ω, the 50 W ones twice as much: estimates.

**Screen resistors** (British Crunch): as on the 1970 drawing, the screens of each EL34
pair take B+ through 500 Ω. The screen voltage is therefore an unknown: it is solved with
Newton's method together with the output (one step per output iteration, until both stand still), with the screen derivatives of Ayumi's model. When the tubes
saturate the screen current rises and the voltage drops: statically, with ±60 V on the
grids, the conducting side's screen falls from 470 to 276 V (ngspice,
`spice/push_pull.cir`). The power amp thus compresses gradually instead of stopping at a
fixed ceiling. At rest the bias for 35 mA comes out at −42.0 V, as on the schematic. The
other archetypes have no screen resistor (`screen_r: 0`).

**Filter chain** (every amp): after the reservoir, a filter choke (5 H,
70 Ω) brings B+ to the screen node with its 50 µF; the plate stays on the reservoir. Choke
and capacitor are two more states (semi-implicit Euler), resonating around 10 Hz: on loud
notes the screen node sags and bounces, instead of following B+ instantly. Further down,
the dropping resistors and capacitors towards the phase inverter and the preamp follow that
sag with a time constant each (`Supply::inverter_tau`, `preamp_tau`: the preamp's last stage). Triodes draw
in proportion to their supply, so every node loses the same share. Every few samples the preamp stages
and the cathode follower get the lowered B+ (`set_supply_droop`); the inverter, being a
table, scales its voltages, and its falling plates pull the power tubes' grids down until the coupling
capacitors catch up. After a loud second the drop
seen by the preamp is a few volts and recovers in a few seconds. Against the NAM it changes
little (bass +0.2 dB): the effect is the slow "breathing" on held chords, not the tone.

**Unmatched tubes** (British Crunch and Lead): the second EL34 pair is 6% weaker than the
first (`mismatch`), like a quartet bought unsorted. With one bias for both sides, the weak
pair idles about 2 mA lower. The primary carries the difference as magnetizing current:
the transformer starts from its idle flux, so silence stays silent, and core saturation
comes sooner on one side than the other. On a clean note the second harmonic rises from
0.8% (due to the inverter) to 1.2%. In ngspice (`spice/push_pull.cir`, `wb=0.94`) the
static output with the grids at rest is already 1.6 V instead of zero. By ear and against
the NAM the effect is minimal: a detail of realism, not a change of tone.

| | American Clean | British Crunch | British Chime | Rectified Lead |
| --- | --- | --- | --- | --- |
| Rectifier | diodes | diodes | GZ34 | diodes or two 5U4 |
| Reservoir | 35 µF (two 70 in series) | 50 µF | 32 µF | 110 µF |
| Choke, screens' capacitor | 4 H, 20 µF | 5 H, 50 µF | 20 H, 32 µF | 5 H, 30 µF |
| To the inverter / the preamp | 0.02 / 0.12 s | 0.4 / 0.4 s | 0.17 / 0.32 s | 0.075 / 0.075 s |

Until December 2026 the supply was a resistor, and on the American Clean and the British Chime the preamp's never sagged.
Validated with ngspice (`spice/supply_sag.cir`): the American Clean's and the British Chime's supplies from the drawings, with a
real rectifier and its ripple, when the power tubes draw more for 0.3 s and stop. Plates, screens, inverter and
preamp stay within 1.3% of their volts, going down and coming back:

| | American Clean | British Chime |
| --- | --- | --- |
| current | 0.12 → 0.45 A | 0.21 → 0.30 A |
| plates, after 0.1 s | −8.0% | −5.2% |
| preamp, after 0.1 / 0.3 s | −4.7 / −8.0% | −1.9 / −4.2% |
| preamp, 0.2 s after the end | −1.5% | −1.8% |

The British Chime sags less than its tube rectifier suggests: with cathode bias its current hardly rises. Its
give under the fingers is mostly the bias.

**Speaker**: an 8 Ω speaker in its cabinet, the voice coil (a resistance and two L ∥ R sections) in
series with the cone resonance (R ∥ L ∥ C), seen through the transformer and scaled so
that 8 Ω is worth `Raa/4`.

**It follows the Cab block** (`SimCab::load`, `Rig::loads`): the simulated cabinet after an amp loads
its power amp with the curve of its speaker, box, volume and back. Effects between the two do not
matter; an amp that goes to two cabinets gets the first; blocks that are off are not there. With an
IR block, whose cabinet nobody has declared, or nothing after it, an amp keeps its own (below). Only
the coefficients change, once, and the voice coil's and the cone's currents carry on, so it costs
nothing per sample and does not click.

Each speaker has a `Motor`, for 8 Ω and 12 inches: Re, coil, free-air resonance fs, its Q from
friction Qms, Vas, and the moving mass over the force factor squared (the resonance's capacitor).
These are separate from the values the sound is fitted with. "Stand-in" is a similar speaker whose data are published.

| Speaker | Re, Ω | fs, Hz | Qms | Vas, L | Source |
| --- | --- | --- | --- | --- | --- |
| Green 25 | 6.73 | 80.8 | 8.8 | 30.8 | a G12M measured by its owner (The Gear Page, quoted on diyAudio) |
| Vintage 30 | 7.3 | 75 | 9.7 | 37.5 | Celestion datasheet (Re, fs); motor of the WGS Retro 30, stand-in; Vas from a Mesa 4x12's 106 Hz |
| British 75 | 6.77 | 85 | 8.8 | 35 | Celestion datasheet (Re, fs); Vas from a Marshall 1960B's 118 Hz; motor as the G12M, estimate |
| Alnico 15 | 6.06 | 79.9 | 10.8 | 39 | a Celestion Blue measured by the same owner |
| American 50 | 6.05 | 113 | 7.5 | 22.6 | Jensen C12N datasheet |
| Neo 100 | 6.81 | 85.4 | 9.5 | 39.7 | Jensen N12/100TR datasheet |
| Silver 50 | 7.47 | 95.7 | 14.6 | 38 | WGS G12C/S, stand-in: no Oxford data found |
| Cream 65 | 6.7 | 75 | 5.4 | 37.5 | Celestion datasheet (Re, fs); motor of the WGS ET65, stand-in |
| Black 200 | 5.71 | 55 | 4.4 | 82.9 | EVM12L datasheet (fs, Q, Vas); Re and coil of the Eminence Delta Pro-12A, stand-in |
| Shadow 90 | 6.9 | 85 | 6.1 | 35 | Celestion Classic Lead 80 datasheet (Re, fs); motor of the WGS ET90, stand-in |

- **Closed**: the box's air stiffens the cones by 1 + Vas·n/V. A Mesa 4x12 with Vintage 30s comes out at
  106 Hz and its oversize one at 103, a Marshall 1960B at 118, as measured (ML Sound Lab's curves on the
  Fractal forum; the 1960B's peak). Losses in the wood and leaks hold the peak at a Q of about 2, from the
  same curves: 24 Ω with Green 25s.
- **Open**: no spring, but air that moves along: a measured speaker went from 112 to 96 Hz, and from
  68 to 41 Ω, in an open box (Zollner, *Physics of the Electric Guitar*, fig. 11.8). Peaks are taller and,
  with most speakers, lower than a closed box's. **Semi-open** is an estimate between the two.
- **8 and 10 inches**: scaled from the 12-inch speaker as a G10 measured by the same owner is from its G12:
  fs with the diameter's power −1.7, inductance with its square, the capacitor with the root of its inverse.
- **Voice coil**: eddy currents in the iron make the impedance rise slower than an inductor's. Two sections
  follow the G12M's and the Blue's measured rise within 0.35 dB from 100 Hz to 12 kHz: about 12 Ω at 1 kHz,
  25 at 5 kHz, 36 at 10 kHz. The old single 0.6 mH had 7 Ω at 1 kHz. The resistors across the sections also
  stop the growth at the top: without them the output voltage jumps, when the pentodes switch hard, beyond
  what the solver can follow. A first fit with 71 Ω there did diverge on the Boutique Crunch; 36 Ω is
  stable on every amp and cabinet at 44.1 to 192 kHz, with 1 kV of drive.

**Each amp's own load**, with no Cab block after it, is its original's where the captures agree:

| Own load | Styles | Resonance | Peak |
| --- | --- | --- | --- |
| `GREEN_4X12` | British Crunch, British Lead, Boutique Crunch | 109 Hz | 24 Ω |
| `V30_4X12` | Boutique Lead, Rectified Lead, Modern High Gain | 106 Hz | 30 Ω |
| `C12N_2X12` (open) | American Clean | 97 Hz | 31 Ω |
| `CLOSED_4X12`, generic | American Lead, Bavarian Lead | 118 Hz | 21 Ω |
| `OPEN_BACK`, generic | British Chime, California Lead | 100 Hz | 41 Ω |

The two generic ones are the older curves with the simple coil. Captures of those amps, on loads nobody
describes, are nearer with them or do not tell: with its own cabinet's curve the Chime goes 14 % further, and the American
Lead's tone 0.1 to 0.2 dB. The Clean's two sources disagree, by 2 % each way.
The Rectified Lead and the Modern High Gain had the generic one until January 2027: 2 to 3 dB too much at 160 to 450 Hz and too
little at 1.3 to 2.5 kHz with the loop open, where the output follows the load. With the Vintage 30 box, the Rectified Lead's own,
its eleven captures are all nearer (mean tone distance on the guitar 1.00 → 0.75 dB, unpublished tone knobs fitted the same
way on both sides). Votes (tone / distortion / dynamics):

| Set | Before | After |
| --- | --- | --- |
| Rectified Lead, Modern | 53 / 57 / 64 | 62 / 57 / 64 |
| Rectified Lead, Vintage | 62 / 57 / 72 | 69 / 58 / 73 |
| Rectified Lead, orange Vintage | 66 / 72 / 83 | 74 / 72 / 82 |
| Rectified Lead, orange Clean | 68 / 60 / 63 | 68 / 61 / 63 |
| Modern High Gain, 1992 6505 lead | 34 / 47 / 42 | 44 / 52 / 42 |
| Modern High Gain, crunch | 38 / 44 / 49 | 45 / 45 / 48 |
| Modern High Gain, clean | 31 / 53 / 70 | 44 / 53 / 72 |
| Mean | 50 / 56 / 63 | 58 / 57 / 63 |

In front of a Cab block every amp gets the real curves.

The load moves the loudness at noon, as on a real amp: at most 1.8 dB between an amp's own and the
Cab block's (Rectified Lead), 1.6 on British Chime, about 1 dB or less on most. `level_db` puts the middle of
the range at the target, so no load is more than 0.9 dB away; `amp-cli level` prints all three.

A real amp on four loads (Lummerland Express, TONE3000 50720; 0.1 V sines against its resistor) rises by
3.6 dB at 100 Hz on a speaker, 6.8 dB at 100 Hz and 7.8 dB at 130 Hz on two reactive loads, and by 2 to
3.5 dB at 5–8 kHz. The Boutique Crunch here gives 5 dB in the lows on a closed 4x12, but still 6 to 7 dB
at 5–8 kHz. Measured coils rise as much as ours there, and the output transformer's leakage moves it by less than 0.1 dB.
It is that comparison, not the amps (January 2027): its Presence is unknown, and at 0 ours gives 4.7 dB at 5 kHz instead
of 6.1. Over every capture the median excess is 0.3, 0.8, 1.1 and 1.9 dB at 2.5, 3.6, 5.1 and 7.2 kHz; those made on a real
4x12 are within 0.5 dB, and it is the ones made into load boxes that lack highs. A Fryette Power Load or PS-2A answers
almost like a resistor: without our loudspeaker's load the tone distance falls on all four sets made with one (3.3 → 1.8 dB,
1.74 → 1.70, 4.2 → 2.0 and 2.2 → 1.4), so their manifests say `speaker-load off`. Still open: Modern High Gain's lows, 10 to 14 dB over the
captures at 125 Hz; the curve moves them by about 0.5 dB (step 6, its Resonance pot).

A tall, narrow peak swells the fundamental of palm mutes for about 10 ms after the hit and softens the
attack: the Crunch once had an open combo's 41 Ω, and lost it when the resonance alone was switched off.
Voice coil and resonance are trapezoidal companion models. Within the sample the load is linear,
`i = g·v − j`, so it enters the output's Newton at no extra cost. The test compares the discrete
impedance with the analytic one within 1%.

Effect against a resistive load, at small signal (100 Hz and 5 kHz against 400 Hz): on the
Chime, without feedback, the pentodes are almost a current source and the output follows
the impedance, +11 dB and +8 dB. With feedback much less: +2.7 and +3.2 dB on the Crunch with 8 dB of it (it has 5 now).

## Calibration at noon

Each chain has two more values, chosen by measuring and not copied: `drive_db` between the
Master and the power amp, for how hard the power amp works with everything at noon, and
`level_db` on the output, for a similar loudness across the three styles.

**The amps without a Master** (American Clean, British Crunch, British Chime with its normal channel, Boutique Crunch):
`drive_db` is not chosen, it gives the phase inverter the original's volts (test
`an_amp_without_a_master_gives_its_phase_inverter_the_original_volts`). The app holds their Master at noon
(`Controls::without_absent_knobs`), which takes 30.3 dB, and a stack at the end of the chain is normalised to its level at
500 Hz at noon. `drive_db` undoes both, less 6 dB where two equal resistors join the channels at the inverter:

| | Master held | Stack | Mixer | `drive_db` | Was |
| --- | --- | --- | --- | --- | --- |
| American Clean | +30.3 | | −6 | +24.3 dB | +17 |
| British Crunch | +30.3 | −11.2 | | +19.1 dB | +19 |
| British Chime | +30.3 | −19.3 | −6 | +5.0 dB | −15.2 |
| Chime, normal channel | +30.3 | | in its network | +30.3 dB | +30.3 |
| Boutique Crunch | +30.3 | | | +30.3 dB | 0 |

The old values were fitted to captures with the Master at 10, a knob these amps do not have: in the app they played up to
30 dB less into the power amp than what was judged. The calibration tools now hold an absent knob where the app does.
Against the captures, votes of `benchmark` (tone / distortion / dynamics), both sides with the Master held:

| Set | Before | After |
| --- | --- | --- |
| Boutique Crunch | 33 / 23 / 37 | 60 / 35 / 51 |
| British Chime | 46 / 43 / 70 | 61 / 52 / 67 |
| Chime, normal channel | 37 / 52 / 68 | 37 / 51 / 71 |
| American Clean, 1992 | 57 / 45 / 56 | 62 / 45 / 78 |
| American Clean, 1971 | 52 / 50 / 41 | 52 / 40 / 51 |
| British Crunch | 43 / 41 / 53 | 42 / 46 / 51 |
| Mean | 45 / 42 / 54 | 52 / 45 / 61 |

Two inputs nobody declared were fitted again, the same on both sides: +6 dB on the Crunch (12.8 was assumed) and −3 dB on the
1971 Clean (it was −21).

On the amps with a Master, `drive_db` is for how hard the power amp works with everything at noon.

**Lead, why −4 dB** (−2.5 since the inverter with its own values gains 1.5 dB less): the saturated preamp already gives its full swing. With +4 dB, like
the Crunch, the power amp saturated already at Master 5 and the bass bloated more than on
the Crunch. Bloat measurement (test `british_lead_keeps_the_bass_tighter_than_the_crunch`):
palm-muted low E, attack (first 15 ms) divided by 40–80 ms, above 600 Hz minus below
120 Hz; higher means spongier. Gain 7:

| Master | Crunch | Lead (+4 dB) | Lead (−4 dB) |
| --- | --- | --- | --- |
| 3 | 1.7 dB | 0.6 dB | 0.7 dB |
| 5 | 1.6 dB | 3.0 dB | 1.0 dB |
| 6.5 | 1.0 dB | 3.6 dB | 3.3 dB |
| 8 | 1.5 dB | 3.6 dB | 3.4 dB |

With a clean power amp the Lead's preamp bloats by 0.7 dB: the bloat comes from the power
amp (speaker, transformer, blocking), as already measured on the Crunch. So the Lead stays
tighter than the Crunch up to Master 5; above that, like a 2203 with the master up, the
power amp joins in.

With
everything at noon the three styles come out at about −20 dBFS RMS, within 6 dB of each
other (test `archetypes_match_in_level_at_noon`). Calibration by ear with the user's DIs is
still to do (step 8).

**Input**: `Controls::input_db` (0 dB: 1.0 = 1 V). The plugin and the app start at 0 dB
(`DEFAULT_INPUT_DB`): the player sets the interface's gain so that the hardest picks just miss
clipping, for the least noise, and they reach the amp at about 1 V. Up to 0.5.0-beta.2 it started at
+12 dB, for picks at −12 dBFS; projects and settings keep the value they saved, also
above +24 dB, today's maximum (it was −12 to +30). Hosts write automation as a
share of the range, so an older Input automation plays other dB and must be drawn again.

Input and Output live in the amps (and in an amp's NAM capture). With none in the chain the rig
applies them itself after the Out block's filters (`Rig::trim_gain`): Input as a volume, so that at
0 dB the chain passes the guitar as it came in, and the first amp's Output. The volts the pedals see
do not change. An amp that is off passes the guitar at the level it came in, whatever Input is, and
keeps its Output. In projects from before, where the two did nothing without an amp, Output becomes
the opposite of Input (`upgrade_levels`): the same sound.

## Overdrive pedal

In front of the amp there is a drive or boost pedal, off by default: **Overdrive** (with a
menu for **Scream 808** and **Super Drive**), **Gold Horse**, **Red Pre** and the boosters
**Clean Lift**, **Range Booster**, **Mid Booster** and **Tape Pre**, and the compressors
**Comp 72**, **Grey Comp** and **Sustainer 81** (below, "Compressors"), names that recall the
originals without their trademarks (below, "Other types").

**One pedal, one set of controls.** Each pedal shows its original's controls, with their names,
and nothing else. Types share a pedal, with a menu to pick one, only if they are in the same
category (overdrive, boost, a modulation) *and* have exactly the same controls; any other type
is a pedal of its own, listed under its category in the block menus. This holds for every block
with types.

Inside, the eleven are still types of one block (`BlockKind::Overdrive`, `od_type`, four copies):
a chain holds four drive, boost and compressor pedals in all, saved sounds need no migration, and a pedal
does not cost a set of host parameters times four. `faces::pedal_name` says which types are one
pedal and `faces::face` gives each its face. A knob the original lacks is hidden and stays
where its circuit has it fixed (`OverdriveControls::as_built`), whatever the host's parameter
says. Swapping to another pedal starts it from its defaults. A scene recalls values, not
pedals: on a block that is now another pedal it only sets on and off.

The Scream 808, the default type, is inspired by
the TS808 (`amp-core/src/overdrive.rs`). It is a block of its own (`amp-core/src/pedal.rs`),
with its own oversampling (the same factor as the amp) and the amp's input trim, so it hears
the guitar in volts as the amp would: so it can sit anywhere in the row, even after the amp
or the cabinet.

- Input: 20 Hz high-pass (the pedal's input capacitor).
- Clipping stage: the non-inverting op-amp with 4.7 kΩ and 56 nF to ground (high-pass at
  about 600 Hz: that is why the TS cuts bass and pushes mids) and, in the feedback, 51 kΩ
  plus the 1 MΩ Drive pot in parallel with 51 pF and the two anti-parallel silicon diodes.
  The feedback voltage is solved with Newton every sample (trapezoidal capacitors); the
  output is the input plus that voltage, limited by the supply to ±4.5 V. The diodes are
  symmetric: odd harmonics.
- Tone: a low-pass whose corner Tone moves from 850 Hz (0) to 2.5 kHz (10), on a squared
  curve (almost all the change in the second half), then a fixed 18.5 kHz low-pass.
- Level: nearly linear, up to +1.2 dB.

Drive follows an audio taper, Tone the squared curve above and Level a linear one; they
move without steps, and with the pedal off the signal is identical to before (test
`overdrive_off_leaves_the_amp_untouched`). In the plugin: Overdrive switch and Drive, Tone
and Level knobs.

Calibration: the TS808 schematic gives the structure; ground capacitor, Drive pot, Tone and
Level were fitted to nine NAM captures of a real TS9 at various knob positions (TONE3000,
outside the repo), with a test signal at several levels and frequencies. The mean distance
(response, gain, harmonics) fell from 13.6 with the schematic values to 5.3. The old Tone
(a blended share of treble) could not darken enough: the real pedal cuts a lot above
1–2 kHz even with Tone at half. Listening tests use
`amp-cli render --od --od-drive --od-tone --od-bass --od-level --od-type`.

### Other types

The other types use the same circuit (`OverdriveValues` in `amp-core/src/overdrive.rs`)
with other values and the parts around them: a clean stage before the op-amp, a pot in the
ground leg, a different number of feedback diodes in each direction, diodes to ground after
the op-amp, the clean signal summed after clipping, and a tone stage that can be a moving
low-pass, an active treble shelf, a peak EQ or an active Bass and Treble. Behind the originals'
names the knobs are the same four: Drive, Tone (the Treble, where there is one), Bass, Level.

| Pedal | Controls on the face | Fixed |
| --- | --- | --- |
| Overdrive (Scream 808, Super Drive) | Drive, Level, Tone | |
| Gold Horse | Gain, Output, Treble | |
| Red Pre, Clean Lift | Volume, Gain, Treble, Bass | |
| Range Booster | Boost (Level) | Drive 10, Tone 5 |
| Mid Booster | Spectrum (Tone), Balance (Drive) | Level 5, unity |
| Tape Pre | Boost (Drive); switches +3 dB (Level) and Bright (Tone) | |
| Comp 72 | Output (Level), Sensitivity (Drive) | |
| Grey Comp | Sustain (Drive), Volume (Level) | |
| Sustainer 81 | Level, Attack (Bass), Sustain (Drive) | |

| Type | Reference | What changes from the Scream 808 |
| --- | --- | --- |
| Super Drive | Boss SD-1 | 1M Drive with a fixed 33k, 100 pF in parallel, 47 nF to ground (720 Hz); three diodes, two one way and one the other: asymmetric clipping, with even harmonics. A more open Tone (1–3.5 kHz) |
| Gold Horse | Klon Centaur | Gain 1 + 422k / (17k + 100k pot), from 4.6 to 26 in the mids, with 82 nF to ground and 390 pF in the feedback (a hump towards 1 kHz); no feedback diodes: it saturates on the ±4.5 V rails, then germanium diodes to ground through 1k. The clean signal is added after, less and less as Gain rises (second pot gang), plus a fixed path that keeps the bass below 106 Hz. Treble: active shelf from 408 Hz, −8 to +18 dB. Drive here is linear |
| Red Pre | Xotic BB Preamp | A transistor stage (about ×3) before the op-amp, 100 nF to ground (fuller bass), two diodes in series each way (more headroom, symmetric), then the active Bass and Treble below |
| Clean Lift | Xotic RC Booster | Gain 1 + Rf / 22k with a 250k Drive pot: unity to ×12 (+22 dB), 1 µF to ground so it is flat to the deep bass. Three silicon diodes in series each way in the feedback: clean on normal playing, then a soft knee instead of the rails. Then the active Bass and Treble below. Level at noon is unity. Values from builders' traces; pot taper is ours |
| Range Booster | germanium treble booster (Rangemaster) | 2.6 kHz high-pass (5 nF into the transistor's 12k), then up to ×70. The feedback diodes stand in for the transistor's 2 V of room one way and 6 V the other: early, asymmetric, even harmonics. Fitted to a SPICE run (`spice/treble_booster.cir`), which agrees within about 1 dB with an independent calibrated NAM capture. The original always runs at full gain; its one knob is the volume. A fixed low-pass near 4 kHz stands for what the pickup loses into the pedal's low input |
| Mid Booster | Boss SP-1 Spectrum | The function, not the circuit: a unity stage and a peaking EQ. Spectrum sweeps the centre as the original's 100k linear pot and 3.3 nF do, 440 Hz to 4.8 kHz and 800 Hz at noon; Balance, a blend with the dry signal there, sets the height here, 0 to +15 dB (Q 1.2; height and Q are ours). Unity at Balance 0 |
| Tape Pre | Xotic EP Booster | One FET stage, +3 dB (Drive 0) to +20 dB, fitted to NAM captures of three units: roll-off from 5.2 kHz; with Bright off, a −8 dB shelf from 2 kHz; with +3 dB off, 3 dB less at the output (3.3 to 4.3 dB in one pair of captures); a limiting diode one way and a 3.2 V rail give even harmonics first, then odd. The captures don't state their level, so the 3 V clipping point is an estimate. Level at noon is unity |

The Bass and Treble of Red Pre and Clean Lift are one active Baxandall stage (`Baxandall` in
`overdrive.rs`), its four capacitors solved with the trapezoidal rule: 10k, a 50k linear pot
with 33 nF to each side and 33k from the wiper for the bass; 4.7k and 4.7 nF at each end of a
50k pot for the treble. The part values are those of builders' lists for both pedals; the
wiring is the standard one, which with those values gives the ±15 dB of the manuals. Flat at
noon.

The values come from public schematics and analyses and are typical, not measured: only the
Scream 808 and Tape Pre are fitted to NAM captures. Each overdrive type's Level is set so that with
every knob at noon the pedal alone has the same RMS loudness as the Scream 808 on the test DI
(within 0.1 dB). The boosters are the exception: Clean Lift and Mid Booster are unity with
Gain or Balance at 0 and add level from there.
Changing type with the pedal on fades it out (about 140 ms), swaps the circuit and fades it
back in.

In the plugin the type is the `od_type` parameter (ids `green`, `yellow`, `gold`, `blue`,
`clean`, `treble`, `mid`, `tape`, `dyna`, `ross`, `sustain`, in menu order; the copies have `od2_od_type` and so on), `green` by
default. Hosts save the id, but store automation as position / (count − 1), so the list has 16
slots from the start: a new pedal takes the first reserved one. Presets save the position / 3,
the scale of the first four pedals, so they too keep their pedal as the list grows.

### Compressors

Comp 72 (reference: MXR Dyna Comp), Grey Comp (Ross Compressor) and Sustainer 81 (Boss CS-2)
are types of the pedal block that run `amp-core/src/compressor.rs` instead of the overdrive
circuit (`OverdriveKind::compressor`), in the same oversampled loop. It is one circuit with
each pedal's values (`CompressorValues`): an OTA whose gain is its bias current, taken from a
10 µF capacitor. Two transistors empty the capacitor when either half of the output passes
0.6 V; a resistor from the supply refills it slowly. At rest the gain is at its highest, so
quiet notes and tails come up, and the first instant of a note after a pause clips on the
supply before the gain falls: the click these pedals are known for.

| What | Value | Where it comes from |
| --- | --- | --- |
| Highest gain and deepest reduction | 36 dB; Sustainer 81 38 dB | Dunlop's M102 manual ("max compression"); Roland's CS-2 specifications |
| Attack | 5 ms to empty the capacitor | Dunlop's manual |
| Release | 1.5 s time constant | 150k × 10 µF (parts lists; LTspice analysis by Cushychicken); Dunlop states 1 s |
| Sensitivity, Sustain | gain 25.8 dB lower at 0 | 27k + 500k linear pot in series with the bias current |
| Threshold | 0.5 V peak at the output, fixed | ElectroSmash: "around 1 Vpp" |
| Distortion | 0.2% at −20 dBV, sets the input divider | Dunlop's manual |
| Sustainer 81's Attack | refill 1.6 s (0) to 0.1 s (10) | Roland: clockwise makes each attack "clearer, even when picking fast"; two builders' sources say the knob sets the release. The range is that of the same control added to a Ross (10k + 150k, Aion FX), not read from a CS-2 |
| Clipping | ±2.25 V | estimate: a 9 V phase splitter |

- **Grey Comp sounds the same as Comp 72**, on purpose. Aion FX's parts list gives both pedals:
  the Ross splits two bias resistors (1M into 470k + 470k, 470k into 220k + 220k) with a
  capacitor in the middle, which filters supply noise the model does not have, and adds 220 pF
  at the input, above the audio band. The names and the order of the knobs differ.
- Output, Volume and Level are an audio pot, silent at 0. Its top is ours: with every knob at
  noon the pedal is as loud as when it is off, on the test DI.

The schematics themselves were not read (the hosts are closed to our sessions): the values come
from the texts and lists above, and nothing is fitted to captures. The pedal takes about 1% of
the 64-sample, 96 kHz budget (the Scream 808, 3%).

## Delay

The delay block (`amp-core/src/delay.rs`) sits after the cabinet and before the Out filters,
at the host rate: the repeats carry the amp's whole sound and stay out of its saturation, as
with a studio delay or one in the effects loop. Signal order in the plugin and the app: gate,
then the blocks in row order (by default pedal, amp, cabinet, delay), then the Out filters.
Off by default; in the grid it is a pedal 1 wide, up to 4 copies, anywhere.

Three types, with the same controls (Time, Feedback, Tone, Mix) and the same feedback loop:

| Type | Reference | Model | Time |
| --- | --- | --- | --- |
| Analog | BBD pedals (DM-2, Memory Man) | anti-aliasing filter, bucket brigade chip at its clock (two of 4096 stages), reconstruction filter | 20–600 ms |
| Tape | tape echo (Space Echo, Echoplex) | saturating record head, tape with wow and flutter, playback head band, motor with inertia | 50–1000 ms |
| Digital | | clean line read between samples | 20–2000 ms |

- **Analog**: Time sets the clock like the pedal's pot (`clock = stages / (2 · time)`): at
  600 ms the chip runs at 6.8 kHz and the repeats darken and alias; turning Time makes the
  pitch slide. The two filters are fourth-order Butterworths at 3.4 kHz (typical values for
  these pedals, not copied from a schematic), written as a sum of first-order complex
  sections: with the input held constant within the sample they have an exact solution at
  any instant, so they are evaluated right at the clock edges, which fall between audio
  samples. It is Holters and Parker's method (DAFx 2018): no resampling or interpolation.
  The buckets saturate gently towards +1.6 dBFS.
- **Tape**: soft saturation on record; playback with a 70 Hz high-pass and a fourth-order
  5 kHz low-pass with a small peak; the speed wobbles with a slow random wow (noise filtered
  at 1 Hz, ±0.25%) and a 6.5 Hz flutter (±0.06%). A Time change arrives in about 0.6 s, like
  a motor speeding up. The values are typical, not measured. First idea for a more faithful
  version: tape hysteresis (Jiles-Atherton, like ChowTape).
- **Common**: Feedback sends the repeat back to the input through Tone (a low-pass from 1.2
  to 16 kHz; the analog originals have none, at 10 only their circuit remains) and a 90 Hz
  high-pass, so the repeats darken and thin out; the type's saturation keeps them bounded
  even with Feedback at maximum. Mix is described below.
- **Off**: the block stops sending signal into the line and the repeats already on their
  way die away by themselves (trails). If it has never been on, the output equals the input,
  sample for sample. Changing type while it plays fades the block in 10 ms and restarts with
  empty lines.
- **Host parameters**: `dly_on`, `dly_type` (analog, tape, digital), `dly_time` (ms),
  `dly_fb`, `dly_tone`, `dly_mix`.
- **Mix** (delay and reverb, `mix::effect_gains`; decided by Daniele on 29/12/2026) is the effect's share of the
  sum, in percent: at 0 the signal is dry, at 50 both are at unity (the first repeat is as loud as the note), at 100
  only the effect passes, for a branch of effect alone (wet/dry/wet). The larger of the two stays at
  unity, so up to 50 the dry signal passes whole. Before, Mix was only the gain of the effect over
  the whole dry signal (squared on the reverb): every old value `g` has its place at `g / (1 + g)`
  (`mix::mix_for_gain`), so saved sounds are converted when they are read and play the same. The plugin does it in
  `filter_state` (field `mix-law`), presets by `version` 2, the app's settings by `mix_is_share`. A
  host's automation of Mix cannot be converted. The parameters keep their ids and 0–10 range and read in %.
  Switching the block off brings the dry signal back whole. There is one Time for the three types: each limits it to
  its range.
- **Listening**: `amp-cli render in.wav out.wav --ir cab.wav --delay analog --delay-time 380`.

## Modulation

The modulation block (`amp-core/src/modulation.rs`, one file per model in `modulation/`) sits
after the cabinet like the delay, at the host rate, wherever it is placed in the grid. In the grid
each type is a pedal 1 wide, up to 4 in the chain, with its own name and only its original's controls
(decided by Daniele on 22/12/2026). Inside it is one block: one set of host parameters whose ids stay
fixed, read by each type its own way. Off by default.

| Pedal | Controls (host parameter) | Held |
| --- | --- | --- |
| Chorus | Rate, Depth, Mix | |
| Flanger | Rate, Range (depth), Color, Filter Matrix (switch: the sweep stops, Range places the comb), Mix | |
| Phaser | Speed (rate), Script (switch: no regeneration, from the Phase 95), Mix | full depth |
| Detune | Pitch (depth: one knob for both voices, where the original has two), Delay (color), Mix | |
| Tremolo | Speed (rate), Intensity (depth) | Mix 100% |
| Vibe | Speed (rate), Intensity (depth), Volume, Vibrato (switch: down is Chorus) | Mix 50%, or 100% on Vibrato |
| Rotary | Fast (switch: 0.8 or 6.7 Hz), Balance (color: horn against drum, the mics' job) | full depth, Mix 100% |

`ModulationControls::as_built` holds what a pedal lacks: Color at its default, the rest as above.

| Type | Reference | Model | Color |
| --- | --- | --- | --- |
| Chorus | BBD pedals (CE-2) | one delay line around 7 ms, up to ±3.5 ms, swept by a triangle like the pedal's; 9 kHz pre-filter. Above 2 Hz the sweep shrinks so the pitch never bends more than about 50 cents | post-filter, 2.5–12 kHz |
| Flanger | BBD flangers (Electric Mistress) | 0.8 to 6 ms, the range measured on the pedal; the triangle sweeps the chip's clock, so the delay is its inverse; Range lowers the bottom of the sweep. Summed in phase (the pedal inverts), which keeps the lows | regeneration, 0–85% |
| Phaser | Phase 90 | four equal all-pass stages, 141 Hz (47 nF and 24k, the FET closed) to 2 kHz, swept in octaves by a triangle | regeneration, 0–75% |
| Detune | Eventide micro-pitch patches | main voice plus one up and one down by Depth (0–50 cents), each reading a delay line that drifts between 2 and 28 ms; at the ends it jumps by the length that best matches the wave (autocorrelation, 6–24 ms) with an 8 ms crossfade | delay of the two voices, 0–30 ms |
| Tremolo | 1960s American amps | gain from 1 down to 1 − Depth | wave, sine to chop (`tanh` of the sine) |
| Vibe | Uni-Vibe | four all-pass stages with the pedal's capacitors (15 nF, 220 nF, 470 pF, 4.7 nF) on photocells from 250k to 10k, each stage with the gains measured on a unit (DAFx 2019, paper 31) | how long the lamp lingers dark before it flashes |
| Rotary | Leslie 122/147 | split at 800 Hz (6 dB per octave) into horn and drum; path, level and the horn's brightness peak together as the rotor faces the mic. The drum runs at 85% of the horn; they settle in about 1.2 s and 5.5 s. Mono, no cabinet reflections | horn against drum |

- **Mix** is on the pedals that add to the signal, whose originals fix it at half (the detune apart): asked by Daniele on
  29/12/2026 for branches of effect alone. It goes from the dry signal to the effect alone; at 50% they are equal, as in the pedals. For
  the types that sum a second voice the crossfade has equal power, so switching the block on does
  not change the loudness; at 100% the chorus and the vibe are a vibrato. The tremolo and the rotary
  are the signal itself, moved: a straight crossfade, always complete.
- **Regeneration** (flanger, phaser): only the fed-back signal is soft-clipped, so the input stays
  clean; a 100 Hz high-pass in the loop keeps the lows from piling up; the level follows
  `sqrt(1 − feedback²)`. The dry side of the sum takes the fed-back signal too, so the notches
  stay full at any setting.
- **Color**'s host id is `mod_tone`.
- **Type change**: the block fades to the dry signal and restarts with empty lines.
- **Room for later types**: hosts store an enum's automation as position / (count − 1), so
  `mod_type` has 16 fixed slots like the pedal's Type: seven built, the rest reserved.
- **Off**: the effect fades out in 20 ms; with the block never turned on the output equals the
  input, sample for sample.
- **Host parameters**: `mod_on`, `mod_type`, `mod_rate` (Hz), `mod_depth`, `mod_tone`,
  `mod_mix`, `mod_switch`, `mod_volume` (Vibe only); copies 2 to 4 are `mod2_mod_on` and so on. Grid code `m`.
- **Listening**: `amp-cli render in.wav out.wav --ir cab.wav --modulation chorus --mod-rate 1.2`;
  `--mod-switch` turns on the pedal's switch.

## Reverb

The reverb block (`amp-core/src/reverb.rs`) sits wherever it is placed in the grid, before
the Out filters. In stereo (see "Mono and stereo") each
side reads the reverb from its own decorrelated taps, fed by the average of the two inputs. Mix is the
reverb's share of the sum, as on the delay. Off by default; in the grid
it is a pedal 1 wide, up to 4 copies, in any row and column. In mono it is like a
reverb pedal in front of the amp or in a branch.

In a reverb the sound comes not from a circuit but from springs, plates or rooms, so the
approach is hybrid (decided with Daniele on 17/12/2026): the schematic where there is one, a
model or an algorithm of our own where there is not. No IRs, because of the same licence
problem as the cabinet.

| Type | Model | Decay (RT60, from 0 to 10) |
| --- | --- | --- |
| Spring | the Fender AB763 / 6G15 tank circuit around two dispersive springs | 0.8–5 s |
| Room | 8-line FDN, small, little modulation, 4 ms pre-delay | 0.3–2.5 s |
| Plate | denser and brighter FDN, 1 ms pre-delay | 0.7–6 s |
| Hall | large, modulated FDN, 22 ms pre-delay | 1.2–10 s |

- **Spring**: the driver is a 12AT7 with both halves in parallel on the tank's transformer,
  and before it the 500 pF capacitor into 1M, so only mids and treble reach the tank. On
  hard picks the driver saturates (the "splash"). It is solved with the same triode stage as
  the preamps: a 45.6k load and a 4.4k cathode for one half, B+ raised because the
  transformer has no DC drop. The recovery is a 12AX7 stage on the output coil (2.25k). The
  tank is two springs, each a loop with 48 "stretched" allpasses (Välimäki, Parker and Abel,
  JAES 2010) that delay the bass more than the treble: every echo is a falling chirp, the
  "drip". The loop is filtered below 4.3 kHz. The two stages' small-signal gains are divided
  out, so the circuit adds colour and saturation but does not change the level.
- **Room, Plate, Hall**: four allpasses in series to diffuse, then an 8-line network with a
  Householder matrix, gains computed for the RT60 and a low-pass in each line (Tone). The
  line lengths are modulated slightly, so the tail does not sound metallic.
- **Common**: Tone goes from dark to bright (treble damping in the tail); the types are set
  to sound equally loud at the same Mix (within 6 dB, test `kinds_sound_about_as_loud`).
  Changing type fades the reverb in 10 ms and restarts empty. Off, the tail fades in 10 ms
  and the block computes nothing more (no trails, unlike the delay).
- **Host parameters**: `rev_on`, `rev_type` (spring, room, plate, hall), `rev_decay`,
  `rev_tone`, `rev_mix`.
- **Listening**: `amp-cli render in.wav out.wav --ir cab.wav --reverb spring --rev-mix 2` (stereo
  WAV, with the tail).

## Settings per style

Each style has its own knobs (Gain, Bass, Mid, Treble, Presence, Master) and its own Output:
changing style brings back its own. Input, input channel, Speaker load and cabinet stay
shared, because they depend on the guitar, the audio interface and the cabinet, not on the
amp. The plugin has one group of parameters per style: American Clean keeps the old ids
(`gain`, `output`…), British Crunch, British Chime, British Lead, Boutique Crunch and Modern
High Gain have them with the prefix `crunch_`, `chime_`, `lead_`, `boutique_` and `modern_`.
A project saved before finds its knobs on the American Clean.

Output starts at 0 dB for every style: each archetype's own level (`Chain::level_db`)
already brings them to the same loudness at noon. Rule (Daniele, December 2026): with every
knob at 5 each amp must sound at the same loudness on its DI. The measurement is
`amp-cli level <DI.wav>` (see CALIBRATION.md): Input as Input Auto sets it (peak at 1 V),
knobs at noon, cabinet approximated by filters, BS.1770 loudness, in the middle of three speaker loads (its own, the Cab block's 4x12, an open combo); the target is −27 LUFS
there, and about the same through an IR; Output Auto aims 9 dB higher (`OUTPUT_TARGET_LUFS`, −18). Every
style within ±0.5 dB, otherwise the command fails and prints the `level_db` correction. Redo
it after every change that moves an amp's level, and for every new amp. With the synthetic
guitars of `archetypes_come_out_at_the_same_loudness_at_noon` (amp-cli) the styles stay
around the target but spread over about 5 dB: the test checks only the mean. −18 LUFS leaves
the Clean, which has the highest peaks, a hard pick below 0 dBFS.

A project saved before keeps the Output it had (−12 dB on Crunch, Lead, Boutique and
Modern): there the loudness changes, and Output Auto puts it right.

## Automatic levels

`amp-core/src/levels.rs`, with the state shared between window and audio in
`amp-ir/src/levels.rs` (atomics only). Plugin and app do the same.

- **Input Auto**: the window asks for a calibration; the audio listens to the raw signal
  (before Input) for 6 s and takes the highest peak. Input becomes the gain that brings that
  peak to 1 V (`CALIBRATION_TARGET_VOLTS`), within the parameter's limits (−24…+24 dB).
  Below −60 dBFS it answers "no signal". The window writes the result into the parameter,
  like a user gesture: the host records and saves it. A calibration and not continuous
  adaptation, because the input level is part of the sound: a continuous adjustment would
  act as a compressor in front of the amp.
- **Output Auto**: like Input Auto, a calibration on request and not continuous adaptation.
  The audio listens to the output (after Output and cabinet) for 6 s and measures its
  loudness (BS.1770: K weighting, 400 ms blocks, absolute gate at −70 LUFS and relative at
  −10 LU, so pauses do not count). Output changes by as much as it takes to reach −18 LUFS,
  within the parameter's limits (−24…+12 dB). Use it after changing Gain, Master or cabinet.
  There used to be a continuous automatic Output (a gain chasing the raw guitar's RMS) and it
  was removed: it changed the level while playing and cancelled the loudness difference
  between Master and Gain. This one acts only when pressed. The `autoout` parameter no longer
  exists: a project that had it ignores it.

Origin: the musician played with Input at +9 dB and his DI peaks at −3.4 dBFS, that is about
2 V at the amp, twice the reference.

## Output protection

`amp-core/src/protect.rs`, run by `LevelStage::protect` (`amp-ir/src/levels.rs`) on what goes
out, after Output Auto has listened and before the tuner's mute. It is safety, not sound: at
noon, and in every style with Gain at 10 and Master at 5, it leaves the DI's samples untouched. One gain, the
same on both sides, holds the output under the lower of two limits:

- **Ceiling**, −1 dBFS. The Lead 6160 with Gain and Master at 10 peaks at +8 dBFS. The gain falls
  on the sample that would go over: no latency, at the cost of rounding the first crest; a 15 ms
  hold and a 150 ms fall keep the next ones clean.
- **Jump**: 8 dB above the loudest recent output, let up at 6 dB a second. A limiter alone would
  let a preset go from −17 to −1 dBFS at once. It watches the raw guitar too: when that gets louder
  the limit goes up with it, so a strum after soft playing is not a jump, while a preset, a knob or
  automation is. The recent levels are forgotten at 1 dB a second, and only while playing: silence
  before the change does not hide it. After a start or the host's reset nothing is known, and only
  the ceiling holds for about two seconds.
- **Fault**: a sample that is not a number (or above 120 dBFS) mutes the rest of the block, resets
  the rig and fades back in over 100 ms.

The **LIMIT** lamp at the top right lights for a second when it holds the output down. The app always
protects. The plugin has a switch in Settings (`protect`, on by default), because a DAW's float
bus does not clip and a mix may want its jumps; the fault is stopped even with it off. It is not
saved in presets. With it off the lamp stays dark.

## Real time

- **Output solver**: the residual grows strictly with the output (slope ≥ 1), so the root is
  unique and lies between the limits given by each side's maximum current. Safeguarded
  Newton: a step that leaves the interval becomes a bisection. It always converges. A step
  that stays put (under the tolerance) has found the root even on an end of the interval: it
  used to count as leaving it, and the whole interval was bisected down to the tolerance, up
  to 30 extra steps on the worst samples. Each
  solve starts from the last three samples' output, extrapolated.
  Below 0 V the plate current is flat and so is its derivative: it used not to be, and
  Newton slowed down at flyback moments.
- **Protection**: if the power amp's state ever became non-finite, it is reset instead of
  leaving the plugin silent.
- **Oversampling by sample rate**: 4× up to 48 kHz, 2× at 88.2–96 kHz, none from 176.4 kHz
  (`Factor::for_rate`). The non-linear stages cost the same at every host sample rate.
- **Cost** (`cargo run --release -p amp-core --example realtime`): 64-sample blocks, loud
  chords every half second, each block measured three times keeping the lowest time. On one
  core of this Linux machine, as a percentage of the block's duration: mean 21–34%, 99.9th
  percentile within 51%, maximum within 64%, for the three styles, at noon and with
  everything at 10, at 44.1, 48 and 96 kHz.
- **Worst block on the DI** (`amp-cli bench DI.wav`): Daniele's DI at 96 kHz in 64-sample
  blocks, every style at noon and with Gain and Master at 10; each block the fastest of three
  passes. The worst block, not the mean, is what clicks: measure it for every new style.
- **Allocations**: the plugin's debug build has `assert_process_allocs`, which aborts the
  process at the first allocation on the audio thread. It passes `clap-validator`'s
  processing tests (30 of 30 among those run).
- **Denormals**: nice-plug enables flush-to-zero during `process` (its `unsafe_flush_denormals`
  feature, on in `amp-plugin`); the app sets the same mode at the top of its output callback.
- **Tube curves** (`amp-core/src/curve.rs`): `exp`, `log1p` and `pow` were 40–60% of an amp's
  instructions. Koren's and Dempwolf's laws are both powers of a softplus, so they read
  `ln(softplus)` and its slope from one 20 kB table (cubic Hermite, error about 1e-8 of the
  current) and take one logarithm and one exponential. Ayumi's EL34 keeps its formula: merging its
  two powers into one saved no measurable time.
- **How precise the solvers need to be**: compare a change with a copy of the crate whose
  tolerances are all tightened until nothing moves, not only with the previous version. The
  feedback loop's tolerance leaves the engine about 90 to 100 dB away from that exact solution,
  so a change that stays as close to it as before is inaudible. That is how Newton's tolerances
  were loosened (0.1 mV in the preamp, 1 mV in the power amp: the error left is about the square
  of the last step). The tubes' currents that load the supply come from the output solve itself:
  they were computed again with the screens one step from the last sample's, which cost two more
  tube evaluations and was off by −66 dB on a Solo 100 with everything at 10.
- **One Newton for the power amp** (`PowerAmp::solve_loop`): the feedback loop used to be a secant
  search around the output stage's Newton, itself around the screens'. Now each iteration carries all
  three, with the phase inverter's and the grids' slopes in the residual's: it still rises strictly
  with the output, so the bracket and bisection work as before. About a quarter off the whole amp,
  and closer to the exact solution at noon.
- **Tangents in the preamp** (`Tangent` in `triode.rs`): a stage's first step reuses the currents and
  slopes from where its tube was last evaluated, and it stops once it lands close enough to that
  point. Most samples save one evaluation.
- **Tried, no gain**: inlined approximations of `exp` and `ln` (the library's are as fast), fewer
  divisions in the triode's step (1%), AVX2 and FMA code (nothing consistent).
- **Stress test** (`survives_hard_attacks_flat_out`): loud chords, everything at 10, with the
  speaker, in the three styles: output finite, bounded and never silent. It found two
  divergences, now fixed. `Speaker load` off returns to the resistive load.

## Tone stack

`amp-core/src/tonestack.rs`: the three archetypes use the FMV topology (treble, middle,
bass), each with its own values. The circuit is solved by nodes: trapezoidal capacitors,
that is the bilinear transform of the analog circuit. The matrix depends only on the knobs:
its inverse is recomputed when a knob moves (at most every 16 internal samples) and each
sample costs a 7×7 matrix-vector product (the seventh node is the wiper of the Gain pot that loads some stacks). The capacitors' state stays, so turning a knob
does not click. It runs at the oversampled rate: no bilinear warping in the audio band.

| | American Clean | British Crunch | British Chime |
| --- | --- | --- | --- |
| Reference | Twin Reverb AB763 | 1959 Super Lead | AC30 Top Boost |
| Slope | 100k | 33k | 100k |
| Treble | 250 pF, 250k audio (18% at noon) | 470 pF, 220k lin | 50 pF, 1M audio (18% at noon) |
| Bass | 100 nF, 250k audio | 22 nF, 1M log | 22 nF, 1M log |
| Mid | 47 nF, 10k audio | 22 nF, 25k log | 22 nF, fixed 10k (20k lin at noon) |
| Driven by | first triode's plate (38k) | cathode follower | cathode follower |
| Position | between the two stages | after the two stages | after the two stages |

Log taper: 10% of the resistance at noon (`Taper::Audio` for a pot of another curve, given as on a drawing: 5%A). Load: 1M, on the Chime 440k.

The position matters as much as the values. On the American Clean the tone stack's loss
(−20 to −32 dB at noon, depending on frequency) comes before the second stage, so it stays
clean even at high Gain, like the Twin. On the two British ones the EQ comes after
saturation. Until there was a power amp, a stack closing the chain was normalized to 0 dB
at 500 Hz with the knobs at noon, so levels stayed comparable.

The Chime's is the original of the 1960s, from the Jennings drawing OS/010 of 1961
([drtube](https://www.drtube.com/schematics/vox/ac30-tbmod-os010.gif)); Vox drawings of 1978, the Silver
Jubilee and the 1994 reissue have the same topology. Unlike the FMV, the Bass pot has all three terminals
in the circuit (`ToneStackValues::bass_grounded`): the fixed 10k goes from its wiper to ground, in
parallel with the part of the pot below. Up to Bass 9 it changes little; at 10 it shorts the 10k and the mids
drop. The load is the 220k mixer to the phase inverter and the normal channel's 220k, whose volume is at
zero: 440k (it was 1M). Treble is an audio pot, as drawn; until December 2026 it was linear, 8 kHz
about 5 dB louder against 1 kHz at noon. Its curve is a real pot's, 18% at noon like the Twin's Volume: the ideal 10% scored
a little worse on the captures of an AC30 (18.4 against 18.3, same drive). The second triode has the drawing's 290 V but a typical 220k plate: with the drawing's 100k,
and 56k under the follower, distortion moves 8 to 15 points away from the captures in the benchmark, also now that
the follower and the stack are solved together. `drive_db`: see "Calibration at noon".

Validation: `spice/tone_stacks.cir` computes the three stacks' response with ngspice at two
knob positions (the Chime also with Bass at 10) at 100 Hz, 300 Hz, 1 kHz, 3 kHz and 8 kHz. The `matches_ngspice` test
compares the analog response within 0.01 dB. A second test checks that the digital stack
follows the analog one within 0.05 dB. The CPU cost does not change measurably: 23 s of
audio in 2.8 s.

## Test inputs

- `di/fetch.sh` downloads two real guitar DIs from Alec Wright's dataset (GPL-3.0, guitar
  model unknown). They stay out of git: details in `di/README.md`.
- `amp-cli synth` generates a phrase of about 21 s (single notes of growing strength,
  chords, power chords, an arpeggio) with a Karplus-Strong string model, the pickup
  position's comb filter and the pickup's RLC resonance: single coil at the neck (Strat
  style) or humbucker at the bridge (Les Paul style).
- Personal DIs go in `di/` and stay out of git.

## Architecture

```
amp-core/    the model: no dependency on plugin or audio interface
amp-cli/     processes WAVs offline: listening tests, measurements, comparison with ngspice
amp-ir/      cabinet IR and NAM files: folders, reading, hand-off to the audio thread
amp-ui/      the interface as data: grid, blocks, faces; no graphics library
amp-ui-egui/ draws amp-ui with egui
amp-plugin/  nice-plug: host parameters → Controls, window with the grid; ships the VST3
amp-app/     the standalone app (bin amp-sim-app): audio with cpal, window with eframe
packaging/   the Mac app's Info.plist
xtask/       plugin bundle: cargo xtask bundle amp-plugin --release
```

Rules of the audio path (`Amp::process` and everything it calls):

- no allocations, locks, I/O or blocking calls. In the debug plugin
  `assert_process_allocs` aborts whoever allocates;
- buffers are sized in `Amp::new` / `Amp::set_sample_rate`;
- every control is smoothed (`Smoothed`), so turning a knob does not click;
- mono input: on a stereo track (or in the app with a two-input interface) the plugin
  processes the channel chosen with **Input channel** (Input 1 or Input 2, id `inch`). Layouts: 2→2 (the default: hosts
  label the plugin after it), 1→2 and 1→1.

## Tuner

`amp-core::tuner` reads the guitar's input on the window's thread, never on the audio thread.
One clear note (YIN) is shown against the nearest open string of the tuning. A polyphonic read
(each open string looked for near its own note in one spectrum, ported from the author's other
app: `PolyAnalyzer`, `StrumTracker`) is in the code but **off** (`Tuner::strum`): it did not
hold up with a real guitar, and a better one is a follow-up of DBR-191. The audio thread only
copies the latest 8192 input samples into a ring (`LevelShared`, `try_lock`, a block is dropped
if the window is reading) while the tuner is on, and the host mutes its output with a 15 ms
fade (`LevelStage::mute`; the plugin on closing its editor turns the tuner off, so it is never
left muted). Tunings: five fixed guitar ones plus a custom one (six notes dragged in the
window), saved when changed in `Music/Oxidize Amps/custom-tuning.txt`, shared by the app and
the plugin (not part of presets). Notes are spelled with `#` (the window's font has no ♯/♭).
`cargo run -p amp-ui-egui --example tuner` shows the window over one synthetic string
(`AMP_TUNER_SCENE`, `AMP_TUNER_TUNING`); under Xvfb `import -window root` takes the screenshot.

## Metronome

A utility next to the Tuner (top right, app and plugin). `LevelStage::click` (amp-ir) adds a
short decaying sine to the output after the tuner's mute, so it is heard while the tuner is on and
never goes through the amp or the cabinet; it is outside the presets. 30 to 300 bpm, 1 to 12
beats per bar (the first is higher), a volume. Its own clock, not the host's tempo; the beat is
kept as a phase, so a new tempo carries on from the same place.

The window draws a wind-up metronome, and it works as one: the weight slides along the rod
to set the tempo (up is slower, on a logarithmic scale) and the pendulum passes the middle on the
click. The audio thread publishes the beat and the pendulum's place once per block
(`LevelShared::metronome_at`); the window runs the pendulum on its own clock and draws it towards
that, so it is smooth at any buffer size. The number can also be dragged or typed, or the tempo
tapped (on the press). The window floats and can be moved, it is not a modal; closing it (or the
plugin's editor) stops the click. `cargo run -p amp-ui-egui --example metronome` shows it
(`AMP_METRO_BPM`, `AMP_METRO_BEATS`, `AMP_METRO_STOPPED`).

## Interface

The plugin window is a **grid of blocks** (see "Grid" below), with the signal going from
left (In) to right (Out). Each cell is empty or holds a block: **pedal** (the overdrive),
**amp**, **cabinet** (the IR convolver), **delay** or **reverb**.

| Rule | Why |
| --- | --- |
| up to 4 pedals, 2 amps, 2 IRs, 2 simulated cabinets, 4 delays, 4 reverbs, 2 graphic EQs, 2 3-band EQs, 2 5-band EQs and 2 Splits | each copy has its own host parameters, which must be fixed |
| parallel branches anywhere, blocks in any order, reverbs too | each block is independent and the DSP runs them as drawn; pedals and amps are mono, the others mono or stereo by choice (see "Mono and stereo") |
| any block can be removed, the amp too | a block outside the grid is bypassed; its parameters remain |

**Two views.** In the **chain** view each block is a simple tile, one unit high and as wide
as its format: name (for the amp, the model), a small drawing of the block, a line on how it
is set (Drive, IR, gate, filters) and the power light, which bypasses it with a click (in
grey). This is where the chain is arranged. There are no
columns or rows to manage: a **+** opens the room it needs. It shows only near the pointer (and all of
them while a block is dragged): on a wire it opens a column right there, on whichever side of a branch's
split or merge it sits; under a block it opens a branch in parallel with that block, right under its row,
even between two rows ("Dry signal" leaves it empty). Resting on a + makes that room before anything
changes: the neighbours slide apart and a placeholder (dashed amber outline, grey bars for the texts)
shows where the block will go; leaving it closes again. A dragged block does the same at the + nearest to it.
The sound changes only with the click or the drop. Every change of the chain slides from what is on screen to
its new shape in 0.24 s, wires included, and new blocks fade in. Its menu has a submenu of models per kind; a new
block takes its kind's first free copy, switched on. Drag a tile onto a + to move it there, or onto
another tile to swap the two; × removes it and the hole closes, with its branch when it was the last block
there; a right click swaps it for another from the same menu. In and Out can be removed and come back with
"+ IN" / "+ OUT". The amber dots at a branch's corners, dragged sideways, move where it splits off and
where it merges back. Each branch's level (−30…+6 dB) and pan are a small knob drawn on its wire,
after its last block, and the main row's before Out while there is a branch to balance it with (or once
they are set), or before the branches that join it there. A Split's left path has one too, where it meets the right one. The mark points where the level is and turns amber once one of the two is set; under the
pointer it opens into two knobs, VOL over the wire and PAN under it: drag up or down (double click:
default value). Under the pointer, and once set, a knob shows its value in place of its name. If the chain does
not fit in the window it scrolls along the x axis (wheel or drag). A click on a block grows
it into the **module** view: its face, large and opaque, with live controls; around it the
chain remains, blurred and translucent (egui has no blur: the chain is drawn once with
egui's anti-aliasing fade widened to 5 points, and only the text in faint copies). A click on that
background, like Chain or Esc, returns to the chain; ‹ › (or the arrow keys) go to the next
block. The mini-map in the top bar shows where you are and leads to the other blocks.

**Faces.** Each module is drawn schematically, white lines on black, with a single accent
colour (amber) for the lights and for the value being changed. A knob's or fader's value takes the place
of its name only while it is changed and for a second after (a click shows it too); its hint opens above it. Each face has its own size
and all use the same scale, so the modules stay in proportion: the pedal is tall and
narrow, the amp is a wide, low **head** (handle, grille cloth with the nameplate that picks
the model, panel with input, a row of knobs and a light), the cabinet a square 4×12 with a
square grid (the cones are as far from each other as from the edge, horizontally and
vertically) and below it the IR choice, folder, rescan and switch. In has the guitar jack
and the noise gate, Out the two filters with their lights and the output jack. Controls
follow the original: the panel's names and order. A control the original lacks is not drawn
(DBR-259): the plugin and the app hold its knob at noon (`Controls::without_absent_knobs`), so it
keeps its host parameter, and projects that moved it sound different. `Amp` itself does not pin;
the calibration tools do, so that they judge what is played.

| Amp | Original panel | Model only (held at noon) |
| --- | --- | --- |
| British Chime | Normal / Top Boost; Input Hi/Lo, Volume, Treble, Bass, Cut (Cut is Presence in reverse); Normal has its own Volume and only the Cut | Mid and Master |
| American Clean | Input Hi/Lo, Bright, Volume, Treble, Middle, Bass | Presence and Master |
| British Crunch | Normal / High treble; Input Hi/Lo, Presence, Bass, Middle, Treble, Volume I, Jumper; Normal has Volume II instead of the last two | Master |
| British Lead | Presence, Bass, Middle, Treble, Master, Pre-amp | |
| Boutique Crunch | Bright (off, 100 pF, 500 pF), Volume, Treble, Middle, Bass, Presence | Master |
| Modern High Gain | Rhythm / Lead; Input Hi/Lo, Pre Gain, Low, Mid, High, Post Gain, Resonance, Presence; Rhythm has its own Pre Gain and Post Gain, Clean / Crunch and Bright | |
| American Lead | Normal / Overdrive; Preamp, Bass, Middle, Treble, Master, Presence, Depth; Normal has its own Preamp and Master, Clean / Crunch and Bright | |
| Boutique Lead | Channel 1 / 2; Presence, Bass, Middle, Treble, Volume, Gain, Thump; channel 1 has its own Volume and Gain, and Bright (off, 100 pF, 500 pF) | |
| California Lead | Rhythm / Lead; Bright, Volume 1, Treble, Bass, Middle, Presence, Master, five-band equalizer; on Lead also Lead Drive and Lead Master ("Drive", "Lead Vol": the slots are narrow) | |
| Rectified Lead | Modern / Vintage, Gain, Treble, Mid, Bass, Presence, Master; Diodes / Tubes (on the back of the original); the channel switch on the grille; Orange has the same six knobs of its own, with Vintage / Clean | |
| Bavarian Lead | Clean / Lead and Blue / Red; Pre EQ (off, 1, 2), Structure (not on clean), Excursion (Tight, Medium, Loose), Boost; Gain, Treble, Middle, Bass, Volume, Presence; red has its own Gain and Volume, clean its own six knobs | |

Not there yet: the 1959's two volumes set apart with its inputs jumped (the Jumper keeps the normal
channel at Volume I's setting, as saved sounds have it), the Twin's vibrato (out of scope); the reverb is a block of its own.

**Grid.** The 5-slot rack became a grid of blocks between an **In** block and an **Out**
block, both removable (the gate lives in In, the filters in Out). The top row is the main
chain and crosses every column; each row below is a **parallel branch** covering a span of
columns: the signal splits right before the span, goes through the branch's blocks alongside
the main chain and merges right after. So you can split after any block and merge before
the Out.

| Rule | Value |
| --- | --- |
| rows | up to 4: the main one and 3 branches |
| columns | up to 8, In and Out excluded |
| block width (height always 1) | In, Out and Split ½, pedal 1, cabinet 1, amp 2; 3 is for future blocks |
| copies per type | pedal 4, amp 2, IR 2, simulated cabinet 2, delay 4, reverb 4, graphic EQ 2, 3-band EQ 2, 5-band EQ 2, Split 2, each with its own parameters (host parameters must be fixed) |
| block off | always bypass, the amp too: the signal passes clean |
| branch merge | level and pan per branch |

The grid holds only where the blocks are and which are stereo (`amp_ui::grid`); on/off and the branch mix are
host parameters, so they can be automated. It is saved in the project as text
(`persist = "grid"`, `Grid::encode`, which starts with the version `g1`); a project saved
with the rack (`persist = "rack"`, kept only to open them) opens with
`Grid::from_rack_bits`: the same slots in the main row, with In and Out. The audio thread
does not read the text: it knows which blocks are there from an `AtomicU64` and takes the
grid itself (it is `Copy`) with `try_lock`, keeping the previous one if the lock is busy.

Every edit goes through `Grid::insert`, `relocate` and `take_out`, which close the columns left empty
(`tidied`). A grid saved with empty columns is shown tidied and saved so at its first change; a column
stays when closing it would change the sound (a dry branch's own, or the last one when it keeps a branch
from running on to Out). Path level and pan belong to a row, so when a branch opens or goes the others'
follow them to their new row (`Grid::rows_from`), in every scene too (`Preset::track`).

**Paths** (`amp_ir::rig`, `amp_core::mix`). The plugin and the app run the grid with the
same `Rig`: the gate, then column by column (`Grid::for_each_step`) the branches starting
there take a copy of the main row's signal, the row's and branches' blocks run, and the
branches ending there are added to the main row at their level; if either is stereo, or the
branch comes from a Split, with their pan too. A branch that
reaches the last column goes to the Out next to the main row: there each path also has its
pan (constant power, the centre at unity gain on each side), and the output is stereo. The pan of a
stereo path balances its two sides. On a mono output the two sides are averaged. New host parameters: `row0_lvl`…`row3_lvl`, `row0_pan`…`row3_pan`
(row 0 the main one).

**Mono and stereo** (DBR-287; decisions by Daniele, 24/12/2026). Pedals and amps are mono. Delay,
modulation, reverb, the EQs, Cab and IR are mono or stereo, chosen above the block's panel; a
new one starts mono, even after a stereo one. A stereo block runs the same processing on each
side with the same settings (only the reverb has two sides of its own, and the Cab pans its
microphones): what each effect should
do in stereo is still open (DBR-292). An IR file with two channels is still averaged.

- **Wires**: a stereo one is drawn double, in amber. Stereo into a mono block is averaged
  (`(L + R) / 2`, so the same signal on both sides keeps its level), marked Σ.
- **Ports** (`Ports`): the input and the output of a stereo block each connect both sides, or the
  left or the right alone. Two dots at each end, L above and R below; a click on that half of the
  edge turns one on or off, and turning off the last one turns on the other. A mono signal feeds
  every side that is on; a side that is off gets silence; one side alone goes on as mono.
- **Split** (`amp_core::split`, only on the main row): the main row goes on as the left path and
  the branches that start right after it carry the right one, so two different amps can take the
  two sides. Adding a Split adds its branch, up to the first delay, modulation or reverb. **L / R**
  sends a mono signal to both paths and takes a stereo one apart; the paths go back to their
  sides. **Frequency** cuts the average of the input in two bands (Linkwitz-Riley, 24 dB per octave,
  60 Hz to 6 kHz, 500 Hz by default), lows left and highs right, and both go back to the centre.
  Each path has a level, before its blocks; the usual level and pan act where it merges. That
  pan starts from the path's own side and still reaches every place (`mix::pan_from`), and the
  pan control shows where it ends up. Where the paths meet before Out the left one has a level and
  a pan of its own (`SplitControls::left_path`), so that both can be balanced after their amps; the
  main row's, at Out, then acts on both. A left path made stereo on the way balances its two sides.
  When the paths only meet at Out, the main row's level and pan are the left path's.
- **Host parameters**: `split_mode`, `split_hz`, `split_l`, `split_r`, `split_l_path_lvl`,
  `split_l_path_pan`; the second's are `split2_…`.
- **Saved** beside the grid, never in it, so older versions still read the grid: `Grid::encode_wiring`
  (`w1;d0:br` is delay 1, both in, right out) in the presets' `wiring` and the app's settings; in
  the plugin's state (`persist = "wiring"`) with the grid it belongs to, because an older version
  would change the grid and leave it. With no wiring the rule from before blocks could be stereo
  applies: only a reverb that ends the main row after every branch has merged is stereo
  (`Grid::last_reverb`). Old projects and presets sound as before.
- Scenes share the wiring, like the grid.
- **Cost**: a stereo block costs twice a mono one, except the reverb. With delay and reverb in
  stereo on two amps it was under one point of a 64-sample block at 96 kHz.

**Changing the grid while playing.** Moving, adding or removing a block changes what every
block downstream receives, and their states (filters, supply, delay lines) belong to the old
order: swapping at once is a loud jump. `Rig` keeps the grid in use; when the one it is given
differs, it fades the output down over 5 ms on the old grid, then swaps, clears every block
(tails included) and fades up over 10 ms. An amp's change of style (or jumped channels) rebuilds its stages, so `Rig::set_controls`
holds those controls for the same fade.

**Presets** (`amp_ui::preset`, `amp_ui_egui::PresetBar`). A preset is read from and written to
a `Host` through the same bindings the window uses, so the app and the plugin share one format
and one implementation: the grid text, each block in the grid (copy, values as the binding's
`0.0..=1.0` travel, an amp's style, a cabinet's IR file name) and the settings of no block
(gate, Out filters, speaker load, path levels and pans). Input is left out: it is calibrated
to the guitar and the interface. Files are JSON with `version: 1`; a reader clamps values, and
an IR name with a path is ignored. What a newer version wrote is never lost: unknown keys are
kept and written back, and a block this version cannot play (its kind, copy, style or type is
unknown, in scene 1 or in any other scene) is a **missing** cell of the grid (`Grid::is_missing`): silent, drawn
as a "Needs a newer version" tile, movable and removable, and saved again as it was. For this a
list of types must grow past 1 on the saved travel (`to_file`), as the overdrive's does. A grid
that does not read at all is not loaded. In the host's own state a missing block of a known kind is
marked with `?` (`o0?`); its settings stay in the preset file only. An IR the computer does not have
keeps its name; the cabinet's tile and panel and a note on loading say so. Banks of 8 presets
(8 banks, A to H) are `bank-a.json`… in `amp_ir::preset_dir()` (`~/Music/Oxidize Amps/Presets`),
written through a temporary file. Preset values are set as gestures, one per binding. Keys in
files (`bindings()`, style names) are never renamed. Scenes (8 per preset) and cloud sync
build on this file format.

Scenes: a preset holds up to 8 (`SCENES`). Scene 1 is the preset's own `blocks` and `globals`;
scenes 2 to 8 are `scenes` (`{"1": …, "7": …}`, files without it are valid). A scene is a
`Snapshot`: values of the blocks in the grid and the globals, plus an amp's style, but never
the grid or an IR name, so recalling one only changes values (and, through the fade, a style).
There is no "save scene": `PresetBar` keeps a working copy of the preset in use and writes the
sound into the current scene every frame (`Preset::track`), so edits survive switching scenes
and one Save stores the preset with all its scenes. A chain or cabinet change made in any scene
belongs to the whole preset. Choosing an empty pad starts it as a copy of the sound (it exists
once the sound differs). After a preset or scene is applied the working copy waits until the sound
shows it (at most a second), because hosts echo old parameter values later. The name turns amber with a dot when
the copy differs from the file (`Preset::same`, values within 0.005).

The window: the bottom bar's strip (`PresetBar::quick`): previous and next preset across the
banks, the name (click opens the browser: banks A to H, 4x2 slots, a right-click menu per slot with
Save current sound here, Rename, Copy, Paste, Clear; replacing or clearing a filled slot asks
inside the slot; an empty slot clicked once says New, clicked again gets `Preset::empty`, only In and
Out, after asking to save or discard a sound that is in no file; double-click renames), Save (a square
button with a disk, amber with unsaved edits; also Ctrl/Cmd+S; with no slot yet it opens the
browser to choose one) and the 8 scene pads (right-click: Copy, Paste, Reset). Loading a preset
over unsaved edits is instant and offers "Undo" for 6 seconds. One **Settings** button in the
top bar opens a modal (`Dialog`) with the audio options only (the app's device settings, under what
the audio is running on; in the plugin the guitar's input channel and the output protection, the
host owns the rest; in both, Oversampling and Speaker load). The plugin's style set from
the window is remembered for a second (`Gui::style`), because a preset sets the style and then
the knobs that belong to it.

**Copies** (`Host::select`). Each copy of a block is a block of its own, with its own
parameters: the first keeps the old ids (`style`, `gain`…, `od_on`…, `cab`, `amp_on`,
`jumped`, IR in `cab-ir`), the others have new ones with a prefix: `amp2_…` for the second
amp (style, each style's knobs, `amp2_jumped`, `amp2_amp_on`), `od2_…`, `od3_…`, `od4_…` for
the pedals, `cab2` and the IR in `cab2-ir` for the second cabinet, `dly2_…`…`dly4_…` for
the delays and `rev2_…`…`rev4_…` for the reverbs (the first keeps `dly_on`…, `rev_on`…).
The faces do not know which copy they show: before drawing a tile or a face the renderer
calls `Host::select` with the block, and the bindings, the amp model and the IR refer to that
copy. Between frames the first copy of each type stays selected, or the block open in the
module view: the bottom bar's Output belongs to that amp (`Grid::output_amp`: the first in the chain if the
selected copy is not there). Input, gate, cone load and filters
remain one for all. The + adds the first free copy; the tiles of copies
after the first have the number in their name ("OVERDRIVE 2", "BRITISH LEAD 2").

**In, Out and bypass** (`amp_core::gate`, `amp_core::filters`). The In block has a **noise
gate**, off by default: a peak follower on the guitar, before every block, opens it above
the threshold (−90…−20 dBFS, default −60) and closes it 6 dB below, after 40 ms; opening
takes half a millisecond, closing the Release (5–500 ms, default 80). The Out block has a
**high-pass** (20–400 Hz, default 80) and a **low-pass** (2–20 kHz, default 8k),
12 dB/octave (Butterworth), off by default and at the very end, after delay, reverb and the
merge of every path: state-variable filters in TPT form, which stay stable while the frequency
turns. Before them sits the Out **equalizer** (`amp_core::eq::GraphicEq`), seven peaking bands an
octave apart (100 Hz to 6.4 kHz, about one octave wide, ±15 dB) and a Level of ±15 dB; flat and
off by default. Gains are smoothed and the coefficients follow every 16 samples; switching off
glides every band and the level to 0 dB, and once flat the module returns the signal untouched
(bit for bit). The same module is the **EQ block** (`BlockKind::Eq`, grid code `e`, width 1, up to 2 copies, anywhere in the chain; host ids `eq_on`, `eq_b0`…`eq_b6`, `eq_level`, `eq2_eq_…` for the second; preset kind `eq` with keys `on`, `band0`…`band6`, `level`). The **3-band EQ pedal** (`amp_core::eq::ToneEq`, `BlockKind::Tone`, grid code `t`, width 1, up to 2 copies) is its own pedal, not a type of the graphic EQ, because its controls differ: Bass, Mid, Treble, Level as knobs 0–10 with 5 flat, (knob − 5) × 3 dB, so ±15 dB. A low shelf at 100 Hz (Q 0.71), a bell at 800 Hz (Q 0.8) and a high shelf at 4 kHz (Q 0.71), RBJ biquads smoothed like the graphic EQ; flat gives bit-for-bit passthrough. Host ids `tone_on`, `tone_bass`, `tone_mid`, `tone_treble`, `tone_level`, `tone2_tone_…`; preset kind `tone` with the same keys. It is a generic tone control, not a model of one unit. The **5-band EQ pedal** (`BlockKind::FiveBand`, grid code `f`, width 1, up to 2 copies) has the bands of the California Lead's own equalizer (80, 240, 750, 2200 and 6600 Hz, Q 1, ±12 dB) and a level (±12 dB), on the graphic EQ's module (`GraphicEq::five_band`); a test holds it to the amp's curve. Flat it changes nothing: the amp's recovery-stage shelf stays in the amp. Host ids `five_on`, `five_b0`…`five_b4`, `five_level`, `five2_five_…`; preset kind `five_band`. Out's panel is
seven faders (`ControlKind::Slider`, double click: 0 dB), the equalizer's switch, then the two
filters and the jack. Every block that is off is a
**bypass**, with a short fade: the amp when off passes what it receives at input level,
whatever the trim, and is not computed. New host parameters: `amp_on`, `gate_on`,
`gate_thr`, `gate_rel`, `hpf_on`, `hpf_hz`, `lpf_on`, `lpf_hz`; the equalizer's
`out_eq_on`, `out_eq_b0`…`out_eq_b6` (dB) and `out_eq_level` (dB).

**Design system.** The look's values live in one place, `amp_ui::theme`, with no graphics
libraries; `amp_ui_egui::theme` turns them into egui colours. Nothing is drawn in a colour
that is not there.

| Token | Where |
| --- | --- |
| `BLACK` | background of everything |
| `WHITE` | main lines and text |
| `GREY` | secondary lines and text (about 7:1 on black) |
| `MUTED` | labels that stay readable but step back (mini-map) |
| `OFF` | controls that are off and those the original panel lacks |
| `BORDER` | border of buttons and fields at rest |
| `DIM` | cell borders and separators inside a face, meter border |
| `RULE` | lines between the window's bars |
| `FAINT` | textures (grille cloth) and the empty part of the meters |
| `ACCENT` (amber) | lights, value being changed, selection, meter level |
| `ALERT` (red) | something is wrong: meter at full scale, audio error |
| `OK` (green) | something works, in Settings: audio running |

Lines: 1.5 points for outlines (`line::NORMAL`), 1 for details (`line::FINE`), scaled with
the face. The **meters** are flat rectangles: empty in `FAINT`, filled in `ACCENT` from
−60 dBFS to 0, in `ALERT` at full scale, with the level in dB written above
(`amp_ui_egui::meter`); the peak falls by 1 dB per frame. OUT is two of them, L above R. In the app, next to IN and OUT,
the **CPU** meter (`amp_ui_egui::load_meter`) shows how much of each buffer's time the audio
callback spends computing (the maximum between one frame and the next, which then falls by
1% per frame); from 80% it is in `ALERT`, because at 100% the sound drops out.

**Bars** (`amp_ui_egui::bar`, the same in the app and the plugin). The logo is the website's
(`site/logo.svg`): the triode of the schematics in place of the O, its leads leaving the glass and
the grid, where the guitar goes in, in amber; then the capitals of Archivo, semi-bold and expanded.
The mark's geometry is `amp_ui::icon::mark` (thicker lines below 40 pixels); the letters are a
font of only those capitals (`amp-ui-egui/assets/lettering.ttf`, OFL, notice in
`packaging/notices/archivo.txt`). A change to the mark goes in `site/logo.svg`, `site/icon.svg` and
`site/og.png` too. Input
and Output are the same `fader`: a track that shows the whole range, a mark at the default, and the
value to type or drag. Metronome, Tuner, Settings and Save are square buttons with an icon drawn in
lines; the name is in the tooltip and for screen readers. Every
button, field and meter in the bars is 28 points tall (`BUTTON`), and the small ones are square. The app has no status line: Settings gets a
red dot when the audio has an error and an amber one after a dropout, and the dialog says which. At
the smallest width (1000 points) the faders shorten and nothing overlaps.

**Icon.** The logo's mark on a black rounded square. It is drawn in code (`amp_ui::icon::rgba`), so there are no icon images in git: the app
uses it for the window (title bar and the taskbar on Windows), and for the Mac package
`packaging/macos/icon.sh` writes it at every size (`cargo run -p amp-ui --example icon -- DIR`)
and packs it with `iconutil` into `AppIcon.icns`. On Windows `amp-app/build.rs` writes an
`.ico` (`amp_ui::icon::ico`, PNGs from 16 to 256 pixels) and embeds it in the executable
with `winresource`, so File Explorer, the Start menu and shortcuts show the icon; the two
build dependencies are only needed when compiling on Windows. The plugins (VST3, CLAP) have
no icon: DAWs do not show one.

**Stack.** egui, the same as the standalone app, for now. The primitives are separate from
the drawing, so changing toolkit means writing a renderer and nothing more:

- `amp-ui`: the grid, the block types and the faces as data (shapes, controls with their
  original name, position and bound parameter, in face units; the head is 600 × 260, the
  pedal 176 × 360). No graphics library. The `Host` trait is what a renderer reads and
  changes.
- `amp-ui-egui`: draws the grid with egui (`chain.rs`: the tiles and the zoom onto the face;
  `lib.rs`: the faces and the controls). `cargo run -p amp-ui-egui --example preview` opens
  it in its own window, with values in memory, to work on the look without a host.
- `amp-plugin`: implements `Host` on the host parameters and adds the two bars (Input with
  Auto; Output and the presets).
  `cargo run -p amp-plugin --features standalone --example window -- --backend dummy` opens
  the plugin's real window without a host, to look at it (to play there is the app).
- `amp-app`: implements `Host` on the settings saved in `settings.json` and uses the same
  grid and bars as the plugin, plus the input and output meters and the Audio options
  in the Settings dialog.

Commercial simulation plugins are mostly C++ with JUCE and bitmap graphics (photographs or
3D renders, filmstrip knobs). Should that look be needed, a renderer drawing images instead
of lines would do; the faces stay.

## Cabinet

After the power amp, if an IR is loaded, `amp_core::Cabinet` convolves it with no latency (in stereo, each side with a history of its own):
the IR's first 128 samples as a direct FIR, the rest in 128-sample partitions convolved in
frequency (uniform overlap-save, 256-point FFT), each one block later, that is exactly when
its output is needed. The cost is a couple of FFTs and one complex multiplication per
partition every 128 samples. The IR is resampled to the project's sample rate, cut to 0.5 s
and scaled to unity gain (`amp_core::prepare_ir`, the same as `amp-cli`): mean power 1 from
100 Hz to 5 kHz, each octave counting the same, so switching the block on leaves the volume
about where it was, whatever the IR (Daniele, December 2026): +1.5 to −4 dB on a DI. Unit energy,
used before, came out 5 to 13 dB louder than no cabinet, so a project saved with it is quieter now.

- The IRs are the `.wav` files in the `~/Music/Oxidize Amps/IR` folder (`AMP_SIM_IR_DIR`
  replaces it, for tests). As long as only the old `~/Music/Amp Sim/IR` exists that one is
  used, so the rename does not lose the IRs; `install.sh` moves it to the new one. The window
  lists them in a menu; the chosen file's name is saved with the project (`cab-ir`). The
  first time, without a saved choice, the plugin takes the folder's first file.
- **Cab** (id `cab`) switches the cabinet in or out with a 10 ms fade; when out, the
  convolution does not run.
- **Cabinet filters**: each cabinet has its own high-pass (20–400 Hz, default 80) and low-pass
  (2–20 kHz, default 8k), the same filters as Out's (`OutFilters`), off by default, right after
  the convolution, so they trim the cabinet's sound before the delay, reverb and modulation
  that follow it. They are part of the cabinet: when it is bypassed (switched off, or out of
  the grid) they are too, and they work with no IR loaded. Host ids `cab_hpf_on`, `cab_hpf_hz`,
  `cab_lpf_on`, `cab_lpf_hz` (`cab2_cab_…` for the second); in a preset, the cab block's
  `high_pass_on`, `high_pass_hz`, `low_pass_on`, `low_pass_hz`. The Out filters keep their
  ids and keys and their place at the end: the new controls are additions, so nothing saved
  sounds different. A file from before them, or without the equalizer's keys, loads with them
  at their defaults (off, flat) instead of keeping what the last preset left.
- The file is read and prepared off the audio thread: in the window, or in `activate`
  (opening the project, sample rate change). The audio thread takes the new cabinet with
  `try_lock` and leaves the old one in the slot, which the window frees: it does not block
  and does not free memory.

## Simulated cabinet

The **Cab** block (`BlockKind::SimCab`, grid code `s`, width 1, up to 2
copies) computes a cabinet instead of loading one; the **IR** block (`BlockKind::Cab`, code `c`)
is the cabinet of the section above, with its ids unchanged. The code and the
ids of the IR block keep the name "cab", because saved projects and presets hold them.

`amp_core::simcab` turns its controls into an impulse response, and the same zero-latency
`Cabinet` plays it. No measured IR is in it: IRs are what its numbers
were fitted to and are compared with.

- **Controls**: box (1x8 to 4x12 and an oversize 4x12, a real one's 9 % more air at the same depth), box volume, back (closed, semi-open, open), speaker (ten),
  microphone (four and "None"), its distance (0.5–30 cm), position (cone centre to edge) and angle
  (0–45°). No room: the reverbs do that.
- **Second microphone**: off by default, on the speaker beside the first's when the box has one,
  which rings a little differently (`NEIGHBOUR`), with its own type, distance, position
  and angle, and a blend (0 the first alone, 10 the second, 5 equal). In phase: each response is
  minimum phase, without the delay of its distance, as two aligned tracks, so they do not comb.
  Each is at unity gain before the blend, and the sum after it. Checked on the eight Fredman pairs of
  a measured 4x12: such a sum is within 0.8 dB (third octaves) of the two recordings added up aligned.
- **Pan** (`SimCab::sides`): in a stereo block each microphone has its place between left and right,
  both in the middle by default. Each side of the signal goes through what the microphones send to that
  side, so a mono amp comes out stereo, a stereo signal keeps its sides, and it costs what any
  stereo Cab does. Constant power: the two sides together are as powerful wherever the microphones are.
  In phase as they are, they fold back to mono without a comb. A mono block ignores the pans and its
  panel hides them.
- **Speaker drive** (`amp_core::cone`, on by default): the speaker being pushed, in front of the linear
  part. It is the circuit of `SimCab::load` (coil, cone, box) run on the amp's real volts, with the force on
  the coil, the suspension and the inductance changing as the cone moves, a coil that heats up (2.5 s, 180 K
  at rated power) and paper that bends between 0.7 and 5 kHz. It gives the voltage that would move an ideal
  speaker the same way (Klippel's equivalent input distortion), so at low level it changes nothing, and the
  impulse response after it stays the measured one.
  - **Real volts**: `level_db` and Output hide how loud an amp is, so `Rig` tells each Cab the volts of the amp
    before it (`Amp::speaker_volts`), and at **Drive** 5 the cone takes exactly those, shared among the
    box's speakers. Drive adds or takes up to 12 dB. Two amps into one Cab: the first's volts. No amp, or a NAM
    capture: 15 W at the playing level. At Master 5 a DI gives, in V²/8 Ω, 0.1 to 5 W on most high-gain
    channels, 7 on the Twin, 26 on the Top Boost, 186 on the Plexi: the first hardly push it.
  - **Loudness**: matched at the playing level from a table worked out when it is built, so an amp keeps its
    volume at noon within about 1 dB; from there Master compresses as the speaker does.
  - **Against the measurement** (Klippel, "Physical and Perceptual Evaluation of Electric Guitar Loudspeakers",
    one 12-inch speaker; its own curves and constants, 25 V RMS):

    | | Measured | Model |
    | --- | --- | --- |
    | Second and third harmonic at the resonance | −17, −14 dB | −14, −12 dB |
    | Harmonics at 100 Hz | −26 dB | −23 dB |
    | at 200 Hz | −35 dB | −39 dB |
    | at 1 and 2 kHz (between the cone's own peaks) | −32, −26 dB | −32, −30 dB |
    | Multi-tone, products under the tones, 50 to 300 Hz | 10 to 18 dB | 14 to 16 dB |
    | the same, above 300 Hz | 25 to 30 dB | 31 to 39 dB |
    | Guitar at 60 V peak: what is not linear | about −20 dB | −24 to −28 dB |

    The first three rows come out of the measured curves with nothing fitted; the paper is fitted on the
    fourth. The highs stay cleaner than measured: the peaks of single cone modes (up to −5 dB at 690 Hz) and
    the inductance's change with current are not in it. The other speakers take the same curves over
    millimetres, with their own mass, suspension, force and rated power: nobody publishes theirs.
- **Wood and floor** (`SimCab::add_body`, off by default): four panel notes of the box ring along (130 to
  385 Hz in a 4x12, higher in a smaller box, 60 dB down in 70 ms, half as loud with an open back), and the
  sound comes back once from the floor, dull, later and quieter the higher the speaker and the closer
  the microphone. At **Floor** 10 it is as loud as a hard floor makes it. All estimates: in an IR they can not be told
  from the room. Added before `to_unity`, for both microphones at the first one's distance.
- **Cone and microphone**: the cone is a few hundred small sources, each at its real distance and
  angle from the microphone. Proximity effect, the darker edge, the angle and the comb from the
  box's other speakers come out of that sum.
- **Box**: the driver's resonance and Q rise with the air spring (`sqrt(1 + Vas/Vb)`), as a
  second-order high-pass. A closed box adds its first standing wave, front to back: a narrow dip
  near 595 Hz in a 4x12 with a shoulder on each side, found in all three measured ones. With an open back the rear wave comes round late and upside down.
- **Voice**: bells and a slope per speaker and per microphone, and narrow bells for the raggedness
  of each speaker's cone in breakup (`ripple`). They are one measured cone's: the dips of several cones
  are not at the same notes, so their average has fewer and shallower ones than any real speaker.
  `moving` is the part that changes with the place, up towards the edge where it goes down towards the centre;
  it stops at positions 20 and 70, about as far as the speakers were measured.
- **Phase**: minimum, from the magnitude through the cepstrum, so there is no latency.
- **Level**: unity gain for a guitar amp, as the IR block (`cab::to_unity`). On a DI through four amps the
  simulated cabinets come within 2.5 dB of the measured IRs, and the variants of one within 1.7 dB.

| Number | Where it comes from |
| --- | --- |
| Green 25, Vintage 30, British 75, American 50; the four microphones; the cone's geometry; the box's standing wave | fitted together on 160 measured IRs of four cabinets (`docs/CALIBRATION.md`) |
| Alnico 15 | fitted on two measured cabinets whose microphone places are not written down |
| Silver 50 (Oxford 12T6) | fitted on an open 2x12: four microphones, four places, two cones |
| Cream 65 (G12M-65) | fitted on a 2x12 and a 4x12, one microphone; resonance and power from the datasheet, `qts` held at 1.25 (the 2x12 alone asks for more) |
| Black 200 (EVM12L) | fitted on a closed 2x12 of the later 300 W version, three microphones, and five IRs of the 1980s one; resonance, `vas` and power from the datasheet |
| Shadow 90 (C90) | fitted on a closed 4x12, one microphone; resonance and power from the maker, `vas` estimated |
| Neo 100 (Jensen Tornado Special Edition) | fitted on a closed 1x12, one microphone, checked on two others; resonance, `vas` and power from the datasheet |
| Ripple of the speakers with known microphone places | fitted on one cone each, and how it changes with the place on all of them (`docs/CALIBRATION.md`) |
| Ripple of the Alnico 15 | estimate: as deep as the measured ones, at made-up notes |
| Speaker drive | one measured guitar speaker's curves (Klippel); motors as in "Power supply and speaker", rated powers from the makers; the heating is an estimate |
| Wood and floor | estimates, except the floor's delay and level (geometry) |
| Box volumes, smaller boxes, semi-open back | estimates |

Changes happen off the audio thread (the plugin's background task, the app's window); the
convolver fades from the old cabinet to the new one in 30 ms. Host ids `sim_on`, `sim_box`,
`sim_vol`, `sim_back`, `sim_spk`, `sim_mic`, `sim_dist`, `sim_pos`, `sim_ang`, `sim_mic2`, `sim_dist2`, `sim_pos2`,
`sim_ang2`, `sim_blend`, `sim_drive_on`, `sim_drive`, `sim_body_on`, `sim_wood`, `sim_floor`, `sim_pan`, `sim_pan2` and the filters
`sim_cab_hpf_on`… (`sim2_…` for the second); preset kind `sim_cab`, with menus stored by number.

The five menus have 16 fixed places in the host parameters (`SIM_MENU_SLOTS`), taken or not, so a new
speaker does not move saved automation; it goes at the end of its list. The app saves the controls by name.

Not in it: the pitch-halving of a cone driven hard.

**Validation**: `amp-cli score-cab` measures it against measured IRs (`docs/CALIBRATION.md`, "The
simulated cabinet"). Peaks against the mean level on a DI come within about 1 dB of the measured IRs'. The tail
does not: it is down 30 dB in 7 to 12 ms against 15 to 29, and what is missing covers every band,
as a room's reflections do.

**Listening**: `amp-cli sim-ir cab.wav box=6 back=2 speaker=0 mic=2` writes the impulse response,
`amp-cli render in.wav out.wav --ir cab.wav` plays it.

## NAM captures

The NAM block plays a `.nam` file (a Neural Amp Modeler capture of a real amp or pedal) in the
place of the amp. It is there to compare: play our amp and a capture of the real one, one after
the other, at the same level. Up to two in a chain; the amps stay the product.

- **Network.** `amp-core/src/nam.rs` runs the WaveNet of both generations, A1 (tanh, 16 and 8
  channels) and A2 (leaky ReLU, 3 or 8 channels; a file with several sizes plays the largest).
  Written here from the format's reference
  (NeuralAmpModelerCore, MIT), none of whose code is in the build. On 15 s of DI it
  differs from the reference by -88 dB (A1, whose tanh is approximated) and by -112 dB or less
  (A2). LSTM, ConvNet, gated and conditioned networks are refused with a message.
- **Real time.** A file is read, checked and warmed up on the window's thread and handed over as an
  IR is. A capture takes about 8% of a core at 128 samples (container Xeon, 2.1 GHz), where our
  amps take 14 to 35%. At a sample rate other than the capture's the block resamples, which adds
  about 1 ms.
- **Input level.** The chain's Input gives volts (as for our amps), and the file's
  `input_level_dbu` turns them into the network's full scale. Most files do not declare it: the
  block takes 12 dBu, says so on its panel, and **Input** trims it. A wrong level there changes the
  distortion, not only the volume, so compare feel on files that declare it where possible.
- **Output level.** Loading plays a synthetic guitar of three seconds through the capture and sets
  its level to where our amps are at noon ("Settings per style"). Over 64 amp captures the real DI
  then reads -26.9 LUFS on average against our target of -27, 0.9 dB RMS apart and 4 dB at worst.
  The loudness in the files' metadata was worse (1.8 dB RMS). A pedal's capture (`gear_type`
  `pedal`) comes out as loud as it went in, at the interface's level, so an amp can follow it.
  An amp's capture also follows the window's **Output** (and its Auto), which belongs to the first
  amp: otherwise turning that amp off to hear the capture would change the volume.
- **Files** are in `~/Music/Oxidize Amps/NAM` (`AMP_SIM_NAM_DIR` for another folder), also one
  folder deep. Presets save the name, scenes only the switch and the two gains.
- **Host ids**: `nam_on`, `nam_in`, `nam_out`; the second copy's are `nam2_nam_on` and so on. Grid
  code `n`.

## IRs

No IR is in the repository or in the installers (decided 2026-12-27): the Cab block simulates
the cabinet, and the IR block loads the user's own `.wav` files from `Music/Oxidize Amps/IR`.
The default chain has a Cab block. A project saved with an IR block keeps it and its file name;
if the file is missing the block says so. To listen to a render through an IR,
`amp-cli render … --ir file.wav` convolves it offline (resampled if needed, scaled to unity
gain); `amp-cli sim-ir` writes the simulated Cab as such a file.

## Plugin for Mac

`packaging/macos/install.sh` builds plugin and app on the Mac itself from the code of
`main` (or of a branch with `--branch`, to try a PR before merging).
The first time it installs Rust with rustup; the code stays in
`~/Library/Caches/amp-sim/src`, so later runs only rebuild what changed. To download from
GitHub, git goes through the authenticated GitHub CLI (`gh`) (it was born for a private
repository), without touching git's global configuration. With `--ci` it instead downloads the latest green build of the
macOS workflow; with `--release` it downloads and installs the latest published version,
with `--bundles DIR` it installs the already built plugin and app it finds in `DIR` (what
the release package does, see "Releases and website"). CI checks it with `shellcheck`.

It builds on the Mac because in December 2026 the macOS builds on GitHub Actions had used
up the month's free minutes: on a private repository macOS minutes count ten times, and
paying is not an option. The VST3 built this way is only for the architecture of the Mac
that builds it (not universal) and does not go through the Steinberg validator.

So `.github/workflows/macos.yml` does not run on every PR or merge: it is started by hand
(**Run workflow**) and called by the **Release** workflow. PRs have the Linux CI, which
builds the VST3 too. One job:

1. builds the universal VST3 (Intel and Apple Silicon) with
   `cargo xtask bundle-universal amp-plugin --release --features vst3`;
2. signs it ad hoc (`codesign --sign -`), because Apple Silicon refuses unsigned code;
3. checks it with Steinberg's official validator (VST3 SDK, tag pinned in the workflow,
   cached): 47 tests, all passing on Linux too;
4. uploads it as the `Oxidize-Amps-VST3-macOS` artifact, zipped with `ditto` so as not to
   lose permissions and signature.

Then, in the same job, the app:

1. builds `amp-sim-app` for both processors and joins them with `lipo`;
2. puts it in `Oxidize Amps.app` with `packaging/macos/Info.plist`. It needs
   `NSMicrophoneUsageDescription`: without it, macOS gives the app silence instead of the
   audio interface's input. Ad hoc signature;
3. starts the app for 10 seconds (the runner has no audio interface: the window says so)
   and fails if it exits or panics. Uploads the screenshot (`Oxidize-Amps-App-window`) and
   the zipped app (`Oxidize-Amps-App-macOS`).

Finally `packaging/macos/package-release.sh` assembles the release package,
`Oxidize-Amps-macOS` (see "Releases and website").

## Standalone app

`amp-app` does not use nice-plug's standalone wrapper: that one opens a device only with
exactly the plugin layout's channels, does not let you change interface while running and,
if it fails, silently falls back to a dummy backend. The first tries on a Mac stayed silent
because of that. The app instead has the Audio options in the Settings dialog, like amp simulator apps:

- input and output device (or the system ones), the guitar input among all of the device's,
  the output pair, sample rate and buffer (32–1024); every change (and the **Restart
  audio** button) closes the streams at once and reopens them two seconds later, so
  CoreAudio and USB drivers can settle: changes in a row push the single restart forward.
  Everything is saved in `~/Library/Application Support/Amp Sim/settings.json` with the
  controls;
- each device opens with all its channels (cpal, CoreAudio). The input callback takes the
  guitar's channel and pushes it into a lock-free ring buffer (`rtrb`); the output callback
  reads a block, passes it through `Amp` and `CabStage` and writes it to the chosen pair,
  silence on the others. Output starts when the ring holds one buffer of samples; if it runs
  dry it counts a dropout and restarts, if it grows (two devices with different clocks) it
  skips ahead. Latency: about three buffers;
- input and output peak meters and the audio status (or the error) at the top of the window,
  so you see at once whether signal arrives.

The controls, all six styles and the grid are the plugin's (with the blocks outside the
grid off and the same starting values); the cabinet and the IR folder are the same
(`amp-ir`), and everything is saved in `settings.json`.

**Plugin window**: egui through `nice-plug-egui`, on OpenGL. It redraws continuously
(about 60 fps, through nice-plug-egui's repaint notifier: on macOS baseview drops the repaints
egui requests while drawing), and opens at its natural size every time:
the size is not saved with the project. Each widget is a host
parameter, so automation and the generic view stay aligned. On Linux it does not open on an
X server without a GPU: baseview wants an sRGB configuration that Mesa's software rendering
does not offer. The app's window (eframe) opens there too.

It is not signed with an Apple certificate nor notarized: whoever installs it removes the
quarantine with `xattr`. Steps for the user: `docs/MAC.md`.

## Licences

- **Project**: proprietary, all rights reserved (`LICENSE`; `license = "LicenseRef-Proprietary"`
  in `Cargo.toml`), from 0.3.0. Versions up to 0.3.0-beta.5 were GPLv3 or later, chosen
  because nih-plug's VST3 bindings (`vst3-sys`) were GPLv3; those releases stay GPL. The plugin
  moved to nice-plug (ISC), whose VST3 export uses the `vst3` crate (MIT/Apache, generated from
  Steinberg's SDK, MIT since 3.8), so no dependency is copyleft.
- **Dependencies**: only permissive licences (`deny.toml`, checked by `cargo deny check licenses`
  in CI). Their texts are in `THIRD-PARTY-NOTICES` (cargo-about, `packaging/notices/generate.sh`;
  CI fails if it is out of date), shipped in both packages and inside the bundles.
- **VST3**: the only format shipped, for Mac and Windows (the user's choice: Reaper).
- **CLAP**: stays in the code and the CI, but is not shipped. The plugin passes
  `clap-validator` 0.4.1 except two state tests (`state-invalid-random` and
  `state-reproducibility-*`). They were nih-plug limits: after loading it did not ask the host to re-read the parameters,
  and a corrupt state made it allocate too much memory; not re-checked with nice-plug yet. A Reaper project saved by the plugin does not run into them.
- **AU** (Logic, GarageBand): not supported directly; it can be added with `clap-wrapper`
  later.

## Releases and website

Only numbered versions are published, never every merge to `main`: to try `main` (or a PR)
on the Mac, build it with `packaging/macos/install.sh`, as before.

**Version and notes.** The version is the workspace's in `Cargo.toml` (read by
`packaging/version.sh`); the plugin reports it to the host. `CHANGELOG.md` has a `## X.Y.Z`
section per version, for players, in English; `packaging/release-notes.sh` extracts it. CI
fails if the current version's section is missing, so the version cannot go up without
writing the notes. GitHub releases up to 0.3.0-beta.4 also have an Italian part (`### English`,
`### Italiano`); the website shows only the English one.

**Publishing.** A PR raises `version` and adds the changelog section; after the merge,
**Actions › Release › Run workflow** on `main` (`.github/workflows/release.yml`):

1. checks it is on `main`, that the `vX.Y.Z` tag does not exist and that there are notes;
2. calls `macos.yml` and `windows.yml`, which build, validate with the Steinberg validator
   and try to start the app;
3. creates the `vX.Y.Z` release with the tag, the changelog notes and two files with fixed
   names: `Oxidize-Amps-macOS.zip` and `Oxidize-Amps-Windows.zip`.

Fixed names because the website always downloads from `releases/latest/download/<name>`.

**Pre-releases.** For a test version, put a version with a suffix in `Cargo.toml`
(`0.3.0-beta.1`, `0.3.0-rc.1`), with its `## 0.3.0-beta.1` section in the changelog, and run
Release with the **Pre-release** box. The workflow refuses a suffix without the box and the
box without a suffix. GitHub marks it as a pre-release: `releases/latest`, and so the
website and `install.sh --release`, stay on the latest stable version; the pre-release is
downloaded from the site's releases page. If GitHub's macOS runners do not start (the job stays
queued and gets cancelled), a pre-release can be published with the **Windows only** box: no
Mac build, only the Windows zip and a line in the notes pointing to `install.sh` on main. A
stable version always ships for both systems. For a build without a release, just run the
macOS or Windows workflows by hand on a branch and download the artifacts.

**Packages.** Mac: the `Oxidize Amps` folder with `Oxidize Amps.vst3`, `Oxidize Amps.app`
(universal, ad hoc signature), `install.sh` and `Install Oxidize Amps.command`, which runs
`install.sh --bundles` on the folder: it installs, removes the quarantine and re-signs if
needed. Windows: the `Oxidize Amps` folder with `Oxidize Amps.vst3` (x86_64),
`Oxidize Amps.exe` (no console) and the instructions. Both have `README.txt`, `LICENSE.txt`,
`THIRD-PARTY-NOTICES.txt` and `VERSION`. IRs never go into the packages (licence).

Not signed with certificates (Apple Developer ID, Authenticode): macOS and SmartScreen warn,
and the instructions say how to get past them. They can be added with an Apple developer
account and a Windows certificate.

**Windows.** The app uses WASAPI through cpal (no ASIO); settings in
`%APPDATA%\Amp Sim\settings.json`, IRs in `%USERPROFILE%\Music\Oxidize Amps\IR`. The Linux
CI checks that the app builds for Windows (`x86_64-pc-windows-gnu`); the plugin builds only
in the Windows workflow, because nice-plug's allocation check refuses that target.

**Website.** `site/index.html` is a static page in English, published on Vercel (project
`oxidize-amps`, linked to the repo, folder `site/`, no build) on every push to `main` that touches `site/` (`ignoreCommand` in
`site/vercel.json` skips the build otherwise): https://oxidizeamps.app/. The first address, `oxidize-amps.vercel.app`, redirects there
(`site/vercel.json`). The old GitHub Pages address stays as a redirect:
`.github/workflows/pages.yml` publishes there only pages that lead to the new one. It reads
the latest release's version, date and notes from the GitHub API, so a release does not
require touching it. The screenshot `site/rack.png` comes from the
`amp-ui-egui --example preview` example, with `AMP_UI_GRID='g1;5;io;o0,a0,s0,d0,r0'` and
`WINIT_X11_SCALE_FACTOR=1.45` (under Xvfb `import -window root` is enough), cropped to the
chain (the pointer away from it). `site/guide.html` is the guide for players (how the chain works, the levels, what each
style emulates, in generic terms without brands): it is updated in the same PR as every
change you can see or hear. `site/releases.html` lists every
release with its notes and direct downloads, pre-releases included and marked Beta, read from the same
API when the page opens: nobody has to go to GitHub, and publishing needs no change here. `site/media.html`
lists published videos and demos, newest first, as links: an embedded player would set cookies before
consent. The pages share `style.css`, and the home and the releases page share `releases.js`.
For search engines: titles and texts target "free guitar amp sim" and its long-tail variants;
`site/sitemap.xml` lists the indexable pages (add new ones); `site/og.png` is the link preview.
`stats.html` stays out with its `noindex` tag, not in `robots.txt`, which would hide the tag.
The site's address is written in the pages' heads, the sitemap, `robots.txt` and
`vercel.json`: a new domain changes them all.

**Update notice.** The window (`amp-ir/src/update.rs`, polled by the settings dialog) asks
`https://oxidizeamps.app/releases.json` at most once a day; it only says that a version is out, and
installing stays with the player. The address is a redirect in `site/vercel.json` to the GitHub
releases API: installed versions cannot be changed, so if the repository moves or closes, only the
redirect changes (the answer needs `tag_name`, `prerelease`, `html_url` and `body`). The system's
`curl` runs as a child process: a thread of ours could outlive the plugin's unloading and crash the
host, and an HTTP crate would bring TLS into the build. The answer, the time and the two choices (check
at all, include pre-releases; on and off by default) are in `Music/Oxidize Amps/updates.json`, shared
by the plugin and the app. **Download** opens the site's releases page. The dot on
the gear is white; red and amber stay for the audio and win over it.

## Plan

1. ✅ Workspace, `Amp`/`Controls` interface, CLI, plugin, CI; VST3 for Mac.
2. ✅ Oversampling (4×, minimum-latency filters) and IR convolution in the CLI.
3. ✅ Triode stage with grid current and bias shift, validated with ngspice; real DIs and a
   synthetic guitar for listening.
4. ✅ FMV tone stack (Fender and Marshall values) and Top Boost, with the shared controls'
   mapping.
5. ✅ Cathode follower and preamp chain for the three archetypes.
6. ✅ Phase inverter, push-pull power amp, feedback and presence.
7. ✅ Power supply with sag and speaker load; robust, bounded solver for real time; levels
   set at noon and the Input parameter.
8. Calibration of the three archetypes by ear (everything at noon = typical) and
   measurement of the CPU cost.
9. ✅ Plugin GUI (egui): styles and one slider per control.
10. ✅ Standalone app for Mac (`amp-sim-app`, `Oxidize Amps.app` from the CI), with its own
    audio settings panel.
11. ✅ Cabinet in the plugin and the app: IR chosen from a folder, zero-latency convolution;
    choice of the interface's input (Input 1 or 2).
12. ✅ Plugin rack: 5 slots (pedal, amp as a head, cabinet), chain view and zoom onto the
    module, schematic faces with the original panels' controls; interface as data in
    `amp-ui`, drawing in `amp-ui-egui`.
13. ✅ The same rack window in the standalone app (with all six styles and the rack saved in
    `settings.json`).
14. Volume I and II of the British Crunch.
