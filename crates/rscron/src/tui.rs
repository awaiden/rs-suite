//! Job list with a detail pane.

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Row, Table, TableState, Wrap};
use rs_common::config::Config;
use rs_common::sanitize_control_chars;
use rs_common::term;
use rs_common::tui::Theme;

use crate::model::Job;
use crate::output::{HEADERS, cells};
use crate::sources::{Snapshot, collect};

const PAGE: usize = 10;

/// TUI state.
pub struct AppState {
    pub jobs: Vec<Job>,
    pub warnings: Vec<String>,
    /// Indices of `jobs` that match the filter.
    pub visible: Vec<usize>,
    pub selected: usize,
    pub filter: String,
    pub filtering: bool,
    pub show_help: bool,
    /// Configured key rebinds, shown in the help window.
    pub rebinds: String,
    pub theme: Theme,
    pub refresh: bool,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(snapshot: Snapshot, theme: Theme) -> Self {
        let mut app = Self {
            jobs: Vec::new(),
            warnings: Vec::new(),
            visible: Vec::new(),
            selected: 0,
            filter: String::new(),
            filtering: false,
            show_help: false,
            rebinds: String::new(),
            theme,
            refresh: false,
            should_quit: false,
        };
        app.load(snapshot);
        app
    }

    /// Replaces the data, keeping the selected job selected.
    pub fn load(&mut self, snapshot: Snapshot) {
        let previous = self
            .selected_job()
            .map(|j| (j.source.clone(), j.name.clone()));
        self.jobs = snapshot.jobs;
        self.warnings = snapshot.warnings;
        self.apply_filter();
        if let Some((source, name)) = previous
            && let Some(position) = self
                .visible
                .iter()
                .position(|&i| self.jobs[i].source == source && self.jobs[i].name == name)
        {
            self.selected = position;
        }
    }

    fn apply_filter(&mut self) {
        self.visible = (0..self.jobs.len())
            .filter(|&i| self.jobs[i].matches(&self.filter))
            .collect();
        self.selected = self.selected.min(self.visible.len().saturating_sub(1));
    }

    pub fn selected_job(&self) -> Option<&Job> {
        self.visible.get(self.selected).map(|&i| &self.jobs[i])
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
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
        if self.filtering {
            match key.code {
                KeyCode::Enter => self.filtering = false,
                KeyCode::Esc => {
                    self.filtering = false;
                    self.filter.clear();
                }
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            self.apply_filter();
            return;
        }
        let last = self.visible.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('R') | KeyCode::F(5) => self.refresh = true,
            KeyCode::Esc => {
                self.filter.clear();
                self.apply_filter();
            }
            KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::PageDown => self.selected = (self.selected + PAGE).min(last),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(PAGE),
            KeyCode::Char('g') | KeyCode::Home => self.selected = 0,
            KeyCode::Char('G') | KeyCode::End => self.selected = last,
            _ => {}
        }
    }
}

/// Runs the TUI until the user quits.
pub fn run_tui(no_color: bool) -> Result<(), String> {
    let config = Config::load("rscron");
    for warning in &config.warnings {
        eprintln!("rscron: {warning}");
    }
    let snapshot = collect();
    // Shown in the TUI too; this copy stays in the scrollback after quitting.
    for warning in &snapshot.warnings {
        eprintln!("rscron: {warning}");
    }
    let mut app = AppState::new(snapshot, config.theme(no_color));
    app.rebinds = config.rebinds();

    let mut terminal = term::enter().map_err(|e| format!("failed to initialize terminal: {e}"))?;
    while !app.should_quit {
        terminal
            .draw(|frame| draw_ui(frame, &app))
            .map_err(|e| format!("TUI error: {e}"))?;
        // Nothing changes on its own, so block until the next event.
        if let Event::Key(key) = event::read().map_err(|e| format!("TUI error: {e}"))?
            && key.kind != KeyEventKind::Release
        {
            app.handle_key(if app.filtering {
                config.translate_typing(key)
            } else {
                config.translate(key)
            });
        }
        if std::mem::take(&mut app.refresh) {
            app.load(collect());
        }
    }
    terminal
        .restore()
        .map_err(|e| format!("failed to restore terminal: {e}"))
}

fn draw_ui(frame: &mut ratatui::Frame, app: &AppState) {
    let show_filter = app.filtering || !app.filter.is_empty();
    let [header, filter, list, detail, warning, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(show_filter)),
        Constraint::Min(4),
        Constraint::Length(9),
        Constraint::Length(u16::from(!app.warnings.is_empty())),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    let theme = &app.theme;

    let title = format!(" rscron  |  {}/{} jobs", app.visible.len(), app.jobs.len());
    frame.render_widget(Paragraph::new(title).style(theme.bar_style()), header);

    if show_filter {
        let line = Line::from(vec![
            Span::styled("Filter: /", theme.accent),
            Span::styled(sanitize_control_chars(&app.filter), theme.text),
        ]);
        frame.render_widget(Paragraph::new(line), filter);
    }

    draw_list(frame, list, app);
    draw_detail(frame, detail, app);

    if let Some(first) = app.warnings.first() {
        let more = match app.warnings.len() - 1 {
            0 => String::new(),
            n => format!(" (+{n} more)"),
        };
        let text = format!(" warning{more}: {first}");
        frame.render_widget(Paragraph::new(text).style(theme.status_alert), warning);
    }

    let hints = " q:Quit  j/k:Move  /:Filter  R:Refresh  ?:Help";
    frame.render_widget(Paragraph::new(hints).style(theme.status_bar), footer);

    if app.show_help {
        draw_help(frame, app);
    }
}

fn draw_list(frame: &mut ratatui::Frame, area: Rect, app: &AppState) {
    let theme = &app.theme;
    let rows = app.visible.iter().map(|&i| {
        let job = &app.jobs[i];
        let style = match job.result.as_deref() {
            None => theme.text,
            Some("success") => theme.proc_running,
            Some("running") => theme.usage_mid,
            Some(_) => theme.proc_zombie,
        };
        // SCHEDULE is in the detail pane; the list shows the columns that fit.
        let [next, last, result, source, name, _] = cells(job);
        Row::new([
            Span::styled(next, theme.text),
            Span::styled(last, theme.muted),
            Span::styled(result, style),
            Span::styled(source, theme.muted),
            Span::styled(name, theme.text),
        ])
    });
    let widths = [
        Constraint::Length(16),
        Constraint::Length(16),
        Constraint::Length(9),
        Constraint::Length(12),
        Constraint::Min(10),
    ];
    let table = Table::new(rows, widths)
        .header(Row::new(HEADERS[..5].iter().copied()).style(theme.table_header))
        .row_highlight_style(theme.selected_row)
        .block(
            Block::bordered()
                .border_style(theme.border)
                .title(Span::styled(" Jobs ", theme.title)),
        );
    let mut state = TableState::default().with_selected(app.selected);
    frame.render_stateful_widget(table, area, &mut state);
}

fn draw_detail(frame: &mut ratatui::Frame, area: Rect, app: &AppState) {
    let theme = &app.theme;
    let lines: Vec<Line> = app
        .selected_job()
        .map(|job| {
            [
                ("Schedule", Some(job.schedule.as_str())),
                ("Command", Some(job.command.as_str())),
                ("Unit", job.unit.as_deref()),
                ("User", job.user.as_deref()),
                ("Source", Some(job.source.as_str())),
                ("About", job.description.as_deref()),
            ]
            .into_iter()
            .filter_map(|(label, value)| {
                Some(Line::from(vec![
                    Span::styled(format!("{label:<9} "), theme.muted),
                    Span::styled(value?, theme.text),
                ]))
            })
            .collect()
        })
        .unwrap_or_default();
    let title = app.selected_job().map_or("", |j| j.name.as_str());
    let detail = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::bordered()
            .border_style(theme.border)
            .title(Span::styled(format!(" {title} "), theme.title)),
    );
    frame.render_widget(detail, area);
}

fn draw_help(frame: &mut ratatui::Frame, app: &AppState) {
    let area = frame
        .area()
        .centered(Constraint::Length(60), Constraint::Length(10));
    frame.render_widget(Clear, area);
    let lines = vec![
        Line::from("  j / k, Up / Down    Move selection"),
        Line::from("  PgUp / PgDn         Move by a page"),
        Line::from("  g / G, Home / End   First / last job"),
        Line::from("  /                   Filter (Enter keep, Esc clear)"),
        Line::from("  R / F5              Reload all sources"),
        Line::from("  ? / F1              Toggle this help"),
        Line::from("  q / F10 / Ctrl+C    Quit"),
    ];
    let help = Paragraph::new(lines).block(
        Block::bordered()
            .border_style(app.theme.accent)
            .title(Span::styled(" rscron Help ", app.theme.title))
            .title_bottom(app.rebinds.as_str()),
    );
    frame.render_widget(help, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn snapshot() -> Snapshot {
        let job = |source: &str, name: &str, command: &str| Job {
            source: source.into(),
            name: name.into(),
            schedule: "daily".into(),
            command: command.into(),
            ..Job::default()
        };
        Snapshot {
            jobs: vec![
                job("system", "a.timer", "/bin/alpha"),
                job("system", "b.timer", "/bin/beta"),
                job("crontab", "crontab:1", "/bin/gamma"),
            ],
            warnings: vec!["user timers: no bus".into()],
        }
    }

    fn press(app: &mut AppState, code: KeyCode) {
        app.handle_key(KeyEvent::from(code));
    }

    #[test]
    fn keys_move_filter_and_quit() {
        let mut app = AppState::new(snapshot(), Theme::new(true));
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.selected, 2);
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.selected_job().unwrap().name, "b.timer");
        app.load(snapshot());
        assert_eq!(app.selected_job().unwrap().name, "b.timer");

        press(&mut app, KeyCode::Char('/'));
        for c in "gammaq".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert!(app.visible.is_empty() && !app.should_quit);
        press(&mut app, KeyCode::Backspace);
        assert_eq!(app.selected_job().unwrap().name, "crontab:1");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.visible.len(), 3);

        press(&mut app, KeyCode::Char('R'));
        assert!(app.refresh);
        press(&mut app, KeyCode::Char('?'));
        press(&mut app, KeyCode::Char('q'));
        assert!(!app.show_help && !app.should_quit);
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn renders_list_detail_warning_and_help() {
        let mut app = AppState::new(snapshot(), Theme::new(false));
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        let mut screen = |app: &AppState| {
            terminal.draw(|f| draw_ui(f, app)).unwrap();
            let buffer = terminal.backend().buffer();
            buffer
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        let text = screen(&app);
        for expected in ["3/3 jobs", "a.timer", "crontab:1", "/bin/alpha", "no bus"] {
            assert!(text.contains(expected), "{expected}");
        }
        app.show_help = true;
        assert!(screen(&app).contains("rscron Help"));
    }
}
