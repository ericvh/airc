//! Merge the local airc registration into Codex's project config.

use std::fs;
use std::io::{self, Write};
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
}

impl Config {
    /// Prepare the merge without changing the config file.
    pub(super) fn prepare(
        directory: PathBuf,
        destination: PathBuf,
        state_dir: Option<&Path>,
    ) -> Result<Self, Failure> {
        let path = directory.join("config.toml");
        let destination = destination.join("config.toml");
        let original = read(&path, &destination)?;
        let state_dir = state_dir
            .map(std::path::absolute)
            .transpose()
            .map_err(|error| io_failure(&destination, error))?;
        let mut document = original
            .as_deref()
            .unwrap_or_default()
            .parse::<DocumentMut>()
            .map_err(|_| conflict(&destination, "expected valid TOML"))?;
        let servers = table(document.as_table_mut(), "mcp_servers", &destination)?;
        let server = table(servers, "airc", &destination)?;
        configure_server(server, state_dir.as_deref(), &destination)?;
        Ok(Self {
            path,
            destination,
            original,
            updated: document.to_string(),
        })
    }

    /// Publish atomically and report whether the file changed.
    pub(super) fn save(self) -> Result<(PathBuf, bool), Failure> {
        if self.original.as_deref() == Some(&self.updated) {
            return Ok((self.destination, false));
        }
        let mut temporary =
            tempfile::NamedTempFile::new_in(self.path.parent().expect("config has a directory"))
                .map_err(|error| io_failure(&self.destination, error))?;
        temporary
            .write_all(self.updated.as_bytes())
            .map_err(|error| io_failure(&self.destination, error))?;

        let current = read(&self.path, &self.destination)?;
        if current.as_deref() == Some(&self.updated) {
            return Ok((self.destination, false));
        }
        if current != self.original {
            return Err(conflict(
                &self.destination,
                "the file changed during setup; rerun init",
            ));
        }
        if current.is_some() {
            let permissions = fs::metadata(&self.path)
                .map_err(|error| io_failure(&self.destination, error))?
                .permissions();
            temporary
                .as_file()
                .set_permissions(permissions)
                .map_err(|error| io_failure(&self.destination, error))?;
            temporary
                .persist(&self.path)
                .map_err(|error| io_failure(&self.destination, error.error))?;
        } else if let Err(error) = temporary.persist_noclobber(&self.path) {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                if read(&self.path, &self.destination)?.as_deref() == Some(&self.updated) {
                    return Ok((self.destination, false));
                }
                return Err(conflict(
                    &self.destination,
                    "the file appeared during setup; rerun init",
                ));
            }
            return Err(io_failure(&self.destination, error.error));
        }
        Ok((self.destination, true))
    }
}

fn configure_server(
    server: &mut dyn TableLike,
    state_dir: Option<&Path>,
    destination: &Path,
) -> Result<(), Failure> {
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
        let cli = Cli::try_parse_from(std::iter::once("airc").chain(args)).ok()?;
        matches!(cli.command, Command::Mcp).then_some(cli.state_dir)
    });
    let existing_state = match existing {
        Some(Some(state)) => state,
        Some(None) => {
            return Err(conflict(
                destination,
                "mcp_servers.airc.args must run airc mcp",
            ));
        }
        None => None,
    };
    if let (Some(existing_state), Some(state_dir)) = (&existing_state, state_dir)
        && existing_state != state_dir
    {
        return Err(conflict(
            destination,
            "mcp_servers.airc already selects a different state directory",
        ));
    }
    if !server.contains_key("args") || (existing_state.is_none() && state_dir.is_some()) {
        let mut args = server
            .get("args")
            .and_then(Item::as_array)
            .cloned()
            .unwrap_or_else(|| Array::from_iter(["mcp"]));
        if let Some(state_dir) = state_dir {
            let path = state_dir
                .to_str()
                .ok_or_else(|| conflict(destination, "the state directory must be valid UTF-8"))?;
            args.push("--state-dir");
            args.push(path);
        }
        server.insert("args", value(args));
    }

    let has_request = |values: &Array| values.iter().any(|item| item.as_str() == Some("request"));
    if server.get("enabled").and_then(Item::as_bool) == Some(false)
        || server
            .get("enabled_tools")
            .and_then(Item::as_array)
            .is_some_and(|items| !has_request(items))
        || server
            .get("disabled_tools")
            .and_then(Item::as_array)
            .is_some_and(has_request)
    {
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
    Ok(())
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
