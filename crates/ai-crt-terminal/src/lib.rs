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
    pub hyperlink: Option<String>,
}

impl Cell {
    fn blank(attrs: CellAttributes) -> Self {
        Self {
            symbol: " ".to_owned(),
            width: 1,
            continuation: false,
            attrs,
            hyperlink: None,
        }
    }

    fn continuation(attrs: CellAttributes, hyperlink: Option<String>) -> Self {
        Self {
            symbol: String::new(),
            width: 0,
            continuation: true,
            attrs,
            hyperlink,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TerminalModes {
    pub application_cursor_keys: bool,
    pub application_keypad: bool,
    pub origin_mode: bool,
    pub insert_mode: bool,
    pub reverse_video: bool,
    pub cursor_blink: bool,
    pub mouse_button_reporting: bool,
    pub mouse_drag_reporting: bool,
    pub mouse_motion_reporting: bool,
    pub focus_reporting: bool,
    pub synchronized_output: bool,
}

impl Default for TerminalModes {
    fn default() -> Self {
        Self {
            application_cursor_keys: false,
            application_keypad: false,
            origin_mode: false,
            insert_mode: false,
            reverse_video: false,
            cursor_blink: true,
            mouse_button_reporting: false,
            mouse_drag_reporting: false,
            mouse_motion_reporting: false,
            focus_reporting: false,
            synchronized_output: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TerminalSnapshot {
    pub rows: usize,
    pub cols: usize,
    pub cursor: Cursor,
    pub modes: TerminalModes,
    pub alternate_screen: bool,
    pub bracketed_paste: bool,
    pub title: Option<String>,
    pub working_directory: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SavedCursor {
    row: usize,
    col: usize,
    attrs: CellAttributes,
    pending_wrap: bool,
    origin_mode: bool,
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
    insert_mode: bool,
    origin_mode: bool,
    tab_stops: Vec<bool>,
    current_hyperlink: Option<String>,
}

impl ScreenBuffer {
    fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.clamp(1, MAX_ROWS);
        let cols = cols.clamp(1, MAX_COLS);
        let attrs = CellAttributes::default();
        let mut tab_stops = vec![false; cols];
        for col in (8..cols).step_by(8) {
            tab_stops[col] = true;
        }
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
                origin_mode: false,
            },
            current_attrs: attrs,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            pending_wrap: false,
            auto_wrap: true,
            insert_mode: false,
            origin_mode: false,
            tab_stops,
            current_hyperlink: None,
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
            origin_mode: self.origin_mode,
        };
    }

    fn restore_cursor(&mut self) {
        self.cursor_row = self.saved.row.min(self.rows - 1);
        self.cursor_col = self.saved.col.min(self.cols - 1);
        self.current_attrs = self.saved.attrs;
        self.pending_wrap = self.saved.pending_wrap;
        self.origin_mode = self.saved.origin_mode;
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
            origin_mode: false,
        };
        self.current_attrs = attrs;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.pending_wrap = false;
        self.auto_wrap = true;
        self.insert_mode = false;
        self.origin_mode = false;
        self.tab_stops.fill(false);
        for col in (8..self.cols).step_by(8) {
            self.tab_stops[col] = true;
        }
        self.current_hyperlink = None;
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
        let region_height = self
            .scroll_bottom
            .saturating_sub(self.scroll_top)
            .saturating_add(1);
        for _ in 0..count.min(region_height) {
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
        let region_height = self
            .scroll_bottom
            .saturating_sub(self.scroll_top)
            .saturating_add(1);
        for _ in 0..count.min(region_height) {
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

        if self.insert_mode {
            let row_start = self.cursor_row * self.cols;
            let row_end = row_start + self.cols;
            shift_right(&mut self.cells, row_start + self.cursor_col, row_end, width);
        }

        let index = self.index(self.cursor_row, self.cursor_col);
        self.cells[index] = Cell {
            symbol: c.to_string(),
            width: width as u8,
            continuation: false,
            attrs: self.current_attrs,
            hyperlink: self.current_hyperlink.clone(),
        };
        if width == 2 && self.cursor_col + 1 < self.cols {
            let next = self.index(self.cursor_row, self.cursor_col + 1);
            self.cells[next] =
                Cell::continuation(self.current_attrs, self.current_hyperlink.clone());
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
        let old_tab_stops = self.tab_stops.clone();
        self.tab_stops = vec![false; cols];
        for col in 0..cols {
            self.tab_stops[col] = if col < old_tab_stops.len() {
                old_tab_stops[col]
            } else {
                col > 0 && col % 8 == 0
            };
        }
        self.scroll_top = 0;
        self.scroll_bottom = rows - 1;
        self.pending_wrap = false;
    }

    fn tab_forward(&mut self) {
        let next = (self.cursor_col + 1..self.cols)
            .find(|&col| self.tab_stops.get(col).copied().unwrap_or(false))
            .unwrap_or(self.cols - 1);
        self.cursor_col = next;
        self.pending_wrap = false;
    }

    fn tab_backward(&mut self) {
        let previous = (0..self.cursor_col)
            .rev()
            .find(|&col| self.tab_stops.get(col).copied().unwrap_or(false))
            .unwrap_or(0);
        self.cursor_col = previous;
        self.pending_wrap = false;
    }

    fn set_tab_stop(&mut self) {
        if let Some(stop) = self.tab_stops.get_mut(self.cursor_col) {
            *stop = true;
        }
    }

    fn clear_tab_stop(&mut self) {
        if let Some(stop) = self.tab_stops.get_mut(self.cursor_col) {
            *stop = false;
        }
    }

    fn clear_all_tab_stops(&mut self) {
        self.tab_stops.fill(false);
    }

    fn home_cursor(&mut self) {
        self.cursor_row = if self.origin_mode { self.scroll_top } else { 0 };
        self.cursor_col = 0;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Charset {
    #[default]
    Ascii,
    DecSpecialGraphics,
}

impl Charset {
    fn map(self, character: char) -> char {
        if self == Self::Ascii {
            return character;
        }
        match character {
            '`' => '◆',
            'a' => '▒',
            'b' => '␉',
            'c' => '␌',
            'd' => '␍',
            'e' => '␊',
            'f' => '°',
            'g' => '±',
            'h' => '␤',
            'i' => '␋',
            'j' => '┘',
            'k' => '┐',
            'l' => '┌',
            'm' => '└',
            'n' => '┼',
            'o' => '⎺',
            'p' => '⎻',
            'q' => '─',
            'r' => '⎼',
            's' => '⎽',
            't' => '├',
            'u' => '┤',
            'v' => '┴',
            'w' => '┬',
            'x' => '│',
            'y' => '≤',
            'z' => '≥',
            '{' => 'π',
            '|' => '≠',
            '}' => '£',
            '~' => '·',
            _ => character,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ActiveCharset {
    #[default]
    G0,
    G1,
}

#[derive(Debug)]
struct TerminalState {
    primary: ScreenBuffer,
    alternate: Option<ScreenBuffer>,
    use_alternate: bool,
    scrollback: VecDeque<Vec<Cell>>,
    scrollback_limit: usize,
    title: Option<String>,
    working_directory: Option<String>,
    cursor_visible: bool,
    bracketed_paste: bool,
    application_cursor_keys: bool,
    application_keypad: bool,
    reverse_video: bool,
    cursor_blink: bool,
    mouse_button_reporting: bool,
    mouse_drag_reporting: bool,
    mouse_motion_reporting: bool,
    focus_reporting: bool,
    synchronized_output: bool,
    g0_charset: Charset,
    g1_charset: Charset,
    active_charset: ActiveCharset,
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
            working_directory: None,
            cursor_visible: true,
            bracketed_paste: false,
            application_cursor_keys: false,
            application_keypad: false,
            reverse_video: false,
            cursor_blink: true,
            mouse_button_reporting: false,
            mouse_drag_reporting: false,
            mouse_motion_reporting: false,
            focus_reporting: false,
            synchronized_output: false,
            g0_charset: Charset::Ascii,
            g1_charset: Charset::Ascii,
            active_charset: ActiveCharset::G0,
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
            origin_mode: self.primary.origin_mode,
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
            self.primary.origin_mode = alternate.saved.origin_mode;
        }
        self.use_alternate = false;
    }

    fn reset(&mut self) {
        self.primary.reset();
        self.alternate = None;
        self.use_alternate = false;
        self.scrollback.clear();
        self.title = None;
        self.working_directory = None;
        self.cursor_visible = true;
        self.bracketed_paste = false;
        self.application_cursor_keys = false;
        self.application_keypad = false;
        self.reverse_video = false;
        self.cursor_blink = true;
        self.mouse_button_reporting = false;
        self.mouse_drag_reporting = false;
        self.mouse_motion_reporting = false;
        self.focus_reporting = false;
        self.synchronized_output = false;
        self.g0_charset = Charset::Ascii;
        self.g1_charset = Charset::Ascii;
        self.active_charset = ActiveCharset::G0;
    }

    fn modes(&self) -> TerminalModes {
        let active = self.active();
        TerminalModes {
            application_cursor_keys: self.application_cursor_keys,
            application_keypad: self.application_keypad,
            origin_mode: active.origin_mode,
            insert_mode: active.insert_mode,
            reverse_video: self.reverse_video,
            cursor_blink: self.cursor_blink,
            mouse_button_reporting: self.mouse_button_reporting,
            mouse_drag_reporting: self.mouse_drag_reporting,
            mouse_motion_reporting: self.mouse_motion_reporting,
            focus_reporting: self.focus_reporting,
            synchronized_output: self.synchronized_output,
        }
    }

    fn set_mode(&mut self, mode: usize, enabled: bool) {
        if mode == 4 {
            self.active_mut().insert_mode = enabled;
        }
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
            1 => self.application_cursor_keys = enabled,
            5 => self.reverse_video = enabled,
            6 => {
                let screen = self.active_mut();
                screen.origin_mode = enabled;
                screen.home_cursor();
            }
            7 => self.active_mut().auto_wrap = enabled,
            12 => self.cursor_blink = enabled,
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
            1000 => {
                if enabled {
                    self.mouse_button_reporting = true;
                    self.mouse_drag_reporting = false;
                    self.mouse_motion_reporting = false;
                } else if !self.mouse_drag_reporting && !self.mouse_motion_reporting {
                    self.mouse_button_reporting = false;
                }
            }
            1002 => {
                if enabled {
                    self.mouse_button_reporting = true;
                    self.mouse_drag_reporting = true;
                    self.mouse_motion_reporting = false;
                } else {
                    self.mouse_drag_reporting = false;
                    if !self.mouse_motion_reporting {
                        self.mouse_button_reporting = false;
                    }
                }
            }
            1003 => {
                if enabled {
                    self.mouse_button_reporting = true;
                    self.mouse_drag_reporting = true;
                    self.mouse_motion_reporting = true;
                } else {
                    self.mouse_motion_reporting = false;
                    self.mouse_drag_reporting = false;
                    self.mouse_button_reporting = false;
                }
            }
            1004 => self.focus_reporting = enabled,
            2004 => self.bracketed_paste = enabled,
            2026 => self.synchronized_output = enabled,
            _ => {}
        }
    }

    fn set_charset(&mut self, slot: Option<u8>, charset: Charset) {
        match slot {
            Some(b')') => self.g1_charset = charset,
            _ => self.g0_charset = charset,
        }
    }

    fn active_character(&self, character: char) -> char {
        let charset = match self.active_charset {
            ActiveCharset::G0 => self.g0_charset,
            ActiveCharset::G1 => self.g1_charset,
        };
        charset.map(character)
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
        let c = self.active_character(c);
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
                self.active_mut().tab_forward();
            }
            0x0A..=0x0C => self.line_feed(),
            0x0D => {
                let screen = self.active_mut();
                screen.cursor_col = 0;
                screen.pending_wrap = false;
            }
            0x0E => self.active_charset = ActiveCharset::G1,
            0x0F => self.active_charset = ActiveCharset::G0,
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let private = intermediates.contains(&b'?');
        let max_dimension = MAX_ROWS.max(MAX_COLS);
        let count = param(params, 0, 1).min(max_dimension);
        let second = param(params, 1, 1).min(max_dimension);
        match action {
            'A' => {
                let screen = self.active_mut();
                screen.cursor_row =
                    if (screen.scroll_top..=screen.scroll_bottom).contains(&screen.cursor_row) {
                        screen
                            .cursor_row
                            .saturating_sub(count)
                            .max(screen.scroll_top)
                    } else {
                        screen.cursor_row.saturating_sub(count)
                    };
                screen.pending_wrap = false;
            }
            'B' => {
                let screen = self.active_mut();
                screen.cursor_row =
                    if (screen.scroll_top..=screen.scroll_bottom).contains(&screen.cursor_row) {
                        (screen.cursor_row + count).min(screen.scroll_bottom)
                    } else {
                        (screen.cursor_row + count).min(screen.rows - 1)
                    };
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
                screen.cursor_row = if screen.origin_mode {
                    (screen.scroll_top + count.saturating_sub(1)).min(screen.scroll_bottom)
                } else {
                    count.saturating_sub(1).min(screen.rows - 1)
                };
                screen.pending_wrap = false;
            }
            'H' | 'f' => {
                let screen = self.active_mut();
                screen.cursor_row = if screen.origin_mode {
                    (screen.scroll_top + count.saturating_sub(1)).min(screen.scroll_bottom)
                } else {
                    count.saturating_sub(1).min(screen.rows - 1)
                };
                screen.cursor_col = second.saturating_sub(1).min(screen.cols - 1);
                screen.pending_wrap = false;
            }
            'J' => self.erase_display(raw_param(params, 0)),
            'K' => self.erase_line(raw_param(params, 0)),
            'I' => {
                let steps = count.min(self.active().cols);
                for _ in 0..steps {
                    self.active_mut().tab_forward();
                }
            }
            'Z' => {
                let steps = count.min(self.active().cols);
                for _ in 0..steps {
                    self.active_mut().tab_backward();
                }
            }
            'g' if !private => match raw_param(params, 0) {
                0 => self.active_mut().clear_tab_stop(),
                3 => self.active_mut().clear_all_tab_stops(),
                _ => {}
            },
            'm' => self.apply_sgr(params),
            'h' | 'l' => {
                let enabled = action == 'h';
                if private {
                    for param in params.iter() {
                        if let Some(mode) = param.first() {
                            self.set_private_mode(usize::from(*mode), enabled);
                        }
                    }
                } else {
                    for param in params.iter() {
                        if let Some(mode) = param.first() {
                            self.set_mode(usize::from(*mode), enabled);
                        }
                    }
                }
            }
            'r' if !private => {
                let rows = self.active().rows;
                let top = param(params, 0, 1).saturating_sub(1).min(rows - 1);
                let bottom_raw = params
                    .iter()
                    .nth(1)
                    .and_then(|param| param.first().copied())
                    .map(usize::from)
                    .unwrap_or(0);
                let bottom = if bottom_raw == 0 {
                    rows - 1
                } else {
                    bottom_raw.saturating_sub(1).min(rows - 1)
                };
                if top < bottom {
                    let screen = self.active_mut();
                    screen.scroll_top = top;
                    screen.scroll_bottom = bottom;
                    screen.home_cursor();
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
                    for _ in 0..count.min(screen.scroll_bottom - row + 1) {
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
                    for _ in 0..count.min(screen.scroll_bottom - row + 1) {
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

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        match intermediates.first().copied() {
            Some(b'(') | Some(b')') => {
                match byte {
                    b'0' => self
                        .set_charset(intermediates.first().copied(), Charset::DecSpecialGraphics),
                    b'B' => self.set_charset(intermediates.first().copied(), Charset::Ascii),
                    _ => {}
                }
                return;
            }
            Some(b'#') if byte == b'8' => {
                let attrs = self.active().current_attrs;
                let rows = self.active().rows;
                let cols = self.active().cols;
                for row in 0..rows {
                    for col in 0..cols {
                        let index = row * cols + col;
                        self.active_mut().cells[index] = Cell {
                            symbol: "E".to_owned(),
                            width: 1,
                            continuation: false,
                            attrs,
                            hyperlink: None,
                        };
                    }
                }
                self.active_mut().home_cursor();
                return;
            }
            Some(_) => return,
            None => {}
        }
        match byte {
            b'7' => self.active_mut().save_cursor(),
            b'8' => self.active_mut().restore_cursor(),
            b'=' => self.application_keypad = true,
            b'>' => self.application_keypad = false,
            b'D' => self.line_feed(),
            b'E' => {
                let screen = self.active_mut();
                screen.cursor_col = 0;
                self.line_feed();
            }
            b'M' => self.active_mut().reverse_index(),
            b'H' => self.active_mut().set_tab_stop(),
            b'c' => self.reset(),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(command) = params.first().copied() else {
            return;
        };
        match command {
            b"0" | b"2" if params.len() >= 2 => {
                if let Some(title) = sanitize_osc_text(params[1], 1024) {
                    self.title = Some(title);
                }
            }
            b"7" if params.len() >= 2 => {
                if let Some(directory) = sanitize_osc_strict(params[1], 4096) {
                    if directory
                        .get(..7)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
                    {
                        self.working_directory = Some(directory);
                    }
                }
            }
            b"8" if params.len() >= 3 => {
                let hyperlink = if params[2].is_empty() {
                    None
                } else {
                    sanitize_osc_strict(params[2], 2048).filter(|uri| is_safe_hyperlink(uri))
                };
                self.active_mut().current_hyperlink = hyperlink;
            }
            _ => {}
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
            modes: self.state.modes(),
            alternate_screen: self.state.use_alternate,
            bracketed_paste: self.state.bracketed_paste,
            title: self.state.title.clone(),
            working_directory: self.state.working_directory.clone(),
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

    pub fn working_directory(&self) -> Option<&str> {
        self.state.working_directory.as_deref()
    }

    pub fn hyperlink_at(&self, row: usize, col: usize) -> Option<&str> {
        let screen = self.state.active();
        if row >= screen.rows || col >= screen.cols {
            return None;
        }
        screen.cell(row, col).hyperlink.as_deref()
    }

    pub fn bell_count(&self) -> u64 {
        self.state.bell_count
    }
}

fn sanitize_osc_text(bytes: &[u8], max_chars: usize) -> Option<String> {
    let text: String = String::from_utf8_lossy(bytes)
        .chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn sanitize_osc_strict(bytes: &[u8], max_chars: usize) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    if text.chars().any(char::is_control) || text.chars().count() > max_chars {
        return None;
    }
    (!text.is_empty()).then(|| text.into_owned())
}

fn is_safe_hyperlink(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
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

    #[test]
    fn supports_tab_stops_and_tab_controls() {
        let mut terminal = Terminal::new(2, 24);

        terminal.feed(b"\x1b[1;4H\x1bH");
        terminal.feed(b"\x1b[1;1H\t");
        assert_eq!(terminal.snapshot().cursor.col, 3);
        terminal.feed(b"\x1b[Z");
        assert_eq!(terminal.snapshot().cursor.col, 0);

        terminal.feed(b"\x1b[1;4H\x1b[g\x1b[1;1H\t");
        assert_eq!(terminal.snapshot().cursor.col, 8);
        terminal.feed(b"\x1b[3g\x1b[1;1H\t");
        assert_eq!(terminal.snapshot().cursor.col, 23);
        terminal.feed(b"\x08");
        assert_eq!(terminal.snapshot().cursor.col, 22);
    }

    #[test]
    fn supports_insert_mode_and_character_editing() {
        let mut terminal = Terminal::new(2, 6);
        terminal.feed(b"abcd\x1b[1;1H\x1b[4hX");
        assert_eq!(terminal.snapshot().lines[0], "Xabcd");
        terminal.feed(b"\x1b[4l\x1b[1;2H\x1b[2P");
        assert_eq!(terminal.snapshot().lines[0], "Xcd");
        terminal.feed(b"\x1b[1;2H\x1b[2@");
        assert_eq!(terminal.snapshot().lines[0], "X  cd");
    }

    #[test]
    fn applies_origin_mode_and_scroll_region() {
        let mut terminal = Terminal::new(5, 8);
        terminal.feed(b"\x1b[2;4r\x1b[?6h\x1b[1;1Hone\x1b[2;1Htwo\x1b[3;1Hthree\x1b[3;1H\r\nnew");
        let snapshot = terminal.snapshot();
        assert!(snapshot.modes.origin_mode);
        assert_eq!(snapshot.lines[1], "two");
        assert_eq!(snapshot.lines[2], "three");
        assert_eq!(snapshot.lines[3], "new");

        terminal.feed(b"\x1b[?6l");
        assert_eq!(terminal.snapshot().cursor.row, 0);
        assert!(!terminal.snapshot().modes.origin_mode);
    }

    #[test]
    fn maps_dec_special_graphics_charset() {
        let mut terminal = Terminal::new(2, 12);
        terminal.feed(b"\x1b(0lqqk\x1b(B");
        assert_eq!(terminal.snapshot().lines[0], "┌──┐");
    }

    #[test]
    fn handles_osc_hyperlinks_and_working_directory() {
        let mut terminal = Terminal::new(2, 16);
        terminal.feed(b"\x1b]7;file://host/tmp/work\x07");
        assert_eq!(terminal.working_directory(), Some("file://host/tmp/work"));

        terminal.feed(b"\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\x");
        assert_eq!(terminal.hyperlink_at(0, 0), Some("https://example.com"));
        assert_eq!(terminal.hyperlink_at(0, 3), Some("https://example.com"));
        assert_eq!(terminal.hyperlink_at(0, 4), None);

        terminal.feed(b"\x1b]8;;javascript:alert(1)\x1b\\x");
        assert_eq!(terminal.hyperlink_at(0, 5), None);
    }

    #[test]
    fn exposes_common_private_modes_and_synchronized_output() {
        let mut terminal = Terminal::new(2, 8);
        terminal.feed(b"\x1b[?1h\x1b=\x1b[?5h\x1b[?12l\x1b[?1003h\x1b[?1004h\x1b[?2026h");
        let modes = terminal.snapshot().modes;
        assert!(modes.application_cursor_keys);
        assert!(modes.application_keypad);
        assert!(modes.reverse_video);
        assert!(!modes.cursor_blink);
        assert!(modes.mouse_button_reporting);
        assert!(modes.mouse_drag_reporting);
        assert!(modes.mouse_motion_reporting);
        assert!(modes.focus_reporting);
        assert!(modes.synchronized_output);

        terminal.feed(b"\x1b[?1003l\x1b[?2026l");
        let modes = terminal.snapshot().modes;
        assert!(!modes.mouse_button_reporting);
        assert!(!modes.mouse_drag_reporting);
        assert!(!modes.mouse_motion_reporting);
        assert!(!modes.synchronized_output);
    }

    #[test]
    fn rejects_unsafe_hyperlinks_and_oversized_osc_values() {
        let mut terminal = Terminal::new(2, 8);
        terminal.feed(b"\x1b]7;javascript:alert(1)\x07");
        assert_eq!(terminal.working_directory(), None);

        let oversized = format!("\x1b]8;;https://example.com/{}\x1b\\x", "a".repeat(3000));
        terminal.feed(oversized.as_bytes());
        assert_eq!(terminal.hyperlink_at(0, 0), None);
    }

    #[test]
    fn malformed_and_oversized_csi_sequences_do_not_corrupt_state() {
        let mut terminal = Terminal::new(3, 8);
        terminal.feed(b"\x1b[1;1Hok");
        let mut oversized = Vec::from(b"\x1b[".as_slice());
        oversized.extend(std::iter::repeat_n(b'9', 2048));
        oversized.extend_from_slice(b";2Hignored");
        terminal.feed(&oversized);
        terminal.feed(b"\x1b[65535L\x1b[1;3Hstill");
        assert!(terminal.plain_text().contains("still"));
        assert_eq!(terminal.snapshot().cursor.row, 0);
    }
}
