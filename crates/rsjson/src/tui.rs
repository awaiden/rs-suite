use std::io;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph};
use rs_common::config::Config;
use rs_common::sanitize_control_chars;
use rs_common::term;
use rs_common::tui::Theme;

use crate::model::{Document, Kind, unquote};

const PAGE: isize = 15;

/// Explorer state: which containers are folded, which rows show, and the search.
pub struct AppState {
    pub doc: Document,
    collapsed: Vec<bool>,
    /// Nodes currently shown, in document order.
    pub visible: Vec<u32>,
    /// Position of the cursor in `visible`.
    pub selected: usize,
    /// First row on screen.
    offset: usize,
    pub query: String,
    pub typing: bool,
    pub matches: Vec<u32>,
    /// Name of the document, already sanitized.
    title: String,
    /// Configured key rebinds, shown in the help window.
    pub rebinds: String,
    pub theme: Theme,
    pub show_help: bool,
    pub should_quit: bool,
    /// Path to print after leaving the TUI.
    pub output: Option<String>,
}

impl AppState {
    pub fn new(doc: Document, title: &str, no_color: bool) -> Self {
        let mut state = Self {
            collapsed: vec![false; doc.nodes.len()],
            doc,
            visible: Vec::new(),
            selected: 0,
            offset: 0,
            query: String::new(),
            typing: false,
            matches: Vec::new(),
            title: sanitize_control_chars(title),
            rebinds: String::new(),
            theme: Theme::new(no_color),
            show_help: false,
            should_quit: false,
            output: None,
        };
        state.rebuild(0);
        state
    }

    /// The node under the cursor.
    pub fn current(&self) -> usize {
        self.visible[self.selected] as usize
    }

    /// Recomputes `visible` and puts the cursor on `node`, or its closest shown ancestor.
    fn rebuild(&mut self, mut node: usize) {
        self.visible.clear();
        let mut i = 0;
        while i < self.doc.nodes.len() {
            self.visible.push(i as u32);
            i = if self.collapsed[i] {
                self.doc.nodes[i].end as usize
            } else {
                i + 1
            };
        }
        loop {
            match self.visible.binary_search(&(node as u32)) {
                Ok(row) => {
                    self.selected = row;
                    return;
                }
                Err(_) => node = self.doc.nodes[node].parent as usize,
            }
        }
    }

    fn set_collapsed(&mut self, node: usize, collapsed: bool) {
        if self.doc.child_count(node) > 0 && self.collapsed[node] != collapsed {
            self.collapsed[node] = collapsed;
            self.rebuild(node);
        }
    }

    fn move_by(&mut self, rows: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(rows)
            .min(self.visible.len() - 1);
    }

    /// Unfolds what hides the next (or previous) match and moves there, wrapping around.
    pub fn jump(&mut self, forward: bool) {
        let count = self.matches.len();
        if count == 0 {
            return;
        }
        let here = self.current() as u32;
        let next = if forward {
            self.matches.partition_point(|&m| m <= here) % count
        } else {
            (self.matches.partition_point(|&m| m < here) + count - 1) % count
        };
        let node = self.matches[next] as usize;
        let mut up = node;
        while up != 0 {
            up = self.doc.nodes[up].parent as usize;
            self.collapsed[up] = false;
        }
        self.rebuild(node);
    }

    fn run_search(&mut self) {
        self.matches = self.doc.search(&self.query);
        if self
            .matches
            .binary_search(&(self.current() as u32))
            .is_err()
        {
            self.jump(true);
        }
    }

    /// Handles a single key press.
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

        if self.typing {
            match key.code {
                KeyCode::Enter => {
                    self.typing = false;
                    self.run_search();
                }
                KeyCode::Esc => {
                    self.typing = false;
                    self.query.clear();
                    self.matches.clear();
                }
                KeyCode::Backspace => {
                    self.query.pop();
                }
                KeyCode::Char(c) => self.query.push(c),
                _ => {}
            }
            return;
        }

        let node = self.current();
        match key.code {
            KeyCode::Char('q') | KeyCode::F(10) => self.should_quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.show_help = true,
            KeyCode::Char('/') => {
                self.typing = true;
                self.query.clear();
                self.matches.clear();
            }
            KeyCode::Esc => {
                self.query.clear();
                self.matches.clear();
            }
            KeyCode::Char('n') => self.jump(true),
            KeyCode::Char('N') => self.jump(false),
            KeyCode::Char('p') => {
                self.output = Some(self.doc.path(node));
                self.should_quit = true;
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.set_collapsed(node, !self.collapsed[node]);
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.collapsed[node] {
                    self.set_collapsed(node, false);
                } else if self.doc.child_count(node) > 0 {
                    self.move_by(1);
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if !self.collapsed[node] && self.doc.child_count(node) > 0 {
                    self.set_collapsed(node, true);
                } else {
                    self.rebuild(self.doc.nodes[node].parent as usize);
                }
            }
            KeyCode::Char('E') => {
                self.collapsed.fill(false);
                self.rebuild(node);
            }
            KeyCode::Char('C') => {
                // The root stays open so there is something to look at.
                for i in 1..self.doc.nodes.len() {
                    self.collapsed[i] = self.doc.child_count(i) > 0;
                }
                self.rebuild(node);
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::PageDown => self.move_by(PAGE),
            KeyCode::PageUp => self.move_by(-PAGE),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = self.visible.len() - 1,
            _ => {}
        }
    }

    /// One tree row, cut to `width` characters so huge strings cost nothing to draw.
    fn row(&self, i: usize, width: usize) -> Line<'static> {
        let node = &self.doc.nodes[i];
        let cut = |s: &str| sanitize_control_chars(&s.chars().take(width).collect::<String>());
        let marker = match self.doc.child_count(i) {
            0 => "  ",
            _ if self.collapsed[i] => "▸ ",
            _ => "▾ ",
        };
        // Indentation stops growing before it pushes the text off the screen.
        let indent = (2 * usize::from(node.depth)).min(width / 2);
        let mut spans = vec![Span::styled(
            format!("{:indent$}{marker}", ""),
            self.theme.muted,
        )];
        let label = match self.doc.key(i) {
            Some(key) => Some(cut(unquote(key))),
            None if i > 0 => Some(format!("[{}]", node.index)),
            None => None,
        };
        if let Some(label) = label {
            spans.push(Span::styled(label, self.theme.accent));
            spans.push(Span::styled(": ", self.theme.muted));
        }
        let count = self.doc.child_count(i);
        let plural = if count == 1 { "" } else { "s" };
        spans.push(match node.kind {
            Kind::Object => Span::styled(format!("{{{count} key{plural}}}"), self.theme.muted),
            Kind::Array => Span::styled(format!("[{count} item{plural}]"), self.theme.muted),
            Kind::String => Span::styled(cut(self.doc.token(i)), self.theme.usage_low),
            Kind::Number | Kind::Bool => Span::styled(cut(self.doc.token(i)), self.theme.text),
            Kind::Null => Span::styled(cut(self.doc.token(i)), self.theme.muted),
        });
        if self.matches.binary_search(&(i as u32)).is_ok() {
            let found = Modifier::BOLD | Modifier::UNDERLINED;
            for span in &mut spans {
                span.style = span.style.patch(self.theme.usage_mid).add_modifier(found);
            }
        }
        Line::from(spans)
    }
}

/// Draws the whole screen.
pub fn draw_ui(frame: &mut ratatui::Frame, app: &mut AppState) {
    let [header, tree, status, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    let title = format!(" rsjson  {}  |  {} values", app.title, app.doc.nodes.len());
    frame.render_widget(Paragraph::new(title).style(app.theme.bar_style()), header);
    draw_tree(frame, tree, app);
    draw_status(frame, status, app);
    let hints = " q:Quit  Enter:Fold  E/C:All  /:Search  n/N:Next/Prev  p:Print path  ?:Help";
    frame.render_widget(Paragraph::new(hints).style(app.theme.status_bar), footer);

    if app.show_help {
        draw_help(frame, &app.theme, &app.rebinds);
    }
}

fn draw_tree(frame: &mut ratatui::Frame, area: Rect, app: &mut AppState) {
    let height = usize::from(area.height).max(1);
    let lowest = app.selected.saturating_sub(height - 1);
    app.offset = app.offset.clamp(lowest, app.selected);
    // Only the rows on screen are built.
    let items: Vec<ListItem> = app
        .visible
        .iter()
        .skip(app.offset)
        .take(height)
        .map(|&i| ListItem::new(app.row(i as usize, usize::from(area.width))))
        .collect();
    let mut state = ListState::default().with_selected(Some(app.selected - app.offset));
    let list = List::new(items).highlight_style(app.theme.selected_row);
    frame.render_stateful_widget(list, area, &mut state);
}

/// The search prompt while typing, otherwise the path and the match position.
fn draw_status(frame: &mut ratatui::Frame, area: Rect, app: &AppState) {
    let line = if app.typing {
        Line::from(vec![
            Span::styled("Search (Enter find, Esc cancel): /", app.theme.accent),
            Span::styled(sanitize_control_chars(&app.query), app.theme.text),
        ])
    } else {
        let mut spans = Vec::new();
        if !app.query.is_empty() {
            let at = app.matches.binary_search(&(app.current() as u32));
            let position = at.map_or_else(|_| "-".to_string(), |p| (p + 1).to_string());
            let text = format!(
                "/{} [{position}/{}]  ",
                sanitize_control_chars(&app.query),
                app.matches.len()
            );
            spans.push(Span::styled(text, app.theme.usage_mid));
        }
        let path = app.doc.path(app.current());
        // A path longer than the line keeps its end, the most specific part.
        let used: usize = spans.iter().map(Span::width).sum();
        let room = usize::from(area.width).saturating_sub(used);
        let skip = path.chars().count().saturating_sub(room);
        let shown: String = path.chars().skip(skip).collect();
        spans.push(Span::styled(shown, app.theme.title));
        Line::from(spans)
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_help(frame: &mut ratatui::Frame, theme: &Theme, rebinds: &str) {
    let lines: Vec<Line> = [
        "j / k, Up / Down     Move",
        "PgUp / PgDn, g / G   Page up/down, jump to top/bottom",
        "Enter / Space        Fold or unfold",
        "l / Right            Unfold, then go to first child",
        "h / Left             Fold, or go to parent",
        "E / C                Expand all / collapse all",
        "/                    Search keys and values",
        "n / N                Next / previous match",
        "Esc                  Clear search",
        "p                    Quit and print the selected path",
        "q / F10 / Ctrl+C     Quit",
    ]
    .into_iter()
    .map(|l| Line::from(format!(" {l}")))
    .collect();
    let area = frame.area();
    let height = (lines.len() as u16 + 2).min(area.height);
    let width = 60.min(area.width);
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.accent)
        .title(Span::styled(" rsjson Help ", theme.title))
        .title_bottom(rebinds);
    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

/// Runs the explorer until the user quits; returns the path chosen with `p`.
pub fn run_tui(doc: Document, title: &str, no_color: bool) -> io::Result<Option<String>> {
    let mut app = AppState::new(doc, title, no_color);
    let config = Config::load("rsjson");
    for warning in &config.warnings {
        eprintln!("rsjson: {warning}");
    }
    app.theme = config.theme(no_color);
    app.rebinds = config.rebinds();

    // `enter_tty` and crossterm's input both use /dev/tty when a stream is redirected,
    // so the keyboard works when the document came from stdin.
    let mut terminal = term::enter_tty()?;
    while !app.should_quit {
        terminal.draw(|frame| draw_ui(frame, &mut app))?;
        if let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
        {
            app.handle_key(if app.typing {
                config.translate_typing(key)
            } else {
                config.translate(key)
            });
        }
    }
    terminal.restore()?;
    Ok(app.output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn app() -> AppState {
        let text = r#"{"name":"demo","list":[1,{"deep":"Needle"}],"empty":{},"last":"needle"}"#;
        let doc = Document::parse(text.as_bytes().to_vec()).unwrap();
        AppState::new(doc, "demo.json", false)
    }

    fn press(app: &mut AppState, keys: &str) {
        for c in keys.chars() {
            app.handle_key(KeyEvent::from(match c {
                '\n' => KeyCode::Enter,
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            }));
        }
    }

    #[test]
    fn folds_and_unfolds() {
        let mut app = app();
        assert_eq!(app.visible.len(), 8);
        press(&mut app, "jj\n");
        assert_eq!(app.visible.len(), 5);
        assert_eq!(app.doc.path(app.current()), ".list");
        press(&mut app, "l");
        assert_eq!(app.visible.len(), 8);
        press(&mut app, "l");
        assert_eq!(app.doc.path(app.current()), ".list[0]");
        press(&mut app, "h");
        assert_eq!(app.doc.path(app.current()), ".list");
        press(&mut app, "C");
        assert_eq!(app.visible.len(), 5);
        press(&mut app, "E");
        assert_eq!(app.visible.len(), 8);
        // Collapsing all from inside a subtree lands on the closest shown ancestor.
        press(&mut app, "GkkkC");
        assert_eq!(app.doc.path(app.current()), ".list");
    }

    #[test]
    fn search_unfolds_matches_and_wraps() {
        let mut app = app();
        press(&mut app, "C/needle\n");
        assert_eq!(app.matches.len(), 2);
        assert_eq!(app.doc.path(app.current()), ".list[1].deep");
        press(&mut app, "n");
        assert_eq!(app.doc.path(app.current()), ".last");
        press(&mut app, "n");
        assert_eq!(app.doc.path(app.current()), ".list[1].deep");
        press(&mut app, "N");
        assert_eq!(app.doc.path(app.current()), ".last");
        press(&mut app, "\x1b");
        assert!(app.matches.is_empty() && app.query.is_empty());
        // Letters typed into the prompt are text, not commands.
        press(&mut app, "/qpn");
        assert!(app.typing && !app.should_quit);
        assert_eq!(app.query, "qpn");
    }

    #[test]
    fn p_quits_with_the_selected_path() {
        let mut app = app();
        press(&mut app, "jp");
        assert!(app.should_quit);
        assert_eq!(app.output.as_deref(), Some(".name"));
    }

    #[test]
    fn renders_tree_status_and_help() {
        let mut app = app();
        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let mut screen = |app: &mut AppState| {
            terminal.draw(|frame| draw_ui(frame, app)).unwrap();
            let cells = terminal.backend().buffer().content.iter();
            cells.map(|c| c.symbol()).collect::<String>()
        };
        press(&mut app, "/needle\n");
        let text = screen(&mut app);
        for part in [
            "demo.json",
            "{4 keys}",
            "[2 items]",
            "deep: \"Needle\"",
            "[1/2]",
            ".list[1].deep",
        ] {
            assert!(text.contains(part), "{part} missing in {text}");
        }
        press(&mut app, "?");
        assert!(screen(&mut app).contains("rsjson Help"));
    }

    #[test]
    fn scrolls_to_keep_the_cursor_on_screen() {
        let items = vec!["0"; 1000].join(",");
        let doc = Document::parse(format!("[{items}]").into_bytes()).unwrap();
        let mut app = AppState::new(doc, "big", true);
        let mut terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
        press(&mut app, "G");
        terminal.draw(|frame| draw_ui(frame, &mut app)).unwrap();
        assert_eq!(app.offset, app.visible.len() - 5);
        press(&mut app, "g");
        terminal.draw(|frame| draw_ui(frame, &mut app)).unwrap();
        assert_eq!(app.offset, 0);
    }
}
