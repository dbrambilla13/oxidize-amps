# Oxidize Amps

A guitar amplifier simulated from its circuit, in real time, in Rust. Eleven styles: Top Boost
30, Blackface Twin, Plexi 59, Brit 800, Wreck Express, Lead 6160, Solo 100, Little Box,
Landmark 2C+, Double Recto, Euphoria 101. The design and its decisions are in [`docs/DESIGN.md`](docs/DESIGN.md). How to compare and
calibrate a model against a NAM profile or a real amp: [`docs/CALIBRATION.md`](docs/CALIBRATION.md).

> Status: the model is complete for the four archetypes (12AX7 triodes, cathode follower,
> tone stack, push-pull power amp with feedback and presence, power-supply sag and speaker
> load; the parts validated with ngspice). VST3 plugin with a window, ready for live use in
> Reaper, and a standalone app for Mac and Windows (see [`docs/MAC.md`](docs/MAC.md)).
> Calibration by ear with real DIs remains (see the plan in the document).

## Commands

```sh
cargo test --workspace                       # tests
cargo run -p amp-cli -- render in.wav out.wav \
  --archetype crunch --gain 7 --master 6     # offline render (knobs 0–10)
irs/fetch.sh                                 # downloads the four cabinets' IRs
di/fetch.sh                                  # downloads two real guitar DIs
cargo run -p amp-cli -- synth strat.wav --pickup single     # synthetic DI
cargo run -p amp-cli -- render di/wright-a.wav out.wav --start 35 --end 58 \
  --archetype crunch --cab --normalize -20   # with the cabinet, at listening level
cargo xtask bundle amp-plugin --release --features vst3   # VST3 plugin in target/bundled/
cargo run --release -p amp-app                # standalone app
cargo run -p amp-ui-egui --example preview    # the plugin's chain, without a host
cargo run -p amp-plugin --features standalone --example window -- --backend dummy  # the plugin's real window
cargo run --release -p amp-core --example realtime   # real-time cost per block
```

`spice/` holds the ngspice netlists used to validate the stages.

**Download** plugin and app for Mac and Windows from the website, https://oxidizeamps.app/,
or from the [releases](https://github.com/dbrambilla13/oxidize-amps/releases). What's new:
[`CHANGELOG.md`](CHANGELOG.md). How a version is published: "Releases and website" in
[`docs/DESIGN.md`](docs/DESIGN.md).

To try the plugin in Reaper on a Mac, or the standalone app: [`docs/MAC.md`](docs/MAC.md).
`packaging/macos/install.sh` builds them on the Mac and installs them with the IRs;
`packaging/macos/pack.sh` makes a zip package of them to install without GitHub; the CI's
macOS workflow, which checks them, runs only by hand.

## License

Oxidize Amps is proprietary software: copyright Daniele Brambilla, all rights reserved (see
[`LICENSE`](LICENSE)). This applies from version 0.3.0. Versions up to and including
0.3.0-beta.5 were released under the GNU GPL v3 or later, and those releases stay available
under that licence. Third-party components keep their own licences:
[`THIRD-PARTY-NOTICES`](THIRD-PARTY-NOTICES), regenerated with `packaging/notices/generate.sh`;
`cargo deny check licenses` (CI) keeps copyleft dependencies out.

## Contributions

This project has a single author and does not accept external pull requests: pull requests are
limited to collaborators. Bug reports and requests are welcome as
[issues](https://github.com/dbrambilla13/oxidize-amps/issues).
