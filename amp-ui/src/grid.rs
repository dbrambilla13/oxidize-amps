//! The block grid, which replaced the five-slot rack: rows of blocks between an In
//! and an Out, where every row below the first is a **branch** that splits off the main row and
//! merges back into it.
//!
//! - **Main row** (row 0): the signal runs left to right across every column.
//! - **Branches** (rows 1..): each covers a span of columns. The signal splits off the main row
//!   just before the span's first column, runs through the branch's blocks in parallel with the
//!   main row, and the branches merge back just after the span's last column. A branch may span
//!   one column or all of them, so the signal can split after any block and merge before the Out.
//! - **In and Out** sit at the two ends, outside the columns, and can be taken out.
//!
//! - **Stereo**: a block that can be stereo ([`BlockKind::can_be_stereo`]) holds a [`Ports`] when
//!   it is, and runs both sides; [`Grid::wires`] says where the signal is stereo. A **Split** block
//!   on the main row sends one side on along it and the other down the branches that start right
//!   after it.
//!
//! The grid holds only where blocks are and how they are wired. Whether a block is on (bypass when off) and the mix of
//! each branch at its merge are host parameters, so hosts can automate them.
//!
//! Hosts allow a fixed set of parameters, so each kind of block has a fixed number of copies
//! ([`BlockKind::copies`]), each with its own parameters; a [`BlockId`] names one copy.

/// Slots of the rack the grid replaced, for [`Grid::from_rack_bits`].
const RACK_SLOTS: usize = 5;
/// No rack saved: it does not read, so [`Grid::from_rack_bits`] gives the default grid.
pub const DEFAULT_RACK_BITS: u64 = 0;

/// Most rows: the main row and three branches.
pub const MAX_ROWS: usize = 4;
/// Most columns of blocks, In and Out not counted.
pub const MAX_COLS: usize = 8;

/// What a block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// The overdrive pedal.
    Overdrive,
    /// An amplifier; its model is chosen on its face.
    Amp,
    /// The IR block: a convolver for a recorded cabinet.
    Cab,
    /// The delay pedal, after the cabinet.
    Delay,
    /// The reverb pedal, after the cabinet.
    Reverb,
    /// The modulation pedal (chorus and kin), after the cabinet.
    Modulation,
    /// The graphic equalizer, before or after anything.
    Eq,
    /// The three-band tone EQ pedal.
    Tone,
    /// The five-band equalizer pedal, with the bands of the California Lead's own.
    FiveBand,
    /// The Cab block: a cabinet and its microphone, simulated.
    SimCab,
    /// Sends one side of the signal along the main row and the other down a branch. Main row only.
    Split,
    /// A Neural Amp Modeler capture, played from its file.
    Nam,
}

/// A block's width in the chain view, in units of the square base block. Every block is one
/// unit high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Width {
    Half,
    One,
    Two,
    Three,
}

impl Width {
    pub fn units(self) -> f32 {
        match self {
            Width::Half => 0.5,
            Width::One => 1.0,
            Width::Two => 2.0,
            Width::Three => 3.0,
        }
    }
}

/// Width of the In and Out blocks.
pub const END_WIDTH: Width = Width::Half;

impl BlockKind {
    pub const ALL: [BlockKind; 12] = [
        BlockKind::Overdrive,
        BlockKind::Amp,
        BlockKind::Nam,
        BlockKind::SimCab,
        BlockKind::Cab,
        BlockKind::Delay,
        BlockKind::Reverb,
        BlockKind::Modulation,
        BlockKind::Eq,
        BlockKind::Tone,
        BlockKind::FiveBand,
        BlockKind::Split,
    ];

    /// Name shown to the musician.
    pub fn display_name(self) -> &'static str {
        match self {
            BlockKind::Overdrive => "Overdrive",
            BlockKind::Amp => "Amp",
            BlockKind::Cab => "IR",
            BlockKind::SimCab => "Cab",
            BlockKind::Nam => "NAM",
            BlockKind::Delay => "Delay",
            BlockKind::Reverb => "Reverb",
            BlockKind::Modulation => "Modulation",
            BlockKind::Eq => "Graphic EQ",
            BlockKind::Tone => "3-Band EQ",
            BlockKind::FiveBand => "5-Band EQ",
            BlockKind::Split => "Split",
        }
    }

    pub fn width(self) -> Width {
        match self {
            BlockKind::Overdrive => Width::One,
            BlockKind::Amp => Width::Two,
            BlockKind::Cab => Width::One,
            BlockKind::SimCab => Width::One,
            BlockKind::Nam => Width::One,
            BlockKind::Delay => Width::One,
            BlockKind::Reverb => Width::One,
            BlockKind::Modulation => Width::One,
            BlockKind::Eq => Width::One,
            BlockKind::Tone => Width::One,
            BlockKind::FiveBand => Width::One,
            BlockKind::Split => Width::Half,
        }
    }

    /// How many copies the grid can hold, each with its own host parameters.
    pub const fn copies(self) -> u8 {
        match self {
            BlockKind::Overdrive => 4,
            BlockKind::Amp => 2,
            BlockKind::Cab => 2,
            BlockKind::SimCab => 2,
            BlockKind::Nam => 2,
            BlockKind::Delay => 4,
            BlockKind::Reverb => 4,
            BlockKind::Modulation => MAX_COPIES as u8,
            BlockKind::Eq => 2,
            BlockKind::Tone => 2,
            BlockKind::FiveBand => 2,
            BlockKind::Split => 2,
        }
    }

    /// Stored code. Never reuse or renumber one: grids are saved in hosts' projects. The same
    /// codes as the rack's modules.
    fn code(self) -> char {
        match self {
            BlockKind::Overdrive => 'o',
            BlockKind::Amp => 'a',
            BlockKind::Cab => 'c',
            BlockKind::SimCab => 's',
            BlockKind::Nam => 'n',
            BlockKind::Delay => 'd',
            BlockKind::Reverb => 'r',
            BlockKind::Modulation => 'm',
            BlockKind::Eq => 'e',
            BlockKind::Tone => 't',
            BlockKind::FiveBand => 'f',
            BlockKind::Split => 'y',
        }
    }

    /// Whether a block of this kind can run in stereo. Amps and drives are mono, like their
    /// originals.
    pub fn can_be_stereo(self) -> bool {
        !matches!(
            self,
            BlockKind::Overdrive | BlockKind::Amp | BlockKind::Nam | BlockKind::Split
        )
    }

    /// Its place in [`BlockKind::ALL`].
    fn index(self) -> usize {
        Self::ALL.iter().position(|&k| k == self).unwrap_or(0)
    }

    fn from_code(code: char) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }
}

/// One step of running the grid, in the order the audio must follow
/// ([`Grid::for_each_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Branch `row` starts: it takes a copy of the main row's signal as it is now or, right after
    /// a Split block, that block's right side, while the main row goes on with the left.
    Split {
        row: usize,
        splitter: Option<BlockId>,
    },
    /// Run the block on `row`'s signal.
    Block { row: usize, id: BlockId },
    /// Branch `row` ends. Before the last column it is mixed back into the main row; at the
    /// last column (`at_end`) it goes on to Out side by side with the main row.
    Merge { row: usize, at_end: bool },
}

/// One copy of a kind of block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId {
    pub kind: BlockKind,
    /// `0..kind.copies()`.
    pub copy: u8,
}

impl BlockId {
    pub const fn new(kind: BlockKind, copy: u8) -> Self {
        Self { kind, copy }
    }
}

/// The sides of a stereo block's input or output that are connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Both,
    Left,
    Right,
}

impl Side {
    pub fn left(self) -> bool {
        self != Side::Right
    }

    pub fn right(self) -> bool {
        self != Side::Left
    }

    /// After a click on `clicked` (left or right): it goes on or off. The last one on hands over
    /// to the other, so a port is never without a side.
    pub fn toggled(self, clicked: Side) -> Side {
        if self != Side::Both && self != clicked {
            Side::Both
        } else if clicked == Side::Left {
            Side::Right
        } else {
            Side::Left
        }
    }

    /// Stored letter.
    fn code(self) -> char {
        match self {
            Side::Both => 'b',
            Side::Left => 'l',
            Side::Right => 'r',
        }
    }

    fn from_code(code: char) -> Option<Self> {
        [Side::Both, Side::Left, Side::Right]
            .into_iter()
            .find(|s| s.code() == code)
    }
}

/// How a stereo block is connected. A mono signal goes to every side of the input that is on;
/// one side of the output on its own goes on as a mono signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ports {
    pub input: Side,
    pub output: Side,
}

/// A mono path that carries one side of a Split: where it meets the other again, it goes back to
/// its side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    /// The Split's copy.
    pub split: u8,
    /// The branch's side, the right; the main row's is the left.
    pub right: bool,
}

/// Where the signal is stereo, along every row ([`Grid::wires`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wires {
    before: [[bool; MAX_COLS]; MAX_ROWS],
    after: [[bool; MAX_COLS]; MAX_ROWS],
    lanes: [Option<Lane>; MAX_ROWS],
    lefts: [Option<LeftEnd>; SPLITS],
}

/// Where a Split's left path, on the main row, meets its right one again before Out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftEnd {
    /// The branch that merges there.
    pub row: u8,
    /// Mono all along: it goes back to its side.
    pub sided: bool,
}

impl Wires {
    /// Whether the signal reaching (`row`, `col`) is stereo.
    pub fn before(&self, row: usize, col: usize) -> bool {
        self.before[row][col]
    }

    /// Whether the signal leaving (`row`, `col`) is stereo, before any branch joins it.
    pub fn after(&self, row: usize, col: usize) -> bool {
        self.after[row][col]
    }

    /// The side of a Split that `row` still carries where it merges (the main row, at Out).
    pub fn lane(&self, row: usize) -> Option<Lane> {
        self.lanes[row]
    }

    /// Where the left path of the Split `copy` ends. `None` when it runs on to Out, as the main row.
    pub fn left_end(&self, copy: usize) -> Option<LeftEnd> {
        self.lefts[copy]
    }
}

const SPLITS: usize = BlockKind::Split.copies() as usize;

/// Most copies of any kind ([`BlockKind::copies`]).
const MAX_COPIES: usize = 4;

/// What a cell holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Block(BlockId),
    /// A block this version cannot play, from a newer one: silent, but kept where it is.
    /// `code` may be a known kind's, with a copy or a model this version does not have.
    Missing {
        code: char,
        copy: u8,
    },
}

impl Cell {
    /// What makes it unique in the grid.
    fn key(self) -> (char, u8) {
        match self {
            Cell::Block(id) => (id.kind.code(), id.copy),
            Cell::Missing { code, copy } => (code, copy),
        }
    }

    fn block(self) -> Option<BlockId> {
        match self {
            Cell::Block(id) => Some(id),
            Cell::Missing { .. } => None,
        }
    }
}

/// The columns a branch covers, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub first: u8,
    pub last: u8,
}

/// Which side of the branches that meet the main row before a column: those that merge there come
/// first, then those that split off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Node {
    /// Before they merge: alongside their last blocks.
    BeforeMerge,
    /// Outside every branch.
    Between,
    /// After they split off: alongside their first blocks.
    AfterSplit,
}

/// Where a block can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Spot {
    /// An empty cell.
    Cell { row: usize, col: usize },
    /// The wire of `row` before `col` (or after the last one): a new column opens there. `node`
    /// counts on the main row only; a branch always takes the column.
    Wire { row: usize, col: usize, node: Node },
    /// In parallel with the block at (`row`, `col`): a new branch opens right under its row.
    Below { row: usize, col: usize },
}

/// The grid. Always valid: every block at most once, copies in range, branch blocks inside
/// their span, at least one column and one row. Every change that would break that is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    cols: u8,
    cells: [[Option<Cell>; MAX_COLS]; MAX_ROWS],
    /// `spans[0]` is unused: the main row spans every column. A branch row without a span is
    /// not in the grid.
    spans: [Option<Span>; MAX_ROWS],
    /// How each stereo block is connected, by kind and copy; `None` for a mono one.
    ports: [[Option<Ports>; MAX_COPIES]; BlockKind::ALL.len()],
    input: bool,
    output: bool,
}

impl Default for Grid {
    /// In, pedal, amp, simulated cab, two empty columns, Out: the rack's default with its ends.
    fn default() -> Self {
        let mut grid = Self::empty(5);
        for (cell, kind) in
            grid.cells[0]
                .iter_mut()
                .zip([BlockKind::Overdrive, BlockKind::Amp, BlockKind::SimCab])
        {
            *cell = Some(Cell::Block(BlockId::new(kind, 0)));
        }
        grid
    }
}

impl Grid {
    pub(crate) fn empty(cols: u8) -> Self {
        Self {
            cols,
            cells: [[None; MAX_COLS]; MAX_ROWS],
            spans: [None; MAX_ROWS],
            ports: [[None; MAX_COPIES]; BlockKind::ALL.len()],
            input: true,
            output: true,
        }
    }

    /// The grid for a project saved with the old rack (a `u64`, four bits per slot for five
    /// slots: 0 empty, 1 pedal, 2 amp, 3 cabinet): its slots as the main row, with In and Out.
    /// A rack that does not read gives the default.
    pub fn from_rack_bits(bits: u64) -> Self {
        let mut grid = Self::empty(RACK_SLOTS as u8);
        for (col, cell) in grid.cells[0].iter_mut().enumerate().take(RACK_SLOTS) {
            *cell = match (bits >> (4 * col)) & 0xf {
                1 => Some(BlockKind::Overdrive),
                2 => Some(BlockKind::Amp),
                3 => Some(BlockKind::Cab),
                _ => None,
            }
            .map(|kind| Cell::Block(BlockId::new(kind, 0)));
        }
        if bits != DEFAULT_RACK_BITS && grid.valid() {
            grid
        } else {
            Self::default()
        }
    }

    pub fn cols(&self) -> usize {
        self.cols as usize
    }

    /// Rows in use: the main row and every branch.
    pub fn rows(&self) -> usize {
        1 + self.spans[1..].iter().take_while(|s| s.is_some()).count()
    }

    /// The block at (`row`, `col`); `None` for an empty cell and for a missing block.
    pub fn get(&self, row: usize, col: usize) -> Option<BlockId> {
        self.cell(row, col).and_then(Cell::block)
    }

    fn cell(&self, row: usize, col: usize) -> Option<Cell> {
        if row < self.rows() && col < self.cols() {
            self.cells[row][col]
        } else {
            None
        }
    }

    pub fn is_empty(&self, row: usize, col: usize) -> bool {
        self.cell(row, col).is_none()
    }

    /// Whether a block this version cannot play is in the grid: `id`, or with `None` any whose
    /// kind it does not know.
    pub fn is_missing(&self, id: Option<BlockId>) -> bool {
        self.cells
            .iter()
            .flatten()
            .flatten()
            .any(|cell| match cell {
                Cell::Block(_) => false,
                Cell::Missing { code, copy } => {
                    BlockKind::from_code(*code).map(|kind| BlockId::new(kind, *copy)) == id
                }
            })
    }

    /// Whether any block of the grid is missing.
    pub fn any_missing(&self) -> bool {
        let mut cells = self.cells.iter().flatten().flatten();
        cells.any(|cell| cell.block().is_none())
    }

    /// Keep `id`'s place but do not play it: it is a model this version does not have.
    pub fn set_missing(&mut self, id: BlockId) {
        for cell in self.cells.iter_mut().flatten() {
            if *cell == Some(Cell::Block(id)) {
                *cell = Some(Cell::Missing {
                    code: id.kind.code(),
                    copy: id.copy,
                });
            }
        }
    }

    /// The columns row `row` covers: all of them for the main row.
    pub fn span(&self, row: usize) -> Option<Span> {
        match row {
            0 => Some(Span {
                first: 0,
                last: self.cols - 1,
            }),
            r if r < self.rows() => self.spans[r],
            _ => None,
        }
    }

    pub fn has_input(&self) -> bool {
        self.input
    }

    pub fn has_output(&self) -> bool {
        self.output
    }

    /// Where `id` is, as (row, column).
    pub fn position(&self, id: BlockId) -> Option<(usize, usize)> {
        (0..self.rows())
            .flat_map(|r| (0..self.cols()).map(move |c| (r, c)))
            .find(|&(r, c)| self.cells[r][c] == Some(Cell::Block(id)))
    }

    /// Whether the chain has a block of this kind.
    pub fn has(&self, kind: BlockKind) -> bool {
        (0..kind.copies()).any(|copy| self.contains(BlockId::new(kind, copy)))
    }

    /// The amp the bottom bar's Output belongs to: `selected`, or the first in the chain. With
    /// no amp it is the first copy's, which the rig then applies to the whole chain.
    pub fn output_amp(&self, selected: usize) -> usize {
        let has = |copy: &usize| self.contains(BlockId::new(BlockKind::Amp, *copy as u8));
        let copies = 0..usize::from(BlockKind::Amp.copies());
        std::iter::once(selected)
            .chain(copies)
            .find(has)
            .unwrap_or(0)
    }

    pub fn contains(&self, id: BlockId) -> bool {
        self.position(id).is_some()
    }

    /// How `id` is connected if it runs in stereo; `None` for a mono block.
    pub fn ports(&self, id: BlockId) -> Option<Ports> {
        self.ports[id.kind.index()]
            .get(usize::from(id.copy))
            .copied()
            .flatten()
    }

    /// Make `id` stereo, connected as `ports`, or mono with `None`. Returns whether it did: not
    /// for a block out of the grid, or one that is always mono.
    pub fn set_ports(&mut self, id: BlockId, ports: Option<Ports>) -> bool {
        let can = id.kind.can_be_stereo() && self.contains(id);
        if can {
            self.ports[id.kind.index()][usize::from(id.copy)] = ports;
        }
        can
    }

    /// The Split that branches starting at `col` take their side from: the one just before it.
    fn splitter(&self, col: usize) -> Option<BlockId> {
        self.get(0, col.checked_sub(1)?)
            .filter(|id| id.kind == BlockKind::Split)
    }

    /// Every step of running the grid, column by column: in each column the branches that
    /// start there split off, then the main row's block runs, then the branches' blocks, then
    /// the branches that end there merge. A Split block acts where its branches start, and on
    /// its own does nothing. Allocates nothing.
    pub fn for_each_step(&self, mut step: impl FnMut(Step)) {
        for col in 0..self.cols() {
            self.starts(col, &mut step);
            self.blocks(col, &mut step);
            self.merges(col, &mut step);
        }
    }

    fn starts(&self, col: usize, step: &mut impl FnMut(Step)) {
        for (row, span) in self.spans.iter().enumerate().take(self.rows()).skip(1) {
            if span.is_some_and(|s| s.first as usize == col) {
                let splitter = self.splitter(col);
                step(Step::Split { row, splitter });
            }
        }
    }

    fn blocks(&self, col: usize, step: &mut impl FnMut(Step)) {
        for (row, cells) in self.cells.iter().enumerate().take(self.rows()) {
            if let Some(id) = cells[col].and_then(Cell::block)
                && id.kind != BlockKind::Split
            {
                step(Step::Block { row, id });
            }
        }
    }

    fn merges(&self, col: usize, step: &mut impl FnMut(Step)) {
        for (row, span) in self.spans.iter().enumerate().take(self.rows()).skip(1) {
            if span.is_some_and(|s| s.last as usize == col) {
                step(Step::Merge {
                    row,
                    at_end: col + 1 == self.cols(),
                });
            }
        }
    }

    /// Where the signal is stereo. A block that is not leaves it mono; a branch makes the main
    /// row stereo when either is, or when it brings back a side of a Split.
    pub fn wires(&self) -> Wires {
        let mut wires = Wires::default();
        let mut wide = [false; MAX_ROWS];
        // The Split whose left path the main row is, and the one each branch comes from.
        let mut left = None;
        let mut origin = [None; MAX_ROWS];
        for col in 0..self.cols() {
            let lanes = &mut wires.lanes;
            self.starts(col, &mut |step| {
                let Step::Split { row, splitter } = step else {
                    return;
                };
                if let Some(id) = splitter {
                    let split = id.copy;
                    left = Some(split);
                    origin[row] = left;
                    lanes[0] = Some(Lane {
                        split,
                        right: false,
                    });
                    lanes[row] = Some(Lane { split, right: true });
                    wide[0] = false;
                }
                wide[row] = wide[0];
            });
            for (before, &wide) in wires.before.iter_mut().zip(&wide) {
                before[col] = wide;
            }
            self.blocks(col, &mut |step| {
                if let Step::Block { row, id } = step {
                    wide[row] = self.ports(id).is_some_and(|p| p.output == Side::Both);
                    if wide[row] {
                        lanes[row] = None;
                    }
                }
            });
            for (after, &wide) in wires.after.iter_mut().zip(&wide) {
                after[col] = wide;
            }
            self.merges(col, &mut |step| {
                if let Step::Merge { row, at_end: false } = step
                    && (wide[row] || wide[0] || lanes[row].is_some())
                {
                    if let Some(split) = left
                        && (origin[row] == left || !wide[0])
                    {
                        wires.lefts[usize::from(split)] = Some(LeftEnd {
                            row: row as u8,
                            sided: lanes[0].is_some(),
                        });
                        left = None;
                    }
                    wide[0] = true;
                    lanes[0] = None;
                }
            });
        }
        wires
    }

    /// The reverb that ends the main row, when every branch has merged before its column. Before
    /// blocks could be stereo it was the only one that was: grids saved then keep it so.
    pub fn last_reverb(&self) -> Option<BlockId> {
        let (col, id) = (0..self.cols())
            .rev()
            .find_map(|c| self.get(0, c).map(|id| (c, id)))?;
        let merged =
            (1..self.rows()).all(|r| self.spans[r].is_none_or(|s| (s.last as usize) < col));
        (id.kind == BlockKind::Reverb && merged).then_some(id)
    }

    /// The first copy of `kind` not in the grid, not even as a missing block, for adding one.
    pub fn free_copy(&self, kind: BlockKind) -> Option<BlockId> {
        (0..kind.copies())
            .map(|c| BlockId::new(kind, c))
            .find(|id| !self.contains(*id) && !self.is_missing(Some(*id)))
    }

    fn valid(&self) -> bool {
        let cols = self.cols as usize;
        if cols == 0 || cols > MAX_COLS {
            return false;
        }
        // Branches are packed from row 1 and lie inside the columns.
        let rows = self.rows();
        if self.spans[rows..].iter().any(Option::is_some) {
            return false;
        }
        let mut seen = [None; MAX_ROWS * MAX_COLS];
        let mut n = 0;
        for (r, row) in self.cells.iter().enumerate() {
            let span = if r < rows { self.span(r) } else { None };
            if let Some(s) = span
                && (s.first > s.last || s.last as usize >= cols)
            {
                return false;
            }
            for (c, cell) in row.iter().enumerate() {
                let Some(cell) = cell else { continue };
                let inside =
                    span.is_some_and(|s| (s.first as usize..=s.last as usize).contains(&c));
                let playable = cell.block().is_none_or(|id| id.copy < id.kind.copies());
                let off_main = r > 0 && cell.block().is_some_and(|id| id.kind == BlockKind::Split);
                if !inside || !playable || off_main || seen[..n].contains(&Some(cell.key())) {
                    return false;
                }
                seen[n] = Some(cell.key());
                n += 1;
            }
        }
        true
    }

    /// Apply `change` to a copy and keep it only if the grid stays valid.
    fn try_change(&mut self, change: impl FnOnce(&mut Self) -> bool) -> bool {
        let mut next = *self;
        let ok = change(&mut next) && next.valid();
        if ok {
            *self = next;
        }
        ok
    }

    /// Put `id` into the empty cell at (`row`, `col`), mono. Returns whether it did.
    pub fn place(&mut self, id: BlockId, row: usize, col: usize) -> bool {
        self.try_change(|g| {
            row < g.rows() && col < g.cols() && g.cells[row][col].is_none() && {
                g.cells[row][col] = Some(Cell::Block(id));
                g.ports[id.kind.index()][usize::from(id.copy)] = None;
                true
            }
        })
    }

    /// Empty the cell at (`row`, `col`). Returns whether there was a block.
    pub fn remove(&mut self, row: usize, col: usize) -> bool {
        self.try_change(|g| row < g.rows() && col < g.cols() && g.cells[row][col].take().is_some())
    }

    /// Put a free copy of `kind` in place of the block at (`row`, `col`). Returns the new
    /// block, or `None` (grid unchanged) when the cell is empty or no copy is free.
    pub fn replace(&mut self, row: usize, col: usize, kind: BlockKind) -> Option<BlockId> {
        let mut next = *self;
        if !next.remove(row, col) {
            return None;
        }
        let id = next.free_copy(kind)?;
        next.place(id, row, col).then(|| {
            *self = next;
            id
        })
    }

    /// Move the block at `from` to `to`, swapping with whatever is there (a block or nothing). A
    /// Split's branches follow it when their blocks leave room.
    pub fn move_block(&mut self, from: (usize, usize), to: (usize, usize)) -> bool {
        let split = from.0 == 0 && self.splitter(from.1 + 1).is_some();
        let moved = self.swap_blocks(from, to);
        for row in 1..self.rows() {
            if let Some(span) = self.spans[row]
                && moved
                && split
                && span.first as usize == from.1 + 1
            {
                let first = to.1 as u8 + 1;
                self.set_span(row, Span { first, ..span });
            }
        }
        moved
    }

    fn swap_blocks(&mut self, from: (usize, usize), to: (usize, usize)) -> bool {
        self.try_change(|g| {
            let in_grid = |(r, c): (usize, usize)| r < g.rows() && c < g.cols();
            in_grid(from) && in_grid(to) && g.cells[from.0][from.1].is_some() && {
                let a = g.cells[from.0][from.1];
                g.cells[from.0][from.1] = g.cells[to.0][to.1];
                g.cells[to.0][to.1] = a;
                true
            }
        })
    }

    /// Add an empty column after `col` (or at the start with `None`). Branches that cover both
    /// sides of the new column stretch over it, and so do those that start at a Split before it.
    pub fn insert_col(&mut self, after: Option<usize>) -> bool {
        self.open_col(after.map_or(0, |c| c + 1), 0, Node::Between)
    }

    /// Open an empty column at `at` for a block on `row`. Besides the branches that cover both its
    /// sides, `row` stretches over it if it ends there, and so do those that `node` is inside of.
    fn open_col(&mut self, at: usize, row: usize, node: Node) -> bool {
        self.try_change(|g| {
            if g.cols() >= MAX_COLS || at > g.cols() {
                return false;
            }
            let split = g.splitter(at).is_some();
            for cells in g.cells.iter_mut() {
                cells[at..].rotate_right(1);
                cells[at] = None;
            }
            for (r, s) in g.spans.iter_mut().enumerate() {
                let Some(s) = s else { continue };
                let (first, last) = (s.first as usize, s.last as usize);
                let own = r == row;
                let main = |n: Node| row == 0 && node == n;
                if first > at || (first == at && !(split || own || main(Node::AfterSplit))) {
                    s.first += 1;
                    s.last += 1;
                } else if last >= at || (last + 1 == at && (own || main(Node::BeforeMerge))) {
                    s.last += 1;
                }
            }
            g.cols += 1;
            true
        })
    }

    /// Make room at `spot`. Returns the empty cell there.
    fn open(&mut self, spot: Spot) -> Option<(usize, usize)> {
        match spot {
            Spot::Cell { row, col } => {
                (row < self.rows() && col < self.cols() && self.is_empty(row, col))
                    .then_some((row, col))
            }
            Spot::Wire { row, col, node } => self.open_col(col, row, node).then_some((row, col)),
            Spot::Below { row, col } => self
                .try_change(|g| {
                    let new = row + 1;
                    (row < g.rows() && g.rows() < MAX_ROWS) && {
                        g.spans[new..].rotate_right(1);
                        g.cells[new..].rotate_right(1);
                        let col = col as u8;
                        g.spans[new] = Some(Span {
                            first: col,
                            last: col,
                        });
                        g.cells[new] = [None; MAX_COLS];
                        true
                    }
                })
                .then_some((row + 1, col)),
        }
    }

    /// Put `id` at `spot`, or open a branch with nothing in it (the dry signal) with `None`.
    /// Returns whether it did.
    pub fn insert(&mut self, id: Option<BlockId>, spot: Spot) -> bool {
        self.try_change(|g| {
            let Some((row, col)) = g.open(spot) else {
                return false;
            };
            id.is_none_or(|id| g.place(id, row, col))
        })
    }

    /// Move the block at `from` to `spot`, closing the hole it leaves. A Split takes the branches
    /// that carry its right side along. Returns whether anything changed.
    pub fn relocate(&mut self, from: (usize, usize), mut spot: Spot) -> bool {
        let old = *self;
        self.try_change(|g| {
            let (row, col) = from;
            let Some(cell) = g.cell(row, col) else {
                return false;
            };
            let is_split = cell.block().is_some_and(|id| id.kind == BlockKind::Split);
            let mut lanes = [false; MAX_ROWS];
            if row == 0 && is_split {
                for (lane, span) in lanes.iter_mut().zip(g.spans).skip(1) {
                    *lane = span.is_some_and(|s| s.first as usize == col + 1);
                }
            }
            g.cells[row][col] = None;
            let (Spot::Cell { row: r, col: c }
            | Spot::Wire { row: r, col: c, .. }
            | Spot::Below { row: r, col: c }) = &mut spot;
            if g.drop_emptied(row) {
                // It was all its branch had: that row is gone.
                if *r == row {
                    return false;
                }
                *r -= usize::from(*r > row);
            }
            if *c != col && g.close_col(col) {
                *c -= usize::from(*c > col);
            }
            let Some((r, c)) = g.open(spot) else {
                return false;
            };
            g.cells[r][c] = Some(cell);
            for row in (1..g.rows()).filter(|&r| lanes[r]) {
                if let Some(span) = g.spans[row] {
                    let first = c as u8 + 1;
                    let last = span.last.max(first);
                    g.set_span(row, Span { first, last });
                }
            }
            *g = g.tidied();
            *g != old
        })
    }

    /// Take out the block at (`row`, `col`) and close the hole: its branch goes when that was its
    /// last block, its column when nothing else is in it. Returns whether there was a block.
    pub fn take_out(&mut self, row: usize, col: usize) -> bool {
        self.try_change(|g| {
            g.remove(row, col) && {
                g.drop_emptied(row);
                g.close_col(col);
                *g = g.tidied();
                true
            }
        })
    }

    /// Take out branch `row` after its last block went, unless it carries a Split's side.
    fn drop_emptied(&mut self, row: usize) -> bool {
        let first = self.span(row).map_or(0, |s| s.first as usize);
        self.splitter(first).is_none() && self.remove_branch(row)
    }

    /// Take out the empty column `col`, unless a branch has only that one.
    fn close_col(&mut self, col: usize) -> bool {
        let only = |s: &Span| s.first as usize == col && s.last as usize == col;
        !self.spans[1..].iter().flatten().any(only) && self.remove_col(col)
    }

    /// The same chain without its empty columns. One stays where taking it out would change the
    /// sound: a branch's only one, or the last when it keeps a branch from running on to Out.
    pub fn tidied(mut self) -> Self {
        for col in (0..self.cols()).rev() {
            let merges = |s: &Span| s.last as usize + 1 == col;
            let at_out = col + 1 == self.cols() && self.spans[1..].iter().flatten().any(merges);
            if !at_out {
                self.close_col(col);
            }
        }
        self
    }

    /// Which row of `old` each row was, so that its level and pan follow it; `None` for a new
    /// branch. Branches are known by their blocks, then empty ones by their order.
    pub fn rows_from(&self, old: &Self) -> [Option<usize>; MAX_ROWS] {
        let mut from = [None; MAX_ROWS];
        if self.rows() == old.rows() {
            for (row, from) in from.iter_mut().enumerate() {
                *from = Some(row);
            }
            return from;
        }
        from[0] = Some(0);
        let blocks = |g: &Self, row: usize| g.cells[row].iter().flatten().count();
        let shared = |new: usize, was: usize| {
            let cells = self.cells[new].iter().flatten();
            cells
                .filter(|&&c| old.cells[was].contains(&Some(c)))
                .count()
        };
        for new in 1..self.rows() {
            let free = (1..old.rows()).filter(|&w| !from.contains(&Some(w)));
            from[new] = if blocks(self, new) == 0 {
                free.min_by_key(|&w| (blocks(old, w) > 0, w))
                    .filter(|&w| blocks(old, w) == 0)
            } else {
                // The first of the best.
                free.rev()
                    .max_by_key(|&w| shared(new, w))
                    .filter(|&w| shared(new, w) > 0)
            };
        }
        from
    }

    /// Take out column `col` if no block is in it. Branches lose the column; a branch that
    /// covered only that column goes away.
    pub fn remove_col(&mut self, col: usize) -> bool {
        self.try_change(|g| {
            if g.cols() <= 1 || col >= g.cols() || g.cells.iter().any(|row| row[col].is_some()) {
                return false;
            }
            for row in g.cells.iter_mut() {
                row[col..].rotate_left(1);
                row[MAX_COLS - 1] = None;
            }
            for span in g.spans.iter_mut().skip(1) {
                if let Some(s) = span {
                    let (first, last) = (s.first as usize, s.last as usize);
                    if first == col && last == col {
                        *span = None;
                    } else if first > col {
                        s.first -= 1;
                        s.last -= 1;
                    } else if last >= col {
                        s.last -= 1;
                    }
                }
            }
            g.cols -= 1;
            g.pack_branches();
            true
        })
    }

    /// Add a branch at the bottom over `span`. Returns whether it did.
    pub fn add_branch(&mut self, span: Span) -> bool {
        self.try_change(|g| {
            let r = g.rows();
            r < MAX_ROWS && {
                g.spans[r] = Some(span);
                true
            }
        })
    }

    /// Give the Split at `col` of the main row a branch, if none starts there: up to the effects
    /// it can join in stereo, or to Out. Adds a column after a Split in the last one. Returns
    /// whether it has one.
    pub fn give_branch(&mut self, col: usize) -> bool {
        self.try_change(|g| {
            let first = col + 1;
            if g.splitter(first).is_none() || (first == g.cols() && !g.insert_col(Some(col))) {
                return false;
            }
            if g.has_split_branch(col) {
                return true;
            }
            let effect = |id: BlockId| {
                use BlockKind::{Delay, Modulation, Reverb};
                matches!(id.kind, Delay | Modulation | Reverb)
            };
            let end = (first + 1..g.cols())
                .find(|&c| g.get(0, c).is_some_and(effect))
                .unwrap_or(g.cols());
            g.add_branch(Span {
                first: first as u8,
                last: end as u8 - 1,
            })
        })
    }

    /// Whether the Split at `col` of the main row has a branch to send a side down.
    pub fn has_split_branch(&self, col: usize) -> bool {
        self.splitter(col + 1).is_some()
            && (1..self.rows()).any(|r| self.spans[r].is_some_and(|s| s.first as usize == col + 1))
    }

    /// Take out branch `row` if it has no blocks.
    pub fn remove_branch(&mut self, row: usize) -> bool {
        self.try_change(|g| {
            row >= 1 && row < g.rows() && g.cells[row].iter().all(Option::is_none) && {
                g.spans[row] = None;
                g.pack_branches();
                true
            }
        })
    }

    /// Change where branch `row` splits off and merges back. Its blocks must stay inside.
    pub fn set_span(&mut self, row: usize, span: Span) -> bool {
        self.try_change(|g| {
            row >= 1 && row < g.rows() && {
                g.spans[row] = Some(span);
                true
            }
        })
    }

    pub fn set_input(&mut self, on: bool) {
        self.input = on;
    }

    pub fn set_output(&mut self, on: bool) {
        self.output = on;
    }

    /// Close gaps left by a removed branch, keeping the order of the others.
    fn pack_branches(&mut self) {
        let mut to = 1;
        for from in 1..MAX_ROWS {
            if self.spans[from].is_some() {
                if from != to {
                    self.spans[to] = self.spans[from].take();
                    self.cells[to] = std::mem::replace(&mut self.cells[from], [None; MAX_COLS]);
                }
                to += 1;
            } else {
                self.cells[from] = [None; MAX_COLS];
            }
        }
    }

    /// The grid as text, for the host's project:
    /// `g1;<cols>;<io>;<row>;<row>…`, where `<io>` is `i`, `o`, both or `-`, and each row is
    /// `<first>-<last>:` (branches only) followed by one cell per column of its span: `-` for
    /// empty, or a kind code and the copy, such as `a0`; a `?` after them marks a missing block
    /// whose code and copy this version would otherwise play.
    pub fn encode(&self) -> String {
        let mut out = format!("g1;{}", self.cols);
        let io = match (self.input, self.output) {
            (true, true) => "io",
            (true, false) => "i",
            (false, true) => "o",
            (false, false) => "-",
        };
        out.push(';');
        out.push_str(io);
        for r in 0..self.rows() {
            out.push(';');
            let span = self.span(r).unwrap_or(Span { first: 0, last: 0 });
            if r > 0 {
                out.push_str(&format!("{}-{}:", span.first, span.last));
            }
            let cells: Vec<String> = (span.first..=span.last)
                .map(|c| match self.cells[r][c as usize] {
                    Some(cell) => {
                        let (code, copy) = cell.key();
                        let marked = cell.block().is_none()
                            && BlockKind::from_code(code).is_some_and(|k| copy < k.copies());
                        format!("{code}{copy}{}", if marked { "?" } else { "" })
                    }
                    None => "-".into(),
                })
                .collect();
            out.push_str(&cells.join(","));
        }
        out
    }

    /// The stereo blocks as text, kept beside [`Grid::encode`]'s so that a version from before
    /// them still opens the grid: `w1`, then for each `;<kind><copy>:<input><output>`, a side
    /// being `b` (both), `l` or `r`. Never empty: an empty one is from before.
    pub fn encode_wiring(&self) -> String {
        let mut out = "w1".to_string();
        for (kind, copies) in BlockKind::ALL.into_iter().zip(&self.ports) {
            for (copy, ports) in copies.iter().enumerate() {
                let id = BlockId::new(kind, copy as u8);
                if let Some(p) = ports.filter(|_| self.contains(id)) {
                    let (code, input, output) = (kind.code(), p.input.code(), p.output.code());
                    out.push_str(&format!(";{code}{copy}:{input}{output}"));
                }
            }
        }
        out
    }

    /// The grid stored by [`Grid::encode`] and [`Grid::encode_wiring`]. What the wiring says of a
    /// block that is not there, or that this version does not know, is skipped.
    pub fn decode_wired(text: &str, wiring: &str) -> Option<Self> {
        let mut grid = Self::decode_blocks(text)?;
        let mut parts = wiring.split(';');
        if parts.next() != Some("w1") {
            if let Some(id) = grid.last_reverb() {
                grid.set_ports(id, Some(Ports::default()));
            }
            return Some(grid);
        }
        for part in parts {
            let mut chars = part.chars();
            let kind = chars.next().and_then(BlockKind::from_code);
            let Some((copy, sides)) = chars.as_str().split_once(':') else {
                continue;
            };
            let mut sides = sides.chars().map(Side::from_code);
            if let (Some(kind), Ok(copy), Some(Some(input)), Some(Some(output))) =
                (kind, copy.parse(), sides.next(), sides.next())
            {
                grid.set_ports(BlockId::new(kind, copy), Some(Ports { input, output }));
            }
        }
        Some(grid)
    }

    /// The grid stored by [`Grid::encode`] alone, before blocks could be stereo.
    pub fn decode(text: &str) -> Option<Self> {
        Self::decode_wired(text, "")
    }

    /// Blocks this version cannot play (from a newer
    /// one: an unknown kind, or one copy too many) are kept as missing; anything else unreadable
    /// or invalid gives `None`.
    fn decode_blocks(text: &str) -> Option<Self> {
        let mut parts = text.split(';');
        if parts.next()? != "g1" {
            return None;
        }
        let cols: u8 = parts.next()?.parse().ok()?;
        let mut grid = Self::empty(cols);
        let io = parts.next()?;
        grid.input = io.contains('i');
        grid.output = io.contains('o');
        for (r, row) in parts.enumerate() {
            if r >= MAX_ROWS {
                return None;
            }
            let (span, cells) = if r == 0 {
                (
                    Span {
                        first: 0,
                        last: cols.checked_sub(1)?,
                    },
                    row,
                )
            } else {
                let (span, cells) = row.split_once(':')?;
                let (first, last) = span.split_once('-')?;
                let span = Span {
                    first: first.parse().ok()?,
                    last: last.parse().ok()?,
                };
                grid.spans[r] = Some(span);
                (span, cells)
            };
            let cells: Vec<&str> = cells.split(',').collect();
            if cells.len() != (span.last as usize + 1).checked_sub(span.first as usize)? {
                return None;
            }
            for (i, cell) in cells.into_iter().enumerate() {
                let col = span.first as usize + i;
                if col >= MAX_COLS {
                    return None;
                }
                let mut chars = cell.chars();
                grid.cells[r][col] = match chars.next()? {
                    '-' => None,
                    code => {
                        let text = chars.as_str();
                        let copy: u8 = text.strip_suffix('?').unwrap_or(text).parse().ok()?;
                        Some(match BlockKind::from_code(code) {
                            Some(kind) if copy < kind.copies() && !text.ends_with('?') => {
                                Cell::Block(BlockId::new(kind, copy))
                            }
                            _ => Cell::Missing { code, copy },
                        })
                    }
                };
            }
        }
        grid.valid().then_some(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_belongs_to_an_amp_in_the_chain() {
        let amp = |grid: &str, selected| Grid::decode(grid).unwrap().output_amp(selected);
        assert_eq!(amp("g1;2;io;a0,a1", 1), 1);
        assert_eq!(amp("g1;1;io;a1", 0), 1);
        assert_eq!(amp("g1;1;io;e0", 1), 0);
    }

    #[test]
    fn steps_split_run_and_merge_column_by_column() {
        let mut grid = Grid::default();
        assert!(grid.add_branch(Span { first: 1, last: 2 }));
        assert!(grid.place(BlockId::new(BlockKind::Delay, 0), 1, 1));
        assert!(grid.add_branch(Span { first: 3, last: 4 }));
        let mut steps = Vec::new();
        grid.for_each_step(|s| steps.push(s));
        let block = |row, kind| Step::Block {
            row,
            id: BlockId::new(kind, 0),
        };
        assert_eq!(
            steps,
            [
                block(0, BlockKind::Overdrive),
                Step::Split {
                    row: 1,
                    splitter: None
                },
                block(0, BlockKind::Amp),
                block(1, BlockKind::Delay),
                block(0, BlockKind::SimCab),
                Step::Merge {
                    row: 1,
                    at_end: false
                },
                Step::Split {
                    row: 2,
                    splitter: None
                },
                Step::Merge {
                    row: 2,
                    at_end: true
                },
            ]
        );
    }

    use BlockKind::*;

    fn id(kind: BlockKind, copy: u8) -> BlockId {
        BlockId::new(kind, copy)
    }

    #[test]
    fn default_matches_the_racks_default() {
        assert_eq!(Grid::from_rack_bits(DEFAULT_RACK_BITS), Grid::default());
        // Pedal, amp, two empty slots, cabinet.
        let g = Grid::from_rack_bits(0x3_0021);
        assert_eq!(g.get(0, 4), Some(id(Cab, 0)));
        assert_eq!(g.get(0, 2), None);
        // Two amps do not read.
        assert_eq!(Grid::from_rack_bits(0x22), Grid::default());
        let g = Grid::default();
        assert_eq!(g.get(0, 0), Some(id(Overdrive, 0)));
        assert_eq!(g.get(0, 1), Some(id(Amp, 0)));
        assert_eq!(g.get(0, 2), Some(id(SimCab, 0)));
        assert!(g.has_input() && g.has_output());
        assert_eq!(g.rows(), 1);
    }

    #[test]
    fn two_amps_in_parallel_into_one_cab() {
        let mut g = Grid::default();
        // Split after the pedal, merge before the cabinet.
        assert!(g.add_branch(Span { first: 1, last: 1 }));
        assert!(g.place(id(Amp, 1), 1, 1));
        assert_eq!(g.rows(), 2);
        assert_eq!(g.span(1), Some(Span { first: 1, last: 1 }));
        // Outside its span a branch holds nothing.
        assert!(!g.place(id(Overdrive, 1), 1, 3));
        // No third amp.
        assert_eq!(g.free_copy(Amp), None);
        assert!(!g.place(id(Amp, 2), 0, 4));
        // The same copy only once.
        assert!(!g.place(id(Amp, 1), 0, 4));
    }

    #[test]
    fn spans_must_hold_their_blocks() {
        let mut g = Grid::default();
        assert!(g.add_branch(Span { first: 1, last: 3 }));
        assert!(g.place(id(Cab, 1), 1, 3));
        assert!(!g.set_span(1, Span { first: 1, last: 2 }));
        assert!(g.set_span(1, Span { first: 3, last: 4 }));
        assert!(!g.set_span(1, Span { first: 4, last: 3 }));
        assert!(!g.set_span(1, Span { first: 3, last: 5 }));
    }

    #[test]
    fn branches_up_to_the_limit_and_packed_on_removal() {
        let mut g = Grid::default();
        for _ in 1..MAX_ROWS {
            assert!(g.add_branch(Span { first: 0, last: 4 }));
        }
        assert!(!g.add_branch(Span { first: 0, last: 4 }));
        assert!(g.place(id(Overdrive, 3), 3, 2));
        assert!(g.remove_branch(1));
        assert_eq!(g.rows(), 3);
        assert_eq!(g.get(2, 2), Some(id(Overdrive, 3)));
        assert!(!g.remove_branch(2), "a branch with blocks stays");
        assert!(!g.remove_branch(0), "the main row stays");
    }

    #[test]
    fn columns_grow_and_shrink() {
        let mut g = Grid::default();
        assert!(g.add_branch(Span { first: 1, last: 2 }));
        assert!(g.place(id(Amp, 1), 1, 2));
        assert!(g.insert_col(None));
        assert_eq!(g.cols(), 6);
        assert_eq!(g.get(0, 1), Some(id(Overdrive, 0)));
        assert_eq!(g.span(1), Some(Span { first: 2, last: 3 }));
        assert_eq!(g.get(1, 3), Some(id(Amp, 1)));
        // Inside a span the branch stretches.
        assert!(g.insert_col(Some(2)));
        assert_eq!(g.span(1), Some(Span { first: 2, last: 4 }));
        assert!(g.remove_col(0));
        assert!(!g.remove_col(0), "column with the pedal");
        assert!(g.remove_col(2));
        assert_eq!(g.span(1), Some(Span { first: 1, last: 2 }));
        while g.cols() < MAX_COLS {
            assert!(g.insert_col(Some(g.cols() - 1)));
        }
        assert!(!g.insert_col(None));
    }

    #[test]
    fn removing_a_branchs_only_column_removes_the_branch() {
        let mut g = Grid::default();
        assert!(g.add_branch(Span { first: 4, last: 4 }));
        assert!(g.remove_col(4));
        assert_eq!(g.rows(), 1);
    }

    #[test]
    fn moves_swap_within_spans() {
        let mut g = Grid::default();
        assert!(g.move_block((0, 2), (0, 4)));
        assert_eq!(g.get(0, 4), Some(id(SimCab, 0)));
        assert_eq!(g.get(0, 2), None);
        assert!(g.add_branch(Span { first: 1, last: 2 }));
        assert!(g.move_block((0, 1), (1, 1)));
        assert_eq!(g.get(1, 1), Some(id(Amp, 0)));
        assert!(!g.move_block((1, 1), (1, 4)), "outside the branch");
        assert!(!g.move_block((0, 3), (0, 0)), "nothing to move");
    }

    #[test]
    fn text_round_trip() {
        let mut g = Grid::default();
        assert!(g.add_branch(Span { first: 1, last: 2 }));
        assert!(g.place(id(Amp, 1), 1, 1));
        assert!(g.place(id(Overdrive, 2), 1, 2));
        g.set_input(false);
        let text = g.encode();
        assert_eq!(text, "g1;5;o;o0,a0,s0,-,-;1-2:a1,o2");
        assert_eq!(Grid::decode(&text), Some(g));
        assert_eq!(
            Grid::decode(&Grid::default().encode()),
            Some(Grid::default())
        );
    }

    #[test]
    fn bad_text_is_refused_and_unknown_blocks_kept() {
        assert_eq!(Grid::decode(""), None);
        assert_eq!(Grid::decode("g2;5;io;-,-,-,-,-"), None);
        assert_eq!(Grid::decode("g1;5;io;-,-"), None, "wrong cell count");
        assert_eq!(Grid::decode("g1;3;io;a0,a0,-"), None, "same block twice");
        assert_eq!(Grid::decode("g1;3;io;z0,z0,-"), None, "same missing twice");
        // From a newer version: an unknown kind, one copy too many, a model it does not have.
        let text = "g1;5;io;o0?,z0,a5,a0,-";
        let mut g = Grid::decode(text).expect("missing blocks are kept");
        assert_eq!(g.encode(), text);
        assert_eq!((g.get(0, 1), g.get(0, 3)), (None, Some(id(Amp, 0))));
        assert!(g.is_missing(None) && g.is_missing(Some(id(Amp, 5))) && !g.is_empty(0, 1));
        let mut steps = 0;
        g.for_each_step(|_| steps += 1);
        assert_eq!(steps, 1, "only the amp plays");
        // Its copy is taken; it moves and goes like any block.
        assert_eq!(g.free_copy(Overdrive), Some(id(Overdrive, 1)));
        assert!(!g.remove_col(1) && g.move_block((0, 1), (0, 4)) && g.remove(0, 4));
        assert_eq!(g.replace(0, 0, Overdrive), Some(id(Overdrive, 0)));
        assert_eq!(g.encode(), "g1;5;io;o0,-,a5,a0,-");
    }

    #[test]
    fn replace_swaps_the_kind_in_place_and_keeps_the_grid_on_failure() {
        let mut g = Grid::default();
        let (r, c) = g.position(id(Overdrive, 0)).expect("default has a pedal");
        assert_eq!(g.replace(r, c, Delay), Some(id(Delay, 0)));
        assert_eq!(g.get(r, c), Some(id(Delay, 0)));
        assert!(!g.contains(id(Overdrive, 0)));
        assert_eq!(g.replace(r, c, Amp), Some(id(Amp, 1)));
        let before = g;
        assert_eq!(g.replace(r, c + 99, Delay), None, "no block there");
        let (r, c) = g.position(id(SimCab, 0)).expect("default has a cabinet");
        assert_eq!(g.replace(r, c, Amp), None, "both amps are in the chain");
        assert_eq!(g, before);
    }

    #[test]
    fn a_grid_saved_before_stereo_keeps_its_last_reverb_stereo() {
        let stereo = |text: &str| Grid::decode(text).expect(text).encode_wiring();
        assert_eq!(stereo("g1;5;io;o0,a0,c0,-,-"), "w1");
        assert_eq!(stereo("g1;5;io;o0,a0,c0,r1,r0"), "w1;r0:bb");
        assert_eq!(stereo("g1;5;io;o0,a0,c0,-,r0;1-3:-,-,-"), "w1;r0:bb");
        // A branch still runs beside it.
        assert_eq!(stereo("g1;5;io;o0,a0,c0,-,r0;1-4:-,-,-,-"), "w1");
        // Saved since, a mono one stays mono.
        let g = Grid::decode_wired("g1;5;io;o0,a0,c0,-,r0", "w1").unwrap();
        assert_eq!(g.ports(id(Reverb, 0)), None);
    }

    #[test]
    fn a_new_block_is_mono_and_ports_follow_a_block_until_it_goes() {
        let mut g = Grid::default();
        let (delay, ports) = (
            id(Delay, 0),
            Ports {
                input: Side::Both,
                output: Side::Right,
            },
        );
        assert!(!g.set_ports(delay, Some(ports)), "not in the grid");
        assert!(g.place(delay, 0, 3));
        assert_eq!(g.ports(delay), None);
        assert!(!g.set_ports(id(Amp, 0), Some(ports)), "an amp is mono");
        assert!(g.set_ports(delay, Some(ports)));
        assert!(g.move_block((0, 3), (0, 4)));
        assert_eq!(g.encode_wiring(), "w1;d0:br");
        let read = |w: &str| Grid::decode_wired(&g.encode(), w).unwrap();
        assert_eq!(read(&g.encode_wiring()), g);
        // Blocks that are not there, unknown ones and nonsense are skipped.
        assert_eq!(read("w1;z9:bb;d1:bb;a0:bb;d;d0;d0:x;;d0:br;d300:bb"), g);
        assert!(g.remove(0, 4) && g.place(delay, 0, 4));
        assert_eq!(g.ports(delay), None);
    }

    #[test]
    fn a_click_turns_a_side_on_or_off_but_never_both_off() {
        use Side::*;
        assert_eq!(Both.toggled(Right), Left);
        assert_eq!(Left.toggled(Right), Both);
        assert_eq!(Left.toggled(Left), Right);
    }

    #[test]
    fn a_split_gives_its_branch_a_side_and_stereo_comes_back_where_they_meet() {
        let mut g = Grid::decode_wired("g1;5;io;m0,y0,a0,d0,o0;2-2:a1", "w1;m0:bb;d0:bb").unwrap();
        let wires = g.wires();
        let main = |w: &Wires| [0, 1, 2, 3, 4].map(|c| w.before(0, c));
        assert_eq!(main(&wires), [false, true, false, true, true]);
        assert!(!wires.after(0, 4), "a drive is mono");
        assert!(!wires.before(1, 2));
        let right = Some(Lane {
            split: 0,
            right: true,
        });
        assert_eq!(wires.lane(1), right);
        assert_eq!(wires.lane(0), None, "they met again");
        let end = |sided| Some(LeftEnd { row: 1, sided });
        assert_eq!(wires.left_end(0), end(true));
        // Up to Out, each stays on its side.
        assert!(g.set_span(1, Span { first: 2, last: 4 }));
        let wires = g.wires();
        assert_eq!(wires.lane(1), right);
        assert_eq!(wires.lane(0), None, "the delay made it stereo");
        assert_eq!(wires.left_end(0), None, "it is the main row, up to Out");
        let mut early = g;
        assert!(early.set_span(1, Span { first: 2, last: 3 }));
        assert_eq!(early.wires().left_end(0), end(false), "after the delay");
        assert!(g.remove(0, 3));
        assert!(g.wires().lane(0).is_some_and(|l| !l.right));
        // Without its Split it is a branch like any other.
        assert!(g.remove(0, 1));
        assert_eq!(g.wires().lane(1), None);
        assert!(g.wires().before(1, 2), "a copy of the stereo signal");
    }

    #[test]
    fn a_split_stays_on_the_main_row_with_its_branch() {
        let mut g = Grid::decode("g1;6;io;o0,y0,a0,c0,-,-;2-3:-,-").unwrap();
        assert!(!g.move_block((0, 1), (1, 2)), "off the main row");
        assert!(g.insert_col(Some(1)));
        assert_eq!(g.span(1), Some(Span { first: 2, last: 4 }));
        assert!(g.move_block((0, 1), (0, 0)));
        assert_eq!(g.span(1), Some(Span { first: 1, last: 4 }));
        assert!(g.has_split_branch(0));
    }

    #[test]
    fn a_new_split_gets_a_branch() {
        let spans = |text: &str, col| {
            let mut g = Grid::decode(text).unwrap();
            assert!(g.give_branch(col), "{text}");
            (g.cols(), g.rows(), g.span(1).map(|s| (s.first, s.last)))
        };
        // Up to the delay; to Out; into a new column; one that starts there already.
        assert_eq!(spans("g1;5;io;o0,y0,a0,c0,d0", 1), (5, 2, Some((2, 3))));
        assert_eq!(spans("g1;3;io;y0,a0,c0", 0), (3, 2, Some((1, 2))));
        assert_eq!(spans("g1;2;io;a0,y0", 1), (3, 2, Some((2, 2))));
        assert_eq!(spans("g1;3;io;y0,a0,-;1-1:a1", 0), (3, 2, Some((1, 1))));
        // No room: the grid is full.
        let mut g = Grid::decode("g1;8;io;-,-,-,-,-,-,-,y0").unwrap();
        assert!(!g.give_branch(7));
        let mut g = Grid::decode("g1;3;io;y0,-,-;0-0:-;0-0:-;0-0:-").unwrap();
        assert!(!g.give_branch(0));
    }

    fn text(g: &Grid) -> String {
        g.encode()
    }

    fn wire(row: usize, col: usize, node: Node) -> Spot {
        Spot::Wire { row, col, node }
    }

    #[test]
    fn a_block_goes_into_the_middle_of_a_row() {
        let start = Grid::decode_wired("g1;3;io;o0,a0,s0;1-1:a1", "w1").unwrap();
        let put = |spot| {
            let mut g = start;
            assert!(g.insert(Some(id(Eq, 0)), spot), "{spot:?}");
            text(&g)
        };
        use Node::{AfterSplit, BeforeMerge, Between};
        // Outside the branch, then alongside its first block and its last.
        assert_eq!(put(wire(0, 1, Between)), "g1;4;io;o0,e0,a0,s0;2-2:a1");
        assert_eq!(put(wire(0, 1, AfterSplit)), "g1;4;io;o0,e0,a0,s0;1-2:-,a1");
        assert_eq!(put(wire(0, 2, BeforeMerge)), "g1;4;io;o0,a0,e0,s0;1-2:a1,-");
        assert_eq!(put(wire(0, 2, Between)), "g1;4;io;o0,a0,e0,s0;1-1:a1");
        // The branch's own ends.
        assert_eq!(put(wire(1, 1, Between)), "g1;4;io;o0,-,a0,s0;1-2:e0,a1");
        assert_eq!(put(wire(1, 2, Between)), "g1;4;io;o0,a0,-,s0;1-2:a1,e0");
    }

    #[test]
    fn a_branch_opens_between_two_rows() {
        let mut g = Grid::decode_wired("g1;2;io;a0,s0;0-1:a1,s1", "w1").unwrap();
        let old = g;
        assert!(g.insert(Some(id(Eq, 0)), Spot::Below { row: 0, col: 0 }));
        assert_eq!(text(&g), "g1;2;io;a0,s0;0-0:e0;0-1:a1,s1");
        assert_eq!(g.rows_from(&old)[..3], [Some(0), None, Some(1)]);
        assert!(g.insert(None, Spot::Below { row: 2, col: 1 }), "dry");
        assert_eq!(text(&g), "g1;2;io;a0,s0;0-0:e0;0-1:a1,s1;1-1:-");
        assert!(!g.insert(None, Spot::Below { row: 0, col: 0 }), "four rows");
        let old = g;
        assert!(g.take_out(1, 0));
        assert_eq!(text(&g), "g1;2;io;a0,s0;0-1:a1,s1;1-1:-");
        assert_eq!(g.rows_from(&old)[..3], [Some(0), Some(2), Some(3)]);
    }

    #[test]
    fn taking_a_block_out_closes_its_hole() {
        let mut g = Grid::decode_wired("g1;4;io;o0,a0,-,s0;1-2:a1,e0", "w1").unwrap();
        assert!(g.take_out(1, 2));
        assert_eq!(text(&g), "g1;3;io;o0,a0,s0;1-1:a1");
        assert!(g.take_out(0, 1));
        assert_eq!(text(&g), "g1;3;io;o0,-,s0;1-1:a1");
        assert!(g.take_out(1, 1));
        assert_eq!(text(&g), "g1;2;io;o0,s0");
        // A Split keeps its branch.
        let mut g = Grid::decode_wired("g1;3;io;y0,a0,s0;1-1:a1", "w1").unwrap();
        assert!(g.take_out(1, 1));
        assert_eq!(text(&g), "g1;3;io;y0,a0,s0;1-1:-");
    }

    #[test]
    fn a_block_moves_to_any_spot_even_when_the_chain_is_full() {
        let mut g = Grid::decode_wired("g1;8;io;o0,o1,o2,o3,a0,s0,d0,r0", "w1").unwrap();
        g.set_ports(id(Delay, 0), Some(Ports::default()));
        assert!(!g.insert(Some(id(Eq, 0)), wire(0, 2, Node::Between)));
        assert!(g.relocate((0, 6), wire(0, 1, Node::Between)));
        assert_eq!(text(&g), "g1;8;io;o0,d0,o1,o2,o3,a0,s0,r0");
        assert!(g.ports(id(Delay, 0)).is_some(), "still stereo");
        assert!(!g.relocate((0, 1), wire(0, 2, Node::Between)), "in place");
        assert!(!g.relocate((0, 1), wire(0, 1, Node::Between)), "in place");
        assert!(g.relocate((0, 1), Spot::Below { row: 0, col: 5 }));
        assert_eq!(text(&g), "g1;7;io;o0,o1,o2,o3,a0,s0,r0;4-4:d0");
        // Its branch goes with it.
        assert!(g.relocate((1, 4), wire(0, 7, Node::Between)));
        assert_eq!(text(&g), "g1;8;io;o0,o1,o2,o3,a0,s0,r0,d0");
    }

    #[test]
    fn a_split_moves_with_its_branch() {
        let mut g = Grid::decode_wired("g1;4;io;y0,o0,a0,s0;1-2:-,a1", "w1").unwrap();
        assert!(g.relocate((0, 0), wire(0, 2, Node::Between)));
        assert_eq!(text(&g), "g1;4;io;o0,y0,a0,s0;2-2:a1");
        assert!(g.has_split_branch(1));
    }

    #[test]
    fn tidying_never_changes_what_plays() {
        let tidy = |t: &str| text(&Grid::decode_wired(t, "w1").unwrap().tidied());
        assert_eq!(tidy("g1;5;io;o0,-,a0,-,-"), "g1;2;io;o0,a0");
        assert_eq!(tidy("g1;2;io;-,-"), "g1;1;io;-");
        // The branch does not reach Out: its pan would start to count.
        assert_eq!(tidy("g1;4;io;-,a0,-,-;1-1:a1"), "g1;2;io;a0,-;0-0:a1");
        // A dry branch adds the signal to itself.
        assert_eq!(tidy("g1;3;io;o0,-,a0;1-1:-"), "g1;3;io;o0,-,a0;1-1:-");
    }
}
