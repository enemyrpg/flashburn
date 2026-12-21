use std::{path::PathBuf, sync::Arc};

use clap::{CommandFactory as _, Parser};
use is_terminal::IsTerminal as _;
use tracing::debug;

use crate::{
    facade::{FlashburnFacade, make_real_facade},
    logging::{ErrorContext, crash_and_burn},
    util::runtime::{AsyncRuntime, RemoteSpawn as _},
};

mod benchmarking;
mod codec;
mod facade;
mod herder_api;
mod herder_daemon;
mod logging;
mod native;
mod tui;
mod util;

/// A lightweight, user-friendly disk imaging tool
#[derive(clap::Parser, Debug)]
#[command(author, version, about, long_about = None, flatten_help = true)]
#[command(propagate_version = true)]
#[command(args_conflicts_with_subcommands = true)]
#[command(
    after_help = "Run flashburn without a subcommand to open the interactive wizard.\nUse \
                  `flashburn burn` for prompts and scripting."
)]
pub struct Args {
    /// Image to preselect in the interactive wizard.
    ///
    /// Running flashburn without a subcommand opens a full-screen wizard that
    /// walks you through picking an image, a target disk and the settings
    /// before burning.
    #[arg(value_parser = tui::cli::parse_image_path)]
    pub image: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
pub enum Command {
    Burn(tui::BurnArgs),

    #[command(hide = true)]
    Bench(benchmarking::BenchArgs),

    /// INTERNAL ONLY!
    ///
    /// This is a backend entrypoint that is used in implementing automatic root
    /// escalation. There are ZERO stability guarantees. Do NOT rely on this
    /// interface for anything.
    #[command(name = "_herder", hide = true)]
    HerderDaemon(HerderDaemonArgs),

    /// INTERNAL ONLY!
    ///
    /// The program `sudo -A` runs to get a password: it asks the flashburn
    /// process that started `sudo`, over a private socket, and prints the
    /// answer. Do NOT rely on this interface for anything.
    #[command(name = "_askpass", hide = true)]
    Askpass(AskpassArgs),
}

#[derive(clap::Parser, Debug)]
pub struct AskpassArgs {
    /// The socket the parent flashburn process listens on.
    #[arg(long)]
    socket: PathBuf,

    /// The prompt `sudo` wants shown.
    prompt: Vec<String>,
}

#[derive(clap::Parser, Debug)]
pub struct HerderDaemonArgs {
    log_file: String,
}

fn main() {
    let args: Args = match std::env::var("_FLASHBURN_CONFIGURE_CLAP_FOR_README") {
        Ok(var) if var == "1" => parse_args_for_readme_generation(),
        _ => Args::parse(),
    };

    match args.command {
        None => run_wizard(args.image),
        Some(Command::Burn(burn_args)) => {
            let fe = init_frontend();
            let result = tui::main(fe.runtime, fe.facade, fe.log_paths, burn_args);
            remove_state_dir_if_empty(&fe.state_dir);
            if let Err(e) = result {
                handle_toplevel_error(&fe.error_context, e);
            }
        }
        Some(Command::HerderDaemon(args)) => {
            logging::init_logging_child(args.log_file);
            herder_daemon::main();
        }
        Some(Command::Bench(args)) => crate::benchmarking::main(args),
        // No logging here: this mode handles a password.
        Some(Command::Askpass(args)) => std::process::exit(facade::askpass::helper_main(
            &args.socket,
            &args.prompt.join(" "),
        )),
    }
}

/// Open the interactive wizard, optionally with `image` already chosen as the
/// source.
///
/// The wizard needs a terminal to draw on, so when stdin is not one this
/// prints a pointer to the scriptable `burn` subcommand and exits non-zero.
fn run_wizard(image: Option<PathBuf>) {
    if !std::io::stdin().is_terminal() {
        eprintln!(
            "flashburn: the interactive wizard needs a terminal, but stdin is not one.\n\
             To burn an image without the wizard, use the `burn` subcommand:\n\
             \n    flashburn burn <IMAGE> -o <DISK>\n\n\
             See `flashburn burn --help` for all options."
        );
        std::process::exit(2);
    }

    let fe = init_frontend();
    let state_dir = fe.state_dir.clone();
    let result = tui::wizard::main(fe.runtime, fe.facade, fe.log_paths, fe.state_dir, image);
    remove_state_dir_if_empty(&state_dir);
    if let Err(e) = result {
        handle_toplevel_error(&fe.error_context, e);
    }
}

/// Remove this run's private directory if nothing was left in it.
///
/// Release builds keep their log file there, so for them the directory
/// stays. Anything other than an empty directory is left alone.
fn remove_state_dir_if_empty(state_dir: &std::path::Path) {
    // `remove_dir` only ever removes an empty directory.
    std::fs::remove_dir(state_dir).ok();
}

/// Everything a frontend process needs: the async runtime, the facade, the
/// log locations and the context for reporting fatal errors.
struct Frontend<F> {
    runtime: AsyncRuntime,
    facade: Arc<F>,
    log_paths: Arc<logging::LogPaths>,
    /// Private directory for this run's files.
    state_dir: PathBuf,
    error_context: Arc<ErrorContext>,
}

/// Create the state directory, start logging, the async runtime and the
/// facade.
fn init_frontend() -> Frontend<impl FlashburnFacade> {
    let state_dir = util::ensure_state_dir().unwrap();
    let log_paths = logging::LogPaths::init(&state_dir);
    let error_context = logging::init_logging_parent(&log_paths);

    let log_path = log_paths.main().to_owned();
    let runtime = AsyncRuntime::start();

    let facade = Arc::new(
        runtime
            .spawn(move || async move { make_real_facade(log_path).await })
            .blocking_recv()
            .expect("unexpectedly dropped!")
            .expect("Failed to initialize backend!"),
    );

    debug!("Starting primary process");
    Frontend {
        runtime,
        facade,
        log_paths: log_paths.into(),
        state_dir,
        error_context,
    }
}

fn handle_toplevel_error(ctx: &ErrorContext, err: anyhow::Error) {
    use inquire::InquireError;

    if let Some(e) = err.downcast_ref::<InquireError>() {
        match e {
            // These "errors" are normal exit statuses
            InquireError::OperationCanceled
            | InquireError::OperationInterrupted
            | InquireError::NotTTY => {
                eprintln!("{e}");
                return;
            }
            _ => (), // fallthrough to crash and burn
        }
    }

    crash_and_burn(ctx, err);
}

/// Parse [Args] from the provided args, but format the help in an easy way for
/// generating the section in the README.md.
fn parse_args_for_readme_generation() -> Args {
    use clap::FromArgMatches;

    let command = Args::command_for_update()
        .color(clap::ColorChoice::Never)
        .term_width(0);

    // The rest of this function is lifted out of clap::Parser::parse().
    let mut matches = command.get_matches();
    let res = Args::from_arg_matches_mut(&mut matches).map_err(|err| {
        let mut cmd = Args::command();
        err.format(&mut cmd)
    });
    match res {
        Ok(s) => s,
        Err(e) => {
            // Since this is more of a development-time error, we aren't doing
            // as fancy of a quit as `get_matches`
            e.exit()
        }
    }
}
