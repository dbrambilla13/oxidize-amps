# Changelog

Each published version has a section here, `## X.Y.Z`, equal to the version in `Cargo.toml`:
the **Release** workflow copies it into the release notes and refuses to run without it. Write
it for players, in English.

## 0.5.0

Three new amps, second channels on seven, a cabinet you build yourself, NAM captures, stereo, and a new
way to edit the chain. Everything since 0.4.0 is here, the 0.5.0 test versions included.

**If you update from 0.4.0**

- **Every amp sounds and feels a little different**: the circuits are closer to the originals. The Lead 6160 is
  rebuilt and changes the most. Listen to your saved sounds again.
- **Saved sounds with an IR are quieter, by 5 to 13 dB**, because an IR no longer raises the volume. Raise
  **Output**, or press its **Auto**.
- **No IRs are supplied any more**: a new chain starts with the simulated **Cab**. The IRs already in your folder
  keep working, and so do your own.
- **Mix of delay and reverb** is now the effect's share: 50% is as loud as your dry sound, the old maximum, and
  100% is the effect alone. Saved sounds are converted, but **automation of Mix in your DAW has to be drawn again**.
- **Input starts at 0 dB** instead of +12. Plug into your interface's instrument (Hi-Z) input and turn its gain up
  until your hardest strums almost clip; **Auto** refines it from there. It now goes from -24 to +24 dB. Saved
  projects keep their own Input, but **automation of Input in your DAW has to be drawn again**.
- **Input, Output and their Auto now work with no amp in the chain too.** Projects like that play as before; a preset
  with no amp now follows your Input and its own Output.
- **Output protection** starts on in saved projects too. If your mix goes over 0 dBFS on purpose, turn it
  off in the plugin's **Settings**.

**If you used a 0.5.0 test version**

- **Projects with the Cab block change a little, mostly in the lows**: each cabinet now loads the amp in its own way.
  The speaker **Neo 50** is now **Neo 100**, measured on a real one, and **Cream 65** is corrected.

**Amps**

- **Landmark 2C+**: the liquid leads and tight, scooped rhythms of a compact Californian head of the mid-1980s, with
  its own five-band equalizer on the panel.
- **Double Recto**: the thick, dark, saturated rhythms of a big Californian head of the early 1990s, with
  Modern or Vintage, and Diodes or Tubes.
- **Euphoria 101**: a three-channel boutique head of the 1990s, from glassy clean to singing leads. Start with
  **Boost** on if you want gain at noon.
- **Second channels** on Top Boost 30, Plexi 59, Lead 6160, Solo 100, Little Box, Landmark 2C+ and Double Recto, from
  the switch next to the name. Scenes and automation can change channel, and delay and reverb tails ring on.
- **Closer circuits**: power tubes, phase inverters and gain knobs follow the originals' drawings and data
  sheets, and the Top Boost has its own tone controls. All amps still play equally loud at noon.
- **Lighter on the CPU**: the amps take about half of what they took in 0.4.0. **Oversampling** in **Settings** goes
  from 96 to 384 kHz, with a **Hybrid** that spends it only where it is needed.

**Cabinets and captures**

- **Cab**: a simulated cabinet, with no file to load. Choose the box, its back, one of ten speakers and one or two
  microphones, and drag them where you want. In stereo, each microphone has its own **pan**.
- **The cabinet loads the amp**: speaker, box and back change how the power amp's lows and highs respond, as with a
  real one.
- **NAM**: plays Neural Amp Modeler captures (`.nam` files) in place of the amp, from `Music/Oxidize Amps/NAM`.

**Chain and effects**

- **A + where you need it**: move the pointer near a wire, rest on the + and the chain opens a place. Blocks slide
  to make room and close the gap when they leave. Drag a branch's ends to change where it starts and comes back.
- **Stereo**: delay, modulation, reverb, EQ, cab and IR can be mono or stereo. The new **Split** block sends the signal
  to two paths, left and right or lows and highs. Every path has its own volume and pan.
- **Mix up to the effect alone** on delay and reverb, for a dry amp in the centre and effects at the sides.
  Chorus, flanger and phaser have a **Mix** too.
- **5-Band EQ**: the Landmark's sliders as a pedal.

**Window**

- **A new look and logo**: faders that show their range, icons for metronome, tuner, settings and save, and
  controls all of one height. **Speaker load** is now in **Settings**. The amps' switches are rockers.
- **New** on an empty preset slot starts from a chain with only In and Out.
- **Metronome**: a wind-up one, from 30 to 300 bpm. Slide its weight, type the tempo or tap it.
- **New versions**: once a day the app and the plugin check whether one is out. A white dot on the gear tells you, and
  **Settings** has what is new and a **Download** button. Nothing installs by itself, and you can turn it off.
- **Output protection**: the output stays just under 0 dBFS and sudden jumps in volume come up gently. **LIMIT**
  lights when it works.

## 0.5.0-beta.2

- **Stereo in the chain**: delay, modulation, reverb, EQ, cab and IR blocks can be mono or stereo, with
  left and right ports you can disconnect one by one, and a new **Split** block sends one side along the
  main row and the other down a branch. A chain with nothing stereo in it costs what it did before.
  The app shows the output's left and right levels.
- **Switches** on the amp panels are now rocker switches, with the names beside them.
- **Lighter amps**: the high-gain amps take about a third less CPU than in the last beta, with the
  same sound.
- **Oversampling** in **Settings**: 96, 192 (as before) or 384 kHz inside. Lower takes about half the
  CPU, higher is cleaner on high notes with a lot of gain. **Hybrid** runs only the parts of each amp
  that need it at 192. You can change it while you play.
- **No IRs are supplied any more.** The Mac installer no longer downloads four cabinet IRs, and a new
  chain starts with the **Cab** block (the simulated cabinet) instead of the IR block. The IR block
  stays for your own `.wav` files in `Music/Oxidize Amps/IR`. Saved projects and presets keep their
  blocks, and IRs already in your folder keep working.
- **Metronome** in the app and the plugin (button at the top right, next to the Tuner): a wind-up
  metronome whose pendulum swings with the click. Slide its weight to set the tempo, from 30 to
  300 bpm, or type it or tap it; 1 to 12 beats per bar with a higher first beat, and its own volume.
- **New amp: Landmark 2C+**, the lead channel of a compact Californian head of the mid-1980s: liquid
  leads and tight, scooped metal rhythms. Two gains in a row (**Volume 1** and **Drive**), tone
  controls before the distortion, and the amp's own five-band **equalizer** after it (80, 240,
  750 Hz, 2.2 and 6.6 kHz) as sliders on the panel.
- **New amp: Double Recto**, the high-gain channel of a big Californian head of the early 1990s:
  thick, dark, saturated rhythms. Two switches: **Modern** or **Vintage** (how tightly the power amp
  holds the speaker) and **Diodes** or **Tubes** (how much it gives way under hard chords).
- **New amp: Euphoria 101**, a three-channel boutique head of the 1990s with four EL34s. **Blue** goes from
  edge of breakup to classic British lead, **Red** adds a tube for singing leads and tight rhythms, and **Clean** is wide
  and glassy, with six knobs of its own. Four switches shape it: **Pre EQ** (bite before the
  distortion), **Structure** (gain and body), **Excursion** (how loosely the power amp holds the speaker)
  and **Boost**. Start with Boost on if you want gain at noon.
- **Double Recto: two channels.** The switch next to the name picks **Red**, the high-gain one, or
  **Orange**, with knobs of its own and two modes: **Vintage**, a thick crunch that goes up to lead, and
  **Clean**. Changing channel or mode while you play does not cut the delay and reverb tails, and
  scenes and host automation can do it.
- **Little Box, Landmark 2C+ and Solo 100: second channels.** The switch next to the name brings in
  the quieter channel of the original. Little Box **Channel 1** goes from clean to classic British
  crunch, with a three-position **Bright**. Landmark 2C+ **Rhythm** is clean and wide, and its Lead
  channel gets **Lead Vol**, to balance the two. Solo 100 **Normal** has **Clean**, which stays clean
  almost all the way up, **Crunch** and **Bright**. Your sounds still open on the channel they had.
- **Lead 6160, Plexi 59 and Top Boost 30: second channels** too. Lead 6160 **Rhythm** has its own **Pre Gain**
  and **Post Gain**, **Clean** or **Crunch** and **Bright**. Plexi 59 **Normal**, with **Volume II**, is the
  dark, round side of the amp. Top Boost 30 **Normal** is one tube straight into the power amp: plain,
  warm and full, with only **Cut** to shape it.
- **Lead 6160** rebuilt from the original's 1992 factory schematic and checked against a capture of a real
  one: a new tone and feel. **Presence** and **Resonance** now follow the original's circuit. Presets
  and projects that use this amp will sound different.
- **5-Band EQ**: the same five sliders as a pedal, with a level, for any amp and any place in the
  chain. Up to two, under **EQ**.
- **NAM**: a new block that plays Neural Amp Modeler captures (`.nam` files, A1 and A2) in the
  place of the amp. Put the files in `Music/Oxidize Amps/NAM`, in folders if you like, and choose
  one on its panel. It comes in at about the same volume as our amps, so you can compare them.
- **Cab**: a new box, **4x12 OS**, the taller American oversize, with slightly deeper lows. With
  **Vintage 30** and a closed back it is the usual partner of the Double Recto.
- **Cab**: two new speakers for Californian combos such as the Landmark 2C+, to try in an open 1x12:
  **Black 200**, big, clean and even, and **Shadow 90**, tighter and more forward in the mids.
- **Chain**: the Cab's box and speaker names are no longer cut off.
- **Output protection**: the output stays just under 0 dBFS, and when a preset or a knob makes the
  sound much louder all at once the volume comes up over a second or two. **LIMIT**, at the top
  right, lights when it is working. Always on in the app; the plugin has a switch in **Settings**.
  It starts on in saved projects too: turn it off if your mix goes over 0 dBFS on purpose.

## 0.5.0-beta.1

Test version: a simulated cabinet, so you can play with no impulse response at all.

- **New Cab block**: a cabinet computed from what you choose, with no file to load. Seven boxes from
  1x8 to 4x12, box volume, closed, semi-open or open back, eight speakers and four microphones. Drag
  the microphone in the pictures to move it from the cone's centre to its edge, or away from it.
- **Two microphones**: the second goes on the speaker next to the first, with its own place, and a
  knob blends the two. They are always in phase.
- **Speaker drive**: the speaker compresses and gets a little dirtier as you push it. On by default,
  with its own switch. **Wood and floor** adds the box's ring and the floor's bounce, off by default.
- The Cab has its own high-pass and low-pass. Up to two in the chain, next to the two IR blocks.
- The block that loads your impulse responses is now called **IR**. Your saved sounds keep it.
- **Saved sounds with an IR are quieter: by 5 to 13 dB, depending on the IR.** An IR used to raise
  the volume; now switching it on or off leaves it about where it was, like the Cab. Raise
  **Output**, or press its **Auto**, in the projects and presets you already have.
- Changing the IR while you play now fades from one to the next.

## 0.4.0

First stable version since 0.3.1. It also carries everything from the 0.4.0 test versions below:
presets and scenes, the new pedals and the right-click menus.

- **Amp panels show only the original's controls.** The grey extras are gone: the Top Boost's
  Mid and Master, the Twin's Presence and Master, the Plexi's Master and the Wreck Express's
  Master. They are held at noon, so a project that had moved one of them sounds different.
- **New amp controls, as on the originals.** **Bright** on the Blackface Twin (on/off) and the Wreck
  Express (three positions); the **Hi** and **Lo** inputs on the Top Boost, Twin, Plexi and
  Lead 6160; and the power amp's low end: **Resonance** on the Lead 6160, **Depth** on the
  Solo 100, **Thump** on the Little Box. All start off, so your sounds do not change.
- **Tuner** in the app and the plugin (button at the top right): it listens to the guitar's input,
  reads one string at a time against the nearest string of the tuning, and mutes the output
  while it is open. Standard, half and whole step down, drop D, drop C or a custom tuning that is remembered, and A4 from 430 to 450 Hz. The output fades out and in, with no click.
- **Cabinet filters**: each cabinet has its own **high-pass** and **low-pass** under its IR, off by
  default. They act before the delay, reverb and modulation, and go off with the cabinet.
- **Out equalizer**: seven bands (100 Hz to 6.4 kHz, ±15 dB) and a Level, off and flat by default,
  before the Out filters. Faders in the Out panel.
- **EQ block**: the same seven-band equalizer as a block of its own, up to two, anywhere in the
  chain (before the amp to shape what hits it, or after).
- **3-Band EQ pedal**: Bass (shelf, 100 Hz), Mid (bell, 800 Hz), Treble (shelf, 4 kHz) and Level,
  ±15 dB around noon; up to two, anywhere in the chain. The seven-band block is now "Graphic EQ".
- **Three compressors**, under **Dynamics** in the block menus, each with its original's
  controls: **Comp 72** (Output, Sensitivity), **Grey Comp** (Sustain, Volume) and **Sustainer 81**
  (Level, Attack, Sustain). They take pedal slots, so a chain still holds four pedals.
- Nothing changes in saved sounds: the Out filters keep their place and their ids, and old presets
  and projects load with the new controls off.

## 0.4.0-beta.3

Test version: seven modulation pedals and four boosters.

- **Seven modulation pedals**, each with the controls of the original it follows: **Chorus**,
  **Flanger**, **Phaser**, **Detune** (your note plus one voice a few cents above and one below),
  **Tremolo**, **Vibe** and **Rotary** (a rotating speaker, in mono, slow or fast). Up to four in
  the chain.
- **Four boosters**, under **Boost** in the block menus: **Clean Lift**, a clean boost of up to
  22 dB; **Range Booster**, a germanium treble booster; **Tape Pre**, a warm
  tape-echo style preamp from +3 to +20 dB; **Mid Booster**, a mid boost whose
  centre you sweep from 440 Hz to 4.8 kHz.
- **Each pedal has its original's controls**. **Gold Horse** and **Red Pre** (Blue Pre until
  now) are pedals of their own, under **Overdrive** in the block menus; Red Pre gains a **Bass** knob. Scream 808
  and Super Drive, which have the same knobs, still share the Overdrive pedal. Swapping a pedal
  for another starts it from its defaults, and a scene no longer turns one pedal into another.
- Saved presets and projects keep their pedal. A host lane that automates the pedal's Type
  moves its steps this once: the list is now sized for future pedals (16 slots), so it will
  not move again. Re-check any such automation.
- **Presets from newer versions are safe**: a block this version does not have shows as
  **Missing**, makes no sound and is kept when you save. A cabinet IR that is not on your
  computer is now marked **IR missing** on the cabinet, and **Rescan** loads it once you add it.

## 0.4.0-beta.2

Test version: block menus, preset slot menu and a cleaner blur.

- **Right-click a block** to swap it for another model; the **+** of an empty cell offers the
  same category and model choice.
- **Preset slots**: rename, copy, paste and clear are now in a right-click menu instead of the
  "..." button.
- **Cleaner blur**: the chain behind an open block is blurred without repeated outlines.
- Still to test in Reaper on Mac: presets and scenes in the plugin.

## 0.4.0-beta.1

Test version: presets and scenes.

- **Presets**: the bottom bar has the preset's name, arrows to step through your presets, **SAVE**
  (or Ctrl/Cmd+S) and eight **scene** pads. Click the name to open the browser: eight banks of
  eight presets, with rename, copy, paste and clear on each slot. The name turns amber when
  the sound differs from the saved one. Load another preset and an **Undo** brings your
  unsaved edits back for six seconds. The app and the plugin share the same preset files in
  `Music/Oxidize Amps/Presets`.
- **Scenes**: eight variations of one sound (clean, crunch, lead…). Switching never moves blocks
  or changes the cabinet; one SAVE stores the preset with all its scenes.
- **Settings** (top right) now holds only the audio options.
- No more volume jumps when you move a block, change an amp's style or load a preset: the sound
  fades for a few milliseconds.
- Not yet tested in a DAW on Mac: please report anything odd with presets in the plugin.

## 0.3.1

- **Smooth plugin window on Mac**: in 0.3.0 the VST3's window could lag behind clicks and
  knob drags. It redraws continuously again, as it did up to 0.3.0-beta.5.

## 0.3.0

Everything new since 0.2.0, the previous stable version.

- **Block grid**: the rack is a grid of blocks between an **In** and an **Out**. Drag blocks in
  any order, switch them off with their light, click one to open its panel. Split the signal
  into up to three **parallel branches**, each with its own level and pan (stereo out).
- **More blocks and copies**: up to 4 overdrives, 2 amps, 2 cabinets, 4 delays (analog, tape,
  digital) and 4 reverbs (spring, room, plate, hall). **In** has a noise gate, **Out** a
  high-pass and a low-pass filter.
- **Four overdrive pedals**: **Scream 808**, **Super Drive**, **Gold Horse** and **Blue Pre**,
  each modelled from its circuit.
- **Eight amps** with new names: **Top Boost 30**, **Blackface Twin**, **Plexi 59**,
  **Brit 800**, **Wreck Express**, **Lead 6160**, and two new ones, **Solo 100** and
  **Little Box**, calibrated against captures of the real amps. Every amp plays at the same
  loudness with its knobs at noon.
- **Lighter on the CPU** at small buffers and high sample rates; a **CPU meter** in the app.
- **Standalone app**: clean audio restart when the interface settings change.
- **New look** for plugin and app, with an app icon, and a **user guide** on the website.
- **New licence**: from this version Oxidize Amps is proprietary software, all rights reserved
  (`LICENSE.txt` in the package). Versions up to 0.3.0-beta.5 stay available under the GNU GPL
  v3. The licences of the third-party components are in `THIRD-PARTY-NOTICES.txt`.
- **New plugin framework** underneath (nice-plug, the maintained successor of the previous
  one): same controls and sound. The plugin window now always opens at its natural size.
- Projects and settings saved with 0.2.0 and the pre-releases open as before.

## 0.3.0-beta.5

Pre-release, with everything in 0.3.0-beta.4: the website still offers 0.2.0.

- **Lighter on the CPU at small buffers**: the power amp no longer does up to thirty needless
  steps on loud transients. At 96 kHz with 64-sample buffers the heaviest moments cost about
  half on Top Boost 30, Blackface Twin and Lead 6160, and less on Solo 100. The sound is
  unchanged.

## 0.3.0-beta.4

Pre-release, with everything in 0.3.0-beta.3: the website still offers 0.2.0.

- **New amp names**, which recall the originals without the brands: British Chime is now
  **Top Boost 30**, American Clean **Blackface Twin**, British Crunch **Plexi 59**, British Lead
  **Brit 800**, Boutique Crunch **Wreck Express**, Modern High Gain **Lead 6160**, American Lead
  **Solo 100** and Boutique Lead **Little Box**. The old descriptive name stays under each amp.
  Saved projects and settings open as before.
- **Solo 100 and Little Box calibrated** against captures of the real amps: closer to the
  originals, with the same loudness as the other amps at noon.
- **Solo 100 runs in real time**: picking hard at 96 kHz with small buffers no longer causes
  dropouts and scratchy distortion. The sound is unchanged.

## 0.3.0-beta.3

Pre-release, with everything in 0.3.0-beta.2: the website still offers 0.2.0.

- **Four overdrive pedals**: a menu under the pedal's name picks **Scream 808** (as before),
  **Super Drive**, **Gold Horse** or **Blue Pre**, each modelled from its circuit and matched in
  level to the Scream 808 with the knobs at noon. Every copy of the pedal has its own choice;
  projects and settings saved before open with the Scream 808.
- **User guide** on the website, in English and Italian: the block grid, each amp style and
  block, and the standalone app's settings.

## 0.3.0-beta.2

Pre-release, with everything in 0.3.0-beta.1: the website still offers 0.2.0.

- **Clean audio restart in the standalone app**: changing the audio interface settings (devices,
  sample rate, buffer size) or pressing **Restart audio** stops the streams and waits two seconds
  before reopening them, so CoreAudio and USB drivers can settle without clicks or artefacts.
  Several changes in a row restart only once, and the status bar says **Restarting audio…**.
- **Two new amps**: **American Lead**, inspired by the overdrive channel of a classic
  Californian high-gain head (four preamp stages with a cold clipper, four 6L6s), and
  **Boutique Lead**, inspired by a modern hot-rodded British 50 W (a tight, aggressive cascade,
  two EL34s). Both are modelled from their circuits.
- **More delays and reverbs**: up to 4 of each, each with its own settings. Reverbs go anywhere
  in the grid, branches included: the one at the end of the main row, after every branch has
  merged, is stereo; the others are mono, like a reverb pedal in front of the amp.
- **Module view**: the rest of the chain stays visible around the open block, blurred; click it
  to go back to the chain.
- **CPU meter** in the standalone app, next to IN and OUT: how much of each audio buffer's time
  the processing takes. It turns red from 80%, close to dropouts.
- **Equal loudness**: every amp with its knobs at noon now plays at the same volume on a real
  guitar DI, within 0.1 dB.

## 0.3.0-beta.1

Pre-release, to try the new block grid: the website still offers 0.2.0.

- **Block grid**: the rack becomes a grid of blocks between an **In** and an **Out**. Drag a
  block to another cell, in any order; switch it off with its light (off is always a clean
  bypass, the amp too); click it to open its panel.
- **Parallel branches**: split the signal after any block into up to three branches that run
  side by side and merge before the Out, each with its own **level** and **pan** (stereo out).
  Add and remove columns and branches with **+** and **−**.
- **More copies**: up to 4 overdrives, 2 amps and 2 cabinets, each with its own settings and IR.
- **New blocks**: **Delay** (analog, tape, digital) and **Reverb** (spring, room, plate, hall).
- **In** has a **noise gate** and **Out** a **high-pass** and **low-pass** filter, all off by
  default.
- **New look**: one design system for plugin and app, flat meters, a square 4x12 cabinet, and an
  app icon (window, Mac app and Windows `.exe`).
- Projects and settings saved with 0.2.0 open as before.

## 0.2.0

- **Rack interface in the standalone app**: the app now shares the plugin's five-slot rack
  window (overdrive pedal, amp head and cabinet IR), with the chain overview, zoom-in module
  view and schematic faceplates matching the original panels.
- **All six styles in the standalone app**: added **Boutique Crunch** and **Modern High Gain**,
  plus rack layout persistence in `settings.json` (modules removed from the rack are bypassed).
- **Refined standalone layout**: top and bottom Input/Output bars with **Auto** calibration,
  `IN`/`OUT` meters, audio status bar and collapsible **Audio settings**.

## 0.1.0

First public version, for Mac (Intel and Apple Silicon) and Windows.

- **VST3 plugin** with its own window, for Reaper and other VST3 hosts, and a **standalone
  app** with its own audio settings (interface, guitar input, outputs, sample rate, buffer).
- Six styles modelled from the circuit: British Chime, American Clean, British Crunch,
  British Lead, Boutique Crunch and Modern High Gain. Tube preamp, tone stack, push-pull
  power amp with presence, power-supply sag and a simulated speaker load.
- Controls: Gain, Bass, Mid, Treble, Presence, Master, Input and Output. Each style remembers
  its own settings.
- **Auto** on Input and Output: sets the input level and brings every style to the same
  loudness.
- Cabinet from an IR of your choice (`.wav` files in **Music › Amp Sim › IR**), with no added
  latency.
