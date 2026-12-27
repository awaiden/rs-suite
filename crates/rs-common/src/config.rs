//! User theme and key settings shared by the TUI tools.
//!
//! ```toml
//! [theme]
//! accent = "magenta"
//! selected_row = { fg = "#ffffff", bg = "blue", bold = true }
//!
//! [keys]
//! "ctrl+n" = "down"
//!
//! [rsdu.keys]        # wins over [keys]
//! "ctrl+n" = "pagedown"
//! ```

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Modifier, Style};
use toml::{Table, Value};

use crate::sanitize_control_chars;
use crate::tui::Theme;

const TOOLS: [&str; 17] = [
    "rsdu", "rsfetch", "rsfind", "rsgrep", "rslog", "rsnet", "rssock", "rssvc", "rstop", "rsvm",
    "rsdf", "rsbox", "rscron", "rssens", "rsbench", "rshex", "rsjson",
];

type Chord = (KeyCode, KeyModifiers);

/// Settings of one tool, as read from the config file.
#[derive(Debug, Clone, Default)]
pub struct Config {
    theme: Vec<(String, Style)>,
    keys: HashMap<Chord, Chord>,
    /// "from=to" as written in the file, per source chord.
    labels: HashMap<Chord, String>,
    /// Problems found while loading; print them to stderr before entering the TUI.
    pub warnings: Vec<String>,
}

impl Config {
    /// Loads `$RS_SUITE_CONFIG`, else `${XDG_CONFIG_HOME:-$HOME/.config}/rs-suite/config.toml`.
    /// Never fails: whatever cannot be used is left at its default and reported in `warnings`.
    pub fn load(tool: &str) -> Self {
        let Some(path) = config_path(|name| std::env::var_os(name)) else {
            return Self::default();
        };
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(tool, &text),
            Err(err) if err.kind() == ErrorKind::NotFound => Self::default(),
            Err(err) => {
                let mut config = Self::default();
                config.warn(&err.to_string());
                config
            }
        };
        let path = sanitize_control_chars(&path.to_string_lossy());
        for warning in &mut config.warnings {
            *warning = format!("{path}: {warning}");
        }
        config
    }

    /// Like [`Config::load`], from the text of a config file.
    pub fn parse(tool: &str, text: &str) -> Self {
        let mut config = Self::default();
        let root = match text.parse::<Table>() {
            Ok(root) => root,
            Err(err) => {
                config.warn(&err.to_string());
                return config;
            }
        };
        for (name, value) in &root {
            match name.as_str() {
                "theme" => config.read_theme(value),
                "keys" => config.read_keys("keys", value),
                other if TOOLS.contains(&other) => {}
                other => config.warn(&format!("unknown entry `{other}`")),
            }
        }
        // Read after [keys] so the tool's own bindings replace the shared ones.
        match root.get(tool).map(Value::as_table) {
            Some(Some(section)) => {
                for (name, value) in section {
                    if name == "keys" {
                        config.read_keys(&format!("{tool}.keys"), value);
                    } else {
                        config.warn(&format!("unknown entry `{tool}.{name}`"));
                    }
                }
            }
            Some(None) => config.warn(&format!("`{tool}` must be a table")),
            None => {}
        }
        config
    }

    /// One line naming the configured rebinds, for help windows; empty without any.
    pub fn rebinds(&self) -> String {
        if self.labels.is_empty() {
            return String::new();
        }
        let mut labels: Vec<&str> = self.labels.values().map(String::as_str).collect();
        labels.sort_unstable();
        format!(" rebound: {} ", labels.join(", "))
    }

    /// `Theme::new(no_color)` with the configured overrides; `no_color` ignores them.
    pub fn theme(&self, no_color: bool) -> Theme {
        let mut theme = Theme::new(no_color);
        if !no_color {
            for (name, patch) in &self.theme {
                if let Some(style) = field(&mut theme, name) {
                    *style = style.patch(*patch);
                }
            }
        }
        theme
    }

    /// Applies the key bindings. Call only outside text input.
    pub fn translate(&self, key: KeyEvent) -> KeyEvent {
        match self.keys.get(&normalize((key.code, key.modifiers))) {
            Some(&(code, modifiers)) => KeyEvent {
                code,
                modifiers,
                ..key
            },
            None => key,
        }
    }

    /// [`Config::translate`] for places where the user is typing: printable characters
    /// pass through, so only chords (ctrl/alt) and special keys can be rebound.
    pub fn translate_typing(&self, key: KeyEvent) -> KeyEvent {
        let typed = matches!(key.code, KeyCode::Char(_))
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if typed { key } else { self.translate(key) }
    }

    fn warn(&mut self, message: &str) {
        let lines: Vec<String> = message.lines().map(sanitize_control_chars).collect();
        self.warnings.push(lines.join("\n"));
    }

    fn read_theme(&mut self, value: &Value) {
        let Some(entries) = value.as_table() else {
            return self.warn("`theme` must be a table");
        };
        for (name, value) in entries {
            if field(&mut Theme::new(false), name).is_none() {
                self.warn(&format!("unknown entry `theme.{name}`"));
                continue;
            }
            let mut patch = Style::default();
            match value {
                Value::String(color) => patch.fg = self.color(name, color),
                Value::Table(parts) => {
                    for (part, value) in parts {
                        match (part.as_str(), value) {
                            ("fg", Value::String(c)) => patch.fg = self.color(name, c),
                            ("bg", Value::String(c)) => patch.bg = self.color(name, c),
                            ("bold", Value::Boolean(true)) => {
                                patch = patch.add_modifier(Modifier::BOLD);
                            }
                            ("bold", Value::Boolean(false)) => {
                                patch = patch.remove_modifier(Modifier::BOLD);
                            }
                            _ => self.warn(&format!("invalid entry `theme.{name}.{part}`")),
                        }
                    }
                }
                _ => self.warn(&format!("`theme.{name}` must be a color or a table")),
            }
            self.theme.push((name.clone(), patch));
        }
    }

    fn color(&mut self, name: &str, text: &str) -> Option<Color> {
        let color = text.parse().ok();
        if color.is_none() {
            self.warn(&format!("`theme.{name}`: unknown color `{text}`"));
        }
        color
    }

    fn read_keys(&mut self, section: &str, value: &Value) {
        let Some(entries) = value.as_table() else {
            return self.warn(&format!("`{section}` must be a table"));
        };
        for (from, to) in entries {
            let chords = parse_key(from).zip(to.as_str().and_then(parse_key));
            match chords {
                Some(((KeyCode::Char('c'), mods), _)) if mods.contains(KeyModifiers::CONTROL) => {
                    self.warn(&format!("`{section}`: ctrl+c cannot be remapped"));
                }
                Some((source, target)) => {
                    self.keys.insert(source, target);
                    let label = format!("{from}={}", to.as_str().unwrap_or_default());
                    self.labels.insert(source, sanitize_control_chars(&label));
                }
                None => self.warn(&format!("`{section}`: invalid binding for `{from}`")),
            }
        }
    }
}

fn config_path(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let dir = |name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    dir("RS_SUITE_CONFIG").or_else(|| {
        dir("XDG_CONFIG_HOME")
            .or_else(|| dir("HOME").map(|home| home.join(".config")))
            .map(|base| base.join("rs-suite/config.toml"))
    })
}

fn field<'a>(theme: &'a mut Theme, name: &str) -> Option<&'a mut Style> {
    Some(match name {
        "text" => &mut theme.text,
        "muted" => &mut theme.muted,
        "title" => &mut theme.title,
        "border" => &mut theme.border,
        "accent" => &mut theme.accent,
        "table_header" => &mut theme.table_header,
        "table_header_active" => &mut theme.table_header_active,
        "selected_row" => &mut theme.selected_row,
        "status_bar" => &mut theme.status_bar,
        "status_alert" => &mut theme.status_alert,
        "proc_running" => &mut theme.proc_running,
        "proc_zombie" => &mut theme.proc_zombie,
        "usage_low" => &mut theme.usage_low,
        "usage_mid" => &mut theme.usage_mid,
        "usage_high" => &mut theme.usage_high,
        "bar_highlight" => &mut theme.bar_highlight,
        _ => return None,
    })
}

/// Parses `down`, `G`, `ctrl+n`, `alt+enter`, `shift+tab`, `f5`, ...
fn parse_key(spec: &str) -> Option<Chord> {
    let mut name = spec;
    let mut mods = KeyModifiers::NONE;
    while let Some((head, tail)) = name.split_once('+') {
        // A lone or trailing "+" is the plus key itself.
        if head.is_empty() || tail.is_empty() {
            break;
        }
        mods |= match head.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return None,
        };
        name = tail;
    }
    let mut chars = name.chars();
    let code = match (chars.next()?, chars.next()) {
        (c, None) => KeyCode::Char(c),
        _ => match name.to_ascii_lowercase().as_str() {
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" | "pgup" => KeyCode::PageUp,
            "pagedown" | "pgdn" => KeyCode::PageDown,
            "enter" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "backtab" => KeyCode::BackTab,
            "backspace" => KeyCode::Backspace,
            "delete" | "del" => KeyCode::Delete,
            "insert" => KeyCode::Insert,
            "space" => KeyCode::Char(' '),
            other => match other.strip_prefix('f')?.parse() {
                Ok(n @ 1..=12) => KeyCode::F(n),
                _ => return None,
            },
        },
    };
    Some(normalize((code, mods)))
}

/// Makes a configured chord and the event a terminal sends for it compare equal.
fn normalize((mut code, mut mods): Chord) -> Chord {
    mods &= KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT;
    if code == KeyCode::Tab && mods.contains(KeyModifiers::SHIFT) {
        code = KeyCode::BackTab;
    }
    match code {
        KeyCode::Char(mut c) => {
            if mods.contains(KeyModifiers::SHIFT) {
                c = c.to_ascii_uppercase();
            }
            if mods.contains(KeyModifiers::CONTROL) {
                c = c.to_ascii_lowercase();
            }
            code = KeyCode::Char(c);
            mods.remove(KeyModifiers::SHIFT);
        }
        KeyCode::BackTab => mods.remove(KeyModifiers::SHIFT),
        _ => {}
    }
    (code, mods)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const NONE: KeyModifiers = KeyModifiers::NONE;

    #[test]
    fn theme_overrides_patch_defaults() {
        let config = Config::parse(
            "rsdu",
            r##"
            [theme]
            accent = "magenta"
            selected_row = { bg = "#102030", bold = true }
            title = { bold = false }
            "##,
        );
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        let theme = config.theme(false);
        assert_eq!(theme.accent, Style::default().fg(Color::Magenta));
        assert_eq!(theme.selected_row.fg, Some(Color::White));
        assert_eq!(theme.selected_row.bg, Some(Color::Rgb(16, 32, 48)));
        assert!(theme.selected_row.add_modifier.contains(Modifier::BOLD));
        assert!(!theme.title.add_modifier.contains(Modifier::BOLD));
        assert_eq!(theme.muted, Theme::new(false).muted);

        let plain = config.theme(true);
        assert_eq!(plain.accent, Theme::new(true).accent);
        assert_eq!(plain.selected_row, Theme::new(true).selected_row);
    }

    #[test]
    fn bad_entries_warn_and_keep_the_rest() {
        let config = Config::parse(
            "rsdu",
            r#"
            colour = 1
            [theme]
            nope = "red"
            text = "no-such-color"
            muted = 3
            border = { fg = "red", blink = true }
            [keys]
            "ctrl+c" = "down"
            "hyper+x" = "down"
            "x" = "sideways"
            "y" = 1
            "z" = "down"
            [rsdu]
            theme = {}
            [rsnet]
            anything = "ignored by rsdu"
            "#,
        );
        assert_eq!(config.warnings.len(), 10, "{:#?}", config.warnings);
        let theme = config.theme(false);
        assert_eq!(theme.text, Theme::new(false).text);
        assert_eq!(theme.border.fg, Some(Color::Red));
        let z = config.translate(key(KeyCode::Char('z'), NONE));
        assert_eq!(z.code, KeyCode::Down);
        let ctrl_c = key(KeyCode::Char('c'), CTRL);
        assert_eq!(config.translate(ctrl_c), ctrl_c);
    }

    #[test]
    fn invalid_toml_gives_defaults_and_one_warning() {
        let config = Config::parse("rsdu", "[theme\naccent = \"\x1b\"");
        assert_eq!(config.warnings.len(), 1);
        assert!(!config.warnings[0].contains('\x1b'));
        assert_eq!(config.theme(false).accent, Theme::new(false).accent);
    }

    #[test]
    fn tool_bindings_win_and_do_not_chain() {
        let text = r#"
            [keys]
            "ctrl+n" = "down"
            "j" = "k"
            "k" = "j"
            "shift+g" = "home"
            "shift+tab" = "up"
            "ctrl++" = "pgdn"
            [rsdu.keys]
            "ctrl+n" = "f5"
        "#;
        let other = Config::parse("rstop", text);
        let dir = Config::parse("rsdu", text);
        assert!(dir.warnings.is_empty(), "{:?}", dir.warnings);
        let ctrl_n = key(KeyCode::Char('n'), CTRL);
        assert_eq!(other.translate(ctrl_n).code, KeyCode::Down);
        assert_eq!(dir.translate(ctrl_n).code, KeyCode::F(5));
        assert_eq!(dir.translate(ctrl_n).modifiers, NONE);
        let code = |code, mods| dir.translate(key(code, mods)).code;
        assert_eq!(code(KeyCode::Char('j'), NONE), KeyCode::Char('k'));
        assert_eq!(code(KeyCode::Char('k'), NONE), KeyCode::Char('j'));
        // Terminals report shifted keys with SHIFT still set.
        let shift = KeyModifiers::SHIFT;
        assert_eq!(code(KeyCode::Char('G'), shift), KeyCode::Home);
        assert_eq!(code(KeyCode::BackTab, shift), KeyCode::Up);
        assert_eq!(code(KeyCode::Char('+'), CTRL), KeyCode::PageDown);
        assert_eq!(code(KeyCode::Char('g'), NONE), KeyCode::Char('g'));
    }

    #[test]
    fn typing_keeps_printable_characters() {
        let config = Config::parse("rsfind", "[keys]\nj = \"down\"\n\"ctrl+j\" = \"down\"\n");
        let j = key(KeyCode::Char('j'), NONE);
        assert_eq!(config.translate_typing(j), j);
        let ctrl_j = key(KeyCode::Char('j'), CTRL);
        assert_eq!(config.translate_typing(ctrl_j).code, KeyCode::Down);
    }

    #[test]
    fn config_path_precedence() {
        let path = |vars: &[(&str, &str)]| {
            config_path(|name| {
                let found = vars.iter().find(|(n, _)| *n == name);
                found.map(|(_, v)| OsString::from(v))
            })
        };
        let home = ("HOME", "/h");
        let xdg = ("XDG_CONFIG_HOME", "/x");
        assert_eq!(
            path(&[home, xdg, ("RS_SUITE_CONFIG", "/c.toml")]),
            Some("/c.toml".into())
        );
        assert_eq!(path(&[home, xdg]), Some("/x/rs-suite/config.toml".into()));
        assert_eq!(
            path(&[home, ("XDG_CONFIG_HOME", "")]),
            Some("/h/.config/rs-suite/config.toml".into())
        );
        assert_eq!(path(&[]), None);
    }

    #[test]
    fn rebinds_describes_the_effective_bindings() {
        assert_eq!(Config::default().rebinds(), "");
        let text = "[keys]\nx = \"q\"\n\"ctrl+n\" = \"down\"\n[rsdu.keys]\n\"ctrl+n\" = \"pgdn\"\n";
        assert_eq!(
            Config::parse("rsdu", text).rebinds(),
            " rebound: ctrl+n=pgdn, x=q "
        );
    }
}
