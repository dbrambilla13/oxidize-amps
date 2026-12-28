# References for the models

External sources used to check and improve the engine, with the values we took from them.
Local copies (PDFs, pages, third-party code) live in `research/`, which is excluded from git:
their licences do not allow redistribution. This file keeps the links and the numbers.

## 12AX7 (ECC83) triode

| Source | What it gives |
| --- | --- |
| Koren, [normankoren.com](https://www.normankoren.com/Audio/Tubemodspice_article.html) | The plate model we use: mu 100, ex 1.4, kg1 1060, kp 600, kvb 300 |
| Giampiccolo et al., DAFx23 (`research/papers/g23.pdf`, from re.public.polimi.it) | Confirms the Koren parameters; table of the Cardarilli model |
| Macak, thesis (`research/papers/ccrma1.pdf`, from ccrma.stanford.edu) | Koren, Dempwolf and Cohen equations; Jiles-Atherton and Frohlich transformer |
| AudioTK `DempwolfTriodeFunction` (`research/code/atk.h`) | Three measured Dempwolf sets, below |
| LiveSPICE `Tubes.xml` ([github](https://github.com/dsharlet/LiveSPICE)) | Koren and Dempwolf for 12AX7, 12AT7, 12AU7, 12AY7; Koren for the pentodes |
| Yeh, thesis and TASLP 2010 ([ccrma](https://ccrma.stanford.edu/~dtyeh/papers/)) | K method, stage models, clipping analysis |

Dempwolf (`Ik = G·(ln(1+e^(C(Vpk/mu+Vgk)))/C)^gamma`, `Ig = Gg·(ln(1+e^(Cg·Vgk))/Cg)^xi + Ig0`):

| Set | G | mu | gamma | C | Gg | xi | Cg | Ig0 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 1.371e-3 | 83.9 | 1.349 | 4.56 | 3.263e-4 | 1.156 | 11.99 | 3.917e-8 |
| 2 | 2.242e-3 | 103.2 | 1.26 | 3.40 | 6.177e-4 | 1.314 | 9.901 | 8.025e-8 |
| 3 | 2.173e-3 | 100.2 | 1.28 | 3.19 | 5.911e-4 | 1.358 | 11.76 | 4.527e-8 |

Checks done:

- Our grid current (gg 6.06e-4, cg 13.9, xi 1.354) matches sets 2 and 3: 0.24 mA at +0.5 V and 0.61 mA at +1 V.
- Koren underestimates the current at low Vpk with Vgk ≈ 0 (0.27 mA against 0.58 mA at 25 V). Koren cutoff −4.4 V against −3.8…−4.0 V measured.
- Dempwolf plate (set 3) in the chain: the 5150 stays the same, the JCM800 gets worse (distance 25.8 → 50.5). Discarded.
- Cardarilli in the chain: no improvement (5150 10.8 → 11.3).

Valve Wizard, *Designing Valve Preamps*, ch. 1 ([valvewizard.co.uk](https://valvewizard.co.uk/gainstage.html), `research/papers/vw_Common_Gain_Stage.pdf`):

- Grid current starts around Vgk = −1 V. The datasheet gives −0.9 V for 0.3 µA.
- Cutoff comes beyond the theoretical −4 V and softly ("island effect").
- The DC shift with clipping changes sign with the side that clips. In cutoff clipping the cathode rises (−2.5 → 2.8 V). In grid-current clipping it falls (1.0 → 0.9 V).
- The hardness of grid clipping grows with the resistance in series with the grid: the previous plate's output, the volume divider, the grid stopper.

Ampbooks, calculators ([ampbooks.com classic circuits](https://www.ampbooks.com/mobile/classic-circuits/)), checked on our `TriodeStage`:

| Stage | Ampbooks | Ours |
| --- | --- | --- |
| 12AX7, 100k, bypassed cathode: gain | 36 dB | 36.3 dB |
| Output impedance | 38 kΩ | — |
| 275 V, 100k, 820 Ω: bias and plate | −1.0 V, 152 V | −0.93 V, 161 V |
| DC cathode follower (JMP50): output impedance | 615 Ω | — |
| JMP50 LTP, tail 10k+5k, plates 82k/100k: gain | 28 dB | — |
| Cathode bypass on the JMP50's first stage | almost 7 dB of bass cut | — |

Valve Wizard, DC cathode follower ([dccf](https://valvewizard.co.uk/dccf.html)): at rest the grid draws current continuously, about 0.4 mA (up to 0.8 mA in some variants). This current compresses the stage driving it.

## Power pentodes

The 6L6GC and EL84 are fitted to the curves of their datasheets (`DESIGN.md`, "Power amp"), all on
drtube.com: [JJ 6L6GC](https://www.drtube.com/datasheets/6l6gc-jj2003.pdf),
[JJ EL84](https://www.drtube.com/datasheets/el84-jj2003.pdf), [Philips EL84, 1969](https://www.drtube.com/datasheets/el84-philips1969.pdf),
[Tung-Sol 5881, 1962](https://www.drtube.com/datasheets/5881-tungsol1962.pdf) and
[Svetlana SV6L6GC](https://www.drtube.com/datasheets/6l6gc-sed1996.pdf).

Koren, from LiveSPICE `Tubes.xml`, compared with what we used until December 2026:

| Tube | mu | ex | kg1 | kp | kvb | Note |
| --- | --- | --- | --- | --- | --- | --- |
| 6L6GC (ours before, original Koren) | 8.7 | 1.35 | 1460 | 48 | 12 | |
| 6L6GC-JJ | 13.94 | 1.063 | 320.2 | 33.2 | 29.6 | |
| EL84 (ours before) | 19.0 | 1.35 | 600 | 200 | 30 | |
| EL84-JJ | 19.56 | 1.35 | 593 | 131.34 | 17.5 | |
| EL34-JJ | 11.55 | 1.35 | 650.2 | 51.85 | 25.4 | we use Ayumi |
| 6V6GTA | 10.7 | 1.31 | 1672 | 41.16 | 12.7 | |
| 6550 | 7.9 | 1.35 | 890 | 60 | 24 | |
| KT88-JJ | 12.43 | 1.218 | 315.7 | 26.72 | 36.1 | |

Ampbooks (JMP50): beam tetrodes (6L6) have a sharper knee than pentodes (EL34). With the speaker's reactive load the load line becomes an ellipse. The falling branch passes through the region below the knee, where the two tubes differ most. There the screen current rises a lot.

## Phase inverter and power amp

- Valve Wizard, AC LTP ([acltp](https://valvewizard.co.uk/acltp.html)): gain ≈ 30, that is 15 per plate. The inverting output is about 6% higher, unless its plate resistor is reduced.
- [Aiken, LTP with the load line](https://aikenamps.com/index.php/designing-long-tail-pairs-the-load-line-approach): blocking distortion with large coupling capacitors. About 22 nF as a practical ceiling.
- Valve Wizard, [push-pull](https://valvewizard.co.uk/pp.html), [bias](https://valvewizard.co.uk/bias.html), [screens and pentodes](https://valvewizard.co.uk/pentode.html), [power supply](https://valvewizard.co.uk/psu.html), [smoothing](https://valvewizard.co.uk/smoothing.html), [grid stopper](https://valvewizard.co.uk/gridstopper.html).
- Valve Wizard, *More Phase Inverters* (`research/papers/vw_More_Phase_Inverters.pdf`).

## Amplifier circuits

Ampbooks pages saved in `research/pages/`:

- JMP50 1987
- AC30
- AC15
- Soldano SLO
- Peavey
- Vibroverb
- Bassman 5F6-A and its tone stack
- JCM800 2204 power amp
- Hiwatt inverter
- Ripple in class AB

2203 schematics from [thetubestore.com](https://www.thetubestore.com/marshall-schematics) (not downloaded yet).

## Pedals

- TS808: [ElectroSmash](https://electrosmash.com/posts/tube-screamer-analysis/), `research/pages/es_tube-screamer-analysis.txt`.
- Klon: [Coda Effects](https://www.coda-effects.com/p/klon-centaur-circuit-analysis.html), `research/pages/coda_klon.txt`. Linear MNA analysis on [tiburonboy.github.io](https://tiburonboy.github.io/Symbolic-Modified-Nodal-Analysis-using-Python/).

## Speakers and rectifiers

- Jensen C12N, official sheet (8 Ω): Re 6.05 Ω, fs 113 Hz, Qms 7.52. Qts 1.02 according to the databases.
- For Celestion we found no published Thiele-Small parameters. loudspeakerdatabase.com refuses automated clients.
- 5U4: about 50 V drop at 250 mA, more series resistance than the GZ34 ([diyaudio](https://diyaudio.com/community/threads/gz34-vs-5u4-vs-diodes.414280)). The GZ34 is the stiffest of the tube rectifiers.

## Real amp datasets (DI + output)

| Dataset | What is there | Licence | Notes |
| --- | --- | --- | --- |
| Marshall JVM410H, OD1 channel (Miklánek, Wright, Välimäki, Schimmel, DAFx 2023), [Zenodo 7970723](https://zenodo.org/record/7970723) | guitar and bass DIs with gain, bass, mid, treble and master varied | CC BY 4.0 | 4.4 GB; the only one with varied knobs |
| Liège (Schmitz and Embrechts, AES 2018/2019), in the [ToneTwist AFx](https://github.com/mcomunita/tonetwist-afx-dataset) collection | Mesa Mark V Clean and Extreme, Mesa 5:50 Crunch, Engl Retro Tube 50 Drive, Blackstar HT5 Metal; on Zenodo only Gain 5 (the original has Gain 1–10) | CC BY-NC 4.0 | ~45 MB each, 44.1 kHz float, ~2.5 min of DI; direct output without cabinet, aligned to 1–3 samples; the other knobs are not documented |
| In the same collection: Blackstar HT-1, Fender Blues Jr, Mesa Mark V Crunch, Mesa 5:50 Clean and Burn, Ibanez TSA15 | as above | various | not downloaded yet |

Discarded: Amp-Space / rockingface (closed, small), GOAT (NAM profiles), EGDB (BIAS FX
plugin), Neural DSP's Matchless DC-30 (not published), papers using only plugins. The DAFx
2023 Peavey 6505 (reamped through a load box) does not appear to be published.

## Other methods studied

- **NAM captures** as a realistic reference for the `score` loop (CALIBRATION.md, point 5):
  downloaded from TONE3000, preferably "calibrated" and with the knobs written down.
- **Fractal**: a generic parametric model fitted to real amps (MIMIC: test tones, noise,
  measured pot curves). The gaps found for us are in DBR-235 (speaker thermal compression)
  and DBR-236 (suppressor diodes and the output tubes' knee), plus measured tapers and the
  resonance of the screen grid filters.
- **Daniele's AX8**: only to check the knob response, not as truth (it is a simulation).
- **A real amp recorded by us** (Koch Twintone, Marshall 1987): DI and `probe.wav` reamped,
  a 1 kHz tone for the level, photos of the knobs, 4–5 settings, output on a load without
  cabinet emulation.

## Still to look for

- Papers on ADAA and anti-aliasing (hsu-hh.de DAFx2019, polimi DAFx2020).
- Holters and Zölzer, Jiles-Atherton (DAFx16).
- DDSP guitar amp (arXiv 2408.11405).
- Cohen and Hélie (HAL hal-00811215).
- Measured impedance curves of 1x12 and 4x12 cabinets.

## Plan of tests and improvements, by priority

1. **DBR-202: source impedance at the grid.** It concerns every amp. The quick test improves the 5150, JCM800 and TW and moves the asymmetry towards the NAMs.
2. **DBR-203: calibration tests** against the Ampbooks and Valve Wizard values. Includes checking the cathode follower's grid current.
3. **DBR-204: 6L6GC and EL84.** Done: fitted to the datasheets' curves instead of Koren's JJ sets.
4. **DBR-193: Clean, Chime and Lead fitted to the NAMs.** The fits are under way: 27.7 → 15.9, 49.5 → 15.7 and 32.8 → 11.5.
5. **DBR-177: soft cutoff** (island effect). Koren cuts at −4.4 V, real data go beyond −4 V with a rounded knee.
6. **DBR-198, DBR-305: inverter with memory.** Done: both grids' capacitors and the load of the power tubes (`DESIGN.md`, "Power amp"). After Macak and Schimmel (DAFx-11; EURASIP 2011, doi 10.1155/2011/629309), who keep the next stage as a block's load, and Aiken, *The Long Tail Pair*, on the second grid's capacitor.
7. **DBR-196, DBR-305: speaker load.** Done: a curve per speaker, box and back from Thiele-Small parameters and measurements (`DESIGN.md`, "Power supply and speaker").
8. **DBR-205: sag by rectifier type.**
9. **DBR-180: anti-aliasing / ADAA**, once we have the papers.
10. **DBR-178: the preamp's RC supply.**
