//! Container list and log viewer. Engine commands run on worker threads, so a slow one never
//! blocks key handling.

use std::io;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Row, Table, TableState, Wrap};
use rs_common::config::Config;
use rs_common::term;
use rs_common::tui::Theme;

use crate::engine::Engine;
use crate::model::{Action, Container, Stats, stats_for};

const REFRESH: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub action: Action,
    /// Captured when the modal opens, so a refresh cannot retarget the confirmation.
    pub id: String,
    pub name: String,
    pub command: String,
}

/// Results coming back from the worker threads.
#[derive(Debug)]
pub enum Msg {
    List(Result<Vec<Container>, String>),
    Stats(Result<Vec<Stats>, String>),
    Logs(String, Result<Vec<String>, String>),
    Action(String, Result<(), String>),
}

pub struct AppState {
    pub engine: Engine,
    pub dry_run: bool,
    pub theme: Theme,
    pub containers: Vec<Container>,
    pub stats: Vec<Stats>,
    pub loaded: bool,
    pub selected: usize,
    pub logs_focused: bool,
    /// Container id and its log lines.
    pub logs: (String, Vec<String>),
    /// Screen rows scrolled up from the end of the log.
    pub log_back: usize,
    pub pending: Option<Pending>,
    /// Command line of the action in flight.
    pub busy: Option<String>,
    /// Message and whether it is an error.
    pub banner: Option<(String, bool)>,
    pub list_error: Option<String>,
    pub stats_error: Option<String>,
    pub show_help: bool,
    pub rebinds: String,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(engine: Engine, dry_run: bool, theme: Theme) -> Self {
        Self {
            engine,
            dry_run,
            theme,
            containers: Vec::new(),
            stats: Vec::new(),
            loaded: false,
            selected: 0,
            logs_focused: false,
            logs: Default::default(),
            log_back: 0,
            pending: None,
            busy: None,
            banner: None,
            list_error: None,
            stats_error: None,
            show_help: false,
            rebinds: String::new(),
            should_quit: false,
        }
    }

    pub fn selected_container(&self) -> Option<&Container> {
        self.containers.get(self.selected)
    }

    pub fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::List(Ok(containers)) => {
                let previous = self.selected_container().map(|c| c.id.clone());
                self.containers = containers;
                self.selected = self
                    .containers
                    .iter()
                    .position(|c| Some(&c.id) == previous.as_ref())
                    .unwrap_or_else(|| self.selected.min(self.containers.len().saturating_sub(1)));
                self.loaded = true;
                self.list_error = None;
            }
            Msg::List(Err(err)) => {
                self.loaded = true;
                self.list_error = Some(err);
            }
            Msg::Stats(result) => match result {
                Ok(stats) => {
                    self.stats = stats;
                    self.stats_error = None;
                }
                Err(err) => {
                    self.stats.clear();
                    self.stats_error = Some(err);
                }
            },
            // Scrolled back: new lines would move the text being read.
            Msg::Logs(id, _) if self.log_back > 0 && id == self.logs.0 => {}
            Msg::Logs(id, result) => {
                self.logs = (id, result.unwrap_or_else(|err| vec![err]));
            }
            Msg::Action(command, result) => {
                self.busy = None;
                self.banner = Some(match result {
                    Ok(()) => (format!("done: {command}"), false),
                    Err(err) => (err, true),
                });
            }
        }
    }

    fn request(&mut self, action: Action) {
        if let Some(busy) = &self.busy {
            self.banner = Some((format!("still running: {busy}"), true));
            return;
        }
        let Some(c) = self.selected_container() else {
            return;
        };
        match self.engine.command_line(action, &c.id) {
            Ok(command) => {
                self.pending = Some(Pending {
                    action,
                    id: c.id.clone(),
                    name: c.name.clone(),
                    command,
                });
            }
            Err(err) => self.banner = Some((err, true)),
        }
    }

    /// Returns the action the user just confirmed and that must now be executed.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Pending> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return None;
        }
        if self.pending.is_some() {
            match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    let pending = self.pending.take()?;
                    if self.dry_run {
                        self.banner = Some((format!("[dry-run] {}", pending.command), false));
                        return None;
                    }
                    self.busy = Some(pending.command.clone());
                    self.banner = Some((format!("running: {}", pending.command), false));
                    return Some(pending);
                }
                KeyCode::Char('n' | 'N') | KeyCode::Esc => self.pending = None,
                _ => {}
            }
            return None;
        }
        if self.show_help {
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?' | 'q') | KeyCode::F(1)
            ) {
                self.show_help = false;
            }
            return None;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Esc => self.banner = None,
            KeyCode::Tab => self.logs_focused = !self.logs_focused,
            KeyCode::Char('s') => self.request(Action::Start),
            KeyCode::Char('x' | 'S') => self.request(Action::Stop),
            KeyCode::Char('r') => self.request(Action::Restart),
            KeyCode::Char('d') | KeyCode::Delete => self.request(Action::Remove),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::PageDown => self.scroll(15),
            KeyCode::PageUp => self.scroll(-15),
            KeyCode::Home | KeyCode::Char('g') => self.scroll(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll(isize::MAX),
            _ => {}
        }
        None
    }

    /// Positive is down, in whichever pane has focus.
    fn scroll(&mut self, by: isize) {
        if self.logs_focused {
            // Clamped to the wrapped length when drawn.
            self.log_back = self.log_back.saturating_add_signed(by.saturating_neg());
        } else {
            let last = self.containers.len().saturating_sub(1);
            let next = self.selected.saturating_add_signed(by).min(last);
            if next != self.selected {
                self.selected = next;
                self.log_back = 0;
            }
        }
    }
}

fn spawn(tx: &Sender<Msg>, work: impl FnOnce(&Sender<Msg>) + Send + 'static) {
    let tx = tx.clone();
    // A send only fails once the TUI is gone.
    thread::spawn(move || work(&tx));
}

pub fn run_tui(engine: Engine, dry_run: bool, no_color: bool) -> Result<(), String> {
    let config = Config::load("rsbox");
    for warning in &config.warnings {
        eprintln!("rsbox: {warning}");
    }
    let mut app = AppState::new(engine, dry_run, config.theme(no_color));
    app.rebinds = config.rebinds();

    let mut terminal = term::enter().map_err(|e| format!("failed to initialize terminal: {e}"))?;
    let (tx, rx) = mpsc::channel();
    // One refresh and one log fetch in flight at most, so a hung engine cannot pile up processes.
    let mut refreshing = false;
    let mut next_refresh = Instant::now();
    let mut fetching_logs = false;
    let mut logs_wanted = String::new();
    let mut logs_due = false;

    let result: io::Result<()> = (|| {
        while !app.should_quit {
            for msg in rx.try_iter() {
                match &msg {
                    Msg::Stats(_) => refreshing = false,
                    Msg::Logs(..) => fetching_logs = false,
                    Msg::Action(..) => next_refresh = Instant::now(),
                    Msg::List(_) => {}
                }
                app.apply(msg);
            }
            if !refreshing && Instant::now() >= next_refresh {
                refreshing = true;
                logs_due = true;
                next_refresh = Instant::now() + REFRESH;
                spawn(&tx, move |tx| {
                    // The list arrives first; stats can take seconds.
                    let _ = tx.send(Msg::List(engine.list()));
                    let _ = tx.send(Msg::Stats(engine.stats()));
                });
            }
            if let Some(id) = app.selected_container().map(|c| c.id.clone())
                && !fetching_logs
                && (logs_due || id != logs_wanted)
            {
                fetching_logs = true;
                logs_due = false;
                logs_wanted.clone_from(&id);
                spawn(&tx, move |tx| {
                    let logs = engine.logs(&id);
                    let _ = tx.send(Msg::Logs(id, logs));
                });
            }

            terminal.draw(|frame| draw_ui(frame, &mut app))?;

            if event::poll(Duration::from_millis(100))?
                && let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
            {
                // The confirm modal reads raw keys: a rebind must never approve an action.
                let key = if app.pending.is_some() {
                    key
                } else {
                    config.translate(key)
                };
                if matches!(key.code, KeyCode::F(5) | KeyCode::Char('R')) && app.pending.is_none() {
                    next_refresh = Instant::now();
                }
                if let Some(pending) = app.handle_key(key) {
                    spawn(&tx, move |tx| {
                        let result = engine.run(pending.action, &pending.id);
                        let _ = tx.send(Msg::Action(pending.command, result));
                    });
                }
            }
        }
        Ok(())
    })();
    let restored = terminal.restore();
    result.map_err(|e| format!("TUI error: {e}"))?;
    restored.map_err(|e| format!("failed to restore terminal: {e}"))
}

pub fn draw_ui(frame: &mut Frame, app: &mut AppState) {
    let note = match (&app.list_error, &app.banner, &app.stats_error) {
        (Some(err), ..) | (None, None, Some(err)) => Some((err, true)),
        (None, Some((text, is_error)), _) => Some((text, *is_error)),
        (None, None, None) => None,
    }
    .map(|(text, is_error)| {
        let style = if is_error {
            app.theme.status_alert
        } else {
            app.theme.accent
        };
        (format!(" {text}"), style)
    });
    // Engine errors carry the full id before the reason, so they get up to three lines.
    let width = usize::from(frame.area().width.max(1));
    let rows = note.as_ref().map_or(1, |(text, _)| {
        text.chars().count().div_ceil(width).clamp(1, 3)
    });
    let [header, list, logs, message, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Percentage(50),
        Constraint::Min(3),
        Constraint::Length(rows as u16),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let dry = if app.dry_run { " [DRY-RUN]" } else { "" };
    let count = if app.loaded {
        format!("{} containers", app.containers.len())
    } else {
        "loading...".to_string()
    };
    let title = format!(" rsbox ({}){dry}  |  {count}", app.engine.program());
    frame.render_widget(Paragraph::new(title).style(app.theme.bar_style()), header);

    draw_list(frame, list, app);
    draw_logs(frame, logs, app);

    if let Some((text, style)) = note {
        // Wrapped by character so that long ids do not push the reason out of view.
        let chars: Vec<char> = text.chars().collect();
        let lines: Vec<Line> = chars
            .chunks(width)
            .map(|c| Line::from(String::from_iter(c)))
            .collect();
        frame.render_widget(Paragraph::new(lines).style(style), message);
    }

    let hints = " q:Quit  s:Start  x:Stop  r:Restart  d:Remove  Tab:Pane  R:Refresh  ?:Help";
    frame.render_widget(Paragraph::new(hints).style(app.theme.status_bar), footer);

    if let Some(pending) = &app.pending {
        draw_confirm(frame, app, pending);
    } else if app.show_help {
        draw_help(frame, app);
    }
}

fn block<'a>(app: &AppState, title: String, focused: bool) -> Block<'a> {
    let border = if focused {
        app.theme.accent
    } else {
        app.theme.border
    };
    Block::bordered()
        .border_style(border)
        .title(Span::styled(title, app.theme.title))
}

fn draw_list(frame: &mut Frame, area: Rect, app: &AppState) {
    let rows = app.containers.iter().map(|c| {
        let usage = stats_for(&app.stats, &c.id).filter(|_| c.state == "running");
        let state_style: Style = match c.state.as_str() {
            "running" => app.theme.proc_running,
            "dead" => app.theme.proc_zombie,
            "paused" | "restarting" | "stopping" => app.theme.usage_mid,
            _ => app.theme.muted,
        };
        Row::new([
            Span::styled(c.name.as_str(), app.theme.text),
            Span::styled(c.state.as_str(), state_style),
            Span::styled(usage.map_or("-", |s| &s.cpu), app.theme.text),
            Span::styled(usage.map_or("-", |s| &s.mem), app.theme.text),
            Span::styled(c.status.as_str(), app.theme.muted),
            Span::styled(c.image.as_str(), app.theme.muted),
        ])
    });
    let widths = [
        Constraint::Min(18),
        Constraint::Length(8),
        Constraint::Length(7),
        Constraint::Length(19),
        Constraint::Min(10),
        Constraint::Min(10),
    ];
    let table = Table::new(rows, widths)
        .header(
            Row::new(["NAME", "STATE", "CPU", "MEM", "STATUS", "IMAGE"])
                .style(app.theme.table_header),
        )
        .block(block(app, " Containers ".to_string(), !app.logs_focused))
        .row_highlight_style(app.theme.selected_row);
    let mut state = TableState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(table, area, &mut state);
}

fn draw_logs(frame: &mut Frame, area: Rect, app: &mut AppState) {
    let selected = app.selected_container();
    let name = selected.map_or("none", |c| &c.name);
    let paused = if app.log_back > 0 { " paused" } else { "" };
    let block = block(app, format!(" Logs ({name}){paused} "), app.logs_focused);
    let inner = block.inner(area);

    let placeholder;
    let lines: &[String] = match selected {
        None => &[],
        Some(c) if c.id != app.logs.0 => {
            placeholder = ["loading...".to_string()];
            &placeholder
        }
        Some(_) if app.logs.1.is_empty() => {
            placeholder = ["(no log output)".to_string()];
            &placeholder
        }
        Some(_) => &app.logs.1,
    };
    // Wrapped by hand so that scrolling can be anchored to the end of the log.
    let width = usize::from(inner.width.max(1));
    let rows: Vec<String> = lines
        .iter()
        .flat_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            if chars.is_empty() {
                vec![String::new()]
            } else {
                chars.chunks(width).map(String::from_iter).collect()
            }
        })
        .collect();
    let height = usize::from(inner.height);
    let max_back = rows.len().saturating_sub(height);
    let start = max_back - app.log_back.min(max_back);
    let text: Vec<Line> = rows
        .into_iter()
        .skip(start)
        .take(height)
        .map(Line::from)
        .collect();
    let widget = Paragraph::new(text).style(app.theme.text).block(block);
    app.log_back = app.log_back.min(max_back);
    frame.render_widget(widget, area);
}

fn centered(frame: &Frame, width: u16, height: u16) -> Rect {
    let area = frame.area();
    let (width, height) = (width.min(area.width), height.min(area.height));
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn draw_confirm(frame: &mut Frame, app: &AppState, pending: &Pending) {
    // Wide enough for the full 64-character id.
    let area = centered(frame, 82, 11);
    frame.render_widget(Clear, area);
    let note = if app.dry_run {
        "Dry-run: the command will NOT be executed."
    } else if pending.action == Action::Remove {
        "Removing a container cannot be undone."
    } else {
        ""
    };
    let lines = vec![
        Line::from(Span::styled(
            format!("{} {}", pending.action.as_str(), pending.name),
            app.theme.accent,
        )),
        Line::from(""),
        Line::from(pending.command.as_str()),
        Line::from(Span::styled(note, app.theme.usage_mid)),
        Line::from(""),
        Line::from(Span::styled(
            "[y / Enter] Confirm    [n / Esc] Cancel",
            app.theme.title,
        )),
    ];
    let modal = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block(app, " Confirm ".to_string(), true));
    frame.render_widget(modal, area);
}

fn draw_help(frame: &mut Frame, app: &AppState) {
    let area = centered(frame, 62, 12);
    frame.render_widget(Clear, area);
    let lines: Vec<Line> = [
        "j / k, Up / Down    Select container or scroll logs",
        "PgUp / PgDn, g / G  Page, jump to top / bottom",
        "Tab                 Switch between list and logs",
        "R / F5              Refresh now (automatic every 3 s)",
        "s / x               Start / stop (asks first)",
        "r                   Restart (asks first)",
        "d / Delete          Remove a stopped container (asks first)",
        "Esc                 Dismiss message",
        "q / F10 / Ctrl+C    Quit",
    ]
    .into_iter()
    .map(Line::from)
    .collect();
    let block = block(app, " rsbox Help ".to_string(), true).title_bottom(app.rebinds.as_str());
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::model::{parse_containers, tests::PODMAN_PS};

    fn app(dry_run: bool) -> AppState {
        let mut app = AppState::new(Engine::Podman, dry_run, Theme::new(true));
        app.apply(Msg::List(Ok(parse_containers(PODMAN_PS).unwrap())));
        app
    }

    fn press(app: &mut AppState, code: KeyCode) -> Option<Pending> {
        app.handle_key(KeyEvent::from(code))
    }

    #[test]
    fn navigation_and_quit() {
        let mut app = app(false);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.selected, 1);
        press(&mut app, KeyCode::Char('g'));
        assert_eq!(app.selected, 0);
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Up);
        assert_eq!((app.selected, app.log_back), (0, 1));
        press(&mut app, KeyCode::End);
        assert_eq!(app.log_back, 0);
        press(&mut app, KeyCode::Char('q'));
        assert!(app.should_quit);
    }

    #[test]
    fn action_needs_confirmation_and_keeps_its_target() {
        let mut app = app(false);
        for (key, action) in [
            ('s', Action::Start),
            ('x', Action::Stop),
            ('r', Action::Restart),
            ('d', Action::Remove),
        ] {
            assert!(press(&mut app, KeyCode::Char(key)).is_none());
            assert_eq!(app.pending.as_ref().unwrap().action, action);
            assert!(press(&mut app, KeyCode::Char('n')).is_none());
            assert!(app.pending.is_none());
        }

        press(&mut app, KeyCode::Char('x'));
        // A refresh that reorders the list while the modal is open.
        let mut reordered = app.containers.clone();
        reordered.reverse();
        app.apply(Msg::List(Ok(reordered)));
        assert_eq!(app.selected, 1, "selection follows the container");
        app.selected = 0;
        let confirmed = press(&mut app, KeyCode::Char('y')).expect("confirmed");
        assert_eq!(confirmed.name, "rsbox-test-fixture");
        assert!(confirmed.command.starts_with("podman stop -- 713edc98"));

        // One action at a time.
        press(&mut app, KeyCode::Char('d'));
        assert!(app.pending.is_none());
        app.apply(Msg::Action(confirmed.command, Err("boom".into())));
        assert_eq!(app.banner, Some(("boom".to_string(), true)));
        press(&mut app, KeyCode::Char('d'));
        assert!(app.pending.is_some());
    }

    #[test]
    fn dry_run_executes_nothing() {
        let mut app = app(true);
        press(&mut app, KeyCode::Char('d'));
        assert!(press(&mut app, KeyCode::Enter).is_none());
        assert!(app.busy.is_none());
        let (banner, _) = app.banner.unwrap();
        assert!(
            banner.starts_with("[dry-run] podman rm -- 713edc98"),
            "{banner}"
        );
    }

    fn screen(app: &mut AppState) -> String {
        let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
        terminal.draw(|frame| draw_ui(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer.content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn renders_list_stats_logs_and_modal() {
        let mut app = app(true);
        app.apply(Msg::Stats(Ok(vec![Stats {
            id: "713edc98781a".into(),
            cpu: "0.26%".into(),
            mem: "1.1MB / 16GB".into(),
            ..Default::default()
        }])));
        assert!(screen(&mut app).contains("loading..."));
        let id = app.containers[0].id.clone();
        let lines = (0..100).map(|i| format!("line-{i:03}")).collect();
        app.apply(Msg::Logs(id, Ok(lines)));
        let text = screen(&mut app);
        for part in [
            "rsbox-test-fixture",
            "0.26%",
            "1.1MB / 16GB",
            "[DRY-RUN]",
            "line-099",
        ] {
            assert!(text.contains(part), "{part} missing");
        }
        assert!(!text.contains("line-000"));

        app.logs_focused = true;
        press(&mut app, KeyCode::Home);
        assert!(screen(&mut app).contains("line-000"));
        // A refresh does not move the text while scrolled back.
        let id = app.containers[0].id.clone();
        app.apply(Msg::Logs(id, Ok(vec!["newer".into()])));
        assert!(screen(&mut app).contains("line-000"));

        press(&mut app, KeyCode::Char('d'));
        assert!(screen(&mut app).contains("podman rm -- 713edc98"));
        press(&mut app, KeyCode::Esc);

        // The reason at the end of a long error stays visible.
        let error = format!("{} is running", "a".repeat(150));
        app.apply(Msg::Action("x".into(), Err(error)));
        assert!(screen(&mut app).contains("is running"));
    }
}
