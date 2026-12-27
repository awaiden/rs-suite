use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row as TableRow, Table, TableState,
};
use rs_common::config::Config;
use rs_common::fmt::{format_bytes, format_rate};
use rs_common::sanitize_control_chars;
use rs_common::term;
use rs_common::tui::Theme;

use crate::model::{Counters, Row, Usage, device_of, rates, snapshot};
use crate::output::percent_text;
use crate::probe::{Prober, TIMEOUT, device_name, read_diskstats, read_mounts};

const REFRESH: Duration = Duration::from_secs(1);
/// Width from which the source and type columns fit; below it the detail line shows them.
const WIDE: u16 = 100;

/// TUI state.
pub struct AppState {
    pub rows: Vec<Row>,
    pub table: TableState,
    pub all: bool,
    pub show_help: bool,
    /// Configured key rebinds, shown in the help window.
    pub rebinds: String,
    pub error: Option<String>,
    pub theme: Theme,
    pub should_quit: bool,
    /// Set by keys that need new data before the next tick.
    pub refresh: bool,
}

impl AppState {
    pub fn new(all: bool, theme: Theme) -> Self {
        Self {
            rows: Vec::new(),
            table: TableState::default().with_selected(0),
            all,
            show_help: false,
            rebinds: String::new(),
            error: None,
            theme,
            should_quit: false,
            refresh: true,
        }
    }

    fn selected(&self) -> usize {
        self.table.selected().unwrap_or(0)
    }

    fn select(&mut self, index: usize) {
        self.table
            .select(Some(index.min(self.rows.len().saturating_sub(1))));
    }

    /// Replaces the rows, keeping the same mount selected.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let target = self
            .rows
            .get(self.selected())
            .map(|r| r.entry.target.clone());
        self.rows = rows;
        let index = target.and_then(|t| self.rows.iter().position(|r| r.entry.target == t));
        self.select(index.unwrap_or_else(|| self.selected()));
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return;
        }
        if self.show_help {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::F(1) | KeyCode::Char('q')
            ) {
                self.show_help = false;
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Char('a') => {
                self.all = !self.all;
                self.refresh = true;
            }
            KeyCode::Char('R') | KeyCode::F(5) => self.refresh = true,
            KeyCode::Down | KeyCode::Char('j') => self.select(self.selected() + 1),
            KeyCode::Up | KeyCode::Char('k') => self.select(self.selected().saturating_sub(1)),
            KeyCode::PageDown => self.select(self.selected() + 15),
            KeyCode::PageUp => self.select(self.selected().saturating_sub(15)),
            KeyCode::Char('g') | KeyCode::Home => self.select(0),
            KeyCode::Char('G') | KeyCode::End => self.select(usize::MAX),
            _ => {}
        }
    }
}

/// Collects mounts and I/O samples between frames without ever blocking on a mount.
struct Sampler {
    prober: Prober,
    counters: Vec<Counters>,
    sampled: Instant,
    rates: std::collections::HashMap<String, (f64, f64)>,
}

impl Sampler {
    fn new() -> Self {
        Self {
            prober: Prober::new(),
            counters: read_diskstats(),
            sampled: Instant::now(),
            rates: Default::default(),
        }
    }

    /// Takes a new rate sample and starts new probes.
    fn tick(&mut self, all: bool) {
        // Too short an interval would turn one request into a wild rate.
        let elapsed = self.sampled.elapsed();
        if elapsed >= REFRESH / 2 {
            let now = read_diskstats();
            self.rates = rates(&self.counters, &now, elapsed.as_secs_f64());
            self.counters = now;
            self.sampled = Instant::now();
        }
        if let Ok(entries) = read_mounts() {
            self.prober.request_all(&entries, all);
        }
    }

    fn rows(&mut self, all: bool) -> Result<Vec<Row>, String> {
        self.prober.poll();
        let entries = read_mounts()?;
        let mut rows = snapshot(&entries, |e| self.prober.status(&e.target, TIMEOUT), all);
        for row in &mut rows {
            row.rate = device_of(&row.entry, &self.counters, device_name)
                .and_then(|name| self.rates.get(&name).copied());
        }
        Ok(rows)
    }
}

/// Runs the interactive TUI until the user quits.
pub fn run_tui(all: bool, no_color: bool) -> Result<(), String> {
    let config = Config::load("rsdf");
    for warning in &config.warnings {
        eprintln!("rsdf: {warning}");
    }
    let mut app = AppState::new(all, config.theme(no_color));
    app.rebinds = config.rebinds();

    let mut sampler = Sampler::new();
    sampler.tick(app.all);
    // Short head start so the first frame has numbers.
    sampler.prober.wait(Duration::from_millis(200));

    let mut terminal = term::enter().map_err(|e| format!("failed to initialize terminal: {e}"))?;
    let mut ticked = Instant::now();
    while !app.should_quit {
        if app.refresh || ticked.elapsed() >= REFRESH {
            sampler.tick(app.all);
            ticked = Instant::now();
            app.refresh = false;
        }
        match sampler.rows(app.all) {
            Ok(rows) => {
                app.set_rows(rows);
                app.error = None;
            }
            Err(err) => app.error = Some(err),
        }
        terminal
            .draw(|frame| draw_ui(frame, &mut app))
            .map_err(|e| format!("TUI error: {e}"))?;

        let ready = event::poll(Duration::from_millis(200)).map_err(|e| e.to_string())?;
        if ready
            && let Event::Key(key) = event::read().map_err(|e| e.to_string())?
            && key.kind != KeyEventKind::Release
        {
            app.handle_key(config.translate(key));
        }
    }
    terminal
        .restore()
        .map_err(|e| format!("failed to restore terminal: {e}"))
}

/// Draws the whole screen.
pub fn draw_ui(frame: &mut Frame, app: &mut AppState) {
    let [header, body, detail, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let all = if app.all { " [all]" } else { "" };
    let title = format!(" rsdf{all}  |  {} mounts", app.rows.len());
    frame.render_widget(Paragraph::new(title).style(app.theme.bar_style()), header);
    draw_table(frame, body, app);
    draw_detail(frame, detail, app);
    let hints = " q:Quit  j/k:Move  a:All  R:Refresh  ?:Help";
    frame.render_widget(Paragraph::new(hints).style(app.theme.status_bar), footer);
    if app.show_help {
        draw_help(frame, &app.theme, &app.rebinds);
    }
}

fn draw_table(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let wide = area.width >= WIDE;
    let theme = app.theme;
    let right = |text: String| Cell::from(Text::from(text).right_aligned());

    let rows = app.rows.iter().map(|row| {
        let u = row.usage();
        let bytes = |f: fn(&Usage) -> u64| u.map_or_else(|| "-".into(), |u| format_bytes(f(u)));
        let percent = |p: Option<u8>| {
            let style = p.map_or(theme.muted, |p| theme.usage_style(f64::from(p)));
            right(percent_text(p)).style(style)
        };
        let rate = |v: Option<f64>| right(v.map_or_else(|| "-".into(), format_rate));
        let target = sanitize_control_chars(&row.entry.target);
        let target = match row.note() {
            Some(note) => Cell::from(format!("{target} ({note})"))
                .style(theme.style_or_default(theme.usage_high)),
            None => Cell::from(target),
        };
        let mut cells = vec![target];
        if wide {
            cells.push(Cell::from(sanitize_control_chars(&row.entry.source)).style(theme.muted));
            cells.push(Cell::from(sanitize_control_chars(&row.entry.fstype)).style(theme.muted));
        }
        cells.extend([
            right(bytes(Usage::size)),
            right(bytes(Usage::used)),
            right(bytes(Usage::available)),
            percent(u.and_then(Usage::percent)),
            percent(u.and_then(Usage::inode_percent)),
            rate(row.rate.map(|r| r.0)),
            rate(row.rate.map(|r| r.1)),
        ]);
        TableRow::new(cells).style(theme.text)
    });

    let mut widths = vec![Constraint::Fill(3)];
    let mut header = vec![Cell::from("MOUNTED ON")];
    if wide {
        widths.extend([Constraint::Fill(2), Constraint::Length(8)]);
        header.extend([Cell::from("SOURCE"), Cell::from("TYPE")]);
    }
    for (name, width) in [
        ("SIZE", 7),
        ("USED", 7),
        ("AVAIL", 7),
        ("USE%", 4),
        ("IUSE%", 5),
        ("READ", 11),
        ("WRITE", 11),
    ] {
        widths.push(Constraint::Length(width));
        header.push(right(name.to_string()));
    }

    let table = Table::new(rows, widths)
        .header(TableRow::new(header).style(theme.table_header))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(theme.border),
        )
        .row_highlight_style(theme.selected_row);
    frame.render_stateful_widget(table, area, &mut app.table);
}

/// Full source, type and inode counts of the selected mount.
fn draw_detail(frame: &mut Frame, area: Rect, app: &AppState) {
    if let Some(error) = &app.error {
        let text = format!(" {}", sanitize_control_chars(error));
        frame.render_widget(Paragraph::new(text).style(app.theme.status_alert), area);
        return;
    }
    let Some(row) = app.rows.get(app.selected()) else {
        return;
    };
    let inodes = row.usage().filter(|u| u.inodes > 0).map_or_else(
        || "-".into(),
        |u| format!("{}/{}", u.inodes_used(), u.inodes),
    );
    let line = Line::from(vec![
        Span::styled(
            format!(" {}", sanitize_control_chars(&row.entry.source)),
            app.theme.accent,
        ),
        Span::styled(
            format!(
                " ({}) on {}  inodes {inodes}",
                sanitize_control_chars(&row.entry.fstype),
                sanitize_control_chars(&row.entry.target),
            ),
            app.theme.text,
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_help(frame: &mut Frame, theme: &Theme, rebinds: &str) {
    let area = frame
        .area()
        .centered(Constraint::Length(56), Constraint::Length(9));
    frame.render_widget(Clear, area);
    let lines = vec![
        Line::from("  j / k, Up / Down     Move selection"),
        Line::from("  PgUp / PgDn, g / G   Page up/down, top/bottom"),
        Line::from("  a                    Toggle --all"),
        Line::from("  R / F5               Refresh now"),
        Line::from("  q / Esc / F10        Quit"),
        Line::from("  ? / F1               Toggle this help"),
        Line::from("  READ/WRITE are per device, updated every second"),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.accent)
        .title(Span::styled(" rsdf Help ", theme.title))
        .title_bottom(rebinds);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::model::{MountEntry, Status};

    fn row(target: &str, status: Status) -> Row {
        Row {
            entry: MountEntry {
                id: 1,
                parent: 0,
                major: 8,
                minor: 1,
                target: target.into(),
                fstype: "ext4".into(),
                source: "/dev/sda1".into(),
            },
            status,
            rate: Some((2048.0, 0.0)),
        }
    }

    fn app() -> AppState {
        let usage = Usage {
            block_size: 4096,
            blocks: 1000,
            blocks_free: 500,
            blocks_available: 500,
            inodes: 100,
            inodes_free: 75,
        };
        let mut app = AppState::new(false, Theme::new(true));
        app.set_rows(vec![
            row("/", Status::Ready { usage, dev: 1 }),
            row("/mnt/nas", Status::Timeout),
        ]);
        app
    }

    fn press(app: &mut AppState, code: KeyCode) {
        app.handle_key(KeyEvent::from(code));
    }

    #[test]
    fn keys_move_toggle_and_quit() {
        let mut app = app();
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.selected(), 1);
        // Selection follows the mount across refreshes.
        let mut rows = app.rows.clone();
        rows.reverse();
        app.set_rows(rows);
        assert_eq!(app.selected(), 0);
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.selected(), 0);

        app.refresh = false;
        press(&mut app, KeyCode::Char('a'));
        assert!(app.all && app.refresh);
        press(&mut app, KeyCode::Char('?'));
        press(&mut app, KeyCode::Char('q'));
        assert!(!app.show_help && !app.should_quit);
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn renders_table_detail_and_help() {
        let mut app = app();
        let screen = |app: &mut AppState, width| {
            let mut terminal = Terminal::new(TestBackend::new(width, 14)).unwrap();
            terminal.draw(|f| draw_ui(f, app)).unwrap();
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        let wide = screen(&mut app, 130);
        for text in [
            "MOUNTED ON",
            "SOURCE",
            "3.9M",
            "50%",
            "25%",
            "2.0KiB/s",
            "(not responding)",
            "inodes 25/100",
        ] {
            assert!(wide.contains(text), "missing {text}");
        }
        assert!(!screen(&mut app, 80).contains("SOURCE"));
        app.show_help = true;
        assert!(screen(&mut app, 80).contains("rsdf Help"));
    }
}
