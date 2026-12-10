//! Slash commands: a draft that starts with `/name` runs a desktop command
//! when it is sent, and is not sent as a message.

use crate::commands::Command;
use crate::icons::Icon;

/// A command typed in the composer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Slash {
    /// The word after the `/`, in lower case.
    pub(crate) name: &'static str,
    /// What the text after the name is, for a command that takes one.
    pub(crate) argument: Option<&'static str>,
    /// One line on what the command does.
    pub(crate) summary: &'static str,
    /// What the command does.
    pub(crate) run: Run,
    /// The glyph the composer shows beside it.
    pub(crate) icon: Icon,
}

/// What a slash command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    /// Runs a desktop command, with the argument where the command has a
    /// field for one.
    Desktop(Command),
    /// Sets the profile's status text, or opens the status settings.
    Status,
    /// Starts a countdown: a message that states when it ends, or, when
    /// the text addresses nobody, a countdown this client keeps.
    Countdown,
}

const fn desktop(
    name: &'static str,
    argument: Option<&'static str>,
    summary: &'static str,
    command: Command,
    icon: Icon,
) -> Slash {
    Slash {
        name,
        argument,
        summary,
        run: Run::Desktop(command),
        icon,
    }
}

/// The commands, in the order the composer lists them.
pub(crate) const COMMANDS: &[Slash] = &[
    desktop(
        "join",
        Some("token"),
        "Join a channel by invitation or token",
        Command::Join,
        Icon::Join,
    ),
    desktop(
        "new",
        Some("name"),
        "Create a channel",
        Command::NewChannel,
        Icon::Channel,
    ),
    desktop(
        "dm",
        Some("contact"),
        "Start a direct conversation",
        Command::NewDirect,
        Icon::Direct,
    ),
    desktop(
        "invite",
        None,
        "Invite participants to this channel",
        Command::Invite,
        Icon::PersonAdd,
    ),
    desktop(
        "leave",
        None,
        "Leave this channel",
        Command::Leave,
        Icon::Leave,
    ),
    desktop(
        "follow",
        None,
        "Choose the sub-channels to follow",
        Command::Follow,
        Icon::Feed,
    ),
    desktop(
        "search",
        Some("words"),
        "Search readable messages",
        Command::Search,
        Icon::Search,
    ),
    desktop(
        "details",
        None,
        "Show or hide the channel details",
        Command::Details,
        Icon::Details,
    ),
    desktop(
        "read",
        None,
        "Mark this conversation as read",
        Command::MarkRead,
        Icon::Check,
    ),
    desktop(
        "attach",
        None,
        "Attach an image",
        Command::Attach,
        Icon::Picture,
    ),
    desktop(
        "token",
        None,
        "Copy the channel token",
        Command::CopyChannel,
        Icon::Copy,
    ),
    Slash {
        name: "status",
        argument: Some("text"),
        summary: "Set your status text",
        run: Run::Status,
        icon: Icon::Smile,
    },
    Slash {
        name: "countdown",
        argument: Some("time text"),
        summary: "Count down to a time; alone, list countdowns",
        run: Run::Countdown,
        icon: Icon::Hourglass,
    },
    desktop(
        "profile",
        None,
        "Open your profile",
        Command::Profile,
        Icon::Person,
    ),
    desktop(
        "settings",
        None,
        "Open the settings",
        Command::Settings,
        Icon::Gear,
    ),
    desktop(
        "daemon",
        None,
        "Show the daemon",
        Command::Daemon,
        Icon::Terminal,
    ),
    desktop("help", None, "Open the guide", Command::Help, Icon::Help),
];

/// How a draft is to be sent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Draft<'a> {
    /// As a message with this text.
    Text(&'a str),
    /// As a command with this argument, which is trimmed and may be empty.
    Run(&'static Slash, &'a str),
    /// Not at all, for this reason.
    Refused(String),
}

/// The name a draft starts with: the ASCII letters after a leading `/`,
/// when white space or the end of the text follows them. `/usr/bin` and
/// `/2` name no command.
fn name(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    (end > 0 && rest[end..].chars().next().is_none_or(char::is_whitespace)).then(|| &rest[..end])
}

/// Reads a draft. A draft that starts with `//` is a message that starts
/// with one `/`.
pub(crate) fn read(text: &str) -> Draft<'_> {
    if let Some(escaped) = text.strip_prefix("//") {
        return Draft::Text(&text[text.len() - escaped.len() - 1..]);
    }
    let Some(name) = name(text) else {
        return Draft::Text(text);
    };
    let argument = text[1 + name.len()..].trim();
    let Some(slash) = COMMANDS
        .iter()
        .find(|slash| slash.name.eq_ignore_ascii_case(name))
    else {
        return Draft::Refused(format!(
            "There is no command /{name}. To send this as a message, start it with //."
        ));
    };
    if slash.argument.is_none() && !argument.is_empty() {
        return Draft::Refused(format!("/{} takes no text after it.", slash.name));
    }
    Draft::Run(slash, argument)
}

/// The commands a draft's first word may become: those whose name starts
/// with the letters after the `/`. `typed` is the text up to the cursor.
pub(crate) fn matching(typed: &str) -> Vec<&'static Slash> {
    let Some(prefix) = typed.strip_prefix('/') else {
        return Vec::new();
    };
    if !prefix.chars().all(|c| c.is_ascii_alphabetic()) {
        return Vec::new();
    }
    let prefix = prefix.to_ascii_lowercase();
    COMMANDS
        .iter()
        .filter(|slash| slash.name.starts_with(&prefix))
        .collect()
}

impl Slash {
    /// The text that stands for this command in a draft: its name, and a
    /// space when an argument follows.
    pub(crate) fn typed(&self) -> String {
        let space = if self.argument.is_some() { " " } else { "" };
        format!("/{}{space}", self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_lower_case_letters() {
        for (index, slash) in COMMANDS.iter().enumerate() {
            assert!(!slash.name.is_empty());
            assert!(slash.name.chars().all(|c| c.is_ascii_lowercase()));
            assert!(COMMANDS[..index].iter().all(|e| e.name != slash.name));
        }
    }

    #[test]
    fn a_draft_that_starts_with_a_command_name_runs_it() {
        let run = |text| match read(text) {
            Draft::Run(slash, argument) => Some((slash.name, argument)),
            _ => None,
        };
        assert_eq!(run("/leave"), Some(("leave", "")));
        assert_eq!(run("/Join  airc:abc \n"), Some(("join", "airc:abc")));
        assert_eq!(run("/search two words"), Some(("search", "two words")));
        assert_eq!(run("/status\nout today"), Some(("status", "out today")));
    }

    #[test]
    fn other_drafts_are_messages() {
        for text in [
            "hello /join",
            " /join",
            "/",
            "/usr/bin",
            "/2 of them",
            "/ join",
        ] {
            assert_eq!(read(text), Draft::Text(text));
        }
        assert_eq!(read("//join us"), Draft::Text("/join us"));
        assert_eq!(read("//"), Draft::Text("/"));
    }

    #[test]
    fn an_unknown_name_and_an_unexpected_argument_are_refused() {
        assert!(matches!(read("/etc is full"), Draft::Refused(_)));
        assert!(matches!(read("/leave now"), Draft::Refused(_)));
    }

    #[test]
    fn the_letters_after_the_slash_choose_the_commands_listed() {
        let names = |typed| {
            matching(typed)
                .iter()
                .map(|slash| slash.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("/").len(), COMMANDS.len());
        assert_eq!(names("/S"), ["search", "status", "settings"]);
        assert_eq!(names("/join"), ["join"]);
        assert!(names("/join ").is_empty());
        assert!(names("/zz").is_empty());
        assert!(names("join").is_empty());
    }
}
