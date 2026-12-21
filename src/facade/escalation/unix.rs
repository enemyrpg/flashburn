use std::{borrow::Cow, fmt};

use itertools::Itertools;
use shell_words::{join, quote};
use which::which;

use super::EscalationError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, derive_more::Display)]
pub enum EscalationMethod {
    // TODO: add a GUI sudo method for Linuxes
    #[display(fmt = "sudo")]
    Sudo,
    #[display(fmt = "doas")]
    Doas,
    #[display(fmt = "su")]
    Su,
    #[display(fmt = "run0")]
    Run0,
}

/// Command components, backed by copy-on-write storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command<'a> {
    pub envs: Vec<(Cow<'a, str>, Cow<'a, str>)>,
    pub proc: Cow<'a, str>,
    pub args: Vec<Cow<'a, str>>,
}

impl EscalationMethod {
    // Order is relevant here. Since this array is enumerated in
    // `EscalationMethod::detect()` The first esalation found tool will be used
    const ALL: [EscalationMethod; 4] = [Self::Sudo, Self::Doas, Self::Run0, Self::Su];

    pub fn detect() -> Result<Self, EscalationError> {
        for m in Self::ALL {
            if m.is_supported() {
                return Ok(m);
            }
        }
        Err(EscalationError::UnixNotDetected)
    }

    fn is_supported(&self) -> bool {
        which(self.cmd_name()).is_ok()
    }

    fn cmd_name(&self) -> &str {
        match self {
            Self::Sudo => "sudo",
            Self::Doas => "doas",
            Self::Su => "su",
            Self::Run0 => "run0",
        }
    }

    /// Wrap `cmd` to run as root through `sudo -A`, which gets the password
    /// from the program `askpass` instead of prompting on the terminal.
    ///
    /// The user's own `SUDO_ASKPASS`, if any, is overridden for this one
    /// command.
    pub fn wrap_command_sudo_askpass(cmd: &Command, askpass: &std::path::Path) -> Command<'static> {
        Command {
            envs: vec![(
                "SUDO_ASKPASS".into(),
                askpass.to_string_lossy().into_owned().into(),
            )],
            proc: "sudo".into(),
            args: vec![
                "-A".into(),
                "sh".into(),
                "-c".into(),
                cmd.to_string().into(),
            ],
        }
    }

    pub fn wrap_command(&self, cmd: &Command) -> Command<'_> {
        let raw = cmd.to_string();

        match self {
            Self::Sudo => Command {
                envs: vec![],
                proc: "sudo".into(),
                args: vec!["sh".into(), "-c".into(), raw.into()],
            },
            Self::Doas => Command {
                envs: vec![],
                proc: "doas".into(),
                args: vec!["sh".into(), "-c".into(), raw.into()],
            },
            Self::Su => Command {
                envs: vec![],
                proc: "su".into(),
                args: vec![
                    "root".into(),
                    "-c".into(),
                    "sh".into(),
                    "-c".into(),
                    raw.into(),
                ],
            },
            Self::Run0 => Command {
                envs: vec![],
                proc: "run0".into(),
                args: vec!["sh".into(), "-c".into(), raw.into()],
            },
        }
    }
}

impl fmt::Display for Command<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let args = join([&self.proc].into_iter().chain(self.args.iter()));

        if self.envs.is_empty() {
            write!(f, "{args}")
        } else {
            let envs: String = (self.envs.iter())
                .map(|(k, v)| format!("{}={}", quote(k), quote(v)))
                .join(" ");

            write!(f, "{envs} {args}")
        }
    }
}

impl From<Command<'_>> for std::process::Command {
    fn from(value: Command<'_>) -> Self {
        let mut c = std::process::Command::new(value.proc.as_ref());
        c.args(value.args.iter().map(|a| a.as_ref()));
        c.envs(value.envs.iter().map(|(k, v)| (k.as_ref(), v.as_ref())));
        c
    }
}

impl From<Command<'_>> for tokio::process::Command {
    fn from(value: Command<'_>) -> Self {
        std::process::Command::from(value).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_string_no_env() {
        let command = Command {
            envs: vec![],
            proc: "foo bar".into(),
            args: vec![
                "mrrrrp\\x12 mrp nya nya!".into(),
                "yip yip".into(),
                "yip".into(),
            ],
        };

        let result = command.to_string();

        assert_eq!(result, "'foo bar' 'mrrrrp\\x12 mrp nya nya!' 'yip yip' yip")
    }

    #[test]
    fn test_to_string_with_env() {
        let command = Command {
            envs: vec![("uwu".into(), "nyaaa aaa!".into())],
            proc: "foo bar".into(),
            args: vec![
                "mrrrrp\\x12 mrp nya nya!".into(),
                "yip yip".into(),
                "yip".into(),
            ],
        };

        let result = command.to_string();

        assert_eq!(
            result,
            "uwu='nyaaa aaa!' 'foo bar' 'mrrrrp\\x12 mrp nya nya!' 'yip yip' yip"
        )
    }

    fn get_test_command() -> Command<'static> {
        Command {
            envs: vec![("asdf".into(), "foo".into())],
            proc: "some/proc".into(),
            args: vec!["two".into(), "--three".into(), "\"four\"".into()],
        }
    }

    #[test]
    fn test_sudo() {
        let result = EscalationMethod::Sudo.wrap_command(&get_test_command());

        assert_eq!(
            result.to_string(),
            "sudo sh -c 'asdf=foo some/proc two --three '\\''\"four\"'\\'''"
        )
    }

    #[test]
    fn test_sudo_askpass() {
        let inner = get_test_command();
        let result = EscalationMethod::wrap_command_sudo_askpass(
            &inner,
            std::path::Path::new("/run/user/1000/ask pass"),
        );

        // sudo is told to use an askpass helper, and runs the same shell
        // command as plain sudo would.
        assert_eq!(result.proc, "sudo");
        assert_eq!(result.args[..3], ["-A", "sh", "-c"]);
        assert_eq!(result.args[3], inner.to_string());
        assert_eq!(result.args.len(), 4);

        // The helper is named in the environment of sudo itself.
        let process = std::process::Command::from(result);
        assert_eq!(process.get_program(), "sudo");
        assert!(process.get_envs().any(|(k, v)| {
            k == "SUDO_ASKPASS" && v == Some(std::ffi::OsStr::new("/run/user/1000/ask pass"))
        }));
    }

    #[test]
    fn test_doas() {
        let result = EscalationMethod::Doas.wrap_command(&get_test_command());

        let printed = format!("{result:?}");
        assert_eq!(
            result.to_string(),
            "doas sh -c 'asdf=foo some/proc two --three '\\''\"four\"'\\'''"
        )
    }

    #[test]
    fn test_su() {
        let result = EscalationMethod::Su.wrap_command(&get_test_command());

        let printed = format!("{result:?}");
        assert_eq!(
            result.to_string(),
            "su root -c sh -c 'asdf=foo some/proc two --three '\\''\"four\"'\\'''"
        )
    }

    #[test]
    fn test_run0() {
        let result = EscalationMethod::Run0.wrap_command(&get_test_command());

        let printed = "result:?".to_string();
        assert_eq!(
            result.to_string(),
            "run0 sh -c 'asdf=foo some/proc two --three '\\''\"four\"'\\'''"
        )
    }
}
