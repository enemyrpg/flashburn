//! Terminal setup and teardown for the wizard.

use std::{
    io::{Stdout, Write as _},
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
};

use crossterm::{
    cursor::Show,
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{
        Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
        enable_raw_mode,
    },
};
use ratatui::{Terminal, backend::CrosstermBackend};

/// Whether the terminal is currently in the wizard's mode (raw, alternate
/// screen, mouse capture) and so needs restoring.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Ensures the panic hook is only wrapped once per process.
static PANIC_HOOK: Once = Once::new();

/// The terminal while the wizard owns it.
///
/// Creating one switches to raw mode and the alternate screen and, if asked,
/// turns on mouse capture. Dropping it undoes all of that. The same teardown also runs
/// if the program panics, because the program's panic handler aborts without
/// unwinding and would otherwise leave the terminal unusable.
pub struct WizardTerminal {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl WizardTerminal {
    /// Take over the terminal. `mouse` says whether to capture the mouse.
    pub fn enter(mouse: bool) -> std::io::Result<Self> {
        install_panic_hook();

        ACTIVE.store(true, Ordering::SeqCst);
        let result = (|| {
            enable_raw_mode()?;
            let mut stdout = std::io::stdout();
            // Clear explicitly rather than rely on the alternate screen
            // starting out blank. (`Terminal::clear` is avoided because it
            // asks the terminal for the cursor position, which not every
            // terminal answers.)
            execute!(stdout, EnterAlternateScreen, Clear(ClearType::All))?;
            if mouse {
                execute!(stdout, EnableMouseCapture)?;
            }
            Terminal::new(CrosstermBackend::new(stdout))
        })();

        match result {
            Ok(terminal) => Ok(Self { terminal }),
            Err(e) => {
                restore();
                Err(e)
            }
        }
    }

    /// Turn mouse capture on or off.
    pub fn set_mouse(&mut self, capture: bool) -> std::io::Result<()> {
        let mut stdout = std::io::stdout();
        if capture {
            execute!(stdout, EnableMouseCapture)
        } else {
            execute!(stdout, DisableMouseCapture)
        }
    }

    /// The ratatui terminal to draw on.
    pub fn terminal(&mut self) -> &mut Terminal<CrosstermBackend<Stdout>> {
        &mut self.terminal
    }
}

impl Drop for WizardTerminal {
    fn drop(&mut self) {
        restore();
    }
}

/// Give the terminal back in the state we found it. Does nothing if the
/// wizard does not own the terminal, so it is safe to call more than once.
fn restore() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    // Best effort: keep going even if one step fails, so that as much as
    // possible is restored.
    let mut stdout = std::io::stdout();
    execute!(stdout, DisableMouseCapture, LeaveAlternateScreen, Show).ok();
    disable_raw_mode().ok();
    stdout.flush().ok();
}

/// Make panics restore the terminal before the existing panic handler runs.
fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            previous(info);
        }));
    });
}
