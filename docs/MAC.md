# Trying Oxidize Amps in Reaper on a Mac

The plugin is a VST3 for Intel and Apple Silicon Macs. It is not signed by Apple: step 3 makes
the Mac accept it. There is also a standalone app: see the end.

## Installing a published version

The simplest way: download **Oxidize-Amps-macOS.zip** from the website
(https://oxidizeamps.app/) or from the GitHub releases, open it and double-click
**Install Oxidize Amps.command**. It installs the already built plugin and app, removes the
quarantine and downloads the four IRs: no Rust, no account. If the Mac does not open it, in
the Terminal type `bash ` (with the space), drag the file in and press Return.

To update to the latest published version, from the Terminal:

```sh
bash <(curl -fsSL https://raw.githubusercontent.com/dbrambilla13/oxidize-amps/main/packaging/macos/install.sh) --release
```

Published versions come out now and then; to try `main` or a PR earlier, use the methods
below, which build on the Mac.

## Installing without GitHub (package)

No GitHub account is needed: just a zip package with the source, for example
`amp-sim-e3eb59f.zip` (the number is the commit). Claude, or whoever has the repository,
makes it with `bash packaging/macos/pack.sh` and puts it on Google Drive, for example.

1. Download the zip and open it: the `amp-sim-…` folder comes out.
2. Double-click **Install Oxidize Amps.command**. The Terminal opens and does everything:
   the first time it installs Rust and the Xcode tools, then builds plugin and app on your
   Mac, installs them and downloads the four IRs.
3. If the Mac does not open it ("unidentified developer"): open the Terminal, type `bash `
   (with the space), drag in the file **Install Oxidize Amps.command** and press Return.

To update: download the new package and double-click again. Builds stay in
`~/Library/Caches/amp-sim/target`, so later runs only rebuild what changed. The folders of
old packages can be deleted.

An internet connection is needed: Rust, the libraries and the IRs are downloaded from public
addresses, with no sign-in.

## Installing with the script and GitHub

`packaging/macos/install.sh` installs or updates the plugin, the app and the four free IRs in
one go. It builds plugin and app on your Mac from the code of `main`: the first time it
installs Rust and the Xcode tools and takes a few minutes, later much less. The GitHub builds
are no longer used by default, because GitHub Actions' macOS minutes ran out and cost money.

If `gh` is already installed and signed in (after the first run), one line in the Terminal is
enough, without downloading anything:

```sh
bash <(gh api -H 'Accept: application/vnd.github.raw' repos/dbrambilla13/oxidize-amps/contents/packaging/macos/install.sh)
```

So you do not have to remember it, add it once as the `ampsim-update` command:

```sh
echo "alias ampsim-update=\"bash <(gh api -H 'Accept: application/vnd.github.raw' repos/dbrambilla13/oxidize-amps/contents/packaging/macos/install.sh)\"" >> ~/.zshrc
```

The first time, or without `gh`:

1. On GitHub open `packaging/macos/install.sh` in the `oxidize-amps` repository and press
   **Download raw file** (the arrow icon at the top right of the file).
2. In the Terminal:

   ```sh
   bash ~/Downloads/install.sh
   ```

The script downloads through the GitHub CLI (`gh`), a leftover from when the repository was
private: if it is missing it installs it with Homebrew (or tells you where to get it), and
the first time it has you sign in to GitHub in the browser. To update, run it again. Other
options:

- `--branch NAME` builds a branch, for example a PR's, so you hear it before the merge:
  `ampsim-update --branch claude/plexi-v2-bypass`. To go back to `main`, run it again
  without options.
- `--ci` downloads the latest green build from GitHub Actions instead of building: someone
  must have started the **macOS VST3** workflow by hand (**Run workflow**) in the last 30
  days.
- `--no-app`, `--no-vst3` and `--no-irs` skip a part.

If the first time a window opens for Xcode's command line tools, install them and run the
script again.

Without the script, these are the steps by hand (they need a build on the Actions page).

## 1. Download the plugin

1. On GitHub open the `oxidize-amps` repository, **Actions** tab, **macOS VST3** workflow.
2. Open the latest run with the green tick on the `main` branch.
3. At the bottom, under **Artifacts**, download **Oxidize-Amps-VST3-macOS**.
4. Open the downloaded zip and then the zip inside it: the `Oxidize Amps.vst3` folder comes
   out.

## 2. Put it in place

In the Finder: menu **Go › Go to Folder…**, type `~/Library/Audio/Plug-Ins/VST3` and drag
`Oxidize Amps.vst3` in there.

## 3. Unblock it

Open **Terminal** and paste:

```sh
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/"Oxidize Amps.vst3"
```

Without this step macOS blocks it because it was downloaded from the internet and is not
signed by Apple.

## 4. In Reaper

1. **Reaper › Settings › Plug-ins › VST**: press **Re-scan**.
2. Create a track, choose the guitar input on the audio interface and arm monitoring (the
   speaker icon on the track).
3. **FX** on the track: add **VST3: Oxidize Amps (Oxidize Amps)**. Its window opens: the
   chain of blocks between In and Out (see the [user guide](https://oxidizeamps.app/guide.html)).
   Reaper's **UI** button switches to the generic view.
4. The cabinet is in the plugin: pick the IR in the cabinet block (see below). If you use a
   real cabinet after the plugin, switch the cabinet block off.
5. **Settings › Device**: a 64 or 128 sample buffer keeps latency low. If you hear clicks,
   go to 128 or 256.

## Cabinet IRs

Without a cabinet the sound is harsh. The plugin and the app read the IRs (`.wav` files) from
the folder **Music › Oxidize Amps › IR** (`~/Music/Oxidize Amps/IR`), which they create
themselves: the **Folder** button in the window opens it in the Finder. Put in the IRs you
like, then press **↻** and pick the file in the menu. The choice is saved with the project;
the first time the plugin takes the folder's first file. IRs longer than 0.5 s are cut.

`install.sh` downloads four free IRs, one per style (repository `fnpngn/IR`), with names
that say style and cabinet:

| Style | IR | Cabinet |
| --- | --- | --- |
| Top Boost 30 | `Chime - Vox AC30.wav` | Vox AC30 2x12 (DYNAX) |
| Blackface Twin | `Clean - Fender Twin Reverb.wav` | Fender Twin Reverb 2x12 (DYNAX) |
| Plexi 59 | `Crunch - Marshall 1960AHW.wav` | Marshall 1960AHW 4x12, Greenback (DYNAX) |
| Brit 800 | `Lead - 4x12 V30.wav` | British 4x12 with Vintage 30 (SMG) |
| Wreck Express | `Crunch - Marshall 1960AHW.wav` | the same as the Crunch, until we choose one of its own |
| Lead 6160 | `Lead - 4x12 V30.wav` | the same as the Lead (4x12 with Vintage 30) |

They die away in a few milliseconds and let the notes' attack through. The Allure IRs
downloaded by earlier versions stay in the folder: they can be deleted.

The plugin's cabinet adds no latency. You can still use **ReaVerb** after the plugin (with
the cabinet off): **Add › File**, **Wet** only, **ZL** on.

## Input level

1. Press **Auto** next to **Input** and, for the six-second countdown ("Play! 6 s"), play as
   hard as you usually do. Oxidize Amps sets Input so that the hardest picks reach the amp at
   about 1 V, like a humbucker played hard. If nothing arrives it says so and Input does not
   change.
2. By hand: Input at +12 dB means hard picks at −12 dBFS on the track's meter. If the amp
   saturates too little raise Input; if it breaks up too early, lower it.

Each style remembers its knobs and its Output: switching from one style to another you find
each one's settings. Output starts at 0 dB for all: at noon the styles come out at the same
loudness.

If you change Gain, Master or cabinet and the loudness changes a lot, press **Auto** next to
**Output** and play for six seconds as you will play: Output adjusts so the sound reaches the
loudness shared by all styles (−18 LUFS). It acts only when you press it.

## Live

- **Levels**: with every knob at noon the styles come out at the same loudness, about
  −18 LUFS. Raising the Master the loudness grows as on a real amp: on the Clean up to 20 dB.
  Use **Output** (or its **Auto**) to put the level right, and keep an eye on Reaper's master
  meter (above 0 dBFS the interface distorts).
- **CPU**: per block the plugin uses on average 20–35% of one core of a recent computer
  (measured on Linux; an Apple Silicon Mac is usually faster), with peaks within 65%, at any
  sample rate: at 88.2–96 kHz it oversamples 2× instead of 4×.
- **Latency**: the plugin adds none (no lookahead).
- **Changing Style**: resets the preamp, so it makes a small gap. Change it between songs,
  not while you play.
- **Saved state**: Reaper saves the controls in the project. To have your sounds at hand,
  save presets from the **+** menu of the FX window.

## What is there and what is missing

- Style, Gain, Bass, Mid, Treble, Presence, Master, Input and Output work. The Master pushes
  the power amp: from the Chime, which already breaks up at noon, to the Clean, which stays
  clean up to about 7.
- Speaker load (on by default) loads the power amp with a simulated speaker: more bass at
  the resonance and more treble, especially on the Chime. Switch it off if you use a real
  cabinet after the plugin.
- **Guitar on: Input 1 / Input 2** chooses which of a stereo track's two channels (or the
  interface's, in the app) carries the guitar. The amp is mono: the other channel is not
  used.
- Licence: proprietary, all rights reserved (see `LICENSE`); versions up to 0.3.0-beta.5
  were GPLv3.

## Standalone app

To play without Reaper: the amp and the cabinet (see "Cabinet IRs") between the audio
interface's input and output, with its own audio settings like amp simulator apps. The
install script installs it together with the plugin; by hand:

1. On GitHub, **Actions** tab, **macOS VST3** workflow, latest green run on `main`: download
   **Oxidize-Amps-App-macOS** and open it until you have `Oxidize Amps.app`.
2. Drag it into **Applications**, then in the Terminal:

   ```sh
   xattr -dr com.apple.quarantine "/Applications/Oxidize Amps.app"
   ```

3. Open it. The first time macOS asks for microphone access: allow it, otherwise the input
   stays silent. If you denied it: **System Settings › Privacy & Security › Microphone**.
4. Press **Audio settings** at the top right (it opens by itself if the audio does not start)
   and choose:
   - **Input device** and **Output device**: the audio interface (or *System default*, the
     devices chosen in System Settings › Sound);
   - **Guitar on**: the interface input the guitar is plugged into. The amp is mono, the
     other inputs are not used;
   - **Outputs**: the output pair to play on (usually 1–2);
   - **Sample rate**: *Device default* is fine;
   - **Buffer**: 128 samples. Lower = less latency and more CPU; if you hear clicks, raise
     it.

   Every change reopens the audio at once. Everything, controls included, is saved and
   reopened at start-up.

At the top of the window the green line says what is open (sample rate, buffer, latency,
devices and channels), or in red why the audio does not start. The **In** and **Out** meters
show the signal: if **In** does not move while you play, the chosen input is not the
guitar's (or the microphone permission is missing); if **In** moves and you hear nothing,
check **Outputs** and the interface's volume. **Out** shows left (L) and right (R), equal
while the chain is mono. **In** should reach about −12 dB on hard
picks: adjust the interface's gain.
