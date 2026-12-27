use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState};
use rs_common::config::Config;
use rs_common::term;
use rs_common::tui::Theme;

use crate::model::{Level, Snapshot, Tracker};
use crate::sysfs::collect;

const REFRESH: Duration = Duration::from_secs(1);
const PAGE: usize = 10;

/// TUI state: the latest snapshot plus the ranges seen since start.
pub struct AppState {
    root: PathBuf,
    tracker: Tracker,
    pub snapshot: Snapshot,
    pub selected: usize,
    pub show_help: bool,
    /// Configured key rebinds, shown in the help window.
    pub rebinds: String,
    pub theme: Theme,
    pub should_quit: bool,
}

impl AppState {
    /// Creates the state and takes the first snapshot below the sysfs `root`.
    pub fn new(root: PathBuf, theme: Theme) -> Self {
        let mut app = Self {
            root,
            tracker: Tracker::default(),
            snapshot: Snapshot::default(),
            selected: 0,
            show_help: false,
            rebinds: String::new(),
            theme,
            should_quit: false,
        };
        app.refresh();
        app
    }

    /// Re-reads every sensor and updates min/max.
    pub fn refresh(&mut self) {
        self.snapshot = collect(&self.root);
        self.tracker.apply(&mut self.snapshot.readings);
        self.selected = self.selected.min(self.last());
    }

    fn last(&self) -> usize {
        self.snapshot.readings.len().saturating_sub(1)
    }

    /// Handles a single keyboard event.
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
            KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = (self.selected + 1).min(self.last());
            }
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::PageDown => self.selected = (self.selected + PAGE).min(self.last()),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(PAGE),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = self.last(),
            _ => {}
        }
    }
}

/// Runs the interactive monitor until the user quits.
pub fn run_tui(root: PathBuf, no_color: bool) -> Result<(), String> {
    let config = Config::load("rssens");
    for warning in &config.warnings {
        eprintln!("rssens: {warning}");
    }
    let mut app = AppState::new(root, config.theme(no_color));
    app.rebinds = config.rebinds();

    let mut terminal = term::enter().map_err(|e| format!("failed to initialize terminal: {e}"))?;
    let result = (|| -> io::Result<()> {
        let mut read_at = Instant::now();
        while !app.should_quit {
            if read_at.elapsed() >= REFRESH {
                app.refresh();
                read_at = Instant::now();
            }
            terminal.draw(|frame| draw_ui(frame, &app))?;
            if event::poll(REFRESH.saturating_sub(read_at.elapsed()))?
                && let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
            {
                app.handle_key(config.translate(key));
            }
        }
        Ok(())
    })();
    let restored = terminal.restore();

    result.map_err(|e| format!("TUI error: {e}"))?;
    restored.map_err(|e| format!("failed to restore terminal: {e}"))
}

fn draw_ui(frame: &mut ratatui::Frame, app: &AppState) {
    let supplies = &app.snapshot.supplies;
    let supply_height = if supplies.is_empty() {
        0
    } else {
        (supplies.len() as u16).saturating_add(2)
    };
    let [header, table, power, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(supply_height),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let count = app.snapshot.readings.len();
    frame.render_widget(
        Paragraph::new(format!(" rssens  |  {count} sensors")).style(app.theme.bar_style()),
        header,
    );
    draw_table(frame, table, app);
    if supply_height > 0 {
        let lines: Vec<Line> = supplies
            .iter()
            .map(|s| Line::from(Span::styled(s.summary(), app.theme.text)))
            .collect();
        frame.render_widget(
            Paragraph::new(lines).block(block(" Power Supplies ", &app.theme)),
            power,
        );
    }
    frame.render_widget(
        Paragraph::new(" q:Quit  j/k:Move  g/G:Top/Bottom  ?:Help").style(app.theme.status_bar),
        footer,
    );
    if app.show_help {
        draw_help(frame, &app.theme, &app.rebinds);
    }
}

fn block<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border)
        .title(Span::styled(title, theme.title))
}

fn draw_table(frame: &mut ratatui::Frame, area: Rect, app: &AppState) {
    let theme = &app.theme;
    let style = |level| match level {
        Level::Normal => theme.usage_low,
        Level::High => theme.usage_mid,
        Level::Critical => theme.usage_high,
    };
    let right = |text: String| Line::from(text).right_aligned();
    let rows = app.snapshot.readings.iter().enumerate().map(|(i, r)| {
        // Muted text would vanish on the selection background.
        let dim = if i == app.selected {
            theme.text
        } else {
            theme.muted
        };
        let colored =
            |value| Cell::from(right(r.kind.format(value))).style(style(r.level_of(value)));
        Row::new([
            Cell::from(r.chip.as_str()).style(dim),
            Cell::from(r.label.as_str()).style(theme.text),
            colored(r.value),
            colored(r.min),
            colored(r.max),
            Cell::from(right(r.kind.format(r.high))).style(dim),
            Cell::from(right(r.kind.format(r.crit))).style(dim),
            Cell::from(r.level().marker()).style(style(r.level())),
        ])
    });
    let widths = [
        Constraint::Fill(2),
        Constraint::Fill(2),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(4),
    ];
    let titles = ["CHIP", "SENSOR"]
        .map(Cell::from)
        .into_iter()
        .chain(["VALUE", "MIN", "MAX", "HIGH", "CRIT"].map(|t| Cell::from(right(t.into()))));
    let table = Table::new(rows, widths)
        .header(Row::new(titles).style(theme.table_header))
        .block(block(" Sensors ", theme))
        .row_highlight_style(Style {
            // No foreground: the selected row must keep its threshold colors.
            fg: None,
            ..theme.selected_row
        });
    let mut state = TableState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(table, area, &mut state);
}

fn draw_help(frame: &mut ratatui::Frame, theme: &Theme, rebinds: &str) {
    let [area] = Layout::vertical([Constraint::Length(8)])
        .flex(ratatui::layout::Flex::Center)
        .areas(frame.area());
    let [area] = Layout::horizontal([Constraint::Length(58)])
        .flex(ratatui::layout::Flex::Center)
        .areas(area);
    let lines = vec![
        Line::from("  j / k, Up / Down     Move selection"),
        Line::from("  PgUp / PgDn          Move by 10"),
        Line::from("  g / G, Home / End    Jump to top / bottom"),
        Line::from("  q / F10 / Ctrl+C     Quit"),
        Line::from("  ? / F1 / Esc         Open or close this help"),
        Line::from("  MIN / MAX are tracked since start."),
    ];
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(block(" rssens Help ", theme).title_bottom(rebinds)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn tree() -> fake::Tree {
        fake::Tree::new(&[
            ("class/hwmon/hwmon0/name", "coretemp"),
            ("class/hwmon/hwmon0/temp1_input", "50000"),
            ("class/hwmon/hwmon0/temp1_crit", "100000"),
            ("class/hwmon/hwmon0/temp2_input", "40000"),
            ("class/power_supply/AC/type", "Mains"),
            ("class/power_supply/AC/online", "1"),
        ])
    }

    fn press(app: &mut AppState, code: KeyCode) {
        app.handle_key(KeyEvent::from(code));
    }

    #[test]
    fn keys_move_help_and_quit() {
        let tree = tree();
        let mut app = AppState::new(tree.0.clone(), Theme::new(true));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.selected, 1);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(app.selected, 0);
        press(&mut app, KeyCode::End);
        assert_eq!(app.selected, 1);

        press(&mut app, KeyCode::Char('?'));
        press(&mut app, KeyCode::Char('q'));
        assert!(!app.show_help && !app.should_quit);
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn renders_min_max_state_and_supplies() {
        let tree = tree();
        let mut app = AppState::new(tree.0.clone(), Theme::new(false));
        for value in ["105000", "30000", "60000"] {
            tree.write("class/hwmon/hwmon0/temp1_input", value);
            app.refresh();
        }
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).expect("terminal");
        terminal.draw(|f| draw_ui(f, &app)).expect("draw");
        let buffer = terminal.backend().buffer();
        let screen: String = buffer.content().iter().map(|c| c.symbol()).collect();
        for expected in [
            "2 sensors",
            "60.0 °C",
            "30.0 °C",
            "105.0 °C",
            "AC  Mains  online",
        ] {
            assert!(screen.contains(expected), "missing {expected}: {screen}");
        }
        // The peak stays colored as critical after the value has dropped.
        let peak = buffer
            .content()
            .iter()
            .any(|c| c.symbol() == "5" && c.fg == app.theme.usage_high.fg.expect("color"));
        assert!(peak);

        app.show_help = true;
        terminal.draw(|f| draw_ui(f, &app)).expect("draw help");
    }
}
