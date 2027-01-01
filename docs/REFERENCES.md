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

## Effects

Searched in December 2026 for the effects map. Read in full or in part unless marked "not read"; the numbers are the
sources', not measured by us. Where the engine differs, the map and DBR-296's sub-issues say so.

### Drives, boosts and fuzzes

| Source | What it gives |
| --- | --- |
| Yeh, Abel, Smith, [DAFx-07](https://ccrma.stanford.edu/~dtyeh/papers/yeh07_dafx_distortion.pdf) | TS and DS-1 stage by stage. TS: 4.7k + 47 nF to ground, 51 pF, 51k + 500k Drive; the tone stage is second order (1k, 220 Ω, 20k pot, 10k, 0.22 µF twice). DS-1: transistor stage of 36 dB (3 and 600 Hz), op-amp with a 100k pot and 250 pF, 2.2k + 10 nF clipper, tone mix of a 320 Hz low-pass and a 1.16 kHz high-pass. The real pedals give even harmonics the models lack |
| Yeh, [thesis](https://ccrma.stanford.edu/~dtyeh/papers/DavidYehThesissinglesided.pdf) and [clipper ODE](https://ccrma.stanford.edu/~dtyeh/papers/yeh07_dafx_clipode.pdf) | Which solver and oversampling a diode clipper needs |
| ElectroSmash, [TS](https://electrosmash.com/posts/tube-screamer-analysis/), [Klon](https://electrosmash.com/posts/klon-centaur-analysis), [DS-1](https://electrosmash.com/boss-ds1-analysis) | TS: 723 Hz low-pass, active tone at about 3.2 kHz, 100k audio volume, 446k in and 1.2k out. Klon: 40 dB at 1 kHz, 1N34A after the op-amp, treble shelf from 408 Hz, −8 to +18 dB, 27 V supply |
| Chowdhury, [Klon Centaur](https://arxiv.org/abs/2009.02833) ([code](https://github.com/jatinchowdhury18/KlonCentaur)) | Nodal and wave digital circuit against recurrent networks; network error (ESR) 0.5 to 1.7 % |
| Electric Druid, [Tube Screamer family](https://electricdruid.net/?p=66938) | OD-1, SD-1 and TS808: 1.56 kHz against 5.6 kHz roll-off in the feedback |
| Holmes, Holters, van Walstijn, [DAFx-17](https://dafx.de/paper-archive/details/WArE-_jX9kqCS3vD56Vyxg); Holmes, [thesis](https://bholmesqub.github.io/DAFx19/thesis.pdf) | Germanium transistors measured and modelled, for the Fuzz Face and the Rangemaster |
| [DAFx23, paper 60](https://dafx.de/paper-archive/2023/DAFx23_paper_60.pdf) | Transistor stages as wave digital filters, Big Muff |
| [diystompboxes on the RAT](https://www.diystompboxes.com/smfforum/index.php?topic=127757.0) | The LM308's slew rate is part of the sound |
| Fractal, [Blocks Guide](https://www.fractalaudio.com/downloads/manuals/fas-guides/Fractal-Audio-Blocks-Guide.pdf) | What a competitor models: clip type, diodes per side, bias, slew rate, dry level |

### Compressors

- ElectroSmash, [Dyna Comp](https://www.electrosmash.com/mxr-dyna-comp-analysis): between the OTA's inputs the gain rises about 1 dB at 300 Hz
  and 4 dB at 10 kHz; 1 nF at the OTA's output; output high-pass from 52 to 310 Hz with the knob. Not in our model.
- [DAFx-11, paper 22](https://www.dafx.de/paper-archive/2011/Papers/22_e.pdf): the same family of circuits, modelled.

### Bucket brigades: chorus, flanger, analog delay

| Source | What it gives |
| --- | --- |
| Raffel, Smith, [DAFx-10](https://www.dafx.de/paper-archive/2010/DAFx10/RaffelSmith_DAFx10_P42.pdf) | About 1 % distortion per 1024 stages, a cubic curve with even harmonics; NE570 compander 2:1 with 10k · 0.22–1 µF; −60 dB of noise; 4 to 6 dB lost at half the clock; filters at a third to a half of it |
| Holters, Parker, [DAFx-18](https://www.dafx.de/paper-archive/2018/papers/DAFx2018_paper_12.pdf) | The method our Analog delay uses |
| ElectroSmash, [CE-2](https://www.electrosmash.com/boss-ce-2-analysis) | Third-order low-passes at 6.6 and 6.9 kHz; +15 dB pre-emphasis above 2.34 kHz, undone after the chip; triangle up to about 3.5 Hz |
| [Gradient-based optimisation of modulation effects](https://arxiv.org/html/2601.04867) | BF-2, SV-1 and Small Stone learnt from recordings: error −16 dB without feedback, −6 dB with; BF-2 delay 1 to 13 ms, cycle 0.1 to 16 s |
| [LFO extraction](https://arxiv.org/pdf/2305.13262) | Real LFOs of a Phase 45, a CE-3 and a Mistress clone: rounded triangles |
| [Electric Mistress measurements](http://www.metzgerralf.de/elekt/stomp/mistress/measure.shtml), [DAFx-16, paper 59](http://dafx16.vutbr.cz/dafxpapers/14-DAFx-16_paper_59-PN.pdf), [DAFx23, paper 63](https://dafx.de/paper-archive/2023/DAFx23_paper_63.pdf) | Flangers; the first was not read this time (the host refuses us) |
| Aion FX, [Deluxe Memory Man](https://aionfx.com/app/files/docs/amethyst_documentation.pdf) | Two MN3005, compander, a preamp that overdrives, 30 to 550 ms with chorus or vibrato |

### Phaser, vibe, tremolo, rotary

| Source | What it gives |
| --- | --- |
| Eichas et al., [DAFx-14](https://dafx14.fau.de/papers/dafx14_felix_eichas_physical_modeling_of_the_.pdf); Giampiccolo et al., [DAFx24](https://www.dafx.de/paper-archive/2024/papers/DAFx24_paper_13.pdf) ([code](https://github.com/polimi-ispl/mxrphase90)) | The Phase 90's circuit: FET distortion, a bent triangle that falls more slowly than it rises, feedback into the second stage and none on the 1974 one. 1.6 dB from SPICE at 0.5 % of a CPU |
| [Differentiable phaser](https://arxiv.org/pdf/2306.01332), Kiiski et al., [DAFx-16](http://research.spa.aalto.fi/publications/papers/dafx16-phaser/) | A Small Stone from recordings: error 1.5 %, 10 % with feedback |
| Darabundit et al., [DAFx-19](https://ccrma.stanford.edu/~champ/files/DAFx2019_paper_31.pdf) | The Uni-Vibe with 640 measured photocell curves: least and most 12.7k–2.79M, 6.86k–2.59M, 7.69k–3.32M, 6.22k–4.16M; each stage's follower saturates |
| Smith et al., [DAFx-02](https://ccrma.stanford.edu/~jos/doppler/dafx02.pdf); Pekonen et al., [DAFx-11](https://research.spa.aalto.fi/publications/papers/dafx11-hammond/Pekonen2011DAFx.pdf) | Leslie: horn filters measured by angle, early reflections, two microphones; fourth-order split at 800 Hz |
| Fractal, [Rotary block](https://wiki.fractalaudio.com/wiki/index.php?title=Rotary_block) | Horn 50 and 400 rpm, drum 40 and 340, drum ramp 5 to 8 s; drive, microphone distance and spread |
| [Types of tremolo](https://cusackmusic.com/blog/types-of-tremolo/), [Valve Wizard](http://www.valvewizard.co.uk/trempcb.html) | Optical, bias and harmonic: three circuits, three shapes |

### Tape

- Chowdhury, [DAFx-19](https://ccrma.stanford.edu/~jatin/420/tape/TapeModel_DAFx.pdf): Jiles-Atherton hysteresis at 16x, losses by gap, spacing and
  thickness, wow and flutter from a recorded pulse train (Sony TC-260). [Neural tape](https://arxiv.org/abs/2305.16862): the same from an Akai 4000D.
- Downing, Terjesen, [RE-201](https://hajim.rochester.edu/ece/sites/zduan/teaching/ece472/projects/2016/Downing_Terjesen_paper.pdf): the motor's time constant is 1.89 s one way and 1.07 s the other (ours 0.6 s); tone split at 750 Hz.
- Arnardottir, Abel, Smith, [Echoplex](https://aes.org/publications/elibrary/elibrary-page/?id=14800) (AES 2008): abstract only.

### Reverb

| Source | What it gives |
| --- | --- |
| Välimäki, Parker, Abel, JAES 2010 ([abstract](https://aes2.org/publications/elibrary-page/?id=15511)) | The spring model we use |
| Parker, Bilbao, [physical perspective](https://www.pure.ed.ac.uk/ws/portalfiles/portal/12456049/Spring_Reverbation_A_Physical_Perspective.pdf); [real-time FDTD](https://www.acoustics.ed.ac.uk/wp-content/uploads/2025/06/Real-time-FDTD-Spring-Reverberation-Simulation-OF-2024.pdf); [DAFx24, paper 77](https://dafx.de/paper-archive/2024/papers/DAFx24_paper_77.pdf) | The spring as a physical system: about 1.4 % of a core for a 2.5 m one |
| [Spring tanks compared](https://www.amplifiedparts.com/tech_corner/spring_reverb_tanks_explained_and_compared) | 33, 37 and 41 ms springs; two in a type 4, three in a type 9; a long decay lasts 2.75 to 4 s |
| [EMT 140 thesis](https://vbn.aau.dk/ws/files/517547034/Master_Thesis_Russo.pdf), [SMC-17](http://smc2017.aalto.fi/media/materials/proceedings/SMC17_p314.pdf), [Valhalla](https://valhalladsp.com/2015/11/08/the-physics-and-psychophysics-of-plates/) | 2 × 1 m of 0.5 mm steel, over 20 000 resonances; highs arrive first, lows about 30 ms later |
| [Colourless FDN](http://research.spa.aalto.fi/publications/papers/dafx23-colorless-fdn/), [list of methods](https://github.com/gdalsanto/delay-network-reverbs) | How to choose lines and matrices so that a small network does not ring |
| Abel, Huang, [echo density](https://aes.org/publications/elibrary-page/?id=13819) | The measure of how fast a reverb becomes smooth |

### Equalizers and pitch

- Vicanek, [matched biquads](https://www.vicanek.de/articles/BiquadFits.pdf) and [shelves](https://www.vicanek.de/articles/2poleShelvingFits.pdf): bands that keep their analogue curve up to half the sample rate.
- Holters, Zölzer, [wah](https://dafx.de/paper-archive/details/hR2kI9NQ8b1kjRgzxNk0pw) (DAFx-11): the Cry Baby's circuit, with its pot moving.
- Eventide on [splicing](https://www.eventideaudio.com/?p=113346): the H949 method our Detune uses.

### Recordings of real effects

| Dataset | What is there | Licence |
| --- | --- | --- |
| [ToneTwist AFx](https://github.com/mcomunita/tonetwist-afx-dataset) ([paper](https://arxiv.org/abs/2502.14405)) | DI and output of tens of units: TS9, Big Muff, a RAT-like and a Klon-like drive, Dyna-style and optical compressors, tremolo, chorus. Dry signal: Zenodo 10901426 | CC BY-NC 4.0: for our measurements, never in the repository |
| [EGFxSet](https://egfxset.github.io) ([Zenodo](https://zenodo.org/record/7044411)) | Single notes through a TS9, BD-2, RAT2, chorus, flanger, Phase 45, two tape echoes, spring, plate and hall, each at one setting | see the record |

### Which pedals a rig is expected to have

[JHS's 25](https://jhspedals.info/blogs/feedback/the-top-25-pedals-ever), [Guitar Player's 50](https://www.guitarplayer.com/gear/the-top-50-stompboxes-of-all-time50-years-of-foot-stompin-tone), and what competitors ship: Fractal's guide above,
[Quad Cortex](https://neuraldsp.com/device-list), [Helix](https://line6.com/helix-models/).

## Speakers and rectifiers

- Jensen C12N, official sheet (8 Ω): Re 6.05 Ω, fs 113 Hz, Qms 7.52. Qts 1.02 according to the databases.
- For Celestion we found no published Thiele-Small parameters. loudspeakerdatabase.com refuses automated clients.
- 5U4-GB: [RCA HB-3](http://bunkerofdoom.com/tube/man/hb3/Receiving_Tubes_Part_1/5U4-GB.PDF), 50 V a plate at 275 mA. 5AR4 / GZ34: 17 V at 225 mA, with Sylvania's typical operation ([jt30.com](https://www.jt30.com/usenet-articles/tubes/5ar4-data.html)).
- Drawings with the supply: [Twin Reverb AB763](https://el34world.com/charts/Schematics/files/Fender/Fender_twin_reverb_ab763.pdf), [AC30 power amp](https://el34world.com/charts/Schematics/files/Vox/Vox_ac30_poweramp.pdf), and its 280 V winding ([Hoffman forum](https://el34world.com/Forum/index.php?topic=19911.0)).
- 5U4 against GZ34: more series resistance ([diyaudio](https://diyaudio.com/community/threads/gz34-vs-5u4-vs-diodes.414280)). The GZ34 is the stiffest of the tube rectifiers.

- Output transformers: Hammond's data sheets of the 1750 and 1760 replacements ([1750U](https://www.hammfg.com/files/parts/pdf/1750U.pdf), [1750N](https://www.hammfg.com/files/parts/pdf/1750N.pdf), [1750P](https://www.hammfg.com/files/parts/pdf/1750P.pdf), [1750V](https://www.hammfg.com/files/parts/pdf/1750V.pdf), [1760W](https://www.hammfg.com/files/parts/pdf/1760W.pdf)): inductance at 1 kHz, leakage, winding resistances.
- How much the primary inductance grows with level: forty output transformers at 650 V peak to peak and 50 Hz against an LCR meter, 5 to 10 times ([Music Electronics Forum](https://music-electronics-forum.com/forum/amplification/guitar-amps/theory-design/47778-characteristics-of-guitar-amplifier-output-transformers-and-criteria-for-design)). Capacitance: Zollner, Physics of the Electric Guitar 10.5.7, output impedance of a JTM45 (about 1 nF plate to plate) and an AC30 (about 0.63 nF).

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
8. **DBR-205: sag by rectifier type.** Done: the datasheets' curves (`DESIGN.md`, "Power supply and speaker").
9. **DBR-180: anti-aliasing / ADAA**, once we have the papers.
10. **DBR-178: the preamp's RC supply.** Done, on every amp.
