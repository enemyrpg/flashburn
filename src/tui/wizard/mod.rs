//! The full-screen setup wizard that opens when flashburn is run without a
//! subcommand.
//!
//! The wizard walks through a fixed list of steps ([`state::Screen`]). All of
//! its state lives in one [`WizardState`]; each screen is a render function from
//! that state to widgets plus an input handler, which keeps every screen
//! testable against ratatui's `TestBackend`.
//!
//! So far only the Source and Target steps exist. The wizard cannot start a
//! write yet.

use std::{path::PathBuf, pin::pin, sync::Arc, time::Duration};

use futures::{Stream, StreamExt as _, stream};
use ratatui::{Terminal, prelude::Backend};
use tokio::sync::mpsc;

use self::{state::WizardState, terminal::WizardTerminal};
use crate::{
    facade::FlashburnFacade,
    util::{device::WriteTarget, runtime::RemoteSpawn},
};

mod chrome;
mod settings;
mod source;
mod state;
mod target;
mod terminal;
#[cfg(test)]
mod tests;

/// How often the wizard wakes up without input, to pick up changes to the
/// list of disks.
const TICK_PERIOD: Duration = Duration::from_millis(250);

/// Something the wizard's event loop reacts to.
#[derive(Debug, Clone, PartialEq)]
pub enum WizardEvent {
    /// Nothing happened for [`TICK_PERIOD`]; time to refresh live data.
    Tick,
    /// Keyboard, mouse or resize input from the terminal.
    Term(crossterm::event::Event),
    /// Reading from the terminal failed.
    TermError(String),
}

/// Run the wizard on the real terminal until the user quits.
///
/// `image`, if given, is preselected as the source and the wizard opens on
/// the Target step.
#[tracing::instrument(skip_all)]
pub fn main(
    runtime: impl RemoteSpawn,
    facade: Arc<impl FlashburnFacade>,
    image: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut state = match image {
        Some(image) => WizardState::with_source(&image)?,
        None => WizardState::new(std::env::current_dir().unwrap_or_else(|_| "/".into())),
    };

    let disks = runtime
        .spawn(move || async move { facade.watch_disks() })
        .blocking_recv()?;

    // Aggregate terminal input and ticks on the async thread, and consume
    // them synchronously here.
    let (tx, mut rx) = mpsc::channel(128);
    let terminal_events = crossterm::event::EventStream::new();
    runtime.spawn(move || async move {
        let mut events = pin!(create_event_stream(terminal_events));
        while let Some(ev) = events.next().await {
            if tx.send(ev).await.is_err() {
                return;
            }
        }
    });

    let mut tui = WizardTerminal::enter()?;
    run_loop(
        tui.terminal(),
        &mut state,
        std::iter::from_fn(move || rx.blocking_recv()),
        || {
            let list = disks.borrow();
            (!list.loading()).then(|| list.disks().to_vec())
        },
    )?;

    Ok(())
}

/// Merge terminal input with a steady tick into one [`WizardEvent`] stream.
fn create_event_stream(
    terminal_events: impl Stream<Item = std::io::Result<crossterm::event::Event>>,
) -> impl Stream<Item = WizardEvent> {
    let terminal_events = terminal_events.map(|e| match e {
        Ok(e) => WizardEvent::Term(e),
        Err(e) => WizardEvent::TermError(e.to_string()),
    });

    let ticks = stream::unfold(tokio::time::interval(TICK_PERIOD), |mut i| async move {
        i.tick().await;
        Some((WizardEvent::Tick, i))
    });

    stream::select(terminal_events, ticks)
}

/// The wizard's event loop: apply each event to `state`, then redraw.
///
/// `poll_disks` is asked for the current list of disks before every draw and
/// returns [`None`] while the list is still loading. The loop ends when the
/// user quits, when `events` runs dry, or with an error if the terminal can
/// no longer be read or drawn to.
pub fn run_loop<B>(
    terminal: &mut Terminal<B>,
    state: &mut WizardState,
    events: impl IntoIterator<Item = WizardEvent>,
    mut poll_disks: impl FnMut() -> Option<Vec<WriteTarget>>,
) -> anyhow::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut refresh_and_draw = |state: &mut WizardState| -> anyhow::Result<()> {
        if let Some(disks) = poll_disks() {
            state.target.set_disks(disks);
        }
        terminal.draw(|frame| state.render(frame))?;
        Ok(())
    };

    refresh_and_draw(state)?;

    for event in events {
        match event {
            WizardEvent::Tick => (),
            WizardEvent::Term(event) => state.handle_event(event),
            WizardEvent::TermError(message) => {
                tracing::error!("Error getting terminal event: {message}");
                anyhow::bail!("Could not read from the terminal: {message}");
            }
        }

        if state.should_quit() {
            break;
        }
        refresh_and_draw(state)?;
    }

    Ok(())
}
