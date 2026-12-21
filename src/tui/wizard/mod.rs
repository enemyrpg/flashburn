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

use std::{
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    time::{Duration, Instant},
};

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
        DiskList, EscalationMethod, FlashburnFacade, OrchestratorExt as _, WVState,
        WriteVerifyWorkflowError,
        askpass::{AskpassReply, AskpassRequest, AskpassServer},
        watch::Watch,
        workflow::{
            WorkflowState as _,
            hash::{HashWorkflow, HashingState},
        },
    },
    herder_api::{error::DiskError, write_verify::WVError},
    logging::LogPaths,
    tui::{cli::UseSudo, hashing::start_hashing, simple_ui::facade_ext::FacadeExt as _},
    util::{device::WriteTarget, runtime::RemoteSpawn},
};

mod chrome;
mod confirm;
mod escalate;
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

/// The wizard's hold on the terminal: the screen and the task that forwards
/// its input. It can be let go of for a while and taken back.
struct Session<'r, R: RemoteSpawn> {
    runtime: &'r R,
    live: Option<Live>,
}

/// The parts of a [`Session`] that exist while it holds the terminal.
struct Live {
    tui: WizardTerminal,
    events: mpsc::Receiver<WizardEvent>,
    events_stopped: oneshot::Receiver<()>,
}

impl<'r, R: RemoteSpawn> Session<'r, R> {
    /// Take over the terminal, with mouse capture on.
    fn start(runtime: &'r R) -> std::io::Result<Self> {
        let mut session = Self {
            runtime,
            live: None,
        };
        session.resume()?;
        Ok(session)
    }

    /// Take the terminal (back).
    fn resume(&mut self) -> std::io::Result<()> {
        if self.live.is_none() {
            let (events, events_stopped) = spawn_event_task(self.runtime);
            self.live = Some(Live {
                tui: WizardTerminal::enter(true)?,
                events,
                events_stopped,
            });
        }
        Ok(())
    }

    /// Give the terminal back and stop reading from it, so that another
    /// program can prompt on it.
    fn suspend(&mut self) {
        if let Some(live) = self.live.take() {
            drop(live.tui);
            drop(live.events);
            live.events_stopped.blocking_recv().ok();
        }
    }

    fn live(&mut self) -> &mut Live {
        self.live.as_mut().expect("the session holds the terminal")
    }
}

impl<R: RemoteSpawn> Drop for Session<'_, R> {
    fn drop(&mut self) {
        self.suspend();
    }
}

/// Run the wizard on the real terminal until the user quits or a write they
/// started has finished.
///
/// `image`, if given, is preselected as the source and the wizard opens on
/// the Drive section. `state_dir` is this run's private directory.
#[tracing::instrument(skip_all)]
pub fn main(
    runtime: impl RemoteSpawn,
    facade: Arc<impl FlashburnFacade>,
    log_paths: Arc<LogPaths>,
    state_dir: PathBuf,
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

    let mut session = Session::start(&runtime)?;
    if cfg!(debug_assertions) && std::env::var_os(DEV_PANIC_VAR).is_some() {
        session
            .live()
            .tui
            .terminal()
            .draw(|frame| state.render(frame))?;
        panic!("{DEV_PANIC_VAR} is set");
    }

    loop {
        let live = session.live();
        let exit = run_loop(
            live.tui.terminal(),
            &mut state,
            std::iter::from_fn(|| live.events.blocking_recv()),
            &mut backend,
        )?;
        let plan = match exit {
            LoopExit::Quit => return Ok(()),
            LoopExit::Burn(plan) => plan,
        };

        tracing::info!(?plan, "wizard confirmed, starting write");
        let child_state = match start_writing(
            &runtime,
            &facade,
            &state_dir,
            &mut state,
            &mut session,
            &plan,
        )? {
            Start::Running(child_state) => child_state,
            Start::NotStarted => continue,
            Start::Quit => return Ok(()),
        };

        // The same screen carries on into the progress. Mouse capture goes
        // off: there is nothing to click, and the user may want to select
        // text.
        let live = session.live();
        live.tui.set_mouse(false)?;
        return progress_loop(
            live.tui.terminal(),
            &mut state,
            std::iter::from_fn(|| live.events.blocking_recv()),
            &child_state,
            ProgressInfo {
                hash_verified: plan.hash_verified,
                log_path: log_paths.main(),
            },
        );
    }
}

/// How an attempt to start writing ended.
enum Start {
    /// The write is running.
    Running(Watch<WVState>),
    /// Nothing was started; the wizard says why and carries on.
    NotStarted,
    /// The user asked to quit while root was being obtained.
    Quit,
}

/// Whether starting the write failed because we may not write to the target.
fn is_permission_denied(error: &WriteVerifyWorkflowError) -> bool {
    matches!(
        error,
        WriteVerifyWorkflowError::Worker(WVError::OutputFile(e))
            if e.kind() == Some(&DiskError::PermissionDenied)
    )
}

/// Start the confirmed write, becoming root first if that is needed and
/// allowed.
///
/// With `sudo` this never leaves the wizard's screen: if a password is
/// needed it is asked for in a pop-up. Other tools can only prompt on the
/// terminal itself, so for them the screen is handed over for a moment.
fn start_writing<R: RemoteSpawn, F: FlashburnFacade>(
    runtime: &R,
    facade: &Arc<F>,
    state_dir: &Path,
    state: &mut WizardState,
    session: &mut Session<'_, R>,
    plan: &BurnPlan,
) -> anyhow::Result<Start> {
    let error = match facade
        .clone()
        .start_write_verify_blocking(runtime, plan.workflow.clone())
    {
        Ok(child_state) => return Ok(Start::Running(child_state)),
        Err(error) => error,
    };
    if !is_permission_denied(&error) {
        tracing::warn!("could not start writing: {error}");
        state.report_start_failure(error.to_string());
        return Ok(Start::NotStarted);
    }

    let device = plan.workflow.target.devnode.to_string_lossy().into_owned();
    if plan.root == UseSudo::Never {
        state.report_start_failure(format!(
            "Run as root is set to never, and you may not write to {device}"
        ));
        return Ok(Start::NotStarted);
    }

    match EscalationMethod::detect() {
        Err(error) => {
            state.report_start_failure(format!("you may not write to {device}. {error}"));
            Ok(Start::NotStarted)
        }
        Ok(EscalationMethod::Sudo) => {
            escalate_in_place(runtime, facade, state_dir, state, session, plan, device)
        }
        Ok(method) => escalate_on_terminal(
            runtime,
            facade,
            state,
            session,
            plan,
            device,
            method,
            HandOver::TerminalOnly,
        ),
    }
}

/// Forget a half-made escalation, so that the next attempt starts afresh.
fn drop_escalation<R: RemoteSpawn, F: FlashburnFacade>(runtime: &R, facade: &Arc<F>) {
    let facade = facade.clone();
    runtime
        .spawn(move || async move { facade.drop_escalation().await })
        .blocking_recv()
        .ok();
}

/// Become root with `sudo` and start the write, without leaving the screen.
///
/// `sudo -A` is pointed at flashburn's own askpass helper. If `sudo` needs a
/// password, the helper's request shows up here and the pop-up asks for it;
/// if it does not (passwordless sudo, or a recent authentication), no
/// request ever comes and the write simply starts.
fn escalate_in_place<R: RemoteSpawn, F: FlashburnFacade>(
    runtime: &R,
    facade: &Arc<F>,
    state_dir: &Path,
    state: &mut WizardState,
    session: &mut Session<'_, R>,
    plan: &BurnPlan,
    device: String,
) -> anyhow::Result<Start> {
    let server = process_path::get_executable_path()
        .ok_or_else(|| std::io::Error::other("cannot find flashburn's own executable"))
        .and_then(|exe| AskpassServer::start(state_dir, &exe));
    let server = match server {
        Ok(server) => server,
        Err(error) => {
            tracing::warn!("cannot set up the askpass helper: {error}");
            return escalate_on_terminal(
                runtime,
                facade,
                state,
                session,
                plan,
                device,
                EscalationMethod::Sudo,
                HandOver::PopUpUnavailable,
            );
        }
    };

    let mut result = {
        let facade = facade.clone();
        let workflow = plan.workflow.clone();
        let helper = server.helper_path().to_owned();
        runtime.spawn(move || async move {
            facade
                .escalate_with_askpass(helper)
                .await
                .map_err(|e| e.to_string())?;
            facade
                .start_workflow_checked(workflow)
                .await
                .map_err(|(_, e)| e.to_string())
        })
    };

    /// How waiting for `sudo` ended.
    enum Waited {
        Running(Watch<WVState>),
        Failed(String),
        Quit,
    }

    let fallback_device = device.clone();
    state.begin_escalation(device);
    // The request `sudo` is waiting on, and whether the user has given up.
    let mut pending: Option<AskpassRequest> = None;
    let mut cancelled = false;
    // Whether sudo ever asked the helper for a password.
    let mut asked = false;
    let live = session.live();

    let waited = loop {
        live.tui.terminal().draw(|frame| state.render(frame))?;

        match live.events.blocking_recv() {
            None => break Waited::Quit,
            Some(WizardEvent::Tick) => state.tick(),
            Some(WizardEvent::Term(event)) => state.handle_event(event),
            Some(WizardEvent::TermError(message)) => {
                anyhow::bail!("Could not read from the terminal: {message}")
            }
        }

        for command in state.take_commands() {
            match command {
                Command::SubmitPassword(password) => {
                    if let Some(request) = pending.take() {
                        request.answer(AskpassReply::Password(password));
                    }
                }
                Command::CancelPassword => {
                    cancelled = true;
                    if let Some(request) = pending.take() {
                        request.answer(AskpassReply::Cancel);
                    }
                }
                Command::StartHash(_) | Command::CancelHash => (),
            }
        }
        if state.should_quit() {
            // Quitting while sudo waits for a password is a cancel. If sudo
            // is already at work it cannot be called back, so wait and see:
            // any further request is declined, and if the write did start,
            // the progress screen is where it can be stopped knowingly.
            cancelled = true;
            if let Some(request) = pending.take() {
                request.answer(AskpassReply::Cancel);
            }
        }

        if pending.is_none()
            && let Some(request) = server.try_request()
        {
            if cancelled {
                request.answer(AskpassReply::Cancel);
            } else {
                tracing::debug!("sudo asks for a password");
                asked = true;
                pending = Some(request);
                state.password_requested();
            }
        }

        match result.try_recv() {
            Ok(Ok(child_state)) => break Waited::Running(child_state),
            Ok(Err(message)) => break Waited::Failed(message),
            Err(oneshot::error::TryRecvError::Empty) => (),
            Err(oneshot::error::TryRecvError::Closed) => {
                break Waited::Failed("the background task stopped".into());
            }
        }
    };

    // Dropping an unanswered request tells sudo that no password is coming.
    drop(pending);
    let attempts = state.end_escalation();
    drop(server);

    Ok(match waited {
        Waited::Running(child_state) => Start::Running(child_state),
        Waited::Failed(_) if state.should_quit() => {
            drop_escalation(runtime, facade);
            Start::Quit
        }
        Waited::Failed(message) => {
            tracing::warn!(
                attempts,
                cancelled,
                "sudo did not start the writer: {message}"
            );
            drop_escalation(runtime, facade);
            match after_sudo_failure(cancelled, asked, attempts) {
                AfterFailure::Cancelled => {
                    state.set_notice("Cancelled. Nothing was written.");
                    Start::NotStarted
                }
                AfterFailure::WrongPassword => {
                    state.report_start_failure("sudo did not accept the password".into());
                    Start::NotStarted
                }
                AfterFailure::Unanswered => {
                    state.report_start_failure(format!("sudo gave up ({message})"));
                    Start::NotStarted
                }
                // sudo failed without ever asking the helper: most likely it
                // cannot use one here. Let it ask on the terminal instead.
                AfterFailure::FallBack => {
                    return escalate_on_terminal(
                        runtime,
                        facade,
                        state,
                        session,
                        plan,
                        fallback_device,
                        EscalationMethod::Sudo,
                        HandOver::PopUpUnavailable,
                    );
                }
            }
        }
        Waited::Quit => {
            drop_escalation(runtime, facade);
            Start::Quit
        }
    })
}

/// What to do after `sudo -A` failed to start the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterFailure {
    /// The user cancelled; say so and carry on.
    Cancelled,
    /// At least one password was handed over and sudo still gave up.
    WrongPassword,
    /// sudo asked, and gave up without getting an answer.
    Unanswered,
    /// sudo never asked the helper at all, so the helper is probably of no
    /// use to it: let it prompt on the terminal instead.
    FallBack,
}

/// Decide what a failure of `sudo -A` means.
///
/// `cancelled` says whether the user gave up, `asked` whether sudo ever
/// asked the helper for a password, and `attempts` how many passwords it was
/// given. Only a failure that has nothing to do with the user's answers
/// leads to the terminal prompt: a wrong password or a cancel never does.
fn after_sudo_failure(cancelled: bool, asked: bool, attempts: u32) -> AfterFailure {
    if cancelled {
        AfterFailure::Cancelled
    } else if attempts > 0 {
        AfterFailure::WrongPassword
    } else if asked {
        AfterFailure::Unanswered
    } else {
        AfterFailure::FallBack
    }
}

/// Why the wizard hands the terminal over for a password prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandOver {
    /// The tool has no way of asking other than on the terminal.
    TerminalOnly,
    /// sudo could not use the wizard's own password pop-up.
    PopUpUnavailable,
}

/// Become root with a tool that can only prompt on the terminal (doas, su,
/// run0), then start the write.
///
/// The wizard lets go of the screen for the prompt and takes it back
/// afterwards. The "Erase this drive?" confirmation was the consent, so the
/// user is not asked again whether to escalate.
#[allow(clippy::too_many_arguments)]
fn escalate_on_terminal<R: RemoteSpawn, F: FlashburnFacade>(
    runtime: &R,
    facade: &Arc<F>,
    state: &mut WizardState,
    session: &mut Session<'_, R>,
    plan: &BurnPlan,
    device: String,
    method: EscalationMethod,
    why: HandOver,
) -> anyhow::Result<Start> {
    session.suspend();
    match why {
        HandOver::TerminalOnly => eprintln!(
            "flashburn left its screen because {method} can only ask for your password here.\n\
             It needs root to write to {device}. The screen comes back afterwards.\n"
        ),
        HandOver::PopUpUnavailable => eprintln!(
            "flashburn left its screen because {method} could not use its password pop-up.\n\
             {method} will ask here instead. It needs root to write to {device}. The screen \
             comes back afterwards.\n"
        ),
    }

    let result = facade
        .clone()
        .escalate_blocking(runtime, Some(method))
        .map_err(|e| e.to_string())
        .and_then(|()| {
            facade
                .clone()
                .start_write_verify_blocking(runtime, plan.workflow.clone())
                .map_err(|e| e.to_string())
        });

    session.resume()?;
    Ok(match result {
        Ok(child_state) => Start::Running(child_state),
        Err(message) => {
            tracing::warn!("{method} did not start the writer: {message}");
            drop_escalation(runtime, facade);
            state.report_start_failure(format!("{method} did not give root access ({message})"));
            Start::NotStarted
        }
    })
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
                // Only issued while root is being obtained, which has its
                // own loop.
                Command::SubmitPassword(_) | Command::CancelPassword => (),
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

#[cfg(test)]
mod fallback_tests {
    use super::{AfterFailure, after_sudo_failure};

    #[test]
    fn only_a_sudo_that_never_asked_falls_back_to_the_terminal() {
        // sudo failed before asking for anything: it cannot use the helper.
        assert_eq!(after_sudo_failure(false, false, 0), AfterFailure::FallBack);

        // A wrong password is the user's to fix, not a reason to prompt
        // somewhere else.
        assert_eq!(
            after_sudo_failure(false, true, 1),
            AfterFailure::WrongPassword
        );
        assert_eq!(
            after_sudo_failure(false, true, 3),
            AfterFailure::WrongPassword
        );

        // Neither is a cancel, whenever it happened.
        for asked in [false, true] {
            for attempts in [0, 1, 3] {
                assert_eq!(
                    after_sudo_failure(true, asked, attempts),
                    AfterFailure::Cancelled
                );
            }
        }

        // sudo asked and then gave up on its own.
        assert_eq!(after_sudo_failure(false, true, 0), AfterFailure::Unanswered);
    }
}
