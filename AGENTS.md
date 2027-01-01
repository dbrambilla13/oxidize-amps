# Oxidize Amps

Circuit-modeled guitar amplifier in Rust. Read the `docs/DESIGN.md` sections for what you touch (map below), not the whole file: it
holds the decisions (three archetypes, shared controls, touch feel first, simulated speaker load,
cabinet as a user-chosen IR) and the build order. Update it in the same change when a decision moves.

Crates: `amp-core` (all the sound), `amp-ir` (cabinet IR loading), `amp-ui` (block grid as data),
`amp-ui-egui` (egui drawing), `amp-plugin` (VST3/CLAP, nice-plug), `amp-app` (standalone),
`amp-cli` (offline render and validation tools), `xtask` (plugin bundling).

Where things are (`amp-core/src/` file → `docs/DESIGN.md` section):
`triode`, `pentode`, `inverter`, `follower` → Triode stage, Cathode follower; `tonestack` → Tone stack;
`power`, `levels` → Power amp, Power supply and speaker, Automatic levels; `feedback` → Presence and Resonance; `protect` → Output protection; `amp`, `archetype`,
`chain`, `controls` → Preamp chain, Settings per style, Calibration at noon; `overdrive`, `pedal` →
Overdrive pedal; `delay`, `reverb` → Delay, Reverb; `cab` → Cabinet; `oversample` → Oversampling;
`nam`, `resample` (and `amp-ir/src/nam.rs`) → NAM captures.
Interface (`amp-ui`, `amp-ui-egui`) → Interface; `web/`, `amp-app/src/web.rs` → Web app; packaging and CI → Releases and website.

- `amp-core` holds all the sound. It must not depend on plugin or audio-device crates.
- Nothing reached from `Amp::process` allocates, locks or blocks. Size buffers in `new` /
  `set_sample_rate`; smooth every control.
  No `unwrap`/`expect`/`panic!` or unchecked indexing that can fail there (amp-core denies the first
  three via clippy). No `Vec` growth, `format!`, logging, I/O or `Arc` clone/drop; denormals are
  flushed by the plugin (`DESIGN.md`, "Real time"). `unsafe` needs a `// SAFETY:` comment.
- Cloud sessions may have the general `rust-skills` skill (installed by the environment, not in the
  repo). Where it disagrees with this file or `docs/DESIGN.md`, this repo wins (e.g. its advice to
  prefer `Vec`/`String` ergonomics or `Arc` sharing does not apply on the audio path).
- User-facing amp names evoke the original's nickname or model number without the brand (Plexi 59,
  Top Boost 30…; table in `docs/DESIGN.md`). Vox, Fender, Marshall and the other makers are
  trademarks: reference circuits only, in comments and docs.
- A new amp, pedal or effect (or a change to a circuit) must pass `amp-core/tests/aliasing.rs`: aliasing under
  the limits with every Oversampling, and no tone of its own at any host rate from 44.1 to 192 kHz.
  Never raise a limit to pass: find the stage (`DESIGN.md`, "Oversampling"). Choose an
  amp's `Chain::fast` for Hybrid and add its row to the table there.
- Types share a pedal (one face with a menu) only if they are in the same category and have exactly
  the same controls as their originals; otherwise each is a pedal of its own (`DESIGN.md`,
  "Overdrive pedal").
- Plugin parameter ids (`#[id = …]`) are saved in hosts' projects: never rename them.
- No cabinet IR enters the repository (the Cab block simulates one; the IR block is for the user's own files).
- Everything in the repository is in English: code, comments, identifiers, tests, docs, the
  website, release packages' readmes, `CHANGELOG.md`, script messages, commit messages and pull
  requests. No translations: the project is international.
- `site/guide.html` is the musician's guide (no amp brand names): a change a player can see or
  hear (a block, a control, an amp style) updates it in the same PR.
- Releases are numbered and published only by the Release workflow, never on merge; see
  "Releases and website" in `docs/DESIGN.md`. Raising `version` needs its `CHANGELOG.md` section.

Pull requests: the session that opens one follows it to green CI, then reviews, fixes, squash-merges
and deletes the branch under the rules in `docs/AUTOMATION.md`.

Checks before every push: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`. CI runs the same on every PR.

Tools (run with `cargo run --release -p amp-cli --`; all need a DI wav, see `di/README.md`):
- `render in.wav out.wav …`: listen to a change; send the person audio after every sound change.
- `level <di>`: the loudness rule (every amp equal at knobs 5). Fails above 0.5 dB off.
- `score <manifests>`: validation loop against NAM captures, no fitting (`docs/CALIBRATION.md`).
  Compare with a saved baseline (`--save`, `--baseline`); a change that helps every amp counts most.
- `benchmark <di> <manifests>`: a 0-100 vote per amp, in itself and against the captures, worst case
  first; `--save` / `--baseline` list the votes a change moved (`docs/CALIBRATION.md`).
- `benchmark-effects <di> <captures.txt>`: the same, shorter, for each pedal and effect.
- `score-cab <manifests>`: the same for the simulated cabinet against measured IRs.
- `bench <di>`: worst-block CPU time against the buffer budget (`docs/DESIGN.md`, "Real time").
- Plugin bundle: `cargo xtask bundle amp-plugin --release --features vst3`.

Never commit audio captures, NAM files or DIs (`nam/`, `di/`, `renders/`): licences differ.
