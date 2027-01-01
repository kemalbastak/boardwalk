//! Claude Code in a terminal tab: everything that forbids it is checked before a start changes anything.

use openidea_plugin::{Error, ProgramState, Project, host};

use crate::flow::Options;

/// The host takes no longer argument.
const ARGUMENT_MAX: usize = 4096;
const NOT_ON_WINDOWS: &str =
    "Starting in a terminal isn't available on Windows. Set “Start in” to Agents window.";

/// A checked prompt: the only thing `open` takes, and only `prepare` makes one.
pub struct Ready {
    command: host::Command,
    key: String,
}

pub fn prepare(project: &Project, opt: &Options, prompt: &str) -> Result<Ready, Error> {
    if opt.provider != "claude" {
        return Err(format!(
            "“Start in” is set to Terminal, which works with Claude Code only, but “Agent” is {}. Choose Claude Code, or set “Start in” to Agents window.",
            opt.agent
        )
        .into());
    }
    if windows(&project.root()?) {
        return Err(NOT_ON_WINDOWS.into());
    }
    ready(host::program_state("claude", Some(project)))?;
    let command = claude(&argument(prompt)?);
    // A new key each time: the host shows a running session with a known key again and ignores the command.
    let key = format!("start-{}", crate::random()?);
    Ok(Ready { command, key })
}

/// The session's key and its title.
pub fn open(ready: Ready, card: &str) -> Result<(String, String), Error> {
    let title = title(card);
    host::open_terminal_session(&ready.key, &title, &ready.command)?;
    Ok((ready.key, title))
}

/// Brings a running session to the front.
pub fn show(key: &str, card: &str) -> Result<(), Error> {
    let title = title(card);
    let failed = |e: Error| {
        Error::from(format!(
            "Couldn't show the terminal: {e}. Look for the tab “{title}”."
        ))
    };
    // Writes nothing: it only tells whether the session still runs.
    match host::write_terminal(key, "") {
        Ok(()) => {}
        Err(Error::NotFound(_)) => return Err(
            "This terminal is closed, or it runs in another window. Start again to open a new one."
                .into(),
        ),
        Err(e) => return Err(failed(e)),
    }
    // A running session ignores the command. If it ended just now, this one does no work.
    host::open_terminal_session(key, &title, &claude("--version"))
        .map(drop)
        .map_err(failed)
}

fn title(card: &str) -> String {
    format!("Claude Code · {card}")
}

/// Project folders are `/…`, on Windows `C:/…` or `//server/…`.
fn windows(root: &str) -> bool {
    !root.starts_with('/') || root.starts_with("//")
}

fn ready(state: Result<ProgramState, Error>) -> Result<(), Error> {
    Err(match state {
        Ok(ProgramState::Ready) => return Ok(()),
        Ok(ProgramState::NotGranted) => "Boardwalk isn't allowed to run Claude Code. Allow process:claude under Settings > Plugins > Boardwalk > Permissions, or set “Start in” to Agents window.",
        Ok(ProgramState::NotApproved) => "Claude Code wasn't found when you allowed process:claude. Install it, then use Reset executable under Settings > Plugins > Boardwalk, or set “Start in” to Agents window.",
        Ok(ProgramState::Changed) => "The claude program changed or was removed since you allowed it, for example by an update. Approve it again with Reset executable under Settings > Plugins > Boardwalk, or set “Start in” to Agents window.",
        // Only an untrusted project is denied here; a missing grant is a state of its own.
        Err(Error::Denied(_)) => "This project isn't trusted in OpenIDEA, so Claude Code can't be started. Trust the project, then start again.",
        Err(e) => return Err(e),
    }
    .into())
}

/// Claude Code would take a leading dash as an option and a lone word as a subcommand; a space in front makes it a prompt.
fn argument(prompt: &str) -> Result<String, Error> {
    if prompt.contains('\0') {
        return Err("The prompt contains a null character, which can't be passed to a terminal. Remove it, or set “Start in” to Agents window.".into());
    }
    let lone = prompt
        .chars()
        .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let argument = if lone || prompt.starts_with('-') {
        format!(" {prompt}")
    } else {
        prompt.to_owned()
    };
    if argument.len() > ARGUMENT_MAX {
        return Err(format!(
            "The prompt is {} bytes, and a start in the terminal takes at most {ARGUMENT_MAX}. Shorten it, or set “Start in” to Agents window.",
            argument.len()
        )
        .into());
    }
    Ok(argument)
}

fn claude(argument: &str) -> host::Command {
    host::Command::new("claude").arg(argument)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_argument_only() {
        let sent = |prompt: &str| argument(prompt).map_err(|e| e.to_string());
        for prompt in ["-x", "--help", "-p do it", "update", "a_b-1", "güncelle"] {
            assert_eq!(sent(prompt), Ok(format!(" {prompt}")));
        }
        for prompt in [
            "/init",
            "fix \"a\" and 'b'",
            "$(x) `y` && z; %PATH%",
            "one\ntwo\r\nthree",
            "Şifre sıfırlama 漢字 🙂",
            "do -x --help",
        ] {
            assert_eq!(sent(prompt), Ok(prompt.to_owned()));
        }
        let command = claude("--model x\n\"y\"");
        assert_eq!(command.program, "claude");
        assert_eq!(command.args, ["--model x\n\"y\""]);
        assert!(command.env.is_empty());

        let long = |n: usize| {
            Err(format!(
                "The prompt is {n} bytes, and a start in the terminal takes at most 4096. Shorten it, or set “Start in” to Agents window."
            ))
        };
        let text = |n: usize| format!("do {}", "x".repeat(n - 3));
        assert_eq!(sent(&text(4096)), Ok(text(4096)));
        assert_eq!(sent(&text(4097)), long(4097));
        assert_eq!(sent(&"x".repeat(4095)).map(|a| a.len()), Ok(4096));
        assert_eq!(sent(&"x".repeat(4096)), long(4097));
        assert_eq!(
            sent("do\0it"),
            Err("The prompt contains a null character, which can't be passed to a terminal. Remove it, or set “Start in” to Agents window.".into())
        );
    }

    #[test]
    fn untrusted_and_windows() {
        let checked = |state| ready(state).map_err(|e| e.to_string());
        assert_eq!(checked(Ok(ProgramState::Ready)), Ok(()));
        assert_eq!(
            checked(Err(Error::Denied("project trust".into()))),
            Err("This project isn't trusted in OpenIDEA, so Claude Code can't be started. Trust the project, then start again.".into())
        );
        assert_eq!(
            ready(Err(Error::Failed("no window".into()))),
            Err(Error::Failed("no window".into()))
        );

        assert!(!windows("/r"));
        for root in ["C:/r", "//wsl$/r", ""] {
            assert!(windows(root), "{root}");
        }
        assert_eq!(
            NOT_ON_WINDOWS,
            "Starting in a terminal isn't available on Windows. Set “Start in” to Agents window."
        );
    }
}
