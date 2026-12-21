#![allow(unused)]
pub mod askpass;
#[cfg(target_os = "macos")]
mod darwin;
mod unix;

use std::process::Stdio;

pub use self::unix::{Command, EscalationMethod};

#[derive(Debug, thiserror::Error)]
pub enum EscalationError {
    #[error("Failed to spawn process: {0}")]
    SpawnFailure(std::io::Error),

    #[error("Could not become root! Searched for sudo, doas, su")]
    UnixNotDetected,

    #[cfg(target_os = "macos")]
    #[error("User failed to confirm")]
    MacOSDenial,
}

/// How to become root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Escalation {
    /// With whichever tool is found first, letting it prompt on the
    /// terminal if it needs a password.
    Detect,
    /// With `sudo -A`, which asks the given program for the password instead
    /// of prompting on the terminal.
    SudoAskpass(std::path::PathBuf),
}

pub async fn run_escalate(
    cmd: &Command<'_>,
    how: &Escalation,
    modify: impl FnOnce(&mut tokio::process::Command),
) -> Result<tokio::process::Child, EscalationError> {
    #[cfg(target_os = "linux")]
    {
        use self::unix::EscalationMethod;

        let mut cmd: tokio::process::Command = match how {
            Escalation::Detect => EscalationMethod::detect()?.wrap_command(cmd).into(),
            Escalation::SudoAskpass(helper) => {
                EscalationMethod::wrap_command_sudo_askpass(cmd, helper).into()
            }
        };
        modify(&mut cmd);
        cmd.spawn().map_err(EscalationError::SpawnFailure)
    }

    #[cfg(target_os = "macos")]
    {
        use self::darwin::wrap_osascript_escalation;

        wrap_osascript_escalation(cmd, modify).await
    }
}
