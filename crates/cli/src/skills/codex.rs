//! Merge the local airc registration into Codex's project config.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser;
use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value, value};

use crate::args::{Cli, Command};
use crate::output::{Failure, failure};

use super::path_label;

/// A config update checked against the existing file before installation.
pub(super) struct Config {
    path: PathBuf,
    destination: PathBuf,
    original: Option<String>,
    updated: String,
    state_dir: PathBuf,
}

impl Config {
    /// Prepare the merge without changing the config file.
    pub(super) fn prepare(
        directory: PathBuf,
        destination: PathBuf,
        project: &Path,
        selected_state: &Path,
        explicit: bool,
    ) -> Result<Self, Failure> {
        let path = directory.join("config.toml");
        let destination = destination.join("config.toml");
        let original = read(&path, &destination)?;
        let mut document = original
            .as_deref()
            .unwrap_or_default()
            .parse::<DocumentMut>()
            .map_err(|_| conflict(&destination, "expected valid TOML"))?;
        let servers = table(document.as_table_mut(), "mcp_servers", &destination)?;
        let server = table(servers, "airc", &destination)?;
        let state_dir = configure_server(server, project, selected_state, explicit, &destination)?;
        Ok(Self {
            path,
            destination,
            original,
            updated: document.to_string(),
            state_dir,
        })
    }

    /// State directory this registration will pass to the AiRC process.
    pub(super) fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Publish atomically and report whether the file changed.
    pub(super) fn save(self) -> Result<(PathBuf, bool), Failure> {
        let changed = super::publish(
            &self.path,
            self.original.as_deref(),
            &self.updated,
            || read(&self.path, &self.destination),
            |error| io_failure(&self.destination, error),
            || {
                conflict(
                    &self.destination,
                    "the file changed during setup; rerun init",
                )
            },
        )?;
        Ok((self.destination, changed))
    }
}

/// The identity selected by an AiRC MCP command.
pub(super) enum McpIdentity {
    Primary,
    Acting(String),
    Helper(String),
}

impl McpIdentity {
    pub(super) fn token(&self) -> Option<&str> {
        match self {
            Self::Primary => None,
            Self::Acting(token) | Self::Helper(token) => Some(token),
        }
    }
}

/// The state directory and identity selected by an AiRC MCP command.
pub(super) struct McpArguments {
    pub(super) state_dir: Option<PathBuf>,
    pub(super) identity: McpIdentity,
}

pub(super) fn mcp_arguments<'a>(args: impl IntoIterator<Item = &'a str>) -> Option<McpArguments> {
    let cli = Cli::try_parse_from(std::iter::once("airc").chain(args)).ok()?;
    let Command::Mcp { helper } = cli.command else {
        return None;
    };
    let identity = match (cli.acting, helper) {
        (None, None) => McpIdentity::Primary,
        (Some(token), None) => McpIdentity::Acting(token),
        (None, Some(token)) => McpIdentity::Helper(token),
        (Some(_), Some(_)) => return None,
    };
    Some(McpArguments {
        state_dir: cli.state_dir,
        identity,
    })
}

fn configure_server(
    server: &mut dyn TableLike,
    project: &Path,
    selected_state: &Path,
    explicit: bool,
    destination: &Path,
) -> Result<PathBuf, Failure> {
    if server.contains_key("url")
        || server.get("command").is_some_and(|command| {
            !matches!(
                command
                    .as_str()
                    .and_then(|path| Path::new(path).file_name())
                    .and_then(|name| name.to_str()),
                Some("airc" | "airc.exe")
            )
        })
    {
        return Err(conflict(
            destination,
            "mcp_servers.airc already names a different server",
        ));
    }
    if !server.contains_key("command") {
        server.insert("command", value("airc"));
    }

    let existing = server.get("args").map(|item| {
        let args = item
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?;
        mcp_arguments(args)
    });
    let argument_state = match existing {
        Some(Some(arguments)) => arguments.state_dir,
        Some(None) => {
            return Err(conflict(
                destination,
                "mcp_servers.airc.args must run airc mcp",
            ));
        }
        None => None,
    };
    let env_state = server
        .get("env")
        .and_then(|env| env.get("AIRC_STATE_DIR"))
        .and_then(Item::as_str)
        .filter(|value| !value.is_empty())
        .map(Path::new);
    let server_cwd = server
        .get("cwd")
        .and_then(Item::as_str)
        .map_or_else(|| project.to_owned(), |cwd| project.join(cwd));
    let existing_state = argument_state
        .as_deref()
        .or(env_state)
        .map(|path| server_cwd.join(path));
    if explicit
        && existing_state
            .as_deref()
            .is_some_and(|path| path != selected_state)
    {
        return Err(conflict(
            destination,
            "mcp_servers.airc already selects a different state directory",
        ));
    }
    let state_dir = existing_state.unwrap_or_else(|| selected_state.to_owned());
    if argument_state.as_deref().is_none_or(Path::is_relative) {
        let mut args = server
            .get("args")
            .and_then(Item::as_array)
            .cloned()
            .unwrap_or_else(|| Array::from_iter(["mcp"]));
        let path = state_dir
            .to_str()
            .ok_or_else(|| conflict(destination, "the state directory must be valid UTF-8"))?;
        set_state_arg(&mut args, path);
        server.insert("args", value(args));
    }

    if request_disabled(server) {
        return Err(conflict(destination, "the airc request tool is disabled"));
    }
    match server
        .get("default_tools_approval_mode")
        .and_then(Item::as_str)
    {
        Some("approve") => {
            return Err(conflict(
                destination,
                "the airc server already preapproves all tools",
            ));
        }
        None => {
            server.insert("default_tools_approval_mode", value("writes"));
        }
        _ => {}
    }
    let tools = table(server, "tools", destination)?;
    if tools.iter().any(|(name, settings)| {
        name != "request" && settings.get("approval_mode").and_then(Item::as_str) == Some("approve")
    }) {
        return Err(conflict(
            destination,
            "an airc tool other than request is already preapproved",
        ));
    }
    let request = table(tools, "request", destination)?;
    if request.get("approval_mode").and_then(Item::as_str) != Some("approve") {
        let mut approved = Value::from("approve");
        if let Some(previous) = request.get("approval_mode").and_then(Item::as_value) {
            *approved.decor_mut() = previous.decor().clone();
        }
        request.insert("approval_mode", Item::Value(approved));
    }
    Ok(state_dir)
}

/// Whether Codex's server or tool settings prevent discovery of `request`.
pub(super) fn request_disabled(server: &dyn TableLike) -> bool {
    let has_request = |values: &Array| values.iter().any(|item| item.as_str() == Some("request"));
    server.get("enabled").and_then(Item::as_bool) == Some(false)
        || server
            .get("enabled_tools")
            .and_then(Item::as_array)
            .is_some_and(|items| !has_request(items))
        || server
            .get("disabled_tools")
            .and_then(Item::as_array)
            .is_some_and(has_request)
}

fn set_state_arg(args: &mut Array, path: &str) {
    let replacement = args.iter().enumerate().find_map(|(index, arg)| {
        let arg = arg.as_str()?;
        if arg == "--state-dir" {
            Some((index + 1, path.to_owned()))
        } else if arg.starts_with("--state-dir=") {
            Some((index, format!("--state-dir={path}")))
        } else {
            None
        }
    });
    if let Some((index, replacement)) = replacement {
        args.replace(index, replacement);
    } else {
        args.push("--state-dir");
        args.push(path);
    }
}

fn table<'a>(
    parent: &'a mut dyn TableLike,
    key: &str,
    destination: &Path,
) -> Result<&'a mut dyn TableLike, Failure> {
    if !parent.contains_key(key) {
        let mut table = Table::new();
        table.set_implicit(true);
        parent.insert(key, Item::Table(table));
    }
    parent
        .get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| conflict(destination, &format!("{key} must be a TOML table")))
}

fn read(path: &Path, destination: &Path) -> Result<Option<String>, Failure> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => fs::read_to_string(path)
            .map(Some)
            .map_err(|error| io_failure(destination, error)),
        Ok(_) => Err(conflict(destination, "expected a regular config file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_failure(destination, error)),
    }
}

fn conflict(path: &Path, reason: &str) -> Failure {
    failure(
        "codex_config_conflict",
        format!(
            "Cannot configure airc MCP in {} ({reason}).",
            path_label(path)
        ),
    )
}

fn io_failure(path: &Path, error: io::Error) -> Failure {
    failure(
        "codex_config",
        format!(
            "Cannot configure airc MCP in {} ({error}).",
            path_label(path)
        ),
    )
}
