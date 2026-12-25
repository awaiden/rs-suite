//! Interactive tool and version browser.

use std::io::{self, Stdout};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{Frame, Terminal};
use rs_common::config::Config;
use rs_common::sanitize_control_chars;
use rs_common::term;
use rs_common::tui::{Theme, spinner_char};
use semver::Version;

use crate::output::{self, Row};
use crate::remote::Remote;
use crate::store::{self, Store, TOOLS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Tools,
    Versions,
}

/// A change to one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Install,
    Global,
    Pin,
    Remove,
}

/// An action awaiting the confirmation modal; `version` is `None` to remove a whole tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub action: Action,
    pub tool: &'static str,
    pub version: Option<Version>,
    pub question: String,
}

/// Outcome of a background job: a message, or an error.
type Outcome = Result<String, String>;

pub struct AppState {
    pub store: Store,
    pub remote: Arc<Remote>,
    pub cwd: Option<PathBuf>,
    pub tool: usize,
    pub row: usize,
    pub rows: Vec<Row>,
    pub pane: Pane,
    pub pending: Option<Pending>,
    /// Message and whether it is an error.
    pub banner: Option<(String, bool)>,
    pub show_help: bool,
    /// Configured key rebinds, shown in the help window.
    pub rebinds: String,
    pub job: Option<(Receiver<Outcome>, Instant)>,
    pub theme: Theme,
    pub quitting: bool,
}

impl AppState {
    pub fn new(store: Store, cwd: Option<PathBuf>, no_color: bool) -> Self {
        let mut app = Self {
            store,
            remote: Arc::default(),
            cwd,
            tool: 0,
            row: 0,
            rows: Vec::new(),
            pane: Pane::Tools,
            pending: None,
            banner: None,
            show_help: false,
            rebinds: String::new(),
            job: None,
            theme: Theme::new(no_color),
            quitting: false,
        };
        app.reload();
        app
    }

    pub fn selected_tool(&self) -> &'static str {
        TOOLS[self.tool]
    }

    /// Rebuilds the version list from disk and, once fetched, the release listing.
    pub fn reload(&mut self) {
        let tool = self.selected_tool();
        // Never fetch on the UI thread; published versions appear after `refresh`.
        let published: Vec<Version> = if self.job.is_none() && self.remote.is_loaded() {
            self.remote
                .assets(tool)
                .map(|list| list.into_iter().map(|a| a.version).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        match output::rows(&self.store, tool, &published, self.cwd.as_deref()) {
            Ok(rows) => self.rows = rows,
            Err(err) => {
                self.rows.clear();
                self.banner = Some((sanitize_control_chars(&err), true));
            }
        }
        self.row = self.row.min(self.rows.len().saturating_sub(1));
    }

    fn spawn(&mut self, work: impl FnOnce() -> Outcome + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(work()));
        self.job = Some((rx, Instant::now()));
        self.banner = None;
    }

    /// Re-fetches the release listing.
    pub fn refresh(&mut self) {
        let remote = Arc::<Remote>::default();
        self.remote = Arc::clone(&remote);
        self.spawn(move || {
            remote.assets(TOOLS[0])?;
            Ok("release list loaded".to_string())
        });
    }

    /// Picks up a finished job. Returns `true` if one finished.
    pub fn poll_job(&mut self) -> bool {
        let Some((rx, _)) = &self.job else {
            return false;
        };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("background job crashed".to_string()),
        };
        self.job = None;
        self.banner = Some(match outcome {
            Ok(text) => (sanitize_control_chars(&text), false),
            Err(text) => (sanitize_control_chars(&text), true),
        });
        self.reload();
        true
    }

    fn selected_version(&self) -> Option<Version> {
        self.rows.get(self.row).map(|r| r.version.clone())
    }

    /// Starts `action`, asking first when it deletes or replaces something.
    pub fn request(&mut self, action: Action) {
        if self.job.is_some() {
            return;
        }
        let tool = self.selected_tool();
        // In the tools pane, install and select mean "latest".
        let version = (self.pane == Pane::Versions)
            .then(|| self.selected_version())
            .flatten();
        let question = if action == Action::Remove {
            Some(match &version {
                Some(v) => format!("Remove {tool} {v}?"),
                None => format!("Remove {tool}, all its versions and its shim?"),
            })
        } else {
            self.store.is_foreign(tool).then(|| {
                format!(
                    "{} is not managed by rsvm. Replace it?",
                    self.store.bin_dir.join(tool).display()
                )
            })
        };
        let pending = Pending {
            action,
            tool,
            version,
            question: question.clone().unwrap_or_default(),
        };
        if question.is_some() {
            self.pending = Some(pending);
        } else {
            self.run(pending, false);
        }
    }

    fn run(&mut self, pending: Pending, force: bool) {
        let store = self.store.clone();
        let remote = Arc::clone(&self.remote);
        let project = self.cwd.as_ref().map(|d| d.join(store::PROJECT_FILE));
        self.spawn(move || {
            let Pending {
                action,
                tool,
                version,
                ..
            } = pending;
            let version = version.as_ref();
            let (message, warnings) = match action {
                Action::Remove => {
                    let warnings = crate::uninstall(&store, tool, version)?;
                    let what = version.map_or_else(String::new, |v| format!(" {v}"));
                    let mut lines = vec![format!("removed {tool}{what}")];
                    lines.extend(warnings);
                    return Ok(lines.join(" | "));
                }
                Action::Install => {
                    let done = crate::install(&store, &remote, tool, version, force)?;
                    let message = format!("{tool} {} installed", done.version);
                    (message, done.warnings)
                }
                Action::Global => {
                    let done = crate::select(&store, &remote, tool, version, None, force)?;
                    let message = format!("{tool} {} is now global", done.version);
                    (message, done.warnings)
                }
                Action::Pin => {
                    let file = project.ok_or("cannot determine the current directory")?;
                    let done = crate::select(&store, &remote, tool, version, Some(&file), force)?;
                    let message = format!("{tool} {} pinned in {}", done.version, file.display());
                    (message, done.warnings)
                }
            };
            let mut lines = vec![message];
            lines.extend(warnings);
            lines.extend(crate::notes(&store, tool));
            Ok(lines.join(" | "))
        });
    }

    fn move_selection(&mut self, down: bool) {
        let (index, len) = match self.pane {
            Pane::Tools => (&mut self.tool, TOOLS.len()),
            Pane::Versions => (&mut self.row, self.rows.len()),
        };
        *index = if down {
            (*index + 1).min(len.saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
        if self.pane == Pane::Tools {
            self.row = 0;
            self.reload();
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.pending.is_some() {
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    if let Some(pending) = self.pending.take() {
                        let force = pending.action != Action::Remove;
                        self.run(pending, force);
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('q') | KeyCode::Esc => self.pending = None,
                _ => {}
            }
            return;
        }
        if self.show_help {
            self.show_help = false;
            return;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quitting = true,
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(true),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(false),
            KeyCode::Tab => {
                self.pane = match self.pane {
                    Pane::Tools => Pane::Versions,
                    Pane::Versions => Pane::Tools,
                };
            }
            KeyCode::Char('h') | KeyCode::Left => self.pane = Pane::Tools,
            KeyCode::Char('l') | KeyCode::Right => self.pane = Pane::Versions,
            KeyCode::Char('i') => self.request(Action::Install),
            KeyCode::Char('u') => self.request(Action::Global),
            KeyCode::Char('p') => self.request(Action::Pin),
            KeyCode::Char('d') => self.request(Action::Remove),
            KeyCode::Char('r') if self.job.is_none() => self.refresh(),
            KeyCode::Char('?') => self.show_help = true,
            _ => {}
        }
    }
}

fn pane_block<'a>(app: &AppState, title: &'a str, pane: Pane) -> Block<'a> {
    let border = if app.pane == pane {
        app.theme.accent
    } else {
        app.theme.border
    };
    Block::default()
        .borders(Borders::ALL)
        .border_style(border)
        .title(Span::styled(title, app.theme.title))
}

pub fn draw(frame: &mut Frame, app: &AppState) {
    let theme = &app.theme;
    let [main, banner, footer] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    let [left, right] =
        Layout::horizontal([Constraint::Length(20), Constraint::Min(10)]).areas(main);

    let global = app.store.global().unwrap_or_default();
    let tools = TOOLS.iter().map(|&tool| {
        let version = global.get(tool).map(Version::to_string).unwrap_or_default();
        ListItem::new(Line::from(vec![
            Span::raw(format!("{tool:<8} ")),
            Span::styled(version, theme.muted),
        ]))
    });
    frame.render_stateful_widget(
        List::new(tools)
            .block(pane_block(app, " tools ", Pane::Tools))
            .highlight_style(theme.selected_row),
        left,
        &mut ListState::default().with_selected(Some(app.tool)),
    );

    let block = pane_block(app, " versions ", Pane::Versions);
    if app.rows.is_empty() {
        let hint = "nothing installed: press i for the latest, r to reload the release list";
        frame.render_widget(
            Paragraph::new(hint)
                .style(theme.muted)
                .wrap(Wrap { trim: true })
                .block(block),
            right,
        );
    } else {
        let versions = app.rows.iter().map(|row| {
            let style = if row.installed {
                theme.text
            } else {
                theme.muted
            };
            ListItem::new(Line::styled(
                format!("{:<12} {}", row.version.to_string(), output::marks(row)),
                style,
            ))
        });
        frame.render_stateful_widget(
            List::new(versions)
                .block(block)
                .highlight_style(theme.selected_row),
            right,
            &mut ListState::default().with_selected(Some(app.row)),
        );
    }

    let status = match (&app.job, &app.banner) {
        (Some((_, started)), _) => {
            let spin = spinner_char(false, started.elapsed().as_millis());
            let note = if app.quitting {
                "finishing, then quitting (Ctrl-C to abort)"
            } else {
                "working…"
            };
            Line::styled(format!("{spin} {note}"), theme.accent)
        }
        (None, Some((text, true))) => Line::styled(text.as_str(), theme.status_alert),
        (None, Some((text, false))) => Line::styled(text.as_str(), theme.accent),
        (None, None) => Line::default(),
    };
    frame.render_widget(Paragraph::new(status).wrap(Wrap { trim: true }), banner);
    frame.render_widget(
        Paragraph::new(" i install  u global  p pin here  d remove  r reload  ? help  q quit")
            .style(theme.bar_style()),
        footer,
    );

    if let Some(pending) = &app.pending {
        modal(frame, app, " confirm ", &[&pending.question, "", "y / n"]);
    } else if app.show_help {
        modal(
            frame,
            app,
            " help ",
            &[
                "j/k  move      Tab h/l  switch pane",
                "i    install   u  make global",
                "p    pin in ./.rsvmrc",
                "d    remove    r  reload release list",
                "In the tools pane i/u/p act on the latest version.",
                app.rebinds.trim(),
            ],
        );
    }
}

fn modal(frame: &mut Frame, app: &AppState, title: &str, lines: &[&str]) {
    let area = frame.area();
    let width = area.width.min(60);
    let height = area.height.min(lines.len() as u16 + 4);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    let text: Vec<Line> = lines.iter().map(|&l| Line::from(l)).collect();
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: true }).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(app.theme.accent)
                .title(Span::styled(title, app.theme.title)),
        ),
        rect,
    );
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut AppState,
    config: &Config,
) -> io::Result<()> {
    loop {
        app.poll_job();
        if app.quitting && app.job.is_none() {
            return Ok(());
        }
        terminal.draw(|frame| draw(frame, app))?;
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        if let Event::Key(key) = event::read()? {
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(());
            }
            if key.kind == KeyEventKind::Press {
                // The confirm modal reads raw keys: a rebind must never approve a removal.
                let key = match app.pending {
                    Some(_) => key,
                    None => config.translate(key),
                };
                app.handle_key(key);
            }
        }
    }
}

pub fn run_tui(store: Store, no_color: bool) -> Result<(), String> {
    let config = Config::load("rsvm");
    for warning in &config.warnings {
        eprintln!("rsvm: {warning}");
    }
    let mut app = AppState::new(store, std::env::current_dir().ok(), no_color);
    app.theme = config.theme(no_color);
    app.rebinds = config.rebinds();
    app.refresh();

    let mut terminal = term::enter().map_err(|e| format!("failed to initialize terminal: {e}"))?;
    let result = event_loop(&mut terminal, &mut app, &config);
    let restored = terminal.restore();

    result.map_err(|e| format!("TUI error: {e}"))?;
    restored.map_err(|e| format!("failed to restore terminal: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn remove_and_replace_ask_first() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store {
            home: dir.path().join("home"),
            bin_dir: dir.path().join("bin"),
            share_dir: None,
        };
        std::fs::create_dir_all(&store.bin_dir).unwrap();
        std::fs::write(store.bin_dir.join("rsdu"), "mine").unwrap();
        let mut app = AppState::new(store, None, true);

        for key in ['i', 'd'] {
            app.handle_key(KeyEvent::from(KeyCode::Char(key)));
            assert!(app.pending.is_some() && app.job.is_none());
            app.handle_key(KeyEvent::from(KeyCode::Char('n')));
            assert!(app.pending.is_none() && app.job.is_none());
        }

        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        app.handle_key(KeyEvent::from(KeyCode::Char('d')));
        terminal.draw(|f| draw(f, &app)).unwrap();
        let screen: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(screen.contains("Remove rsdu"));
    }
}
