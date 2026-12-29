//! The chain view and the module view of [`amp_ui`]'s grid.
//!
//! - **Chain**: every block a plain tile, one unit high and as wide as its [`Width`]: its name,
//!   a small drawing, what it is set to and its power switch (off is bypass). Tiles are moved by
//!   dragging them onto a + or another tile and taken out with ×. A + shows near the pointer: on a
//!   wire it opens a column there, under a tile a branch in parallel with it. On it, the chain makes
//!   that room at once, with a placeholder where the block goes; every change slides into place.
//!   In and Out sit at the two ends and can be taken out too. A stereo wire is drawn double, and a
//!   stereo block has a dot per side at each end: L above, R below, a click turns one on or off.
//! - **Module**: a click on a tile zooms it into the block's face, which fills the view and is the
//!   only thing shown; its controls work, with Mono or Stereo above it. ‹ › (or the arrow keys) go to the next block, Chain
//!   (or Escape) back.

use amp_core::{Archetype, SimControl};
use amp_ui::grid::END_WIDTH;
use amp_ui::{
    Binding, BlockId, BlockKind, Face, Grid, Host, Lane, Node, Ports, Side, Spot, Wires, faces,
};
use egui::{
    Align2, CornerRadius, FontId, Id, Key, LayerId, Mesh, Order, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    epaint::{RoundedRect, TessellationOptions, Tessellator, tessellator::path},
    pos2, vec2,
};

use crate::theme::{ACCENT, BLACK, BORDER, DIM, GREY, MUTED, OFF, RULE, WHITE};
use crate::{DRAG_RANGE, Draw, NO_FILE, SWEEP, Xf, draw_face, file_missing, gesture, label_button};

/// The bar above the stage (screen pixels).
const NAV_H: f32 = 40.0;
/// In chain units: the base tile's side, the wire between tiles, the gap between rows.
const UNIT: f32 = 100.0;
const WIRE: f32 = 36.0;
const ROW_GAP: f32 = 62.0;
/// How much longer a wire is where branches merge, and where they split off.
const NODE: f32 = 36.0;
/// A +: its radius, how far under a tile it sits, and how near the pointer shows it.
const PLUS: f32 = 8.0;
const PLUS_DROP: f32 = 20.0;
const PLUS_NEAR: f32 = 60.0;
/// How long the chain takes to slide to a new shape, and the pointer is still on a + before it opens.
const MOVE_TIME: f32 = 0.24;
const OPEN_AFTER: f32 = 0.08;
/// How far from the pointer an opened cell may be centred, to keep the chain in the middle.
const OPEN_SLACK: f32 = 48.0;
/// How far the two lines of a stereo wire run from its centre, and their dots' radius.
const SIDE: f32 = 8.0;
const DOT: f32 = 3.8;
/// Room left of In and right of Out when they are taken out: the + that brings them back.
const STUB: f32 = 30.0;
/// Under the rows: the last row's +.
const FOOT: f32 = 32.0;
/// Room on the wire for a row's level and pan: after a branch's last block, and before Out.
const MIX: f32 = 36.0;
/// The mark there, and each of the knobs it opens into.
const MARK: f32 = 6.0;
/// Room for a knob's name (screen pixels).
const CAPTION: f32 = 13.0;
const DIAL: f32 = 34.0;
/// Left free around the chain, both sides together (screen pixels).
const MARGIN: f32 = 40.0;
/// The chain is drawn between these scales; past the window it pans.
const CHAIN_SCALE: (f32, f32) = (0.6, 1.4);
/// How much of the stage a zoomed module may fill, and how far it may grow.
const ZOOM_FILL: (f32, f32) = (0.92, 0.86);
const ZOOM_MAX: f32 = 3.0;
const ZOOM_TIME: f32 = 0.28;
/// Behind an open face the chain stays: its lines fade out over this width, in points…
const BACKDROP_BLUR: f32 = 5.0;
/// …this opaque.
const BACKDROP_ALPHA: f32 = 0.5;

/// Copies of each text in the blur, and how opaque each is.
const GLYPH_COPIES: usize = 24;
const GLYPH_ALPHA: f32 = 0.05;

/// Something the chain shows: an end or a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Item {
    In,
    Out,
    Block(BlockId),
}

/// What the view remembers between frames.
#[derive(Clone, Copy, Default)]
struct View {
    /// The item zoomed into.
    focus: Option<Item>,
    /// The last one, for zooming out.
    last: Option<Item>,
    /// Pan of the chain view, in chain units.
    pan: f32,
}

/// Where everything sits, in chain units: x from the left end, y from the main row's top.
#[derive(Clone)]
struct Layout {
    input: Rect,
    output: Rect,
    /// Left edge and width of each column.
    cols: Vec<(f32, f32)>,
    /// The wire before each column, and before Out.
    gaps: Vec<Gap>,
    /// Top of each row.
    tops: Vec<f32>,
    width: f32,
    height: f32,
}

/// The wire before a column: branches merge near its start, then others split off near its end.
#[derive(Clone, Copy)]
struct Gap {
    from: f32,
    to: f32,
    merge: Option<f32>,
    split: Option<f32>,
}

impl Gap {
    /// The wire before column `col`, from `from`.
    fn new(grid: &Grid, col: usize, from: f32) -> Self {
        let spans = || (1..grid.rows()).filter_map(|r| grid.span(r));
        let merge = spans()
            .any(|s| s.last as usize + 1 == col)
            .then_some(from + MIX + NODE);
        let mid = merge.unwrap_or(from) + WIRE;
        let split = spans().any(|s| s.first as usize == col).then_some(mid);
        let mut to = split.map_or(mid, |x| x + NODE);
        if col == grid.cols() && grid.rows() > 1 && merge.is_none() {
            to += MIX;
        }
        Self {
            from,
            to,
            merge,
            split,
        }
    }

    /// Where a + goes on the main row, on the given side of the branches.
    fn plus(&self, node: Node) -> f32 {
        let (a, b) = match node {
            Node::BeforeMerge => match self.merge {
                Some(merge) => (merge - NODE, merge),
                None => (self.from, self.to),
            },
            // As long as it was without the main row's own mark, before Out.
            Node::Between => {
                let from = self.merge.unwrap_or(self.from);
                (from, self.split.unwrap_or(self.to).min(from + WIRE))
            }
            Node::AfterSplit => (self.split.unwrap_or(self.from), self.to),
        };
        (a + b) / 2.0
    }
}

impl Layout {
    fn new(grid: &Grid) -> Self {
        let end = END_WIDTH.units() * UNIT;
        let mut x = 0.0;
        let input = if grid.has_input() {
            let r = Rect::from_min_size(pos2(x, 0.0), vec2(end, UNIT));
            x += end;
            r
        } else {
            let r = Rect::from_min_size(pos2(x, 0.0), vec2(STUB, UNIT));
            x += STUB;
            r
        };
        let rows = grid.rows();
        let mut cols = Vec::with_capacity(grid.cols());
        let mut gaps = Vec::with_capacity(grid.cols() + 1);
        for c in 0..grid.cols() {
            let gap = Gap::new(grid, c, x);
            x = gap.to;
            gaps.push(gap);
            let w = (0..rows)
                .filter_map(|r| grid.get(r, c))
                .map(|id| id.kind.width().units())
                .fold(1.0_f32, f32::max)
                * UNIT;
            cols.push((x, w));
            x += w;
        }
        let gap = Gap::new(grid, grid.cols(), x);
        x = gap.to;
        gaps.push(gap);
        let out_w = if grid.has_output() { end } else { STUB };
        let output = Rect::from_min_size(pos2(x, 0.0), vec2(out_w, UNIT));
        x += out_w;
        Self {
            input,
            output,
            cols,
            gaps,
            tops: (0..rows).map(|r| r as f32 * (UNIT + ROW_GAP)).collect(),
            width: x,
            height: rows as f32 * UNIT + (rows - 1) as f32 * ROW_GAP + FOOT,
        }
    }

    /// This layout of `old` as the start of a move to `target`, the layout of `new`: what is in
    /// both stays where it is, a new column opens from nothing and a new row from the one above.
    /// The block `moving` counts as in neither.
    fn aligned(&self, old: &Grid, new: &Grid, target: &Layout, moving: Option<BlockId>) -> Self {
        let from = cols_from(new, old, moving);
        // The wire after the last column before `c` that was there, and before the first from `c`.
        let after = |c: usize| {
            let was = from[..c].iter().rev().find_map(|&o| o);
            self.gaps[was.map_or(0, |o| o + 1)]
        };
        let before = |c: usize| self.gaps[from[c..].iter().find_map(|&o| o).unwrap_or(old.cols())];
        let cols: Vec<_> = (0..new.cols())
            .map(|c| match from[c] {
                Some(o) => self.cols[o],
                None => {
                    // On the wire, on its side of the branches.
                    let (l, r) = (after(c), before(c));
                    let a = match &target.gaps[c] {
                        gap if gap.split.is_some() => r.split.unwrap_or(l.from),
                        gap if gap.merge.is_some() => l.merge.unwrap_or(l.from),
                        _ => l.from,
                    };
                    let b = match &target.gaps[c + 1] {
                        gap if gap.merge.is_some() => l.merge.unwrap_or(r.to),
                        gap if gap.split.is_some() => r.split.unwrap_or(r.to),
                        _ => r.to,
                    };
                    ((a + b) / 2.0, 0.0)
                }
            })
            .collect();
        let gaps = target.gaps.iter().enumerate().map(|(c, gap)| {
            let from = c
                .checked_sub(1)
                .map_or(self.input.right(), |c| cols[c].0 + cols[c].1);
            let to = cols.get(c).map_or(self.output.left(), |&(x, _)| x);
            let within = |x: f32| x.max(from).min(to);
            Gap {
                from,
                to,
                merge: gap.merge.map(|_| within(after(c).merge.unwrap_or(from))),
                split: gap.split.map(|_| within(before(c).split.unwrap_or(to))),
            }
        });
        let mut tops = Vec::with_capacity(new.rows());
        for was in new.rows_from(old).into_iter().take(new.rows()) {
            let above = tops.last().map_or(0.0, |y| y + (UNIT + ROW_GAP) / 2.0);
            tops.push(was.map_or(above, |r| self.tops[r]));
        }
        Self {
            gaps: gaps.collect(),
            cols,
            tops,
            ..self.clone()
        }
    }

    /// `k` of the way (0 to 1) to `to`, which has as many rows and columns.
    fn towards(&self, to: &Layout, k: f32) -> Self {
        let mix = |a: f32, b: f32| egui::lerp(a..=b, k);
        let some = |a: Option<f32>, b: Option<f32>| Some(mix(a?, b?));
        let pair = |(a, b): (&(f32, f32), &(f32, f32))| (mix(a.0, b.0), mix(a.1, b.1));
        let gap = |(a, b): (&Gap, &Gap)| Gap {
            from: mix(a.from, b.from),
            to: mix(a.to, b.to),
            merge: some(a.merge, b.merge),
            split: some(a.split, b.split),
        };
        let tops = self.tops.iter().zip(&to.tops);
        Self {
            input: self.input.lerp_towards(&to.input, k),
            output: self.output.lerp_towards(&to.output, k),
            cols: self.cols.iter().zip(&to.cols).map(pair).collect(),
            gaps: self.gaps.iter().zip(&to.gaps).map(gap).collect(),
            tops: tops.map(|(&a, &b)| mix(a, b)).collect(),
            width: mix(self.width, to.width),
            height: mix(self.height, to.height),
        }
    }

    fn row_top(&self, row: usize) -> f32 {
        self.tops[row]
    }

    /// The cell at (`row`, `col`): as wide as its block, or one unit when empty, centred in the
    /// column. A column still opening squeezes it.
    fn cell(&self, grid: &Grid, row: usize, col: usize) -> Rect {
        let (x, cw) = self.cols[col];
        let w = grid
            .get(row, col)
            .map_or(UNIT, |id| id.kind.width().units() * UNIT)
            .min(cw);
        Rect::from_min_size(pos2(x + (cw - w) / 2.0, self.row_top(row)), vec2(w, UNIT))
    }

    fn rect(&self, grid: &Grid, item: Item) -> Option<Rect> {
        match item {
            Item::In => grid.has_input().then_some(self.input),
            Item::Out => grid.has_output().then_some(self.output),
            Item::Block(id) => grid.position(id).map(|(r, c)| self.cell(grid, r, c)),
        }
    }
}

/// Which column of `old` each column of `new` was, in order: the match that keeps the most blocks,
/// then the most columns. The block `moving` does not count.
fn cols_from(new: &Grid, old: &Grid, moving: Option<BlockId>) -> Vec<Option<usize>> {
    let shares = |i: usize, j: usize| {
        (0..new.rows())
            .filter_map(|r| new.get(r, i))
            .any(|id| Some(id) != moving && (0..old.rows()).any(|r| old.get(r, j) == Some(id)))
    };
    let (n, m) = (new.cols(), old.cols());
    let pair = |i, j| if shares(i, j) { 100 } else { 1 };
    let mut best = vec![vec![0; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let both = best[i + 1][j + 1] + pair(i, j);
            best[i][j] = both.max(best[i + 1][j]).max(best[i][j + 1]);
        }
    }
    let mut from = vec![None; n];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if best[i][j] == best[i + 1][j + 1] + pair(i, j) {
            from[i] = Some(j);
            (i, j) = (i + 1, j + 1);
        } else if best[i][j] == best[i + 1][j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    from
}

/// Chain units to screen: `cam` (in units) lands on the stage's centre.
#[derive(Clone, Copy)]
struct Camera {
    center: Pos2,
    cam: Vec2,
    scale: f32,
}

impl Camera {
    /// The whole chain in the middle of `stage`, or as much of it as fits, `pan` along it.
    fn over(stage: Rect, layout: &Layout, pan: f32) -> Self {
        let room = stage.size() - Vec2::splat(MARGIN);
        let fit = (room.x / layout.width).min(room.y / layout.height);
        Self {
            center: stage.center(),
            cam: vec2(layout.width / 2.0 + pan, layout.height / 2.0),
            scale: fit.clamp(CHAIN_SCALE.0, CHAIN_SCALE.1),
        }
    }

    fn p(&self, p: Pos2) -> Pos2 {
        self.center + (p.to_vec2() - self.cam) * self.scale
    }
    fn r(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.p(r.min), self.p(r.max))
    }
}

/// Room opened in the chain before anything changes: for the + under the pointer, or for the block
/// being dragged.
#[derive(Clone, Copy)]
struct Open {
    spot: Spot,
    /// The chain with that room, and which cell it is.
    grid: Grid,
    cell: (usize, usize),
    /// Where its + is on screen.
    at: Pos2,
}

/// What a frame draws: the musician's chain, or with `open` that one, on its way from the shape
/// it had before.
struct Scene {
    grid: Grid,
    open: Option<Open>,
    layout: Layout,
    camera: Camera,
    /// The same once it stops.
    settled: (Layout, Camera),
    /// How far it is, 0 to 1, and the blocks that appear meanwhile.
    k: f32,
    fresh: Vec<BlockId>,
    /// When it stops.
    stops: f64,
}

/// The chain's last move.
#[derive(Clone)]
struct Motion {
    /// What it goes to: the chain and the + opened in it.
    to: (Grid, Option<Spot>),
    from: (Layout, Camera),
    now: (Layout, Camera),
    since: f64,
    fresh: Vec<BlockId>,
}

/// This frame's scene. A new shape starts from what is on screen, so a change in the middle of
/// another is as smooth.
fn scene(
    ui: &Ui,
    id: Id,
    grid: Grid,
    open: Option<Open>,
    settled: (Layout, Camera),
    moving: Option<BlockId>,
) -> Scene {
    let id = id.with("motion");
    let time = ui.input(|i| i.time);
    let to = (grid, open.map(|o| o.spot));
    let mut m = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| Motion {
        to,
        from: settled.clone(),
        now: settled.clone(),
        since: f64::NEG_INFINITY,
        fresh: Vec::new(),
    });
    if m.to != to {
        let old = m.to.0;
        let (rows, cols) = (grid.rows_from(&old), cols_from(&grid, &old, moving));
        let stayed = |id: BlockId| {
            let (r, c) = grid.position(id)?;
            Some(old.position(id)? == (rows[r]?, cols[c]?))
        };
        m.fresh = items(&grid)
            .into_iter()
            .filter_map(|item| match item {
                Item::Block(id) if stayed(id) != Some(true) => Some(id),
                _ => None,
            })
            .collect();
        m.from = (m.now.0.aligned(&old, &grid, &settled.0, moving), m.now.1);
        m.since = time;
        m.to = to;
    }
    let t = ((time - m.since) as f32 / MOVE_TIME).clamp(0.0, 1.0);
    let k = 1.0 - (1.0 - t).powi(3);
    if k < 1.0 {
        ui.ctx().request_repaint();
        let (from, to) = (m.from.1, settled.1);
        let camera = Camera {
            center: to.center,
            cam: from.cam + (to.cam - from.cam) * k,
            scale: egui::lerp(from.scale..=to.scale, k),
        };
        m.now = (m.from.0.towards(&settled.0, k), camera);
    } else {
        m.now = settled.clone();
    }
    let (layout, camera) = m.now.clone();
    let fresh = m.fresh.clone();
    let stops = m.since + f64::from(MOVE_TIME);
    ui.data_mut(|d| d.insert_temp(id, m));
    Scene {
        grid,
        open,
        layout,
        camera,
        settled,
        k,
        fresh,
        stops,
    }
}

/// The + of `grid` to open now: the one a dragged block is nearest to, or the one the pointer
/// rested on. An empty chain keeps its own open.
fn opened(ui: &Ui, id: Id, grid: &Grid, layout: &Layout, camera: &Camera) -> Option<Open> {
    let pluses = pluses(layout, grid);
    let open = |spot, at, grid, cell| Open {
        spot,
        grid,
        cell,
        at: camera.p(at),
    };
    if let Some(from) = ui.data(|d| d.get_temp::<(usize, usize)>(id.with("drag"))) {
        let pointer = ui.input(|i| i.pointer.interact_pos())?;
        let block = grid.get(from.0, from.1)?;
        return pluses
            .into_iter()
            .map(|(at, spot)| (camera.p(at).distance(pointer), at, spot))
            .filter(|&(d, ..)| d < PLUS_NEAR * camera.scale)
            .filter_map(|(d, at, spot)| {
                let mut g = *grid;
                let cell = g.relocate(from, spot).then(|| g.position(block))??;
                Some((d, open(spot, at, g, cell)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, open)| open);
    }
    let bare = grid.cols() == 1 && grid.rows() == 1 && grid.is_empty(0, 0);
    let spot = if bare {
        Spot::Cell { row: 0, col: 0 }
    } else {
        ui.data(|d| d.get_temp(id.with("open")))?
    };
    let (at, _) = pluses.into_iter().find(|&(_, s)| s == spot)?;
    let mut g = *grid;
    g.insert(None, spot).then(|| {
        let cell = match spot {
            Spot::Cell { row, col } | Spot::Wire { row, col, .. } => (row, col),
            Spot::Below { row, col } => (row + 1, col),
        };
        open(spot, at, g, cell)
    })
}

/// Every item in the chain's order: In, the blocks column by column (main row first), Out.
fn items(grid: &Grid) -> Vec<Item> {
    let mut out = Vec::new();
    if grid.has_input() {
        out.push(Item::In);
    }
    for c in 0..grid.cols() {
        for r in 0..grid.rows() {
            if let Some(id) = grid.get(r, c) {
                out.push(Item::Block(id));
            }
        }
    }
    if grid.has_output() {
        out.push(Item::Out);
    }
    out
}

fn face_of(item: Item, host: &dyn Host) -> Face {
    match item {
        Item::In => faces::input(),
        Item::Out => faces::output(),
        Item::Block(id) => block_face(id.kind, host),
    }
}

/// The face of the selected copy of `kind`, for the model it is now.
fn block_face(kind: BlockKind, host: &dyn Host) -> Face {
    if kind == BlockKind::Amp {
        let on = |b| host.value(b) > 0.5;
        let archetype = host.archetype();
        let channel = archetype.channel(on(Binding::Channel), false, on(Binding::Third));
        return faces::amp(archetype, channel);
    }
    let model = current_model(host, kind).unwrap_or_default();
    faces::face(kind, host.archetype(), model)
}

/// The pedal the selected copy of `kind` is.
fn pedal_name(kind: BlockKind, host: &dyn Host) -> &'static str {
    faces::pedal_name(kind, current_model(host, kind).unwrap_or_default())
}

fn title(item: Item, host: &dyn Host) -> String {
    match item {
        Item::In => "IN".into(),
        Item::Out => "OUT".into(),
        Item::Block(id) => {
            let name = match id.kind {
                BlockKind::Amp => host.archetype().display_name().to_uppercase(),
                BlockKind::Overdrive | BlockKind::Modulation => {
                    pedal_name(id.kind, host).to_uppercase()
                }
                BlockKind::Cab => "IR".into(),
                BlockKind::SimCab => "CAB".into(),
                BlockKind::Nam => "NAM".into(),
                BlockKind::Delay => "DELAY".into(),
                BlockKind::Reverb => "REVERB".into(),
                BlockKind::Eq => "GRAPHIC EQ".into(),
                BlockKind::Tone => "3-BAND EQ".into(),
                BlockKind::FiveBand => "5-BAND EQ".into(),
                BlockKind::Split => "SPLIT".into(),
            };
            // Copies after the first carry their number, but not a pedal with a name of its own.
            let own_name = pedal_name(id.kind, host) != id.kind.display_name();
            if id.copy > 0 && !own_name {
                format!("{name} {}", id.copy + 1)
            } else {
                name
            }
        }
    }
}

/// Point the host at `item`'s copy before reading anything about it.
fn pick(host: &mut dyn Host, item: Item) {
    if let Item::Block(id) = item {
        host.select(id);
    }
}

/// Whether the selected Split sends its paths back to the sides, not to the centre.
fn by_side(host: &dyn Host) -> bool {
    host.value(Binding::SplitMode) < 0.5
}

/// What the block is set to, in a line or two.
fn detail(item: Item, host: &dyn Host) -> String {
    use amp_ui::Binding as B;
    let fmt = |b: B| b.scale().format(host.value(b));
    let on = |b: B| host.value(b) > 0.5;
    match item {
        Item::In => {
            if on(B::GateOn) {
                format!("Gate {}", fmt(B::GateThreshold))
            } else {
                "Gate off".into()
            }
        }
        Item::Out => {
            let hp = if on(B::HighPassOn) {
                fmt(B::HighPassHz)
            } else {
                "off".into()
            };
            let lp = if on(B::LowPassOn) {
                fmt(B::LowPassHz)
            } else {
                "off".into()
            };
            format!("HP {hp} · LP {lp}")
        }
        Item::Block(id) => match id.kind {
            BlockKind::Amp => faces::amp_subtitle(host.archetype()).into(),
            // A pedal of its own already has its name as the title.
            BlockKind::Overdrive => {
                match current_model(host, id.kind).and_then(|i| amp_ui::PEDAL_KINDS.get(i)) {
                    Some(k) if k.is_booster() => "Boost".into(),
                    Some(k) if k.is_compressor() => "Dynamics".into(),
                    Some(_) if pedal_name(id.kind, host) != id.kind.display_name() => {
                        "Overdrive".into()
                    }
                    _ => fmt(B::PedalType),
                }
            }
            // Short enough for a one-unit tile: "Analog 380", "Digital 2000".
            BlockKind::Delay => format!(
                "{} {:.0}",
                fmt(B::DelayKind),
                B::DelayTime.scale().plain(host.value(B::DelayTime))
            ),
            BlockKind::Cab | BlockKind::Nam => {
                let file = host.file(id.kind);
                let name = id.kind.display_name();
                if file.is_empty() {
                    let none = if id.kind == BlockKind::Nam {
                        "file"
                    } else {
                        name
                    };
                    format!("No {none}")
                } else if file_missing(host, id.kind) {
                    format!("{name} missing")
                } else {
                    // The capture's own name says more than its folder.
                    let name = file.rsplit('/').next().unwrap_or(&file);
                    name.to_string()
                }
            }
            // Side by side they are wider than the tile.
            BlockKind::SimCab => format!(
                "{}\n{}",
                fmt(B::SimCab(SimControl::Box)),
                fmt(B::SimCab(SimControl::Speaker))
            ),
            BlockKind::Reverb => fmt(B::ReverbType),
            // Its tile is half a unit wide.
            BlockKind::Split if by_side(host) => fmt(B::SplitMode),
            BlockKind::Split => fmt(B::SplitCrossover),
            BlockKind::Modulation => id.kind.display_name().into(),
            BlockKind::Tone => {
                if on(B::ToneOn) {
                    "Bass · Mid · Treble".into()
                } else {
                    "Off".into()
                }
            }
            BlockKind::FiveBand => {
                if on(B::FiveBandOn) {
                    "5 bands".into()
                } else {
                    "Off".into()
                }
            }
            BlockKind::Eq => {
                if on(B::EqOn) {
                    "7 bands".into()
                } else {
                    "Off".into()
                }
            }
        },
    }
}

/// `shapes` out of focus. egui has no blur, but it fades every edge over a pixel against
/// aliasing: a wider fade is a blur, for the price of drawing once. Glyphs are pictures and have
/// no such edge: they are spread in faint copies, close enough to merge.
fn blurred(shapes: impl IntoIterator<Item = Shape>, width: f32, ppp: f32) -> Vec<Shape> {
    let options = TessellationOptions {
        feathering_size_in_pixels: (width * ppp).max(1.0),
        prerasterized_discs: false,
        ..Default::default()
    };
    // Text never reaches the tessellator, so it needs no font texture.
    let mut tessellator = Tessellator::new(ppp, options, [1, 1], Vec::new());
    let mut mesh = Mesh::default();
    let mut texts = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Text(text) => {
                for i in 0..GLYPH_COPIES {
                    // A sunflower: even cover of a disc, with no rows to show as lines.
                    let k = (i as f32 + 0.5) / GLYPH_COPIES as f32;
                    let offset = Vec2::angled(i as f32 * 2.4) * (k.sqrt() * width * 0.6);
                    let mut copy = text.clone();
                    copy.pos += offset;
                    copy.opacity_factor *= GLYPH_ALPHA;
                    texts.push(Shape::Text(copy));
                }
            }
            shape => tessellator.tessellate_shape(shape, &mut mesh),
        }
    }
    texts.insert(0, Shape::mesh(mesh));
    texts
}

/// Draw the chain in the space `ui` has left and apply what the musician does.
pub fn chain(ui: &mut Ui, host: &mut dyn Host) {
    let id = ui.scope_id().with("amp-ui-chain");
    let mut view: View = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    // Columns left empty by an older version are not shown, and go with the first change.
    let grid = host.grid().tidied();
    let own = Layout::new(&grid);
    // A block taken out since the last frame cannot stay zoomed.
    if view.focus.is_some_and(|f| own.rect(&grid, f).is_none()) {
        view.focus = None;
    }
    if view.last.is_some_and(|f| own.rect(&grid, f).is_none()) {
        view.last = None;
    }

    let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let nav = Rect::from_min_size(area.min, vec2(area.width(), NAV_H));
    let stage = Rect::from_min_max(pos2(area.left(), nav.bottom()), area.max);

    // The chain view's camera.
    let scale = Camera::over(stage, &own, 0.0).scale;
    let spare = (own.width - (stage.width() - MARGIN) / scale).max(0.0) / 2.0;
    view.pan = view.pan.clamp(-spare, spare);
    let camera = Camera::over(stage, &own, view.pan);

    let ctx = ui.ctx().clone();
    let t = ctx.animate_bool_with_time(id.with("zoom"), view.focus.is_some(), ZOOM_TIME);
    let chain_live = t == 0.0;
    if !chain_live {
        ui.data_mut(|d| d.remove::<Spot>(id.with("open")));
    }
    let open = opened(ui, id, &grid, &own, &camera).filter(|_| chain_live);
    let dragging: Option<(usize, usize)> = ui.data(|d| d.get_temp(id.with("drag")));
    let settled = match open {
        // The room opens where the pointer is; a dragged block is already there.
        Some(o) => {
            let layout = Layout::new(&o.grid);
            let mut camera = Camera::over(stage, &layout, view.pan);
            if dragging.is_none() {
                let x = layout.cell(&o.grid, o.cell.0, o.cell.1).center().x;
                let under = x - (o.at.x - camera.center.x) / camera.scale;
                camera.cam.x = camera.cam.x.clamp(under - OPEN_SLACK, under + OPEN_SLACK);
            }
            (layout, camera)
        }
        None => (own, camera),
    };
    let moving = dragging.and_then(|(r, c)| grid.get(r, c));
    let scene = scene(ui, id, open.map_or(grid, |o| o.grid), open, settled, moving);
    let painter = ui.painter_at(stage);
    let mut new_view = view;

    // Behind the face, the chain stays, faint and blurred. A click there goes back to the chain.
    if t > 0.0 {
        let scratch = LayerId::new(Order::Background, id.with("backdrop"));
        let mut p = painter.clone().with_layer_id(scratch);
        p.multiply_opacity(BACKDROP_ALPHA * t);
        let mut ignored = view;
        draw_chain(ui, host, &p, &scene, &grid, false, &mut ignored, id);
        let sharp = ctx.graphics_mut(|g| std::mem::take(g.entry(scratch)));
        let shapes = sharp.all_entries().map(|s| s.shape.clone());
        painter.extend(blurred(shapes, BACKDROP_BLUR * t, ctx.pixels_per_point()));
    }

    if t < 1.0 {
        // Pan a wide chain with the wheel or by dragging the empty stage.
        if chain_live && spare > 0.0 {
            let response = ui.interact(stage, id.with("pan"), Sense::drag());
            let wheel = if response.hovered() {
                ui.input(|i| i.smooth_scroll_delta)
            } else {
                Vec2::ZERO
            };
            let delta = response.drag_delta().x + wheel.x + wheel.y;
            new_view.pan = (view.pan - delta / scale).clamp(-spare, spare);
        }
        let mut p = painter.clone();
        p.multiply_opacity(1.0 - t);
        if let Some(changed) =
            draw_chain(ui, host, &p, &scene, &grid, chain_live, &mut new_view, id)
        {
            keep_paths(host, &grid, &changed);
            host.set_grid(changed);
            ui.data_mut(|d| d.remove::<Spot>(id.with("open")));
        }
    }

    // The module view: the face grows out of its tile.
    if let Some(item) = view.focus.or(view.last).filter(|_| t > 0.0)
        && let Some(tile) = scene.layout.rect(&scene.grid, item)
    {
        pick(host, item);
        let face = face_of(item, host);
        let s = (stage.width() * ZOOM_FILL.0 / face.width)
            .min(stage.height() * ZOOM_FILL.1 / face.height)
            .min(ZOOM_MAX);
        let full = Rect::from_center_size(stage.center(), vec2(face.width, face.height) * s);
        let from = scene.camera.r(tile);
        let rect = Rect::from_min_max(from.min.lerp(full.min, t), from.max.lerp(full.max, t));
        let mut p = painter.clone();
        p.multiply_opacity(t);
        let xf = Xf {
            origin: rect.min,
            scale: rect.width() / face.width,
        };
        let editable = t == 1.0 && view.focus == Some(item);
        // Registered before the face, so the face's own controls win where they are.
        if editable {
            let back = ui.interact(stage, id.with("backdrop"), Sense::click());
            let outside = back
                .interact_pointer_pos()
                .is_some_and(|at| !rect.contains(at));
            if back.clicked() && outside {
                new_view.focus = None;
            }
            if back.hovered() && back.hover_pos().is_some_and(|at| !rect.contains(at)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        // The face is opaque: the chain behind shows only around it.
        for shape in face.drawing {
            match *shape {
                amp_ui::face::Shape::Rect { rect, radius, .. } => {
                    let r = CornerRadius::same(xf.s(radius).round().min(255.0) as u8);
                    p.rect_filled(xf.r(rect), r, egui::Color32::BLACK);
                }
                amp_ui::face::Shape::Circle { center, radius, .. } => {
                    p.circle_filled(xf.p(center), xf.s(radius), egui::Color32::BLACK);
                }
                _ => {}
            }
        }
        let above = pos2(rect.center().x, rect.top() - 15.0);
        draw_face(
            ui,
            host,
            &Draw {
                p: p.clone(),
                editable,
                stereo: matches!(item, Item::Block(b) if grid.ports(b).is_some()),
            },
            xf,
            &face,
            id.with(item),
        );
        if let Item::Block(block) = item
            && block.kind.can_be_stereo()
            && editable
            && let Some(stereo) =
                mono_stereo(ui, &p, above, grid.ports(block).is_some(), id.with(item))
        {
            let mut g = grid;
            if g.set_ports(block, stereo.then(Ports::default)) {
                host.set_grid(g);
            }
        }
    }

    nav_bar(ui, host, nav, &grid, &mut new_view, t, id);
    if t == 1.0 {
        keys(ui, &grid, &mut new_view);
    }
    // Leave the host on the first copy of each block, or on the one open in the module view,
    // for whatever it draws around the chain (the plugin's and the app's Output).
    for kind in BlockKind::ALL {
        host.select(BlockId::new(kind, 0));
    }
    if let Some(item) = new_view.focus {
        pick(host, item);
    }
    ui.data_mut(|d| d.insert_temp(id, new_view));
}

fn keys(ui: &Ui, grid: &Grid, view: &mut View) {
    let (escape, left, right) = ui.input(|i| {
        (
            i.key_pressed(Key::Escape),
            i.key_pressed(Key::ArrowLeft),
            i.key_pressed(Key::ArrowRight),
        )
    });
    if escape {
        view.focus = None;
    } else if let Some(item) = view.focus {
        let step = if left {
            -1
        } else if right {
            1
        } else {
            return;
        };
        if let Some(next) = neighbour(grid, item, step) {
            view.focus = Some(next);
            view.last = Some(next);
        }
    }
}

fn neighbour(grid: &Grid, item: Item, step: isize) -> Option<Item> {
    let all = items(grid);
    let i = all.iter().position(|&x| x == item)?;
    all.get(i.checked_add_signed(step)?).copied()
}

/// The chain view: wires, tiles, empty cells and the ends. `own` is the musician's chain, without
/// the room the scene may have open. Returns the new one when they changed it.
#[allow(clippy::too_many_arguments)]
fn draw_chain(
    ui: &mut Ui,
    host: &mut dyn Host,
    p: &Painter,
    scene: &Scene,
    own: &Grid,
    live: bool,
    view: &mut View,
    id: Id,
) -> Option<Grid> {
    let (camera, layout, grid) = (&scene.camera, &scene.layout, &scene.grid);
    // With room open the chain on screen is not the musician's: nothing else in it answers.
    let answers = live && scene.open.is_none();
    let s = camera.scale;
    let wires = grid.wires();
    let sums = draw_wires(host, p, camera, layout, grid, &wires);

    let mut changed = None;
    // The ends.
    for (item, rect, present) in [
        (Item::In, layout.input, grid.has_input()),
        (Item::Out, layout.output, grid.has_output()),
    ] {
        let screen = camera.r(rect);
        if present {
            if let Some(action) = tile(ui, host, p, screen, s, item, answers, id.with(item), None) {
                match action {
                    Action::Open => {
                        view.focus = Some(item);
                        view.last = Some(item);
                    }
                    Action::Lift | Action::Swap(..) => {}
                    Action::Remove => {
                        let mut g = *grid;
                        if item == Item::In {
                            g.set_input(false);
                        } else {
                            g.set_output(false);
                        }
                        changed = Some(g);
                    }
                }
            }
        } else if live {
            let label = if item == Item::In { "+ IN" } else { "+ OUT" };
            let b = Rect::from_center_size(screen.center(), vec2(44.0, 22.0));
            if label_button(
                ui,
                p,
                b,
                id.with((item, "add")),
                label,
                FontId::proportional(10.0),
            ) {
                let mut g = *grid;
                if item == Item::In {
                    g.set_input(true);
                } else {
                    g.set_output(true);
                }
                changed = Some(g);
            }
        }
    }

    // Cells, with dragging between them.
    let drag_id = id.with("drag");
    let dragging: Option<(usize, usize)> = ui.data(|d| d.get_temp(drag_id));
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let mut drop_on = None;
    let pluses = pluses(layout, grid);
    // While a block is dragged every + that would take it shows, until one opens.
    if let (Some(from), None) = (dragging, scene.open) {
        for &(q, spot) in &pluses {
            if { *grid }.relocate(from, spot) {
                draw_plus(p, camera.p(q), s, ACCENT, false);
            }
        }
    }
    for r in 0..grid.rows() {
        let Some(span) = grid.span(r) else { continue };
        for c in span.first as usize..=span.last as usize {
            let rect = camera.r(layout.cell(grid, r, c));
            let cell_id = id.with(("cell", r, c));
            if let Some(open) = scene.open.filter(|o| o.cell == (r, c)) {
                let mut p = p.clone();
                p.multiply_opacity(scene.k);
                draw_placeholder(ui, &p, rect, s);
                if dragging.is_none() {
                    let hot = open.grid != *own || ui.rect_contains_pointer(rect);
                    draw_plus(&p, rect.center(), s, ACCENT, hot);
                }
                continue;
            }
            if let (Some(from), Some(at)) = (dragging, pointer)
                && from != (r, c)
                && scene.open.is_none()
                && !grid.is_empty(r, c)
                && rect.contains(at)
            {
                let mut g = *grid;
                let ok = g.move_block(from, (r, c));
                if ok {
                    drop_on = Some((r, c));
                }
                p.rect_stroke(
                    rect.expand(4.0),
                    CornerRadius::same(4),
                    Stroke::new(1.5_f32, if ok { ACCENT } else { OFF }),
                    StrokeKind::Outside,
                );
            }
            match grid.get(r, c) {
                Some(block) => {
                    let item = Item::Block(block);
                    let lifted = scene.open.is_none() && dragging == Some((r, c));
                    let mut tp = p.clone();
                    if lifted {
                        tp.multiply_opacity(0.3);
                    } else if scene.fresh.contains(&block) {
                        tp.multiply_opacity(scene.k);
                    }
                    match tile(ui, host, &tp, rect, s, item, answers, cell_id, Some(grid)) {
                        Some(Action::Lift) => {
                            ui.data_mut(|d| d.insert_temp(drag_id, (r, c)));
                        }
                        Some(Action::Open) => {
                            view.focus = Some(item);
                            view.last = Some(item);
                        }
                        Some(Action::Remove) => {
                            let mut g = *grid;
                            if g.take_out(r, c) {
                                changed = Some(g);
                            }
                        }
                        Some(Action::Swap(kind, i)) => {
                            let mut g = *grid;
                            let target = if kind == block.kind {
                                Some(block)
                            } else {
                                g.replace(r, c, kind)
                            };
                            if let Some(id) = target {
                                if kind == block.kind {
                                    host.select(id);
                                    set_model(host, kind, i);
                                } else {
                                    if kind == BlockKind::Split {
                                        g.give_branch(c);
                                    }
                                    set_up(host, id, i);
                                    changed = Some(g);
                                }
                            }
                        }
                        None => {}
                    }
                    if let Some(ports) = grid.ports(block)
                        && let Some(ports) = port_dots(ui, &tp, rect, s, ports, answers, cell_id)
                    {
                        let mut g = *grid;
                        if g.set_ports(block, Some(ports)) {
                            changed = Some(g);
                        }
                    }
                    if r == 0 && grid.has_split_branch(c) {
                        for side in [-SIDE, SIDE] {
                            let at = pos2(rect.right(), rect.center().y + side * s);
                            tp.circle_filled(at, DOT * s, ACCENT);
                        }
                    }
                }
                None if !grid.is_empty(r, c) => {
                    let mut tp = p.clone();
                    if dragging == Some((r, c)) {
                        tp.multiply_opacity(0.3);
                    }
                    let mut g = *grid;
                    match missing_tile(ui, host, &tp, rect, s, answers, cell_id, grid, r == 0) {
                        Some(Action::Lift) => {
                            ui.data_mut(|d| d.insert_temp(drag_id, (r, c)));
                        }
                        Some(Action::Remove) if g.take_out(r, c) => changed = Some(g),
                        Some(Action::Swap(kind, i)) => {
                            if let Some(id) = g.replace(r, c, kind) {
                                if kind == BlockKind::Split {
                                    g.give_branch(c);
                                }
                                set_up(host, id, i);
                                changed = Some(g);
                            }
                        }
                        _ => {}
                    }
                }
                None => {}
            }
        }
    }

    if live && dragging.is_none() {
        let pluses = match scene.open {
            Some(o) => vec![(o.at, o.spot)],
            None => pluses
                .into_iter()
                .map(|(q, spot)| (camera.p(q), spot))
                .collect(),
        };
        for (at, spot) in pluses {
            let Some(added) = add_here(ui, host, p, at, scene, own, spot, id) else {
                continue;
            };
            let mut g = *own;
            let block = added.and_then(|(kind, _)| own.free_copy(kind));
            if (added.is_none() || block.is_some()) && g.insert(block, spot) {
                if let (Some(block), Some((_, i))) = (block, added) {
                    if block.kind == BlockKind::Split
                        && let Some((_, c)) = g.position(block)
                    {
                        g.give_branch(c);
                    }
                    set_up(host, block, i);
                }
                changed = Some(g);
            }
        }
        // After the +, so that a dry branch's × wins over the one it lies in.
        if let Some(g) = edit_branches(ui, p, scene, id)
            && grid == own
        {
            changed = Some(g);
        }
        for (k, &at) in sums.iter().enumerate() {
            let hit = Rect::from_center_size(at, Vec2::splat(14.0 * s));
            ui.interact(hit, id.with(("sum", k)), Sense::hover())
                .on_hover_text("Stereo into a mono block: left and right are averaged");
        }
    }

    if live {
        mixer(
            ui,
            host,
            p,
            scene,
            own,
            &wires,
            answers && dragging.is_none(),
            id,
        );
    }

    // The tile being dragged follows the pointer; letting go over a cell moves it there.
    if let Some(from) = dragging {
        let released = ui.input(|i| i.pointer.any_released());
        if let (Some(at), Some(block)) = (pointer, own.get(from.0, from.1)) {
            let size = vec2(block.kind.width().units(), 1.0) * UNIT * s;
            let ghost = Rect::from_center_size(at, size);
            let mut gp = ui
                .ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Tooltip, id.with("ghost")));
            gp.multiply_opacity(0.6);
            let item = Item::Block(block);
            pick(host, item);
            let on = face_of(item, host)
                .power
                .is_none_or(|b| host.value(b) > 0.5);
            draw_tile(
                &gp,
                host,
                ghost,
                s,
                item,
                on,
                false,
                own.ports(block).is_some(),
            );
        }
        if released || !live {
            ui.data_mut(|d| d.remove::<(usize, usize)>(drag_id));
            if let (Some(open), true) = (scene.open, released) {
                changed = Some(open.grid);
            } else if let (Some(to), true) = (drop_on, released) {
                let mut g = *grid;
                if g.move_block(from, to) {
                    changed = Some(g);
                }
            }
        }
    }
    changed
}

/// Every place a block can be added, in chain units: an empty stretch of a row has one, and so does
/// each wire between two blocks, on each side of the branches that meet it. Under each block, one
/// more for a branch.
fn pluses(layout: &Layout, grid: &Grid) -> Vec<(Pos2, Spot)> {
    let mut all = Vec::new();
    for row in 0..grid.rows() {
        let Some(span) = grid.span(row) else { continue };
        let (first, last) = (span.first as usize, span.last as usize);
        let y = layout.row_top(row) + UNIT / 2.0;
        let empty = |c: usize| (first..=last).contains(&c) && grid.is_empty(row, c);
        for col in (first..=last).filter(|&c| empty(c) && (c == first || !empty(c - 1))) {
            let end = (col..=last).take_while(|&c| empty(c)).last().unwrap_or(col);
            let col = (col + end) / 2;
            let (x, w) = layout.cols[col];
            all.push((pos2(x + w / 2.0, y), Spot::Cell { row, col }));
        }
        for (col, gap) in layout.gaps.iter().enumerate() {
            if !(first..=last + 1).contains(&col) {
                continue;
            }
            let (before, after) = (col > first && empty(col - 1), empty(col));
            let mut wire = |x: f32, node| all.push((pos2(x, y), Spot::Wire { row, col, node }));
            if row > 0 {
                // A branch's ends are inside where it leaves the main row and comes back.
                if !before && !after {
                    let node = match col {
                        c if c == first => Node::AfterSplit,
                        c if c == last + 1 => Node::BeforeMerge,
                        _ => Node::Between,
                    };
                    let x = if node == Node::Between {
                        (gap.from + gap.to) / 2.0
                    } else {
                        gap.plus(node)
                    };
                    wire(x, node);
                }
                continue;
            }
            if gap.merge.is_some() && !before {
                wire(gap.plus(Node::BeforeMerge), Node::BeforeMerge);
            }
            // A Split's branches leave from the block itself.
            let split = col > 0 && grid.has_split_branch(col - 1);
            if !(split || before && gap.merge.is_none() || after && gap.split.is_none()) {
                wire(gap.plus(Node::Between), Node::Between);
            }
            if gap.split.is_some() && !after {
                wire(gap.plus(Node::AfterSplit), Node::AfterSplit);
            }
        }
        for col in first..=last {
            if grid
                .get(row, col)
                .is_some_and(|b| b.kind != BlockKind::Split)
            {
                let (x, w) = layout.cols[col];
                let at = pos2(x + w / 2.0, layout.row_top(row) + UNIT + PLUS_DROP);
                all.push((at, Spot::Below { row, col }));
            }
        }
    }
    all
}

fn draw_plus(p: &Painter, c: Pos2, s: f32, colour: egui::Color32, hot: bool) {
    let r = (PLUS * s).max(6.5) * if hot { 1.35 } else { 1.0 };
    let (fill, ink) = if hot {
        (ACCENT, egui::Color32::BLACK)
    } else {
        (egui::Color32::BLACK, colour)
    };
    p.circle(c, r, fill, Stroke::new(1.2_f32, colour));
    let (u, stroke) = (r * 0.5, Stroke::new(1.4_f32, ink));
    p.line_segment([c - vec2(u, 0.0), c + vec2(u, 0.0)], stroke);
    p.line_segment([c - vec2(0.0, u), c + vec2(0.0, u)], stroke);
}

/// Where a block is about to go: its outline and its texts as grey bars, breathing.
fn draw_placeholder(ui: &Ui, p: &Painter, rect: Rect, s: f32) {
    let breath = (ui.input(|i| i.time) * 4.0).sin() as f32;
    ui.ctx().request_repaint();
    let corner = CornerRadius::same((6.0 * s) as u8);
    p.rect_filled(rect, corner, egui::Color32::BLACK);
    p.rect_filled(rect, corner, ACCENT.gamma_multiply(0.09 + 0.03 * breath));
    let mut outline = Vec::new();
    let round = RoundedRect::new(rect.shrink(1.0), 6.0 * s);
    path::rounded_rectangle(&mut outline, round);
    outline.extend(outline.first().copied());
    let stroke = Stroke::new(1.5_f32, ACCENT);
    p.extend(Shape::dashed_line(&outline, stroke, 5.0 * s, 4.0 * s));
    let grey = WHITE.gamma_multiply(0.16 + 0.06 * breath);
    let (pad, h) = (9.0 * s, 7.0 * s);
    for (y, w) in [(rect.top() + pad, 0.45), (rect.bottom() - pad - h, 0.6)] {
        let bar = Rect::from_min_size(
            pos2(rect.left() + pad, y),
            vec2((rect.width() - 2.0 * pad).max(0.0) * w, h),
        );
        p.rect_filled(bar, CornerRadius::same(2), grey);
    }
    p.circle_filled(
        pos2(rect.right() - pad - h / 2.0, rect.top() + pad + h / 2.0),
        h / 2.0,
        grey,
    );
}

/// The + at `at`, hidden until the pointer comes near; resting on it opens its room, and then the
/// whole placeholder answers. Returns what was chosen in its menu: a
/// block, or `None` for a branch with nothing in it.
#[allow(clippy::too_many_arguments)]
fn add_here(
    ui: &mut Ui,
    host: &dyn Host,
    p: &Painter,
    at: Pos2,
    scene: &Scene,
    grid: &Grid,
    spot: Spot,
    id: Id,
) -> Option<Option<(BlockKind, usize)>> {
    let s = scene.camera.scale;
    let open_id = id.with("open");
    let id = id.with(("plus", spot));
    let below = matches!(spot, Spot::Below { .. });
    let main = matches!(spot, Spot::Cell { row: 0, .. } | Spot::Wire { row: 0, .. });
    let blocks = BlockKind::ALL
        .into_iter()
        .any(|kind| grid.free_copy(kind).is_some());
    let mut trial = *grid;
    let refused = if !trial.insert(None, spot) {
        Some(if below {
            "The chain is full: 4 rows at most"
        } else {
            "The chain is full: 8 columns at most"
        })
    } else if !blocks && !below {
        Some("Every block is already in the chain")
    } else {
        None
    };
    let mut hit = Rect::from_center_size(at, Vec2::splat((28.0 * s).max(20.0)));
    if let Spot::Cell { row, col } = spot {
        hit = scene.camera.r(scene.layout.cell(grid, row, col));
    }
    if let Some(open) = scene.open {
        let (layout, camera) = &scene.settled;
        hit = hit.union(camera.r(layout.cell(&open.grid, open.cell.0, open.cell.1)));
    }
    let sense = if refused.is_none() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(hit, id, sense);
    let menu = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    if scene.open.is_some() {
        if !menu && !response.clicked() && !ui.rect_contains_pointer(hit) {
            ui.data_mut(|d| d.remove::<Spot>(open_id));
        }
    } else {
        // Only a pointer that came to rest there: not one on its way past, nor a still one that the
        // chain slid under.
        let rests = refused.is_none() && response.hovered() && scene.k == 1.0;
        let (still, since) = ui.input(|i| {
            let still = i.pointer.time_since_last_movement();
            (still, i.time - f64::from(still))
        });
        if rests && since > scene.stops {
            let left = (OPEN_AFTER - still).max(0.0);
            ui.ctx().request_repaint_after_secs(left);
        }
        if rests && since > scene.stops && still >= OPEN_AFTER || response.clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, spot));
            ui.ctx().request_repaint();
        }
        let around = Rect::from_center_size(at, Vec2::splat(PLUS_NEAR * s * 2.0));
        let near = ui.rect_contains_pointer(around);
        let shown = ui.ctx().animate_bool(id.with("near"), near);
        if shown > 0.0 {
            let mut p = p.clone();
            p.multiply_opacity(shown);
            let colour = if refused.is_some() { OFF } else { GREY };
            draw_plus(&p, at, s, colour, false);
        }
    }
    if let Some(why) = refused {
        response = response.on_hover_text(why);
    }
    egui::Popup::menu(&response)
        .show(|ui| {
            let picked = block_menu(ui, host, grid, None, main).map(Some);
            if below && ui.button("Dry signal").clicked() {
                ui.close();
                return Some(None);
            }
            picked
        })?
        .inner
}

/// After a change from `old` to `new`, the level and pan of each branch follow it to its new row; a
/// new branch starts from the defaults.
fn keep_paths(host: &mut dyn Host, old: &Grid, new: &Grid) {
    let from = new.rows_from(old);
    for binding in [Binding::PathLevel, Binding::PathPan] {
        let was: [f32; amp_ui::grid::MAX_ROWS] =
            std::array::from_fn(|r| host.value(binding(r as u8)));
        for (row, from) in from.into_iter().enumerate() {
            let b = binding(row as u8);
            let value = from.map_or(b.default_travel(), |r| was[r]);
            if value != was[row] {
                gesture(host, b, value);
            }
        }
    }
}

/// The branches' own controls: a dot at each corner, dragged sideways to move where the branch
/// splits off or merges back, and × on one with nothing in it.
fn edit_branches(ui: &mut Ui, p: &Painter, scene: &Scene, id: Id) -> Option<Grid> {
    let (camera, layout, grid) = (&scene.camera, &scene.layout, &scene.grid);
    let s = camera.scale;
    let mut changed = None;
    for r in 1..grid.rows() {
        let Some(span) = grid.span(r) else { continue };
        let (first, last) = (span.first as usize, span.last as usize);
        let y = layout.row_top(r) + UNIT / 2.0;
        let start = layout.gaps[first].split.unwrap_or_default();
        let end = layout.gaps[last + 1].merge.unwrap_or_default();
        for (is_end, x) in [(false, start), (true, end)] {
            // A Split's branch starts at the Split.
            if !is_end && first > 0 && grid.has_split_branch(first - 1) {
                continue;
            }
            let c = camera.p(pos2(x, y));
            let hit = Rect::from_center_size(c, Vec2::splat((16.0 * s).max(14.0)));
            let response = ui
                .interact(hit, id.with(("corner", r, is_end)), Sense::drag())
                .on_hover_text(if is_end {
                    "Drag to move where the branch merges back"
                } else {
                    "Drag to move where the branch splits off"
                });
            let hot = response.hovered() || response.dragged();
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            p.circle_filled(c, DOT * s * if hot { 1.6 } else { 1.0 }, ACCENT);
            let Some(at) = response
                .interact_pointer_pos()
                .filter(|_| response.dragged())
            else {
                continue;
            };
            // To the wire nearest the pointer, among those its blocks leave free.
            let (layout, camera) = &scene.settled;
            let distance = |k: usize| {
                let gap = &layout.gaps[k];
                (camera.p(pos2((gap.from + gap.to) / 2.0, y)).x - at.x).abs()
            };
            let here = distance(if is_end { last + 1 } else { first });
            let best = (0..grid.cols())
                .filter_map(|c| {
                    let mut next = span;
                    *(if is_end {
                        &mut next.last
                    } else {
                        &mut next.first
                    }) = c as u8;
                    let mut g = *grid;
                    let ok = next != span && g.set_span(r, next);
                    ok.then(|| (distance(if is_end { c + 1 } else { c }), g))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            // The wires move as the branch does: only a clear step, or it would flicker.
            if let Some((d, g)) = best
                && d + 20.0 * s < here
            {
                changed = Some(g);
            }
        }
        let opened =
            matches!(scene.open, Some(o) if o.cell.0 == r && matches!(o.spot, Spot::Below { .. }));
        if !opened && (first..=last).all(|c| grid.is_empty(r, c)) {
            let at = camera.p(pos2(layout.cols[first].0 + 10.0, y - 26.0));
            p.text(
                at,
                Align2::LEFT_CENTER,
                "DRY",
                FontId::proportional((9.5 * s).max(8.0)),
                GREY,
            );
            let rect = Rect::from_center_size(at + vec2(36.0 * s.max(0.8), 0.0), Vec2::splat(18.0));
            let font = FontId::proportional(10.0);
            if label_button(ui, p, rect, id.with(("row-", r)), "×", font) {
                let mut g = *grid;
                if g.remove_branch(r) {
                    changed = Some(g.tidied());
                }
            }
        }
    }
    changed
}

/// Each row's level and pan, where it comes back: a small knob drawn on the wire, amber once one of
/// them is set. Under the pointer it opens into the two of them, level over the wire and pan under
/// it. The main row has its own before Out, while there is a branch to balance it with or once they
/// are set, and the left path of a Split where it meets the right one again. A path of a Split
/// shows the place it ends up, which starts from its own side.
#[allow(clippy::too_many_arguments)]
fn mixer(
    ui: &mut Ui,
    host: &mut dyn Host,
    p: &Painter,
    scene: &Scene,
    own: &Grid,
    wires: &Wires,
    answers: bool,
    id: Id,
) {
    let (camera, layout, grid) = (&scene.camera, &scene.layout, &scene.grid);
    let s = camera.scale;
    let ctx = ui.ctx().clone();
    let after = |col: usize| layout.gaps[col + 1].from + MIX / 2.0;
    // Each one's row and place on it, its bindings, and the side of a Split it brings back.
    let mut marks = Vec::new();
    for (r, path) in grid.rows_from(own).into_iter().enumerate() {
        // A row just opened has none yet.
        let (Some(span), Some(path)) = (grid.span(r), path) else {
            continue;
        };
        // The main row's acts on it alone where a branch joins it at Out.
        let x = if r == 0 && layout.gaps[grid.cols()].merge.is_none() {
            layout.output.left() - MIX / 2.0
        } else {
            after(span.last as usize)
        };
        let (level, pan) = (Binding::PathLevel(path as u8), Binding::PathPan(path as u8));
        marks.push((
            r,
            x,
            level,
            pan,
            wires.lane(r).map(|l| (true, l)),
            id.with(("mix", path)),
        ));
    }
    for split in 0..BlockKind::Split.copies() {
        let Some(end) = wires.left_end(usize::from(split)) else {
            continue;
        };
        let Some(span) = grid.span(usize::from(end.row)) else {
            continue;
        };
        let (level, pan) = (Binding::SplitLeftPathLevel, Binding::SplitLeftPathPan);
        let right = false;
        let (x, id) = (after(span.last as usize), id.with(("mix left", split)));
        marks.push((
            0,
            x,
            level,
            pan,
            Some((end.sided, Lane { split, right })),
            id,
        ));
    }
    for (r, x, level, pan, lane, id) in marks {
        let mut from = 0.0;
        if let Some((sided, lane)) = lane {
            host.select(BlockId::new(BlockKind::Split, lane.split));
            if sided && by_side(host) {
                from = amp_core::SplitMode::Sides.home(lane.right);
            }
        }
        let set = [level, pan]
            .iter()
            .any(|&b| host.value(b) != b.default_travel());
        if level == Binding::PathLevel(0) && own.rows() == 1 && !set {
            continue;
        }
        let at = camera.p(pos2(x, layout.row_top(r) + UNIT / 2.0));

        // Open while the pointer is on the mark or on the knobs, or turns one.
        let hit = Rect::from_center_size(at, Vec2::splat((20.0 * s).max(18.0)));
        let d = (DIAL * s).max(28.0);
        // From the wire to a knob's centre, past the two lines of a stereo one.
        let off = (SIDE + 3.0) * s + d / 2.0;
        let panel = Rect::from_center_size(at, vec2(d + 8.0, 2.0 * off + d + 2.0 * CAPTION));
        let was: bool = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let turning = [level, pan]
            .iter()
            .any(|&b| ctx.is_being_dragged(id.with(b)));
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let on = pointer.is_some_and(|q| panel.union(hit).contains(q));
        let open = answers && (turning || ui.rect_contains_pointer(hit) || was && on);
        ui.data_mut(|d| d.insert_temp(id, open));
        let k = ctx.animate_bool_with_time(id.with("open"), open, 0.14);

        let ring = if set || open { ACCENT } else { GREY };
        let (radius, value) = (MARK * s, host.value(level));
        p.circle(at, radius, BLACK, Stroke::new(1.3_f32, ring));
        let tip = at + turn(value) * (radius - 1.5);
        p.line_segment([at, tip], Stroke::new(1.5_f32, WHITE));
        if k == 0.0 {
            continue;
        }
        // They come out of the mark, over what is beside it.
        egui::Area::new(id.with("knobs"))
            .order(Order::Foreground)
            .fixed_pos(panel.min)
            .constrain(false)
            .show(&ctx, |ui| {
                ui.allocate_rect(panel, Sense::hover());
                let mut p = ui.painter().clone();
                p.multiply_opacity(k);
                for (side, binding, name) in [(-1.0, level, "VOL"), (1.0, pan, "PAN")] {
                    let c = at + vec2(0.0, side * off * (0.5 + 0.5 * k));
                    let rect = Rect::from_center_size(c, Vec2::splat(d));
                    let id = id.with(binding);
                    dial(ui, host, &p, rect, id, binding, from, name, side);
                }
            });
    }
}

/// Which way a knob at `v` (0 to 1) points.
fn turn(v: f32) -> Vec2 {
    Vec2::angled((-90.0 - SWEEP / 2.0 + v * SWEEP).to_radians())
}

/// A knob in outline, dragged up or down, with an arc for how far it is: a level's from its
/// lowest, a pan's from the centre. Its name is over it or under it (`side`, −1 or 1), or its value
/// under the pointer and once it is set. A pan is shown as where it takes a path that starts at `from`.
#[allow(clippy::too_many_arguments)]
fn dial(
    ui: &mut Ui,
    host: &mut dyn Host,
    p: &Painter,
    rect: Rect,
    id: Id,
    binding: Binding,
    from: f32,
    name: &str,
    side: f32,
) {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let default = binding.default_travel();
    let mut value = host.value(binding);
    if response.drag_started() {
        host.begin(binding);
    }
    if response.dragged() {
        value = (value - response.drag_delta().y / DRAG_RANGE).clamp(0.0, 1.0);
        host.set(binding, value);
    }
    if response.drag_stopped() {
        host.end(binding);
    }
    if response.double_clicked() {
        value = default;
        gesture(host, binding, value);
    }
    let busy = response.hovered() || response.dragged();
    let scale = binding.scale();
    let (shown, rest) = if matches!(binding, Binding::PathPan(_)) {
        let place = amp_core::mix::pan_from(from, scale.plain(value));
        (scale.travel(place), 0.5)
    } else {
        (value, 0.0)
    };

    let (c, r) = (rect.center(), rect.width() / 2.0 - 2.0);
    p.circle_filled(c, r + 2.0, BLACK);
    let arc = |a: f32, b: f32, stroke: Stroke| {
        let points = (0..=32).map(|i| c + turn(egui::lerp(a..=b, i as f32 / 32.0)) * r);
        p.add(Shape::line(points.collect(), stroke));
    };
    arc(0.0, 1.0, Stroke::new(2.0_f32, RULE));
    arc(rest, shown, Stroke::new(2.0_f32, ACCENT));
    let ring = if busy { ACCENT } else { WHITE };
    p.circle_stroke(c, r - 4.5, Stroke::new(1.4_f32, ring));
    let hand = [c + turn(shown) * (r * 0.25), c + turn(shown) * (r - 7.5)];
    p.line_segment(hand, Stroke::new(1.8_f32, WHITE));

    let text_at = c + vec2(0.0, side * (rect.height() + CAPTION) / 2.0);
    let (text, font, ink) = if busy || value != default {
        (scale.format(shown), FontId::monospace(10.0), WHITE)
    } else {
        (name.to_owned(), FontId::proportional(9.5), GREY)
    };
    p.text(text_at, Align2::CENTER_CENTER, text, font, ink);
}

/// Lines between two points of the chain, in its units.
struct Pen<'a> {
    p: &'a Painter,
    camera: &'a Camera,
}

impl Pen<'_> {
    fn line(&self, points: &[Pos2], colour: egui::Color32) {
        let points = points.iter().map(|&q| self.camera.p(q)).collect();
        self.p
            .add(Shape::line(points, Stroke::new(1.3_f32, colour)));
    }

    /// Along `y`, from `a` to `b` (x and offset from `y`), with the step in the middle.
    fn strand(&self, y: f32, a: (f32, f32), b: (f32, f32), colour: egui::Color32) {
        let mid = (a.0 + b.0) / 2.0;
        let half = ((b.1 - a.1).abs() / 2.0).min((b.0 - a.0) / 2.0);
        self.line(
            &[
                pos2(a.0, y + a.1),
                pos2(mid - half, y + a.1),
                pos2(mid + half, y + b.1),
                pos2(b.0, y + b.1),
            ],
            colour,
        );
    }

    /// Both sides of a stereo wire, straight.
    fn pair(&self, y: f32, a: f32, b: f32, colour: egui::Color32) {
        for side in [-SIDE, SIDE] {
            self.line(&[pos2(a, y + side), pos2(b, y + side)], colour);
        }
    }
}

/// Every wire: single where the signal is mono, double where it is stereo. Returns where a
/// stereo wire is summed into a mono block, on screen.
fn draw_wires(
    host: &mut dyn Host,
    p: &Painter,
    camera: &Camera,
    layout: &Layout,
    grid: &Grid,
    wires: &Wires,
) -> Vec<Pos2> {
    let pen = Pen { p, camera };
    let cols = grid.cols();
    let y_of = |r: usize| layout.row_top(r) + UNIT / 2.0;
    // Where the main row changes before a column, and where branches leave it and join it.
    let mid = |c: usize| {
        let gap = &layout.gaps[c];
        gap.merge.or(gap.split).unwrap_or((gap.from + gap.to) / 2.0)
    };
    let leave = |c: usize| layout.gaps[c].split.unwrap_or(mid(c));
    let join = |c: usize| layout.gaps[c].merge.unwrap_or(mid(c));
    let left = |r: usize, c: usize| match layout.cols.get(c) {
        None => layout.output.left(),
        Some(&(x, _)) if grid.is_empty(r, c) => x,
        _ => layout.cell(grid, r, c).left(),
    };
    let right = |r: usize, c: usize| {
        let (x, w) = layout.cols[c];
        if grid.is_empty(r, c) {
            x + w
        } else {
            layout.cell(grid, r, c).right()
        }
    };
    // Whether a path comes back to a side of its own.
    let mut to_side = [false; amp_ui::grid::MAX_ROWS];
    for (row, to_side) in to_side.iter_mut().enumerate().skip(1) {
        if let Some(lane) = wires.lane(row) {
            host.select(BlockId::new(BlockKind::Split, lane.split));
            *to_side = by_side(host);
        }
    }
    let joins = |c: usize| {
        (1..grid.rows()).filter(move |&r| grid.span(r).is_some_and(|s| s.last as usize + 1 == c))
    };

    // Out of the block in column `c` and up to `end`: straight if stereo, else to `to`.
    let depart = |r: usize, c: usize, end: f32, to: &[f32]| {
        let (y, x) = (y_of(r), right(r, c));
        if r == 0 && grid.has_split_branch(c) {
            pen.strand(y, (x, -SIDE), (end, 0.0), GREY);
        } else if wires.after(r, c) {
            pen.pair(y, x, end, ACCENT);
        } else {
            let from = match grid.get(r, c).and_then(|id| grid.ports(id)) {
                Some(ports) if ports.output == Side::Left => -SIDE,
                Some(_) => SIDE,
                None => 0.0,
            };
            for &to in to {
                pen.strand(y, (x, from), (end, to), GREY);
            }
        }
    };
    let mut sums = Vec::new();
    // Into column `c` (Out after the last) from `start`.
    let mut arrive = |r: usize, c: usize, start: f32, wide: bool| {
        let (y, x) = (y_of(r), left(r, c));
        let block = (c < cols).then(|| grid.get(r, c)).flatten();
        if let Some(ports) = block.and_then(|id| grid.ports(id)) {
            for (side, on) in [(-SIDE, ports.input.left()), (SIDE, ports.input.right())] {
                if wide {
                    let colour = if on { ACCENT } else { DIM };
                    pen.line(&[pos2(start, y + side), pos2(x, y + side)], colour);
                } else if on {
                    pen.strand(y, (start, 0.0), (x, side), GREY);
                }
            }
        } else if !wide {
            pen.line(&[pos2(start, y), pos2(x, y)], GREY);
        } else if block.is_some_and(|id| id.kind != BlockKind::Split) {
            let at = x - 5.0;
            for side in [-SIDE, SIDE] {
                pen.line(&[pos2(start, y + side), pos2(at, y)], ACCENT);
            }
            sums.push(camera.p(pos2(at, y)));
        } else {
            pen.pair(y, start, x, ACCENT);
        }
    };

    for r in 0..grid.rows() {
        let Some(span) = grid.span(r) else { continue };
        for c in span.first as usize..=span.last as usize {
            // Under an empty cell the wire runs on.
            if grid.is_empty(r, c) {
                let (a, b, y) = (left(r, c), right(r, c), y_of(r));
                if wires.before(r, c) {
                    pen.pair(y, a, b, ACCENT.gamma_multiply(0.4));
                } else {
                    pen.line(&[pos2(a, y), pos2(b, y)], DIM);
                }
            }
            if c > span.first as usize && r > 0 {
                depart(r, c - 1, mid(c), &[0.0]);
                arrive(r, c, mid(c), wires.before(r, c));
            }
        }
    }
    let y = y_of(0);
    for c in 0..=cols {
        // At Out, a branch still to join is panned, so the main row is stereo from there.
        let joined = joins(c).next().is_some();
        let wide = if c < cols {
            wires.before(0, c)
        } else {
            wires.after(0, cols - 1) || joined
        };
        if c == 0 {
            pen.line(&[pos2(layout.input.right(), y), pos2(mid(0), y)], GREY);
        } else {
            let to: &[f32] = if !wide {
                &[0.0]
            } else if joins(c).any(|r| to_side[r]) {
                &[-SIDE]
            } else {
                &[-SIDE, SIDE]
            };
            depart(0, c - 1, mid(c), to);
        }
        arrive(0, c, mid(c), wide);
    }
    // Branches: down from the main row before their span, up after it. A stereo one goes down
    // and up as two lines that do not cross.
    let d = SIDE / 2.0;
    for (r, &own_side) in to_side.iter().enumerate().take(grid.rows()).skip(1) {
        let Some(span) = grid.span(r) else { continue };
        let (first, last) = (span.first as usize, span.last as usize);
        let yr = y_of(r);
        let m = leave(first);
        if first > 0 && grid.has_split_branch(first - 1) {
            let x = right(0, first - 1);
            let points = [pos2(x, y + SIDE), pos2(m, y + SIDE), pos2(m, yr)];
            pen.line(&points, GREY);
            arrive(r, first, m, false);
        } else if wires.before(r, first) {
            pen.line(&[pos2(m + d, y - SIDE), pos2(m + d, yr - SIDE)], ACCENT);
            let points = [
                pos2(m - d, y + SIDE),
                pos2(m - d, yr + SIDE),
                pos2(m + d, yr + SIDE),
            ];
            pen.line(&points, ACCENT);
            arrive(r, first, m + d, true);
        } else {
            pen.line(&[pos2(m, y), pos2(m, yr)], GREY);
            arrive(r, first, m, false);
        }
        let m = join(last + 1);
        if wires.after(r, last) {
            depart(r, last, m - d, &[]);
            pen.line(&[pos2(m - d, yr - SIDE), pos2(m - d, y - SIDE)], ACCENT);
            let points = [
                pos2(m - d, yr + SIDE),
                pos2(m + d, yr + SIDE),
                pos2(m + d, y + SIDE),
            ];
            pen.line(&points, ACCENT);
        } else {
            depart(r, last, m, &[0.0]);
            let wide = last + 1 == cols || wires.before(0, last + 1);
            let up = match (wide, own_side) {
                (false, _) => 0.0,
                (true, true) => SIDE,
                (true, false) => -SIDE,
            };
            pen.line(&[pos2(m, yr), pos2(m, y + up)], GREY);
        }
    }
    for &at in &sums {
        let radius = 5.0 * camera.scale;
        p.circle(
            at,
            radius,
            egui::Color32::BLACK,
            Stroke::new(1.2_f32, ACCENT),
        );
        let font = FontId::proportional((8.0 * camera.scale).max(7.0));
        p.text(at, Align2::CENTER_CENTER, "Σ", font, ACCENT);
    }
    sums
}

/// The dots of a block with two sides, each in the middle of its half of the edge: the whole
/// half takes the click. Returns the ports after it.
fn port_dots(
    ui: &mut Ui,
    p: &Painter,
    rect: Rect,
    s: f32,
    ports: Ports,
    live: bool,
    id: Id,
) -> Option<Ports> {
    let mut changed = None;
    for (output, port) in [(false, ports.input), (true, ports.output)] {
        for (side, on) in [(Side::Left, port.left()), (Side::Right, port.right())] {
            let (x, inward) = if output {
                (rect.right(), -1.0)
            } else {
                (rect.left(), 1.0)
            };
            let up = if side == Side::Left { -1.0 } else { 1.0 };
            let c = pos2(x, rect.center().y + up * SIDE * s);
            // Clear of the light and the × in the corners.
            let hit = Rect::from_two_pos(
                pos2(x + inward * 5.0 * s, rect.center().y),
                pos2(
                    x - inward * 12.0 * s,
                    rect.center().y + up * rect.height() / 2.0,
                ),
            );
            let (letter, name) = if side == Side::Left {
                ("L", "Left")
            } else {
                ("R", "Right")
            };
            let response = live.then(|| {
                let end = if output { "output" } else { "input" };
                let turn = if on { "off" } else { "on" };
                ui.interact(hit, id.with(("port", output, letter)), Sense::click())
                    .on_hover_text(format!("{name} {end}: click to turn it {turn}"))
            });
            let hot = response.as_ref().is_some_and(Response::hovered);
            let radius = DOT * s * if hot { 1.35 } else { 1.0 };
            if on {
                p.circle_filled(c, radius, ACCENT);
            } else {
                let edge = if hot { ACCENT } else { OFF };
                p.circle(c, radius, egui::Color32::BLACK, Stroke::new(1.4_f32, edge));
            }
            if hot {
                p.text(
                    c + vec2(inward * 11.0 * s, 0.0),
                    Align2::CENTER_CENTER,
                    letter,
                    FontId::proportional((10.0 * s).max(9.0)),
                    ACCENT,
                );
            }
            if response.is_some_and(|r| r.clicked()) {
                let port = port.toggled(side);
                changed = Some(if output {
                    Ports {
                        output: port,
                        ..ports
                    }
                } else {
                    Ports {
                        input: port,
                        ..ports
                    }
                });
            }
        }
    }
    changed
}

/// Mono or Stereo for the block open in the module view, above its face.
fn mono_stereo(ui: &mut Ui, p: &Painter, center: Pos2, stereo: bool, id: Id) -> Option<bool> {
    let mut picked = None;
    let size = vec2(64.0, 20.0);
    for (k, (label, wide)) in [("MONO", false), ("STEREO", true)].into_iter().enumerate() {
        let x = center.x + (k as f32 - 0.5) * (size.x + 4.0);
        let rect = Rect::from_center_size(pos2(x, center.y), size);
        let response = ui.interact(rect, id.with(("stereo", wide)), Sense::click());
        let on = stereo == wide;
        let edge = if on || response.hovered() {
            WHITE
        } else {
            BORDER
        };
        p.rect(
            rect,
            CornerRadius::same(2),
            egui::Color32::BLACK,
            Stroke::new(1.0_f32, edge),
            StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.0),
            if on { ACCENT } else { GREY },
        );
        if response.clicked() && !on {
            picked = Some(wide);
        }
    }
    picked
}

/// Where a tile's power light and × go: top right and bottom right on a wide tile; on a
/// narrow one (In, Out) the light at the bottom and the × at the top right.
struct Spots {
    narrow: bool,
    power: Pos2,
    remove: Pos2,
    radius: f32,
}

fn spots(rect: Rect, s: f32) -> Spots {
    let pad = 8.0 * s;
    let radius = (7.0 * s).max(5.0);
    let narrow = rect.width() < 70.0 * s;
    if narrow {
        Spots {
            narrow,
            power: pos2(rect.center().x, rect.bottom() - pad - radius),
            remove: pos2(
                rect.right() - pad * 0.6 - radius * 0.6,
                rect.top() + pad + radius * 0.6,
            ),
            radius,
        }
    } else {
        Spots {
            narrow,
            power: pos2(rect.right() - pad - radius, rect.top() + pad + radius),
            remove: pos2(rect.right() - pad - radius, rect.bottom() - pad - radius),
            radius,
        }
    }
}

enum Action {
    Open,
    /// A drag started on the tile.
    Lift,
    Remove,
    /// Another model chosen from the right-click menu: its kind and its place in that kind's list.
    Swap(BlockKind, usize),
}

/// The models a block of `kind` can be, by name.
fn models(host: &dyn Host, kind: BlockKind) -> Vec<String> {
    let steps = |b: Binding| match b.scale() {
        amp_ui::Scale::Steps(names) => names.iter().map(|n| n.to_string()).collect(),
        _ => Vec::new(),
    };
    match kind {
        BlockKind::Overdrive => steps(Binding::PedalType),
        BlockKind::Amp => Archetype::ALL.map(|a| a.display_name().to_string()).into(),
        BlockKind::Cab => std::iter::once(NO_FILE.to_string())
            .chain(host.files(kind).iter().cloned())
            .collect(),
        BlockKind::SimCab => steps(Binding::SimCab(SimControl::Box)),
        BlockKind::Delay => steps(Binding::DelayKind),
        BlockKind::Reverb => steps(Binding::ReverbType),
        BlockKind::Modulation => steps(Binding::ModKind),
        // The files are chosen on its face: there can be hundreds.
        BlockKind::Nam => vec!["Capture".into()],
        BlockKind::Eq => vec!["7 bands".into()],
        BlockKind::Tone => vec!["Bass, Mid, Treble".into()],
        BlockKind::FiveBand => vec!["5 bands".into()],
        BlockKind::Split => steps(Binding::SplitMode),
    }
}

/// Which of [`models`] the selected copy of `kind` is set to.
fn current_model(host: &dyn Host, kind: BlockKind) -> Option<usize> {
    let step = |b: Binding| Some(b.scale().plain(host.value(b)) as usize);
    match kind {
        BlockKind::Overdrive => step(Binding::PedalType),
        BlockKind::Amp => Archetype::ALL.iter().position(|a| *a == host.archetype()),
        BlockKind::Cab if host.file(kind).is_empty() => Some(0),
        BlockKind::Cab => host
            .files(kind)
            .iter()
            .position(|n| *n == host.file(kind))
            .map(|i| i + 1),
        BlockKind::SimCab => step(Binding::SimCab(SimControl::Box)),
        BlockKind::Delay => step(Binding::DelayKind),
        BlockKind::Reverb => step(Binding::ReverbType),
        BlockKind::Modulation => step(Binding::ModKind),
        BlockKind::Split => step(Binding::SplitMode),
        BlockKind::Nam | BlockKind::Eq | BlockKind::Tone | BlockKind::FiveBand => Some(0),
    }
}

/// Set the selected copy of `kind` to model `i`. Another pedal starts from its own defaults.
fn set_model(host: &mut dyn Host, kind: BlockKind, i: usize) {
    if pedal_name(kind, host) != faces::pedal_name(kind, i) {
        let face = faces::face(kind, host.archetype(), i);
        for b in face.controls.iter().filter_map(|c| c.binding) {
            if face.power != Some(b) {
                gesture(host, b, b.default_travel());
            }
        }
    }
    let step = |host: &mut dyn Host, b: Binding| gesture(host, b, b.scale().travel(i as f32));
    match kind {
        BlockKind::Overdrive => step(host, Binding::PedalType),
        BlockKind::Amp => host.set_archetype(Archetype::ALL[i]),
        BlockKind::Cab => {
            let name = i
                .checked_sub(1)
                .map_or(String::new(), |i| host.files(kind)[i].clone());
            host.select_file(kind, &name);
        }
        BlockKind::SimCab => step(host, Binding::SimCab(SimControl::Box)),
        BlockKind::Delay => step(host, Binding::DelayKind),
        BlockKind::Reverb => step(host, Binding::ReverbType),
        BlockKind::Modulation => step(host, Binding::ModKind),
        BlockKind::Split => step(host, Binding::SplitMode),
        BlockKind::Nam | BlockKind::Eq | BlockKind::Tone | BlockKind::FiveBand => {}
    }
}

/// Set up a block just put in the grid: model `i`, and on, not bypassed.
fn set_up(host: &mut dyn Host, block: BlockId, i: usize) {
    host.select(block);
    set_model(host, block.kind, i);
    if let Some(power) = block_face(block.kind, host).power {
        gesture(host, power, 1.0);
    }
}

/// The menu to choose a block: a category per kind, its models inside. `here` is the kind of
/// the block already in the cell, if any, and `main` whether that is on the main row, the only
/// one a Split can sit on. Returns the kind and the model's place in its list.
fn block_menu(
    ui: &mut Ui,
    host: &dyn Host,
    grid: &Grid,
    here: Option<BlockKind>,
    main: bool,
) -> Option<(BlockKind, usize)> {
    let mut picked = None;
    for kind in BlockKind::ALL {
        // The EQ pedals share one category, drawn with the graphic one.
        if matches!(kind, BlockKind::Tone | BlockKind::FiveBand)
            || (kind == BlockKind::Split && !main)
        {
            continue;
        }
        if kind == BlockKind::Eq {
            let open = |k: BlockKind| here == Some(k) || grid.free_copy(k).is_some();
            ui.menu_button("EQ", |ui| {
                for k in [BlockKind::Eq, BlockKind::FiveBand, BlockKind::Tone] {
                    let label = if open(k) {
                        k.display_name().to_string()
                    } else {
                        format!("{}  ·  all {} copies used", k.display_name(), k.copies())
                    };
                    if ui
                        .add_enabled(open(k), egui::Button::selectable(here == Some(k), label))
                        .clicked()
                    {
                        picked = Some((k, 0));
                        ui.close();
                    }
                }
            });
            continue;
        }
        let same = here == Some(kind);
        let free = same || grid.free_copy(kind).is_some();
        let current = same.then(|| current_model(host, kind)).flatten();
        let names = models(host, kind);
        // The boosters and the compressors are models of the overdrive block, but a player looks
        // for them apart.
        let sections: &[(&str, std::ops::Range<usize>)] = if kind == BlockKind::Overdrive {
            let first = |f: fn(&amp_core::OverdriveKind) -> bool| {
                amp_core::OverdriveKind::ALL
                    .iter()
                    .position(f)
                    .unwrap_or(names.len())
            };
            let (booster, comp) = (first(|k| k.is_booster()), first(|k| k.is_compressor()));
            &[
                (kind.display_name(), 0..booster),
                ("Boost", booster..comp),
                ("Dynamics", comp..names.len()),
            ]
        } else {
            &[(kind.display_name(), 0..names.len())]
        };
        for (title, range) in sections {
            let label = if free {
                title.to_string()
            } else {
                let slots = match kind {
                    BlockKind::Overdrive => "drive, boost and compressor pedals",
                    BlockKind::Modulation => "pedals",
                    _ => "copies",
                };
                format!("{title}  ·  all {} {slots} used", kind.copies())
            };
            ui.add_enabled_ui(free, |ui| {
                ui.menu_button(label, |ui| {
                    // The IR list can be longer than the window.
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for i in range.clone() {
                                if ui.selectable_label(current == Some(i), &names[i]).clicked() {
                                    picked = Some((kind, i));
                                    ui.close();
                                }
                            }
                        });
                });
            });
        }
    }
    picked
}

/// A tile with its power switch and ×. Returns what was clicked.
#[allow(clippy::too_many_arguments)]
fn tile(
    ui: &mut Ui,
    host: &mut dyn Host,
    p: &Painter,
    rect: Rect,
    s: f32,
    item: Item,
    live: bool,
    id: Id,
    menu: Option<&Grid>,
) -> Option<Action> {
    pick(host, item);
    let face = face_of(item, host);
    let power = face.power;
    let on = power.is_none_or(|b| host.value(b) > 0.5);
    // Blocks can be dragged to another cell; the ends only open.
    let body = live.then(|| {
        if matches!(item, Item::Block(_)) {
            ui.interact(rect, id.with("tile"), Sense::click_and_drag())
        } else {
            ui.interact(rect, id.with("tile"), Sense::click())
        }
    });
    let hovered = body
        .as_ref()
        .is_some_and(|r| r.hovered() || r.contains_pointer());
    let stereo = matches!((menu, item), (Some(g), Item::Block(b)) if g.ports(b).is_some());
    draw_tile(p, host, rect, s, item, on, hovered, stereo);

    let mut action = None;
    if let (Some(b), Some(grid), Item::Block(block)) = (&body, menu, item) {
        let main = grid.position(block).is_some_and(|(row, _)| row == 0);
        b.context_menu(|ui| {
            if let Some((kind, i)) = block_menu(ui, host, grid, Some(block.kind), main) {
                action = Some(Action::Swap(kind, i));
            }
        });
    }
    if !live {
        return None;
    }
    let spot = spots(rect, s);
    let r = spot.radius;
    if let Some(binding) = power {
        let c = spot.power;
        let hit = Rect::from_center_size(c, Vec2::splat(r * 2.0 + 6.0));
        let response = ui
            .interact(hit, id.with("power"), Sense::click())
            .on_hover_text(if on {
                "On: click to bypass"
            } else {
                "Bypassed: click to turn on"
            });
        if response.hovered() {
            p.circle_stroke(c, r + 3.0, Stroke::new(1.0_f32, ACCENT));
        }
        if response.clicked() {
            gesture(host, binding, if on { 0.0 } else { 1.0 });
        }
    }
    if (hovered || ui.rect_contains_pointer(rect)) && remove_button(ui, p, &spot, id) {
        action = Some(Action::Remove);
    }
    if action.is_none()
        && let Some(b) = &body
    {
        if b.drag_started() {
            action = Some(Action::Lift);
        } else if b.clicked() {
            action = Some(Action::Open);
        }
    }
    action
}

/// A tile's ×. Returns whether it was clicked.
fn remove_button(ui: &mut Ui, p: &Painter, spot: &Spots, id: Id) -> bool {
    let (c, r) = (spot.remove, spot.radius);
    let hit = Rect::from_center_size(c, Vec2::splat(r * 2.0 + 4.0));
    let response = ui
        .interact(hit, id.with("remove"), Sense::click())
        .on_hover_text("Take out of the chain");
    let colour = if response.hovered() { ACCENT } else { GREY };
    let u = r * 0.6;
    let stroke = Stroke::new(1.4_f32, colour);
    p.line_segment([c + vec2(-u, -u), c + vec2(u, u)], stroke);
    p.line_segment([c + vec2(u, -u), c + vec2(-u, u)], stroke);
    response.clicked()
}

/// The tile of a block this version cannot play: silent, but it moves, goes and is swapped like
/// the others.
#[allow(clippy::too_many_arguments)]
fn missing_tile(
    ui: &mut Ui,
    host: &dyn Host,
    p: &Painter,
    rect: Rect,
    s: f32,
    live: bool,
    id: Id,
    grid: &Grid,
    main: bool,
) -> Option<Action> {
    let radius = CornerRadius::same((6.0 * s) as u8);
    p.rect_filled(rect, radius, egui::Color32::BLACK);
    p.rect_stroke(
        rect,
        radius,
        Stroke::new(1.5_f32, ACCENT),
        StrokeKind::Inside,
    );
    let at = |y: f32| pos2(rect.center().x, rect.center().y + y * s);
    let font = |size: f32| FontId::proportional((size * s).max(8.0));
    for (y, text, size, ink) in [
        (-14.0, "MISSING", 11.0, ACCENT),
        (4.0, "Needs a newer", 9.0, GREY),
        (16.0, "version", 9.0, GREY),
    ] {
        p.text(at(y), Align2::CENTER_CENTER, text, font(size), ink);
    }
    if !live {
        return None;
    }
    let body = ui
        .interact(rect, id.with("tile"), Sense::click_and_drag())
        .on_hover_text("It makes no sound here, and saving keeps it in the preset");
    let mut action = body.drag_started().then_some(Action::Lift);
    body.context_menu(|ui| {
        if let Some((kind, i)) = block_menu(ui, host, grid, None, main) {
            action = Some(Action::Swap(kind, i));
        }
    });
    if ui.rect_contains_pointer(rect) && remove_button(ui, p, &spots(rect, s), id) {
        action = Some(Action::Remove);
    }
    action
}

/// A tile's drawing: outline, name, a small picture of the block, what it is set to and the
/// power light. A bypassed block is drawn in grey, a stereo one is marked ST.
#[allow(clippy::too_many_arguments)]
fn draw_tile(
    p: &Painter,
    host: &dyn Host,
    rect: Rect,
    s: f32,
    item: Item,
    on: bool,
    hot: bool,
    stereo: bool,
) {
    let ink = if on { WHITE } else { GREY };
    let edge = if hot { ACCENT } else { ink };
    p.rect_filled(
        rect,
        CornerRadius::same((6.0 * s) as u8),
        egui::Color32::BLACK,
    );
    p.rect_stroke(
        rect,
        CornerRadius::same((6.0 * s) as u8),
        Stroke::new(1.5_f32, edge),
        StrokeKind::Inside,
    );
    let pad = 8.0 * s;
    let font = (11.0 * s).clamp(9.0, 14.0);
    let small = (9.0 * s).clamp(8.0, 12.0);
    let spot = spots(rect, s);
    if spot.narrow {
        p.text(
            pos2(rect.center().x, rect.top() + pad + font / 2.0),
            Align2::CENTER_CENTER,
            title(item, host),
            FontId::proportional(font),
            ink,
        );
        if matches!(item, Item::Block(_)) {
            p.text(
                pos2(rect.center().x, rect.bottom() - pad - small * 0.5),
                Align2::CENTER_CENTER,
                detail(item, host),
                FontId::monospace(small * 0.9),
                GREY,
            );
        }
    } else {
        let title_clip = Rect::from_min_max(
            rect.min,
            pos2(spot.power.x - spot.radius - 4.0, rect.bottom()),
        );
        // A long pedal name is set smaller, not cut.
        let name = title(item, host);
        let room = title_clip.right() - rect.left() - pad;
        let width = p
            .layout_no_wrap(name.clone(), FontId::proportional(font), ink)
            .size()
            .x;
        p.with_clip_rect(title_clip.intersect(p.clip_rect())).text(
            pos2(rect.left() + pad, rect.top() + pad + font / 2.0),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(font * (room / width).min(1.0)),
            ink,
        );
        // The × takes the mark's place under the pointer.
        let mark = Rect::from_min_max(
            pos2(rect.right() - 27.0 * s, rect.bottom() - 21.0 * s),
            rect.max - vec2(7.0, 7.0) * s,
        );
        if stereo && !hot {
            p.rect_stroke(
                mark,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, ACCENT),
                StrokeKind::Inside,
            );
            let font = FontId::proportional((8.5 * s).max(7.0));
            p.text(mark.center(), Align2::CENTER_CENTER, "ST", font, ACCENT);
        }
        let room = if stereo {
            mark.left()
        } else {
            spot.remove.x - spot.radius - 4.0
        };
        let detail_clip = Rect::from_min_max(rect.min, pos2(room, rect.bottom()));
        let color = if matches!(item, Item::Block(id) if matches!(id.kind, BlockKind::Cab | BlockKind::Nam) && file_missing(host, id.kind))
        {
            ACCENT
        } else {
            GREY
        };
        let p = p.with_clip_rect(detail_clip.intersect(p.clip_rect()));
        for (up, line) in detail(item, host).lines().rev().enumerate() {
            p.text(
                pos2(
                    rect.left() + pad,
                    rect.bottom() - pad - small * (0.5 + 1.2 * up as f32),
                ),
                Align2::LEFT_CENTER,
                line,
                FontId::monospace(small),
                color,
            );
        }
    }
    // The power light.
    let face = face_of(item, host);
    if face.power.is_some() {
        let (c, r) = (spot.power, spot.radius);
        if on {
            p.circle_filled(c, r * 0.6, ACCENT);
            p.circle_stroke(c, r, Stroke::new(1.2_f32, ACCENT));
        } else {
            p.circle_stroke(c, r, Stroke::new(1.2_f32, OFF));
        }
    }
    glyph(p, rect, s, item, if on { WHITE } else { OFF });
}

/// The small picture in the middle of a tile.
fn glyph(p: &Painter, rect: Rect, s: f32, item: Item, ink: egui::Color32) {
    let c = rect.center() + vec2(0.0, -2.0 * s);
    let line = Stroke::new(1.5_f32, ink);
    let thin = Stroke::new(1.0_f32, ink.gamma_multiply(0.7));
    let u = 1.0 * s;
    match item {
        Item::In | Item::Out => {
            p.circle_stroke(c, 9.0 * u, line);
            p.circle_filled(c, 3.0 * u, ink);
        }
        Item::Block(id) => match id.kind {
            BlockKind::Overdrive => {
                let body = Rect::from_center_size(c, vec2(26.0, 38.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                p.circle_stroke(body.center() + vec2(0.0, 8.0) * u, 5.0 * u, line);
                for dx in [-6.0, 6.0] {
                    p.circle_stroke(body.center() + vec2(dx, -9.0) * u, 3.0 * u, thin);
                }
            }
            BlockKind::Amp => {
                let body = Rect::from_center_size(c + vec2(0.0, 2.0) * u, vec2(84.0, 36.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                let handle = Rect::from_center_size(
                    pos2(body.center().x, body.top() - 3.0 * u),
                    vec2(24.0, 6.0) * u,
                );
                p.rect_stroke(
                    handle,
                    CornerRadius::same((2.0 * s) as u8),
                    thin,
                    StrokeKind::Middle,
                );
                let grille = Rect::from_min_max(
                    body.min + vec2(5.0, 5.0) * u,
                    pos2(body.right() - 5.0 * u, body.center().y),
                );
                p.rect_stroke(grille, CornerRadius::ZERO, thin, StrokeKind::Middle);
                for i in 0..5 {
                    let x = body.left() + (14.0 + i as f32 * 12.0) * u;
                    p.circle_stroke(pos2(x, body.bottom() - 8.0 * u), 3.0 * u, thin);
                }
                let light = if ink == WHITE { ACCENT } else { OFF };
                p.circle_filled(
                    pos2(body.right() - 10.0 * u, body.bottom() - 8.0 * u),
                    2.5 * u,
                    light,
                );
            }
            BlockKind::Delay => {
                // A pedal with its repeats fading out to the right.
                let body = Rect::from_center_size(c + vec2(-6.0, 0.0) * u, vec2(26.0, 38.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                p.circle_stroke(body.center() + vec2(0.0, 8.0) * u, 5.0 * u, line);
                for (i, fade) in [0.8, 0.55, 0.3].into_iter().enumerate() {
                    let x = body.right() + (6.0 + 6.0 * i as f32) * u;
                    p.circle_filled(
                        pos2(x, body.top() + 9.0 * u),
                        2.0 * u,
                        ink.gamma_multiply(fade),
                    );
                }
            }
            BlockKind::Tone => {
                // A pedal with three knobs in a row.
                let body = Rect::from_center_size(c, vec2(26.0, 38.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                for dx in [-7.0, 0.0, 7.0] {
                    p.circle_stroke(body.center() + vec2(dx, -8.0) * u, 2.6 * u, thin);
                }
                p.circle_stroke(body.center() + vec2(0.0, 8.0) * u, 5.0 * u, line);
            }
            BlockKind::Eq | BlockKind::FiveBand => {
                // A row of faders at different heights.
                let body = Rect::from_center_size(c, vec2(40.0, 40.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                for (i, at) in [0.3, 0.6, 0.2, 0.5, 0.75].into_iter().enumerate() {
                    let x = body.left() + (7.0 + i as f32 * 6.5) * u;
                    p.line_segment(
                        [
                            pos2(x, body.top() + 5.0 * u),
                            pos2(x, body.bottom() - 5.0 * u),
                        ],
                        thin,
                    );
                    let y = body.top() + (5.0 + at * 30.0) * u;
                    p.line_segment([pos2(x - 2.5 * u, y), pos2(x + 2.5 * u, y)], line);
                }
            }
            BlockKind::Modulation => {
                // A pedal with a wave leaving it.
                let body = Rect::from_center_size(c + vec2(-6.0, 0.0) * u, vec2(26.0, 38.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((3.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                p.circle_stroke(body.center() + vec2(0.0, 8.0) * u, 5.0 * u, line);
                let wave: Vec<Pos2> = (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        pos2(
                            body.right() + (4.0 + 14.0 * t) * u,
                            body.top() + 9.0 * u + 5.0 * u * (t * std::f32::consts::TAU).sin(),
                        )
                    })
                    .collect();
                p.add(Shape::line(wave, line));
            }
            BlockKind::Cab => {
                let body = Rect::from_center_size(c, vec2(40.0, 40.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((2.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                for (dx, dy) in [(-9.0, -9.0), (9.0, -9.0), (-9.0, 9.0), (9.0, 9.0)] {
                    p.circle_stroke(c + vec2(dx, dy) * u, 7.0 * u, thin);
                }
            }
            BlockKind::Nam => {
                // A small neural network.
                let column = |x: f32, ys: &[f32]| -> Vec<Pos2> {
                    ys.iter().map(|y| c + vec2(x, *y) * u).collect()
                };
                let layers = [
                    column(-20.0, &[0.0]),
                    column(0.0, &[-15.0, 0.0, 15.0]),
                    column(20.0, &[0.0]),
                ];
                for pair in layers.windows(2) {
                    for a in &pair[0] {
                        for b in &pair[1] {
                            p.line_segment([*a, *b], thin);
                        }
                    }
                }
                for at in layers.iter().flatten() {
                    p.circle(*at, 4.5 * u, BLACK, line);
                }
            }
            BlockKind::SimCab => {
                // A cabinet with one big speaker and its microphone.
                let body = Rect::from_center_size(c - vec2(5.0, 0.0) * u, vec2(36.0, 40.0) * u);
                p.rect_stroke(
                    body,
                    CornerRadius::same((2.0 * s) as u8),
                    line,
                    StrokeKind::Middle,
                );
                p.circle_stroke(body.center(), 13.0 * u, thin);
                p.circle_stroke(body.center(), 4.0 * u, thin);
                let mic = body.center() + vec2(8.0, 4.0) * u;
                p.line_segment([mic, mic + vec2(18.0, 9.0) * u], line);
                p.circle_filled(mic, 3.0 * u, ink);
            }
            BlockKind::Split => {
                for up in [-1.0, 1.0] {
                    let points = [
                        c + vec2(-14.0, 0.0) * u,
                        c + vec2(-4.0, 0.0) * u,
                        c + vec2(4.0, up * SIDE) * u,
                        c + vec2(14.0, up * SIDE) * u,
                    ];
                    p.add(Shape::line(points.into(), line));
                }
            }
            BlockKind::Reverb => {
                // A spring between its two transducers.
                let half = 18.0 * u;
                let left = c - vec2(half, 0.0);
                let right = c + vec2(half, 0.0);
                for end in [left, right] {
                    p.rect_stroke(
                        Rect::from_center_size(end, vec2(6.0, 14.0) * u),
                        CornerRadius::ZERO,
                        line,
                        StrokeKind::Middle,
                    );
                }
                let turns = 7;
                let a = left + vec2(3.0 * u, 0.0);
                let b = right - vec2(3.0 * u, 0.0);
                let step = (b.x - a.x) / (2 * turns) as f32;
                let mut points = vec![a];
                for i in 1..2 * turns {
                    let dy = if i % 2 == 1 { -6.0 } else { 6.0 } * u;
                    points.push(pos2(a.x + step * i as f32, c.y + dy));
                }
                points.push(b);
                p.add(egui::Shape::line(points, thin));
            }
        },
    }
}

/// The bar over the stage: a hint in the chain view; in the module view, the way back, a map of
/// the chain, the block's name and the way to its neighbours.
fn nav_bar(
    ui: &mut Ui,
    host: &mut dyn Host,
    nav: Rect,
    grid: &Grid,
    view: &mut View,
    t: f32,
    id: Id,
) {
    let p = ui.painter_at(nav);
    let y = nav.center().y;
    let Some(item) = view.focus.filter(|_| t > 0.0) else {
        return;
    };
    let mut p = p;
    p.multiply_opacity(t);
    p.line_segment(
        [nav.left_bottom(), nav.right_bottom()],
        Stroke::new(1.0_f32, RULE),
    );
    let font = FontId::proportional(11.0);
    let back = Rect::from_min_size(pos2(nav.left(), y - 14.0), vec2(84.0, 28.0));
    if label_button(ui, &p, back, id.with("back"), "‹  CHAIN", font.clone()) {
        view.focus = None;
        return;
    }
    // The chain in miniature: one box per item, as wide as its tile, the one being edited filled.
    let all = items(grid);
    let mut x = back.right() + 18.0;
    for &other in &all {
        let w = match other {
            Item::In | Item::Out => END_WIDTH.units(),
            Item::Block(b) => b.kind.width().units(),
        } * 16.0;
        let r = Rect::from_min_size(pos2(x, y - 7.0), vec2(w, 14.0));
        if other != item
            && ui
                .interact(r, id.with(("map", other)), Sense::click())
                .clicked()
        {
            view.focus = Some(other);
            view.last = Some(other);
        }
        if other == item {
            p.rect_filled(r, CornerRadius::ZERO, ACCENT);
        } else {
            p.rect_stroke(
                r,
                CornerRadius::ZERO,
                Stroke::new(1.0_f32, MUTED),
                StrokeKind::Inside,
            );
        }
        x += w + 5.0;
    }
    pick(host, item);
    p.text(
        pos2(x + 12.0, y),
        Align2::LEFT_CENTER,
        title(item, host),
        FontId::monospace(11.0),
        GREY,
    );
    let mut right = nav.right();
    for (step, arrow) in [(1, "›"), (-1, "‹")] {
        if let Some(next) = neighbour(grid, item, step) {
            let r = Rect::from_min_max(pos2(right - 120.0, y - 14.0), pos2(right, y + 14.0));
            pick(host, next);
            let name = title(next, host);
            let text = if step > 0 {
                format!("{name}  {arrow}")
            } else {
                format!("{arrow}  {name}")
            };
            if label_button(ui, &p, r, id.with(("step", step)), &text, font.clone()) {
                view.focus = Some(next);
                view.last = Some(next);
            }
            right = r.left() - 8.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_line_is_one_soft_line() {
        let line = Shape::line_segment([pos2(0.0, 0.0), pos2(100.0, 0.0)], Stroke::new(1.0, WHITE));
        let shapes = blurred([line], 5.0, 2.0);
        let [Shape::Mesh(mesh)] = &shapes[..] else {
            panic!("one mesh, not {shapes:?}");
        };
        // Brightest on the line, gone at the edges, nothing in between to read as a second line.
        for v in &mesh.vertices {
            assert_eq!(v.color.a() > 0, v.pos.y.abs() < 0.01, "{v:?}");
        }
        let reach = mesh.vertices.iter().map(|v| v.pos.y).fold(0.0, f32::max);
        assert!((reach - 5.0).abs() < 0.5, "{reach}");
    }

    /// Drive, amp and cab on the main row, a delay in parallel with the amp.
    fn example() -> Grid {
        let mut g = Grid::decode("g1;3;io;o0,a0,s0").expect("a grid");
        let delay = BlockId::new(BlockKind::Delay, 0);
        assert!(g.insert(Some(delay), Spot::Below { row: 0, col: 1 }));
        g
    }

    #[test]
    fn a_move_starts_from_what_is_on_screen() {
        let old = example();
        let was = Layout::new(&old);
        for (_, spot) in pluses(&was, &old) {
            let mut new = old;
            assert!(new.insert(None, spot), "{spot:?}");
            // There and back: every block starts where it was, and no wire runs backwards.
            for (a, b) in [(old, new), (new, old)] {
                let (from, to) = (Layout::new(&a), Layout::new(&b));
                let start = from.aligned(&a, &b, &to, None);
                for item in items(&old) {
                    assert_eq!(
                        start.rect(&b, item),
                        from.rect(&a, item),
                        "{spot:?} {item:?}"
                    );
                }
                for gap in &start.gaps {
                    let split = gap.split.unwrap_or(gap.to);
                    let merge = gap.merge.unwrap_or(gap.from);
                    assert!(
                        gap.from <= merge && merge <= split && split <= gap.to,
                        "{spot:?}"
                    );
                }
                let end = start.towards(&to, 1.0);
                assert_eq!((end.cols, end.tops), (to.cols, to.tops), "{spot:?}");
            }
        }
    }

    #[test]
    fn a_dragged_block_opens_a_column_and_leaves_the_others_theirs() {
        let old = example();
        let mut new = old;
        let spot = Spot::Wire {
            row: 0,
            col: 3,
            node: Node::Between,
        };
        assert!(new.relocate((0, 0), spot));
        let moving = Some(BlockId::new(BlockKind::Overdrive, 0));
        assert_eq!(cols_from(&new, &old, moving), [Some(1), Some(2), None]);
    }
}
