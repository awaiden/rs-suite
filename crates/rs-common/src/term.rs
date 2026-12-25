//! The one place that puts the terminal into TUI mode and takes it out again.

use std::fs::OpenOptions;
use std::io::{self, IsTerminal, Stdout, Write};
use std::ops::{Deref, DerefMut};
use std::panic;
use std::sync::Once;
use std::sync::atomic::{AtomicU8, Ordering};

use crossterm::cursor::{Hide, Show};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

// Which writer the panic hook must restore, if any.
const OFF: u8 = 0;
const STDOUT: u8 = 1;
const TTY: u8 = 2;
static ACTIVE: AtomicU8 = AtomicU8::new(OFF);

/// Raw mode plus alternate screen; dropping it (or panicking) restores the terminal.
///
/// Dereferences to the ratatui [`Terminal`]. Only one guard may be alive at a time.
pub struct TerminalGuard<W: Write = Stdout> {
    terminal: Terminal<CrosstermBackend<W>>,
}

/// Enters the TUI, drawing on stdout.
pub fn enter() -> io::Result<TerminalGuard> {
    enter_on(io::stdout, STDOUT)
}

/// Enters the TUI, drawing on stdout, or on `/dev/tty` (else stderr) when stdout is
/// redirected, so the tool can still print its result into a pipe.
pub fn enter_tty() -> io::Result<TerminalGuard<Box<dyn Write>>> {
    enter_on(tty_writer, TTY)
}

impl<W: Write> TerminalGuard<W> {
    /// Restores the terminal now, reporting errors that `Drop` would swallow.
    pub fn restore(&mut self) -> io::Result<()> {
        if ACTIVE.swap(OFF, Ordering::SeqCst) == OFF {
            return Ok(());
        }
        let left = leave(self.terminal.backend_mut());
        left.and(self.terminal.show_cursor())
    }
}

impl<W: Write> Deref for TerminalGuard<W> {
    type Target = Terminal<CrosstermBackend<W>>;

    fn deref(&self) -> &Self::Target {
        &self.terminal
    }
}

impl<W: Write> DerefMut for TerminalGuard<W> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.terminal
    }
}

impl<W: Write> Drop for TerminalGuard<W> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn enter_on<W: Write>(open: fn() -> W, kind: u8) -> io::Result<TerminalGuard<W>> {
    install_panic_hook();
    enable_raw_mode()?;
    ACTIVE.store(kind, Ordering::SeqCst);
    let mut writer = open();
    let terminal = execute!(writer, EnterAlternateScreen, Hide)
        .and_then(|()| Terminal::new(CrosstermBackend::new(writer)));
    match terminal {
        Ok(terminal) => Ok(TerminalGuard { terminal }),
        Err(err) => {
            ACTIVE.store(OFF, Ordering::SeqCst);
            let _ = leave(&mut open());
            Err(err)
        }
    }
}

fn tty_writer() -> Box<dyn Write> {
    if io::stdout().is_terminal() {
        return Box::new(io::stdout());
    }
    match OpenOptions::new().read(true).write(true).open("/dev/tty") {
        Ok(tty) => Box::new(tty),
        Err(_) => Box::new(io::stderr()),
    }
}

/// Undoes `enter_on`, attempting every step even if one fails.
fn leave<W: Write>(writer: &mut W) -> io::Result<()> {
    let raw = disable_raw_mode();
    let screen = execute!(writer, LeaveAlternateScreen, Show);
    raw.and(screen)
}

fn install_panic_hook() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            // Restore before the previous hook prints, so the message stays visible.
            let _ = match ACTIVE.swap(OFF, Ordering::SeqCst) {
                STDOUT => leave(&mut io::stdout()),
                TTY => leave(&mut tty_writer()),
                _ => Ok(()),
            };
            previous(info);
        }));
    });
}
