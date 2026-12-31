use std::collections::VecDeque;

use serde::Serialize;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use vte::{Params, Parser, Perform};

pub const MAX_ROWS: usize = 1024;
pub const MAX_COLS: usize = 1024;
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CellAttributes {
    pub bold: bool,
    pub underline: bool,
    pub inverse: bool,
    pub fg: Color,
    pub bg: Color,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub symbol: String,
    pub width: u8,
    pub continuation: bool,
    pub attrs: CellAttributes,
}

impl Cell {
    fn blank(attrs: CellAttributes) -> Self {
        Self {
            symbol: " ".to_owned(),
            width: 1,
            continuation: false,
            attrs,
        }
    }

    fn continuation(attrs: CellAttributes) -> Self {
        Self {
            symbol: String::new(),
            width: 0,
            continuation: true,
            attrs,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TerminalSnapshot {
    pub rows: usize,
    pub cols: usize,
    pub cursor: Cursor,
    pub alternate_screen: bool,
    pub bracketed_paste: bool,
    pub title: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SavedCursor {
    row: usize,
    col: usize,
    attrs: CellAttributes,
    pending_wrap: bool,
}

#[derive(Clone, Debug)]
struct ScreenBuffer {
    rows: usize,
    cols: usize,
    cells: Vec<Cell>,
    cursor_row: usize,
    cursor_col: usize,
    saved: SavedCursor,
    current_attrs: CellAttributes,
    scroll_top: usize,
    scroll_bottom: usize,
    pending_wrap: bool,
    auto_wrap: bool,
}

impl ScreenBuffer {
    fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.clamp(1, MAX_ROWS);
        let cols = cols.clamp(1, MAX_COLS);
        let attrs = CellAttributes::default();
        Self {
            rows,
            cols,
            cells: vec![Cell::blank(attrs); rows * cols],
            cursor_row: 0,
            cursor_col: 0,
            saved: SavedCursor {
                row: 0,
                col: 0,
                attrs,
                pending_wrap: false,
            },
            current_attrs: attrs,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            pending_wrap: false,
            auto_wrap: true,
        }
    }

    fn index(&self, row: usize, col: usize) -> usize {
        row * self.cols + col
    }

    fn cell(&self, row: usize, col: usize) -> &Cell {
        &self.cells[self.index(row, col)]
    }

    fn clear_row(&mut self, row: usize, attrs: CellAttributes) {
        let start = row * self.cols;
        self.cells[start..start + self.cols].fill(Cell::blank(attrs));
    }

    fn clear_cells(
        &mut self,
        start_row: usize,
        start_col: usize,
        count: usize,
        attrs: CellAttributes,
    ) {
        for offset in 0..count {
            let index = start_row * self.cols + start_col + offset;
            if let Some(cell) = self.cells.get_mut(index) {
                *cell = Cell::blank(attrs);
            }
        }
    }

    fn save_cursor(&mut self) {
        self.saved = SavedCursor {
            row: self.cursor_row,
            col: self.cursor_col,
            attrs: self.current_attrs,
            pending_wrap: self.pending_wrap,
        };
    }

    fn restore_cursor(&mut self) {
        self.cursor_row = self.saved.row.min(self.rows - 1);
        self.cursor_col = self.saved.col.min(self.cols - 1);
        self.current_attrs = self.saved.attrs;
        self.pending_wrap = self.saved.pending_wrap;
    }

    fn reset(&mut self) {
        let attrs = CellAttributes::default();
        self.cells.fill(Cell::blank(attrs));
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.saved = SavedCursor {
            row: 0,
            col: 0,
            attrs,
            pending_wrap: false,
        };
        self.current_attrs = attrs;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.pending_wrap = false;
        self.auto_wrap = true;
    }

    fn line_feed(&mut self, scrollback: Option<&mut VecDeque<Vec<Cell>>>) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up(1, scrollback);
        } else {
            self.cursor_row = (self.cursor_row + 1).min(self.rows - 1);
        }
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down(1);
        } else {
            self.cursor_row = self.cursor_row.saturating_sub(1);
        }
    }

    fn scroll_up(&mut self, count: usize, mut scrollback: Option<&mut VecDeque<Vec<Cell>>>) {
        for _ in 0..count.min(self.scroll_bottom - self.scroll_top + 1) {
            if self.scroll_top == 0 {
                if let Some(ref mut buffer) = scrollback {
                    buffer.push_back(self.cells[0..self.cols].to_vec());
                }
            }
            let start = self.scroll_top * self.cols;
            let end = (self.scroll_bottom + 1) * self.cols;
            shift_left(&mut self.cells, start, end, self.cols);
            let blank = Cell::blank(CellAttributes::default());
            self.cells[end - self.cols..end].fill(blank);
        }
    }

    fn scroll_down(&mut self, count: usize) {
        for _ in 0..count.min(self.scroll_bottom - self.scroll_top + 1) {
            let start = self.scroll_top * self.cols;
            let end = (self.scroll_bottom + 1) * self.cols;
            shift_right(&mut self.cells, start, end, self.cols);
            let blank = Cell::blank(CellAttributes::default());
            self.cells[start..start + self.cols].fill(blank);
        }
    }

    fn print(&mut self, c: char, scrollback: &mut VecDeque<Vec<Cell>>) {
        let width = c.width().unwrap_or(0);
        if width == 0 {
            if let Some(cell) = self.previous_symbol_cell() {
                cell.symbol.push(c);
            }
            return;
        }

        if self.pending_wrap {
            if self.auto_wrap {
                self.cursor_col = 0;
                self.line_feed(Some(scrollback));
            }
            self.pending_wrap = false;
        }

        let width = width.min(2);
        if self.cursor_col + width > self.cols {
            if self.auto_wrap {
                self.cursor_col = 0;
                self.line_feed(Some(scrollback));
            } else {
                self.cursor_col = self.cols.saturating_sub(width);
            }
        }

        if width == 2 {
            self.clear_wide_overlap(self.cursor_row, self.cursor_col);
            self.clear_wide_overlap(self.cursor_row, self.cursor_col + 1);
        } else {
            self.clear_wide_overlap(self.cursor_row, self.cursor_col);
        }

        let index = self.index(self.cursor_row, self.cursor_col);
        self.cells[index] = Cell {
            symbol: c.to_string(),
            width: width as u8,
            continuation: false,
            attrs: self.current_attrs,
        };
        if width == 2 && self.cursor_col + 1 < self.cols {
            let next = self.index(self.cursor_row, self.cursor_col + 1);
            self.cells[next] = Cell::continuation(self.current_attrs);
        }

        self.cursor_col += width;
        if self.cursor_col >= self.cols {
            self.cursor_col = self.cols - 1;
            self.pending_wrap = self.auto_wrap;
        }
    }

    fn previous_symbol_cell(&mut self) -> Option<&mut Cell> {
        if self.cursor_col == 0 && !self.pending_wrap {
            return None;
        }
        let col = if self.pending_wrap {
            self.cols - 1
        } else {
            self.cursor_col.saturating_sub(1)
        };
        let row = self.cursor_row;
        if self.cells[self.index(row, col)].continuation && col > 0 {
            let index = row * self.cols + col - 1;
            return Some(&mut self.cells[index]);
        }
        let index = row * self.cols + col;
        Some(&mut self.cells[index])
    }

    fn clear_wide_overlap(&mut self, row: usize, col: usize) {
        let index = self.index(row, col);
        if self.cells[index].continuation && col > 0 {
            let prev = self.index(row, col - 1);
            self.cells[prev] = Cell::blank(self.cells[prev].attrs);
            self.cells[index] = Cell::blank(self.cells[index].attrs);
        } else if self.cells[index].width == 2 && col + 1 < self.cols {
            let next = self.index(row, col + 1);
            self.cells[next] = Cell::blank(self.cells[next].attrs);
        }
    }

    fn resize(&mut self, rows: usize, cols: usize) {
        let rows = rows.clamp(1, MAX_ROWS);
        let cols = cols.clamp(1, MAX_COLS);
        if rows == self.rows && cols == self.cols {
            return;
        }
        let mut cells = vec![Cell::blank(CellAttributes::default()); rows * cols];
        let copy_rows = rows.min(self.rows);
        let copy_cols = cols.min(self.cols);
        for row in 0..copy_rows {
            for col in 0..copy_cols {
                cells[row * cols + col] = self.cells[self.index(row, col)].clone();
            }
        }
        self.rows = rows;
        self.cols = cols;
        self.cells = cells;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols - 1);
        self.saved.row = self.saved.row.min(rows - 1);
        self.saved.col = self.saved.col.min(cols - 1);
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.pending_wrap = false;
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::with_capacity(self.rows);
        for row in 0..self.rows {
            let mut line = String::with_capacity(self.cols);
            for col in 0..self.cols {
                let cell = self.cell(row, col);
                if !cell.continuation {
                    line.push_str(&cell.symbol);
                }
            }
            while line.ends_with(' ') {
                line.pop();
            }
            lines.push(line);
        }
        lines
    }
}

#[derive(Debug)]
struct TerminalState {
    primary: ScreenBuffer,
    alternate: Option<ScreenBuffer>,
    use_alternate: bool,
    scrollback: VecDeque<Vec<Cell>>,
    scrollback_limit: usize,
    title: Option<String>,
    cursor_visible: bool,
    bracketed_paste: bool,
    bell_count: u64,
}

impl TerminalState {
    fn new(rows: usize, cols: usize, scrollback_limit: usize) -> Self {
        Self {
            primary: ScreenBuffer::new(rows, cols),
            alternate: None,
            use_alternate: false,
            scrollback: VecDeque::with_capacity(scrollback_limit.min(1024)),
            scrollback_limit,
            title: None,
            cursor_visible: true,
            bracketed_paste: false,
            bell_count: 0,
        }
    }

    fn active(&self) -> &ScreenBuffer {
        if self.use_alternate {
            self.alternate.as_ref().unwrap_or(&self.primary)
        } else {
            &self.primary
        }
    }

    fn active_mut(&mut self) -> &mut ScreenBuffer {
        if self.use_alternate {
            self.alternate.as_mut().unwrap_or(&mut self.primary)
        } else {
            &mut self.primary
        }
    }

    fn line_feed(&mut self) {
        if self.use_alternate {
            self.active_mut().line_feed(None);
        } else {
            let primary = &mut self.primary;
            primary.line_feed(Some(&mut self.scrollback));
        }
    }

    fn enter_alternate(&mut self) {
        if self.use_alternate {
            return;
        }
        let rows = self.primary.rows;
        let cols = self.primary.cols;
        let mut alternate = ScreenBuffer::new(rows, cols);
        alternate.saved = SavedCursor {
            row: self.primary.cursor_row,
            col: self.primary.cursor_col,
            attrs: self.primary.current_attrs,
            pending_wrap: self.primary.pending_wrap,
        };
        self.alternate = Some(alternate);
        self.use_alternate = true;
    }

    fn leave_alternate(&mut self) {
        if !self.use_alternate {
            return;
        }
        if let Some(alternate) = &self.alternate {
            self.primary.cursor_row = alternate.saved.row.min(self.primary.rows - 1);
            self.primary.cursor_col = alternate.saved.col.min(self.primary.cols - 1);
            self.primary.current_attrs = alternate.saved.attrs;
            self.primary.pending_wrap = alternate.saved.pending_wrap;
        }
        self.use_alternate = false;
    }

    fn resize(&mut self, rows: usize, cols: usize) {
        self.primary.resize(rows, cols);
        if let Some(alternate) = &mut self.alternate {
            alternate.resize(rows, cols);
        }
    }

    fn erase_display(&mut self, mode: usize) {
        let attrs = self.active().current_attrs;
        let row = self.active().cursor_row;
        let col = self.active().cursor_col;
        let rows = self.active().rows;
        let cols = self.active().cols;
        match mode {
            0 => {
                self.active_mut().clear_cells(row, col, cols - col, attrs);
                for r in row + 1..rows {
                    self.active_mut().clear_row(r, attrs);
                }
            }
            1 => {
                for r in 0..row {
                    self.active_mut().clear_row(r, attrs);
                }
                self.active_mut().clear_cells(row, 0, col + 1, attrs);
            }
            2 => {
                for r in 0..rows {
                    self.active_mut().clear_row(r, attrs);
                }
            }
            3 => self.scrollback.clear(),
            _ => {}
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let attrs = self.active().current_attrs;
        let row = self.active().cursor_row;
        let col = self.active().cursor_col;
        let cols = self.active().cols;
        match mode {
            0 => self.active_mut().clear_cells(row, col, cols - col, attrs),
            1 => self.active_mut().clear_cells(row, 0, col + 1, attrs),
            2 => self.active_mut().clear_row(row, attrs),
            _ => {}
        }
    }

    fn set_private_mode(&mut self, mode: usize, enabled: bool) {
        match mode {
            1 => self.active_mut().auto_wrap = enabled,
            25 => self.cursor_visible = enabled,
            47 | 1047 => {
                if enabled {
                    self.enter_alternate();
                } else {
                    self.leave_alternate();
                }
            }
            1048 => {
                if enabled {
                    self.active_mut().save_cursor();
                } else {
                    self.active_mut().restore_cursor();
                }
            }
            1049 => {
                if enabled {
                    self.primary.save_cursor();
                    self.enter_alternate();
                } else {
                    self.leave_alternate();
                    self.primary.restore_cursor();
                }
            }
            2004 => self.bracketed_paste = enabled,
            _ => {}
        }
    }

    fn apply_sgr(&mut self, params: &Params) {
        let mut values: Vec<usize> = params
            .iter()
            .map(|param| param.first().copied().map(usize::from).unwrap_or(0))
            .collect();
        if values.is_empty() {
            values.push(0);
        }

        let attrs = &mut self.active_mut().current_attrs;
        let mut index = 0;
        while index < values.len() {
            match values[index] {
                0 => *attrs = CellAttributes::default(),
                1 => attrs.bold = true,
                4 => attrs.underline = true,
                7 => attrs.inverse = true,
                22 => attrs.bold = false,
                24 => attrs.underline = false,
                27 => attrs.inverse = false,
                30..=37 => attrs.fg = Color::Indexed((values[index] - 30) as u8),
                39 => attrs.fg = Color::Default,
                40..=47 => attrs.bg = Color::Indexed((values[index] - 40) as u8),
                49 => attrs.bg = Color::Default,
                90..=97 => attrs.fg = Color::Indexed((values[index] - 90 + 8) as u8),
                100..=107 => attrs.bg = Color::Indexed((values[index] - 100 + 8) as u8),
                38 | 48 => {
                    let target = if values[index] == 38 {
                        &mut attrs.fg
                    } else {
                        &mut attrs.bg
                    };
                    match values.get(index + 1).copied() {
                        Some(5) => {
                            if let Some(value) = values.get(index + 2) {
                                *target = Color::Indexed((*value).min(255) as u8);
                            }
                            index += 2;
                        }
                        Some(2) => {
                            if let (Some(r), Some(g), Some(b)) = (
                                values.get(index + 2),
                                values.get(index + 3),
                                values.get(index + 4),
                            ) {
                                *target = Color::Rgb(
                                    (*r).min(255) as u8,
                                    (*g).min(255) as u8,
                                    (*b).min(255) as u8,
                                );
                            }
                            index += 4;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }
}

impl Perform for TerminalState {
    fn print(&mut self, c: char) {
        if self.use_alternate {
            let mut discard = VecDeque::new();
            self.active_mut().print(c, &mut discard);
        } else {
            let primary = &mut self.primary;
            primary.print(c, &mut self.scrollback);
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell_count = self.bell_count.saturating_add(1),
            0x08 => {
                let screen = self.active_mut();
                screen.cursor_col = screen.cursor_col.saturating_sub(1);
                screen.pending_wrap = false;
            }
            0x09 => {
                let screen = self.active_mut();
                let next = ((screen.cursor_col / 8) + 1) * 8;
                screen.cursor_col = next.min(screen.cols - 1);
                screen.pending_wrap = false;
            }
            0x0A..=0x0C => self.line_feed(),
            0x0D => {
                let screen = self.active_mut();
                screen.cursor_col = 0;
                screen.pending_wrap = false;
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let private = intermediates.contains(&b'?');
        let count = param(params, 0, 1);
        let second = param(params, 1, 1);
        match action {
            'A' => {
                let screen = self.active_mut();
                screen.cursor_row = screen.cursor_row.saturating_sub(count);
                screen.pending_wrap = false;
            }
            'B' => {
                let screen = self.active_mut();
                screen.cursor_row = (screen.cursor_row + count).min(screen.rows - 1);
                screen.pending_wrap = false;
            }
            'C' => {
                let screen = self.active_mut();
                screen.cursor_col = (screen.cursor_col + count).min(screen.cols - 1);
                screen.pending_wrap = false;
            }
            'D' => {
                let screen = self.active_mut();
                screen.cursor_col = screen.cursor_col.saturating_sub(count);
                screen.pending_wrap = false;
            }
            'E' => {
                let screen = self.active_mut();
                screen.cursor_row = (screen.cursor_row + count).min(screen.rows - 1);
                screen.cursor_col = 0;
                screen.pending_wrap = false;
            }
            'F' => {
                let screen = self.active_mut();
                screen.cursor_row = screen.cursor_row.saturating_sub(count);
                screen.cursor_col = 0;
                screen.pending_wrap = false;
            }
            'G' | '`' => {
                let screen = self.active_mut();
                screen.cursor_col = count.saturating_sub(1).min(screen.cols - 1);
                screen.pending_wrap = false;
            }
            'd' => {
                let screen = self.active_mut();
                screen.cursor_row = count.saturating_sub(1).min(screen.rows - 1);
                screen.pending_wrap = false;
            }
            'H' | 'f' => {
                let screen = self.active_mut();
                screen.cursor_row = count.saturating_sub(1).min(screen.rows - 1);
                screen.cursor_col = second.saturating_sub(1).min(screen.cols - 1);
                screen.pending_wrap = false;
            }
            'J' => self.erase_display(raw_param(params, 0)),
            'K' => self.erase_line(raw_param(params, 0)),
            'm' => self.apply_sgr(params),
            'h' | 'l' => {
                let enabled = action == 'h';
                if private {
                    for param in params.iter() {
                        if let Some(mode) = param.first() {
                            self.set_private_mode(usize::from(*mode), enabled);
                        }
                    }
                }
            }
            'r' if !private => {
                let top = count.saturating_sub(1).min(self.active().rows - 1);
                let bottom = second.saturating_sub(1).min(self.active().rows - 1);
                if top < bottom {
                    let screen = self.active_mut();
                    screen.scroll_top = top;
                    screen.scroll_bottom = bottom;
                    screen.cursor_row = 0;
                    screen.cursor_col = 0;
                    screen.pending_wrap = false;
                }
            }
            's' if !private => self.active_mut().save_cursor(),
            'u' if !private => self.active_mut().restore_cursor(),
            'P' => {
                let screen = self.active_mut();
                let row = screen.cursor_row;
                let col = screen.cursor_col;
                let cols = screen.cols;
                let delete = count.min(cols - col);
                let start = row * cols + col;
                shift_left(&mut screen.cells, start, start + cols, delete);
                let tail = row * cols + cols - delete;
                let attrs = screen.current_attrs;
                screen.cells[tail..tail + delete].fill(Cell::blank(attrs));
            }
            '@' => {
                let screen = self.active_mut();
                let row = screen.cursor_row;
                let col = screen.cursor_col;
                let cols = screen.cols;
                let insert = count.min(cols - col);
                let start = row * cols + col;
                let end = row * cols + cols;
                shift_right(&mut screen.cells, start, end, insert);
                let attrs = screen.current_attrs;
                screen.cells[start..start + insert].fill(Cell::blank(attrs));
            }
            'X' => {
                let screen = self.active_mut();
                let row = screen.cursor_row;
                let col = screen.cursor_col;
                let delete = count.min(screen.cols - col);
                let attrs = screen.current_attrs;
                screen.clear_cells(row, col, delete, attrs);
            }
            'L' => {
                let screen = self.active_mut();
                if screen.cursor_row >= screen.scroll_top
                    && screen.cursor_row <= screen.scroll_bottom
                {
                    let row = screen.cursor_row;
                    for _ in 0..count {
                        let start = row * screen.cols;
                        let end = (screen.scroll_bottom + 1) * screen.cols;
                        shift_right(&mut screen.cells, start, end, screen.cols);
                        let blank = Cell::blank(CellAttributes::default());
                        screen.cells[start..start + screen.cols].fill(blank);
                    }
                }
            }
            'M' => {
                let screen = self.active_mut();
                if screen.cursor_row >= screen.scroll_top
                    && screen.cursor_row <= screen.scroll_bottom
                {
                    let row = screen.cursor_row;
                    for _ in 0..count {
                        let start = row * screen.cols;
                        let end = (screen.scroll_bottom + 1) * screen.cols;
                        shift_left(&mut screen.cells, start, end, screen.cols);
                        let blank = Cell::blank(CellAttributes::default());
                        screen.cells[end - screen.cols..end].fill(blank);
                    }
                }
            }
            'S' => {
                let mut discard = VecDeque::new();
                self.active_mut().scroll_up(count, Some(&mut discard));
            }
            'T' => self.active_mut().scroll_down(count),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        match byte {
            b'7' => self.active_mut().save_cursor(),
            b'8' => self.active_mut().restore_cursor(),
            b'D' => self.line_feed(),
            b'E' => {
                let screen = self.active_mut();
                screen.cursor_col = 0;
                self.line_feed();
            }
            b'M' => self.active_mut().reverse_index(),
            b'c' => self.primary.reset(),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.len() >= 2 && (params[0] == b"0" || params[0] == b"2") {
            let raw = String::from_utf8_lossy(params[1]);
            let title: String = raw.chars().filter(|c| !c.is_control()).take(1024).collect();
            self.title = Some(title);
        }
    }
}

pub struct Terminal {
    parser: Parser,
    state: TerminalState,
}

impl Terminal {
    pub fn new(rows: usize, cols: usize) -> Self {
        Self::with_scrollback(rows, cols, DEFAULT_SCROLLBACK_LINES)
    }

    pub fn with_scrollback(rows: usize, cols: usize, scrollback_limit: usize) -> Self {
        Self {
            parser: Parser::new(),
            state: TerminalState::new(rows, cols, scrollback_limit),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.state, bytes);
        while self.state.scrollback.len() > self.state.scrollback_limit {
            self.state.scrollback.pop_front();
        }
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        self.state.resize(rows, cols);
    }

    pub fn snapshot(&self) -> TerminalSnapshot {
        let active = self.state.active();
        TerminalSnapshot {
            rows: active.rows,
            cols: active.cols,
            cursor: Cursor {
                row: active.cursor_row,
                col: active.cursor_col,
                visible: self.state.cursor_visible,
            },
            alternate_screen: self.state.use_alternate,
            bracketed_paste: self.state.bracketed_paste,
            title: self.state.title.clone(),
            lines: active.lines(),
        }
    }

    pub fn plain_text(&self) -> String {
        self.snapshot().lines.join("\n")
    }

    pub fn scrollback_len(&self) -> usize {
        self.state.scrollback.len()
    }

    pub fn title(&self) -> Option<&str> {
        self.state.title.as_deref()
    }

    pub fn bell_count(&self) -> u64 {
        self.state.bell_count
    }
}

fn raw_param(params: &Params, index: usize) -> usize {
    params
        .iter()
        .nth(index)
        .and_then(|param| param.first().copied())
        .map(usize::from)
        .unwrap_or(0)
}

fn shift_left(cells: &mut [Cell], start: usize, end: usize, count: usize) {
    if count >= end - start {
        return;
    }
    for index in start + count..end {
        cells[index - count] = cells[index].clone();
    }
}

fn shift_right(cells: &mut [Cell], start: usize, end: usize, count: usize) {
    if count >= end - start {
        return;
    }
    for index in (start..end - count).rev() {
        cells[index + count] = cells[index].clone();
    }
}

fn param(params: &Params, index: usize, default: usize) -> usize {
    let value = raw_param(params, index);
    if value == 0 {
        default
    } else {
        value
    }
}

pub fn display_width(input: &str) -> usize {
    UnicodeWidthStr::width(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_text_and_handles_newline() {
        let mut terminal = Terminal::new(3, 10);
        terminal.feed(b"hello\r\nworld");
        let snapshot = terminal.snapshot();
        assert_eq!(snapshot.lines[0], "hello");
        assert_eq!(snapshot.lines[1], "world");
        assert_eq!(snapshot.cursor.row, 1);
        assert_eq!(snapshot.cursor.col, 5);
    }

    #[test]
    fn parses_cursor_position_and_clear() {
        let mut terminal = Terminal::new(4, 12);
        terminal.feed(b"abc\x1b[2;4Hdef\x1b[2K");
        let snapshot = terminal.snapshot();
        assert_eq!(snapshot.lines[0], "abc");
        assert_eq!(snapshot.lines[1], "");
    }

    #[test]
    fn applies_sgr_attributes() {
        let mut terminal = Terminal::new(2, 8);
        terminal.feed(b"\x1b[1;4;38;2;1;2;3mA");
        let attrs = terminal.state.active().cell(0, 0).attrs;
        assert!(attrs.bold);
        assert!(attrs.underline);
        assert_eq!(attrs.fg, Color::Rgb(1, 2, 3));
    }

    #[test]
    fn switches_alternate_screen_and_restores_primary() {
        let mut terminal = Terminal::new(3, 12);
        terminal.feed(b"primary\x1b[?1049hALT\x1b[?1049l");
        let snapshot = terminal.snapshot();
        assert!(!snapshot.alternate_screen);
        assert_eq!(snapshot.lines[0], "primary");
    }

    #[test]
    fn records_scrollback() {
        let mut terminal = Terminal::with_scrollback(2, 8, 10);
        terminal.feed(b"a\r\nb\r\nc");
        assert_eq!(terminal.scrollback_len(), 1);
        assert_eq!(terminal.snapshot().lines[0], "b");
        assert_eq!(terminal.snapshot().lines[1], "c");
    }

    #[test]
    fn handles_utf8_split_across_chunks() {
        let mut terminal = Terminal::new(2, 8);
        let bytes = "中".as_bytes();
        terminal.feed(&bytes[..1]);
        terminal.feed(&bytes[1..]);
        assert_eq!(terminal.snapshot().lines[0], "中");
        assert_eq!(terminal.snapshot().cursor.col, 2);
    }

    #[test]
    fn combines_zero_width_character() {
        let mut terminal = Terminal::new(2, 8);
        terminal.feed("e\u{0301}".as_bytes());
        assert_eq!(terminal.snapshot().lines[0], "e\u{0301}");
    }

    #[test]
    fn captures_osc_title() {
        let mut terminal = Terminal::new(2, 8);
        terminal.feed(b"\x1b]2;safe title\x07");
        assert_eq!(terminal.title(), Some("safe title"));
    }

    #[test]
    fn resizes_preserving_content() {
        let mut terminal = Terminal::new(2, 4);
        terminal.feed(b"abcd");
        terminal.resize(3, 6);
        assert_eq!(terminal.snapshot().rows, 3);
        assert_eq!(terminal.snapshot().cols, 6);
        assert_eq!(terminal.snapshot().lines[0], "abcd");
    }
}
