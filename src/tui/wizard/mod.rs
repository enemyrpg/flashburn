//! The full-screen wizard that opens when flashburn is run without a
//! subcommand.
//!
//! Everything is on one screen: a sidebar with a card per decision (image,
//! drive, options) and the Burn button, and a main panel showing the active
//! section. All of the wizard's state lives in one [`WizardState`]; each
//! section is a render function from that state to widgets plus an input
//! handler, which keeps it testable against ratatui's `TestBackend`. Anything
//! that touches the outside world (disks, hashing) goes through a
//! [`WizardBackend`]. Colours and attributes come from [`theme`].
//!
//! When the user confirms, the wizard starts the write through the same
//! start-or-escalate path as the `burn` subcommand and then shows its own
//! progress screen.

use std::{path::PathBuf, pin::pin, sync::Arc, time::Duration, time::Instant};

use futures::{Stream, StreamExt as _, stream};
use ratatui::{Terminal, prelude::Backend};
use tokio::sync::{mpsc, oneshot};

use self::{
    progress::{ProgressInfo, ProgressOutcome},
    state::{BurnPlan, Command, HashUpdate, WizardState},
    terminal::WizardTerminal,
};
use crate::{
    facade::{
        DiskList, FlashburnFacade, WVState,
        watch::Watch,
        workflow::{
            WorkflowState as _,
            hash::{HashWorkflow, HashingState},
        },
    },
    logging::LogPaths,
    tui::{hashing::start_hashing, simple_ui},
    util::{device::WriteTarget, runtime::RemoteSpawn},
};

mod chrome;
mod confirm;
mod progress;
mod settings;
mod sidebar;
mod source;
mod state;
mod target;
mod terminal;
#[cfg(test)]
mod tests;
mod theme;

/// How often the wizard wakes up without input, to pick up changes to the
/// list of disks and to the hash computation.
const TICK_PERIOD: Duration = Duration::from_millis(250);

/// Debug builds only: path of a plain file to offer as a target, so the whole
/// flow can be exercised without touching a real disk.
const DEV_FILE_TARGET_VAR: &str = "FLASHBURN_DEV_FILE_TARGET";

/// Debug builds only: if set, the wizard panics right after its first draw,
/// to check that a panic gives the terminal back.
const DEV_PANIC_VAR: &str = "FLASHBURN_DEV_PANIC";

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

/// The wizard's window on the rest of the program.
///
/// The event loop polls it before every draw. Tests substitute a scripted
/// implementation.
pub trait WizardBackend {
    /// The disks currently attached, or [`None`] while the first enumeration
    /// is still running.
    fn poll_disks(&mut self) -> Option<Vec<WriteTarget>>;

    /// Start computing a hash, replacing any computation already running.
    fn start_hash(&mut self, workflow: HashWorkflow);

    /// News about the running hash computation, if there is one. After
    /// reporting [`HashUpdate::Finished`] the computation is forgotten.
    fn poll_hash(&mut self) -> Option<HashUpdate>;

    /// Forget the running hash computation.
    fn cancel_hash(&mut self);
}

/// Why the wizard's event loop ended.
#[derive(Debug, PartialEq, Eq)]
pub enum LoopExit {
    /// The user quit, or input ran dry.
    Quit,
    /// The user pressed Burn; writing should start with this plan.
    Burn(BurnPlan),
}

/// [`WizardBackend`] backed by the facade.
struct FacadeBackend<'a, R, F> {
    runtime: &'a R,
    facade: Arc<F>,
    disks: Watch<DiskList>,
    /// The running hash computation, or the error that kept it from starting.
    hash: Option<Result<Watch<HashingState>, String>>,
}

impl<R: RemoteSpawn, F: FlashburnFacade> WizardBackend for FacadeBackend<'_, R, F> {
    fn poll_disks(&mut self) -> Option<Vec<WriteTarget>> {
        let list = self.disks.borrow();
        (!list.loading()).then(|| list.disks().to_vec())
    }

    fn start_hash(&mut self, workflow: HashWorkflow) {
        self.hash = Some(
            start_hashing(self.runtime, self.facade.clone(), workflow).map_err(|e| e.to_string()),
        );
    }

    fn poll_hash(&mut self) -> Option<HashUpdate> {
        let update = match self.hash.as_ref()? {
            Err(message) => HashUpdate::Finished(Err(message.clone())),
            Ok(watch) => {
                let state = watch.borrow();
                match state.result() {
                    Some(result) => HashUpdate::Finished(
                        result
                            .as_ref()
                            .map(|digest| digest.to_vec())
                            .map_err(|e| e.to_string()),
                    ),
                    None => HashUpdate::Progress {
                        done: state.read_bytes_history().last_datapoint().1,
                        total: state.file_size_bytes(),
                    },
                }
            }
        };
        if matches!(update, HashUpdate::Finished(_)) {
            self.hash = None;
        }
        Some(update)
    }

    fn cancel_hash(&mut self) {
        // The hashing threads cannot be interrupted; they run to the end of
        // the file in the background and their result is dropped.
        self.hash = None;
    }
}

/// Run the wizard on the real terminal until the user quits or a write they
/// started has finished.
///
/// `image`, if given, is preselected as the source and the wizard opens on
/// the Target step.
#[tracing::instrument(skip_all)]
pub fn main(
    runtime: impl RemoteSpawn,
    facade: Arc<impl FlashburnFacade>,
    log_paths: Arc<LogPaths>,
    image: Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut state = match image {
        Some(image) => WizardState::with_source(&image)?,
        None => WizardState::new(std::env::current_dir().unwrap_or_else(|_| "/".into())),
    };
    state.target.set_pinned_targets(dev_file_targets());

    let disks = {
        let facade = facade.clone();
        runtime
            .spawn(move || async move { facade.watch_disks() })
            .blocking_recv()?
    };
    let mut backend = FacadeBackend {
        runtime: &runtime,
        facade: facade.clone(),
        disks,
        hash: None,
    };

    loop {
        let plan = {
            let (mut events, events_stopped) = spawn_event_task(&runtime);
            let mut tui = WizardTerminal::enter(true)?;
            if cfg!(debug_assertions) && std::env::var_os(DEV_PANIC_VAR).is_some() {
                tui.terminal().draw(|frame| state.render(frame))?;
                panic!("{DEV_PANIC_VAR} is set");
            }
            let exit = run_loop(
                tui.terminal(),
                &mut state,
                std::iter::from_fn(|| events.blocking_recv()),
                &mut backend,
            );

            // Give the terminal back and stop reading from it before anything
            // else (a sudo prompt, the progress view) wants its input.
            drop(tui);
            drop(events);
            events_stopped.blocking_recv().ok();

            match exit? {
                LoopExit::Quit => return Ok(()),
                LoopExit::Burn(plan) => plan,
            }
        };

        // Same path as the `burn` subcommand from here on. This runs on the
        // normal screen because escalating may prompt for a password.
        tracing::info!(?plan, "wizard confirmed, starting write");
        let child_state = match simple_ui::try_start_write_or_escalate(
            facade.clone(),
            &runtime,
            &plan.workflow,
            plan.root,
            true,
        ) {
            Ok(child_state) => child_state,
            Err(e) => {
                tracing::warn!("could not start writing: {e}");
                state.report_start_failure(e.to_string());
                continue;
            }
        };

        // Mouse capture stays off from here on: the progress screen has
        // nothing to click, and the user may want to select text.
        let (mut events, events_stopped) = spawn_event_task(&runtime);
        let mut tui = WizardTerminal::enter(false)?;
        let result = progress_loop(
            tui.terminal(),
            &mut state,
            std::iter::from_fn(|| events.blocking_recv()),
            &child_state,
            ProgressInfo {
                hash_verified: plan.hash_verified,
                log_path: log_paths.main(),
            },
        );
        drop(tui);
        drop(events);
        events_stopped.blocking_recv().ok();
        return result;
    }
}

/// Show the progress of a running write until the user quits.
fn progress_loop<B>(
    terminal: &mut Terminal<B>,
    state: &mut WizardState,
    events: impl IntoIterator<Item = WizardEvent>,
    child: &Watch<WVState>,
    info: ProgressInfo,
) -> anyhow::Result<()>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut draw = |state: &mut WizardState| -> anyhow::Result<()> {
        let child = child.borrow();
        terminal.draw(|frame| state.render_progress(frame, &child, Instant::now(), info))?;
        Ok(())
    };

    draw(state)?;
    for event in events {
        match event {
            WizardEvent::Tick | WizardEvent::Term(crossterm::event::Event::Resize(..)) => (),
            WizardEvent::Term(crossterm::event::Event::Key(key)) => {
                let outcome = state.handle_progress_key(key, &child.borrow());
                if outcome == ProgressOutcome::Quit {
                    break;
                }
            }
            WizardEvent::Term(_) => continue,
            WizardEvent::TermError(message) => {
                tracing::error!("Error getting terminal event: {message}");
                anyhow::bail!("Could not read from the terminal: {message}");
            }
        }
        draw(state)?;
    }
    Ok(())
}

/// In debug builds, the plain file named by [`DEV_FILE_TARGET_VAR`] as an
/// extra target. Always empty in release builds.
fn dev_file_targets() -> Vec<WriteTarget> {
    if !cfg!(debug_assertions) {
        return Vec::new();
    }
    std::env::var_os(DEV_FILE_TARGET_VAR)
        .map(PathBuf::from)
        // Never let this point the wizard at a device node.
        .filter(|path| path.is_file())
        .and_then(|path| WriteTarget::try_from(path.as_path()).ok())
        .into_iter()
        .collect()
}

/// Start forwarding terminal input and ticks from the async thread.
///
/// Dropping the returned receiver stops the task; the second receiver
/// resolves once the task has let go of the terminal's input.
fn spawn_event_task(
    runtime: &impl RemoteSpawn,
) -> (mpsc::Receiver<WizardEvent>, oneshot::Receiver<()>) {
    let (tx, rx) = mpsc::channel(128);
    let stopped = runtime.spawn(move || async move {
        let mut events = pin!(create_event_stream(crossterm::event::EventStream::new()));
        loop {
            tokio::select! {
                _ = tx.closed() => break,
                event = events.next() => {
                    let Some(event) = event else { break };
                    if tx.send(event).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    (rx, stopped)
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

/// The wizard's event loop: apply each event to `state`, carry out what the
/// state asks of the `backend`, feed the backend's news back in, and redraw.
///
/// Ends when the user quits or presses Burn, when `events` runs dry, or with
/// an error if the terminal can no longer be read or drawn to.
pub fn run_loop<B>(
    terminal: &mut Terminal<B>,
    state: &mut WizardState,
    events: impl IntoIterator<Item = WizardEvent>,
    backend: &mut impl WizardBackend,
) -> anyhow::Result<LoopExit>
where
    B: Backend,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let mut sync_and_draw = |state: &mut WizardState| -> anyhow::Result<()> {
        for command in state.take_commands() {
            match command {
                Command::StartHash(workflow) => backend.start_hash(workflow),
                Command::CancelHash => backend.cancel_hash(),
            }
        }
        if let Some(disks) = backend.poll_disks() {
            state.set_disks(disks);
        }
        if let Some(update) = backend.poll_hash() {
            state.handle_hash_update(update);
        }
        terminal.draw(|frame| state.render(frame))?;
        Ok(())
    };

    sync_and_draw(state)?;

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
        if let Some(plan) = state.take_burn() {
            return Ok(LoopExit::Burn(plan));
        }
        sync_and_draw(state)?;
    }

    Ok(LoopExit::Quit)
}
