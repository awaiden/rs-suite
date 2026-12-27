//! The interactive viewer. Only the visible page is ever held in memory.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use rs_common::config::Config;
use rs_common::tui::Theme;
use rs_common::{sanitize_control_chars, term};

use crate::model::{
    CHUNK, MAX_OFFSET, Search, Step, WIDTH, parse_hex_pattern, parse_offset, printable, read_at,
};

// Without it, opening a FIFO or reading a terminal or /proc/kmsg would hang the viewer.
#[cfg(any(target_os = "linux", target_os = "android"))]
const O_NONBLOCK: i32 = 0o4000;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const O_NONBLOCK: i32 = 0x4;

/// How far `G` reads to find the end of an input that reports no size.
const END_PROBE_MAX: u64 = 64 << 20;

const HELP: &str = "\
h j k l / arrows   move cursor
PageUp / PageDown  move one page
Home / End         start / end of line
g / G              first / last byte
: or o             jump to offset (decimal or 0x hex)
/                  search text
x                  search bytes (hex)
n / N              next / previous match
Esc                cancel search or prompt
q / F10 / Ctrl+C   quit
? / F1             close this help";

/// What the bottom-line prompt is asking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    Goto,
    Text,
    Hex,
}

/// Viewer state over any seekable input.
pub struct App<R> {
    src: R,
    name: String,
    /// `None` until known: /proc files and devices report no size.
    pub size: Option<u64>,
    /// Offset of the first visible byte, a multiple of [`WIDTH`].
    pub top: u64,
    pub cursor: u64,
    rows: u64,
    page: Vec<u8>,
    pub input: Option<(Prompt, String)>,
    pattern: Vec<u8>,
    pub match_at: Option<u64>,
    pub search: Option<Search>,
    pub status: String,
    pub show_help: bool,
    pub should_quit: bool,
    pub theme: Theme,
    pub rebinds: String,
}

impl<R: Read + Seek> App<R> {
    pub fn new(src: R, name: &str, size: Option<u64>, rows: u16, theme: Theme) -> Self {
        let mut app = Self {
            src,
            name: sanitize_control_chars(name),
            size,
            top: 0,
            cursor: 0,
            rows: u64::from(rows.max(1)),
            page: Vec::new(),
            input: None,
            pattern: Vec::new(),
            match_at: None,
            search: None,
            status: String::new(),
            show_help: false,
            should_quit: false,
            theme,
            rebinds: String::new(),
        };
        app.move_to(0);
        app
    }

    /// Adapts to the terminal height.
    pub fn set_rows(&mut self, rows: u16) {
        let rows = u64::from(rows.max(1));
        if rows != self.rows {
            self.rows = rows;
            self.move_to(self.cursor);
        }
    }

    /// Moves the cursor to `target`, clamped to the input, and loads the page around it.
    pub fn move_to(&mut self, target: u64) {
        let mut target = target.min(MAX_OFFSET);
        if let Some(size) = self.size {
            target = target.min(size.saturating_sub(1));
        }
        let width = WIDTH as u64;
        let row = target / width;
        let top_row = (self.top / width).clamp(row.saturating_sub(self.rows - 1), row);
        let top = top_row * width;
        let len = (self.rows * width) as usize;
        let (page, result) = read_at(&mut self.src, top, len);
        let end = top + page.len() as u64;
        match result {
            Err(err) if target >= end => {
                self.status = format!("read error at {top:#x}: {err}");
                return;
            }
            // A short page is the end of input, unless it is empty further in.
            Ok(()) if page.len() < len && (!page.is_empty() || top == 0) => {
                self.size = Some(end);
                if target >= end && end > 0 {
                    return self.move_to(end - 1);
                }
                target = target.min(end.saturating_sub(1));
            }
            _ if target >= end => {
                self.status = format!("offset {target:#x} is past the end");
                return;
            }
            _ => {}
        }
        self.top = top;
        self.page = page;
        self.cursor = target;
    }

    fn move_to_end(&mut self) {
        if self.size.is_none() {
            let mut at = self.top;
            while at - self.top < END_PROBE_MAX {
                let (buf, result) = read_at(&mut self.src, at, CHUNK);
                at += buf.len() as u64;
                if let Err(err) = result {
                    self.status = format!("read error at {at:#x}: {err}");
                    return;
                }
                if buf.len() < CHUNK {
                    self.size = Some(at);
                    break;
                }
            }
        }
        match self.size {
            Some(size) => self.move_to(size.saturating_sub(1)),
            None => self.status = "no end found (endless input?)".to_string(),
        }
    }

    fn start_search(&mut self, search: Search) {
        if self.pattern.is_empty() {
            self.status = "nothing to search for yet (/ text, x hex)".to_string();
        } else {
            self.search = Some(search);
        }
    }

    /// Advances the running search by one chunk.
    pub fn search_tick(&mut self) {
        let Some(search) = self.search else { return };
        match search.step(&mut self.src, &self.pattern) {
            Ok(Step::Continue(next)) => {
                self.search = Some(next);
                return;
            }
            Ok(Step::Found(at)) => {
                self.status = format!("match at {at:#x}");
                self.match_at = Some(at);
                self.move_to(at);
            }
            Ok(Step::NotFound) => self.status = "no more matches".to_string(),
            Err(err) => self.status = format!("search failed: {err}"),
        }
        self.search = None;
    }

    fn submit(&mut self, prompt: Prompt, text: &str) {
        let pattern = match prompt {
            Prompt::Goto => {
                match parse_offset(text) {
                    Ok(offset) => {
                        self.move_to(offset);
                        if self.cursor != offset && self.status.is_empty() {
                            self.status = format!("{offset:#x} is past the end");
                        }
                    }
                    Err(err) => self.status = err,
                }
                return;
            }
            Prompt::Text => Ok(text.as_bytes().to_vec()),
            Prompt::Hex => parse_hex_pattern(text),
        };
        match pattern {
            Ok(pattern) if pattern.is_empty() => {}
            Ok(pattern) => {
                self.pattern = pattern;
                self.match_at = None;
                self.start_search(Search::Forward(self.cursor));
            }
            Err(err) => self.status = err,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        if self.search.is_some() {
            match key.code {
                KeyCode::Esc => {
                    self.search = None;
                    self.status = "search cancelled".to_string();
                }
                KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
                _ => {}
            }
            return;
        }
        if self.show_help {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?' | 'q') | KeyCode::F(1)
            ) {
                self.show_help = false;
            }
            return;
        }
        if let Some((prompt, mut text)) = self.input.take() {
            match key.code {
                KeyCode::Esc => return,
                KeyCode::Enter => return self.submit(prompt, &text),
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Char(c)
                    if !key.modifiers.contains(KeyModifiers::CONTROL) && !c.is_control() =>
                {
                    text.push(c);
                }
                _ => {}
            }
            self.input = Some((prompt, text));
            return;
        }

        self.status.clear();
        let width = WIDTH as u64;
        let page = self.rows * width;
        let at = self.cursor;
        match key.code {
            KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Char('h') | KeyCode::Left => self.move_to(at.saturating_sub(1)),
            KeyCode::Char('l') | KeyCode::Right => self.move_to(at + u64::from(at < MAX_OFFSET)),
            KeyCode::Char('k') | KeyCode::Up if at >= width => self.move_to(at - width),
            KeyCode::Char('j') | KeyCode::Down => self.move_to(at.saturating_add(width)),
            KeyCode::PageUp => self.move_to(at.saturating_sub(page)),
            KeyCode::PageDown => self.move_to(at.saturating_add(page)),
            KeyCode::Home => self.move_to(at - at % width),
            KeyCode::End => self.move_to(at | (width - 1)),
            KeyCode::Char('g') => self.move_to(0),
            KeyCode::Char('G') => self.move_to_end(),
            KeyCode::Char(':' | 'o') => self.input = Some((Prompt::Goto, String::new())),
            KeyCode::Char('/') => self.input = Some((Prompt::Text, String::new())),
            KeyCode::Char('x') => self.input = Some((Prompt::Hex, String::new())),
            KeyCode::Char('n') => self.start_search(Search::Forward(at.saturating_add(1))),
            KeyCode::Char('N') => self.start_search(Search::Backward(at)),
            _ => {}
        }
    }

    fn byte_style(&self, offset: u64) -> Style {
        let matched = self
            .match_at
            .is_some_and(|at| offset >= at && offset - at < self.pattern.len() as u64);
        if offset == self.cursor {
            self.theme.selected_row
        } else if matched {
            self.theme.status_alert
        } else {
            self.theme.text
        }
    }

    fn row(&self, offset: u64, bytes: &[u8]) -> Line<'static> {
        let mut spans = vec![Span::styled(format!("{offset:08x}:"), self.theme.muted)];
        for i in 0..WIDTH {
            if i % 2 == 0 {
                spans.push(Span::raw(" "));
            }
            spans.push(match bytes.get(i) {
                Some(byte) => {
                    Span::styled(format!("{byte:02x}"), self.byte_style(offset + i as u64))
                }
                None => Span::raw("  "),
            });
        }
        spans.push(Span::raw("  "));
        for (i, &byte) in bytes.iter().enumerate() {
            let style = self.byte_style(offset + i as u64);
            spans.push(Span::styled(printable(byte).to_string(), style));
        }
        Line::from(spans)
    }

    pub fn draw(&self, frame: &mut Frame) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(frame.area());

        let size = self
            .size
            .map_or_else(|| "unknown".to_string(), |n| n.to_string());
        let title = format!(
            " rshex  {}  offset {} ({:#x})  size {size}",
            self.name, self.cursor, self.cursor
        );
        frame.render_widget(Paragraph::new(title).style(self.theme.title), header);

        let mut lines: Vec<Line> = self
            .page
            .chunks(WIDTH)
            .enumerate()
            .map(|(i, bytes)| self.row(self.top + (i * WIDTH) as u64, bytes))
            .collect();
        if self.size == Some(0) {
            lines.push(Line::styled("(empty)", self.theme.muted));
        }
        frame.render_widget(Paragraph::new(lines), body);

        let text = if let Some((prompt, text)) = &self.input {
            let label = match prompt {
                Prompt::Goto => "offset: ",
                Prompt::Text => "search text: ",
                Prompt::Hex => "search hex: ",
            };
            format!("{label}{text}_")
        } else if let Some(search) = self.search {
            format!("searching at {:#x} (Esc cancels)", search.position())
        } else if !self.status.is_empty() {
            sanitize_control_chars(&self.status)
        } else {
            format!(
                "q quit  : offset  / text  x hex  n/N next/prev  ? help{}",
                self.rebinds
            )
        };
        frame.render_widget(Paragraph::new(text).style(self.theme.status_bar), footer);

        if self.show_help {
            let area = frame.area();
            let (w, h) = (
                58.min(area.width),
                (HELP.lines().count() as u16 + 2).min(area.height),
            );
            let popup = Rect::new((area.width - w) / 2, (area.height - h) / 2, w, h);
            frame.render_widget(Clear, popup);
            let block = Block::bordered()
                .title(" Help ")
                .border_style(self.theme.border);
            frame.render_widget(Paragraph::new(HELP).block(block), popup);
        }
    }
}

/// Opens `path` for viewing and reports its size where the system knows it.
pub fn open_viewable(path: &Path) -> io::Result<(File, Option<u64>)> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if meta.is_dir() {
        return Err(io::Error::other("is a directory"));
    }
    if meta.file_type().is_fifo() {
        return Err(io::Error::other(
            "is a pipe, which cannot be scrolled; use --plain",
        ));
    }
    let size = if meta.is_file() {
        Some(meta.len())
    } else if meta.file_type().is_block_device() {
        file.seek(SeekFrom::End(0)).ok()
    } else {
        None
    };
    // /proc files claim to be 0 bytes long.
    Ok((file, size.filter(|&n| n > 0)))
}

/// Runs the viewer on `path`, starting at `offset`.
pub fn run_tui(path: &Path, offset: u64, no_color: bool) -> io::Result<()> {
    let (file, size) = open_viewable(path)?;
    let config = Config::load("rshex");
    for warning in &config.warnings {
        eprintln!("rshex: {warning}");
    }
    let mut app = App::new(
        file,
        &path.to_string_lossy(),
        size,
        1,
        config.theme(no_color),
    );
    app.rebinds = config.rebinds();

    let mut terminal = term::enter()?;
    app.set_rows(terminal.size()?.height.saturating_sub(2));
    if offset > 0 {
        app.submit(Prompt::Goto, &offset.to_string());
    }
    while !app.should_quit {
        app.set_rows(terminal.size()?.height.saturating_sub(2));
        terminal.draw(|frame| app.draw(frame))?;

        // Search in slices so that the screen updates and Esc is seen.
        let wait = if app.search.is_some() {
            let slice = Instant::now();
            while app.search.is_some() && slice.elapsed() < Duration::from_millis(50) {
                app.search_tick();
            }
            Duration::ZERO
        } else {
            Duration::from_millis(200)
        };
        if event::poll(wait)?
            && let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
        {
            let key = if app.input.is_some() {
                config.translate_typing(key)
            } else {
                config.translate(key)
            };
            app.handle_key(key);
        }
    }
    terminal.restore()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::io::Cursor;

    type TestApp = App<Cursor<Vec<u8>>>;

    fn app(data: Vec<u8>) -> TestApp {
        let size = Some(data.len() as u64).filter(|&n| n > 0);
        App::new(Cursor::new(data), "t\x1b[31m", size, 4, Theme::new(true))
    }

    fn press(app: &mut TestApp, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
        while app.search.is_some() {
            app.search_tick();
        }
    }

    fn typed(app: &mut TestApp, keys: &str) {
        for c in keys.chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter);
    }

    #[test]
    fn navigation_keeps_cursor_in_view() {
        let mut app = app(vec![0; 200]);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!((app.cursor, app.top), (16, 0));
        press(&mut app, KeyCode::PageDown);
        assert_eq!((app.cursor, app.top), (80, 32));
        press(&mut app, KeyCode::Char('G'));
        assert_eq!((app.cursor, app.top), (199, 144));
        press(&mut app, KeyCode::Char('l'));
        assert_eq!(app.cursor, 199);
        press(&mut app, KeyCode::Char('g'));
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char('h'));
        assert_eq!((app.cursor, app.top), (0, 0));
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn jumps_to_offsets() {
        let mut app = app(vec![0; 200]);
        typed(&mut app, ":0x42");
        assert_eq!(app.cursor, 0x42);
        typed(&mut app, ":10");
        assert_eq!(app.cursor, 10);
        typed(&mut app, ":9999");
        assert_eq!(app.cursor, 199);
        assert!(app.status.contains("past the end"), "{}", app.status);
        typed(&mut app, ":nope");
        assert_eq!(app.cursor, 199);
        assert!(app.status.contains("hex"));
    }

    #[test]
    fn searches_text_and_bytes_both_ways() {
        let mut data = vec![0; 300];
        data[10..12].copy_from_slice(b"hi");
        data[250..252].copy_from_slice(b"hi");
        let mut app = app(data);
        press(&mut app, KeyCode::Char('n'));
        assert!(app.status.contains("nothing"));
        typed(&mut app, "/hi");
        assert_eq!(app.cursor, 10);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.cursor, 250);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!((app.cursor, app.status.as_str()), (250, "no more matches"));
        press(&mut app, KeyCode::Char('N'));
        assert_eq!(app.cursor, 10);
        press(&mut app, KeyCode::Char('g'));
        typed(&mut app, "x68 69");
        assert_eq!(app.match_at, Some(10));
        // Keys are text inside a prompt, and Esc leaves it.
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Esc);
        assert!(app.input.is_none() && !app.should_quit);
    }

    #[test]
    fn endless_search_can_be_cancelled_and_end_is_not_found() {
        let mut app = App::new(Endless, "zero", None, 4, Theme::new(true));
        app.submit(Prompt::Hex, "01");
        app.search_tick();
        assert!(app.search.is_some());
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.search.is_none());
        app.handle_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::NONE));
        assert!(app.size.is_none() && app.status.contains("no end"));
    }

    struct Endless;
    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            buf.fill(0);
            Ok(buf.len())
        }
    }
    impl Seek for Endless {
        fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
            Ok(0)
        }
    }

    #[test]
    fn unknown_size_is_learnt_from_a_short_read() {
        let mut app = App::new(Cursor::new(vec![7; 100]), "proc", None, 4, Theme::new(true));
        assert_eq!(app.size, None);
        typed(&mut app, ":1000");
        assert_eq!(app.cursor, 0);
        assert!(app.status.contains("past the end"), "{}", app.status);
        press(&mut app, KeyCode::Char('G'));
        assert_eq!((app.size, app.cursor), (Some(100), 99));
    }

    #[test]
    fn renders_dump_prompt_and_empty_file() {
        let render = |app: &TestApp| {
            let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let cells = terminal.backend().buffer().content();
            cells.iter().map(|c| c.symbol()).collect::<String>()
        };
        let mut full = app(b"Hello, world! 0123456789".to_vec());
        let screen = render(&full);
        assert!(screen.contains("00000000: 4865 6c6c 6f2c"), "{screen}");
        assert!(screen.contains("Hello, world! 01"));
        assert!(screen.contains("size 24") && !screen.contains('\x1b'));
        press(&mut full, KeyCode::Char(':'));
        assert!(render(&full).contains("offset: _"));
        press(&mut full, KeyCode::Esc);
        press(&mut full, KeyCode::Char('?'));
        assert!(render(&full).contains("search bytes"));

        let empty = app(Vec::new());
        assert_eq!(empty.size, Some(0));
        assert!(render(&empty).contains("(empty)"));
    }
}
