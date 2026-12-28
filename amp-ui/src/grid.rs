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
//! The grid holds only where blocks are. Whether a block is on (bypass when off) and the mix of
//! each branch at its merge are host parameters, so hosts can automate them.
//!
//! Hosts allow a fixed set of parameters, so each kind of block has a fixed number of copies
//! ([`BlockKind::copies`]), each with its own parameters; a [`BlockId`] names one copy.

/// Slots of the rack the grid replaced, for [`Grid::from_rack_bits`].
const RACK_SLOTS: usize = 5;
/// The old rack's default: pedal, amp, cabinet.
pub const DEFAULT_RACK_BITS: u64 = 0x321;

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
    pub const ALL: [BlockKind; 11] = [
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
            BlockKind::Modulation => 4,
            BlockKind::Eq => 2,
            BlockKind::Tone => 2,
            BlockKind::FiveBand => 2,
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
        }
    }

    fn from_code(code: char) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }
}

/// One step of running the grid, in the order the audio must follow
/// ([`Grid::for_each_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Branch `row` starts: it takes a copy of the main row's signal as it is now.
    Split { row: usize },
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

/// The grid. Always valid: every block at most once, copies in range, branch blocks inside
/// their span, at least one column and one row. Every change that would break that is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    cols: u8,
    cells: [[Option<Cell>; MAX_COLS]; MAX_ROWS],
    /// `spans[0]` is unused: the main row spans every column. A branch row without a span is
    /// not in the grid.
    spans: [Option<Span>; MAX_ROWS],
    input: bool,
    output: bool,
}

impl Default for Grid {
    /// In, pedal, amp, cabinet, two empty columns, Out: the rack's default with its ends.
    fn default() -> Self {
        let mut grid = Self::empty(5);
        for (cell, kind) in
            grid.cells[0]
                .iter_mut()
                .zip([BlockKind::Overdrive, BlockKind::Amp, BlockKind::Cab])
        {
            *cell = Some(Cell::Block(BlockId::new(kind, 0)));
        }
        grid
    }
}

impl Grid {
    fn empty(cols: u8) -> Self {
        Self {
            cols,
            cells: [[None; MAX_COLS]; MAX_ROWS],
            spans: [None; MAX_ROWS],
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
        if grid.valid() { grid } else { Self::default() }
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

    pub fn contains(&self, id: BlockId) -> bool {
        self.position(id).is_some()
    }

    /// Every step of running the grid, column by column: in each column the branches that
    /// start there split off, then the main row's block runs, then the branches' blocks, then
    /// the branches that end there merge. Allocates nothing.
    pub fn for_each_step(&self, mut step: impl FnMut(Step)) {
        let rows = self.rows();
        let last = self.cols() - 1;
        for col in 0..self.cols() {
            for (row, span) in self.spans.iter().enumerate().take(rows).skip(1) {
                if span.is_some_and(|s| s.first as usize == col) {
                    step(Step::Split { row });
                }
            }
            for (row, cells) in self.cells.iter().enumerate().take(rows) {
                if let Some(id) = cells[col].and_then(Cell::block) {
                    step(Step::Block { row, id });
                }
            }
            for (row, span) in self.spans.iter().enumerate().take(rows).skip(1) {
                if span.is_some_and(|s| s.last as usize == col) {
                    step(Step::Merge {
                        row,
                        at_end: col == last,
                    });
                }
            }
        }
    }

    /// The reverb that runs stereo on a stereo Out: the main row's last block, when it is a
    /// reverb and every branch has merged before its column. Every other reverb runs mono,
    /// like the other blocks.
    pub fn stereo_reverb(&self) -> Option<BlockId> {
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
                if !inside || !playable || seen[..n].contains(&Some(cell.key())) {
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

    /// Put `id` into the empty cell at (`row`, `col`). Returns whether it did.
    pub fn place(&mut self, id: BlockId, row: usize, col: usize) -> bool {
        self.try_change(|g| {
            row < g.rows() && col < g.cols() && g.cells[row][col].is_none() && {
                g.cells[row][col] = Some(Cell::Block(id));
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

    /// Move the block at `from` to `to`, swapping with whatever is there (a block or nothing).
    pub fn move_block(&mut self, from: (usize, usize), to: (usize, usize)) -> bool {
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
    /// sides of the new column stretch over it.
    pub fn insert_col(&mut self, after: Option<usize>) -> bool {
        self.try_change(|g| {
            let at = after.map_or(0, |c| c + 1);
            if g.cols() >= MAX_COLS || at > g.cols() {
                return false;
            }
            for row in g.cells.iter_mut() {
                row[at..].rotate_right(1);
                row[at] = None;
            }
            for s in g.spans.iter_mut().flatten() {
                if s.first as usize >= at {
                    s.first += 1;
                    s.last += 1;
                } else if s.last as usize >= at {
                    s.last += 1;
                }
            }
            g.cols += 1;
            true
        })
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

    /// The grid stored by [`Grid::encode`]. Blocks this version cannot play (from a newer
    /// one: an unknown kind, or one copy too many) are kept as missing; anything else unreadable
    /// or invalid gives `None`.
    pub fn decode(text: &str) -> Option<Self> {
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
                Step::Split { row: 1 },
                block(0, BlockKind::Amp),
                block(1, BlockKind::Delay),
                block(0, BlockKind::Cab),
                Step::Merge {
                    row: 1,
                    at_end: false
                },
                Step::Split { row: 2 },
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
        assert_eq!(Grid::default(), Grid::from_rack_bits(DEFAULT_RACK_BITS));
        // Pedal, amp, two empty slots, cabinet.
        let g = Grid::from_rack_bits(0x3_0021);
        assert_eq!(g.get(0, 4), Some(id(Cab, 0)));
        assert_eq!(g.get(0, 2), None);
        // Two amps do not read.
        assert_eq!(Grid::from_rack_bits(0x22), Grid::default());
        let g = Grid::default();
        assert_eq!(g.get(0, 0), Some(id(Overdrive, 0)));
        assert_eq!(g.get(0, 1), Some(id(Amp, 0)));
        assert_eq!(g.get(0, 2), Some(id(Cab, 0)));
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
        assert_eq!(g.get(0, 4), Some(id(Cab, 0)));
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
        assert_eq!(text, "g1;5;o;o0,a0,c0,-,-;1-2:a1,o2");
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
        let (r, c) = g.position(id(Cab, 0)).expect("default has a cabinet");
        assert_eq!(g.replace(r, c, Amp), None, "both amps are in the chain");
        assert_eq!(g, before);
    }

    #[test]
    fn only_a_reverb_last_on_the_main_row_after_every_merge_is_stereo() {
        let mut g = Grid::default();
        assert_eq!(g.stereo_reverb(), None, "the last block is the cabinet");
        assert!(g.place(id(Reverb, 0), 0, 4));
        assert_eq!(g.stereo_reverb(), Some(id(Reverb, 0)));
        assert!(g.place(id(Reverb, 1), 0, 3));
        assert_eq!(
            g.stereo_reverb(),
            Some(id(Reverb, 0)),
            "the one before is mono"
        );
        assert!(g.add_branch(Span { first: 1, last: 3 }));
        assert_eq!(g.stereo_reverb(), Some(id(Reverb, 0)));
        assert!(g.set_span(1, Span { first: 1, last: 4 }));
        assert_eq!(g.stereo_reverb(), None, "a branch still runs beside it");
    }
}
