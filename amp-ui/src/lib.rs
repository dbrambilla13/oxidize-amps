//! The plugin's interface as data, apart from any graphics library: the [`grid`] of blocks, the
//! [`face`] primitives (shapes, controls, what each control drives) and every block's face in
//! [`faces`]. A renderer draws a [`Grid`] through a [`Host`], which owns the values; changing
//! the toolkit means writing a renderer, not touching this crate.

pub mod face;
pub mod faces;
pub mod grid;
pub mod icon;
pub mod preset;
mod racks;
pub mod theme;

use amp_core::Archetype;

pub use face::{AmpControl, Binding, Control, ControlKind, Face, PEDAL_KINDS, REVERB_KINDS, Scale};
pub use grid::{BlockId, BlockKind, Grid, Lane, Node, Ports, Side, Span, Spot, Step, Width, Wires};

/// What a renderer reads and changes. The plugin implements it over its host parameters.
pub trait Host {
    /// A binding's travel `0.0..=1.0` ([`Binding::scale`] says what it stands for), switches 0
    /// or 1.
    fn value(&self, binding: Binding) -> f32;
    /// The value a double click brings back.
    fn default_value(&self, binding: Binding) -> f32;
    /// A gesture starts: the host records one undo step for begin, sets, end.
    fn begin(&mut self, binding: Binding);
    fn set(&mut self, binding: Binding, value: f32);
    fn end(&mut self, binding: Binding);

    /// The copy that bindings, the archetype and the file refer to from now on: the renderer
    /// calls it before drawing each block's tile or face. Hosts with one copy of each block
    /// can ignore it.
    fn select(&mut self, _block: BlockId) {}

    /// The loudest the selected delay's input has been since the last call, `1.0` at full scale:
    /// its meter. Hosts that measure nothing leave the needle at rest.
    fn delay_peak(&self) -> f32 {
        0.0
    }

    fn archetype(&self) -> Archetype;
    fn set_archetype(&mut self, archetype: Archetype);

    fn grid(&self) -> Grid;
    fn set_grid(&mut self, grid: Grid);

    /// The files the blocks of `kind` (IR or NAM) can play, and the selected copy's (empty:
    /// none).
    fn files(&self, kind: BlockKind) -> &[String];
    fn file(&self, kind: BlockKind) -> String;
    fn select_file(&mut self, kind: BlockKind, name: &str);
    fn rescan_files(&mut self, kind: BlockKind);
    fn open_folder(&self, kind: BlockKind);
    /// One line on the file: loaded, failed, or where to put files.
    fn file_status(&self, kind: BlockKind) -> String;
}
