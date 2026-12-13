//! Inspect the selected host's project binding without starting it or changing files.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use airc_api::{api, client};
use airc_daemon::state::Keys;
use airc_state::Paths;
use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item};

use super::codex::{McpIdentity, mcp_arguments, request_disabled};
use super::{Host, installed_state, project_root, read_local_text, read_skill, requested_state};
use crate::output::{Failure, Output, field, label, optional};

/// A personal Claude config can hold registrations for many projects.
const CONFIG_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Server {
    command: Option<String>,
    args: Option<Vec<String>>,
    cwd: Option<String>,
    env_state: Option<String>,
    disabled: bool,
}

enum Registration {
    Missing,
    Unreadable,
    Configured(PathBuf, Server),
}

struct Binding {
    directory: PathBuf,
    identity: McpIdentity,
}

impl Registration {
    fn binding(&self, project: &Path) -> Option<Binding> {
        let Self::Configured(_, server) = self else {
            return None;
        };
        let command = Path::new(server.command.as_deref()?)
            .file_name()?
            .to_str()?;
        if server.disabled || !matches!(command, "airc" | "airc.exe") {
            return None;
        }
        let arguments = mcp_arguments(server.args.as_ref()?.iter().map(String::as_str))?;
        let state = arguments
            .state_dir
            .or_else(|| server.env_state.as_ref().map(PathBuf::from))?;
        if state.as_os_str().is_empty() || state.to_string_lossy().contains("${") {
            return None;
        }
        let cwd = server
            .cwd
            .as_deref()
            .map_or_else(|| project.to_owned(), |cwd| project.join(cwd));
        Some(Binding {
            directory: cwd.join(state),
            identity: arguments.identity,
        })
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Configured(path, _) => Some(path),
            _ => None,
        }
    }
}

impl Binding {
    fn matches_identity(&self, requested: Option<&str>, daemon: &Daemon) -> bool {
        if let Some((registered, requested)) = self.identity.token().zip(requested)
            && registered != requested
        {
            let equivalent = airc_api::text::parse_identity(registered)
                .zip(airc_api::text::parse_identity(requested))
                .is_some_and(|(registered, requested)| registered == requested);
            if !equivalent {
                return false;
            }
        }
        match self.identity {
            McpIdentity::Primary => daemon.helper != Some(true),
            McpIdentity::Acting(_) => true,
            McpIdentity::Helper(_) => daemon.helper != Some(false),
        }
    }
}

fn codex_registration(project: &Path) -> Registration {
    let path = project.join(".codex/config.toml");
    let document = match read_local_text(&path, CONFIG_LIMIT) {
        Ok(Some(text)) => match text.parse::<DocumentMut>() {
            Ok(document) => document,
            Err(_) => return Registration::Unreadable,
        },
        Ok(None) => return Registration::Missing,
        Err(_) => return Registration::Unreadable,
    };
    let Some(server) = document
        .get("mcp_servers")
        .and_then(|servers| servers.get("airc"))
        .and_then(Item::as_table_like)
    else {
        return Registration::Missing;
    };
    let string = |key| server.get(key).and_then(Item::as_str).map(str::to_owned);
    Registration::Configured(
        path,
        Server {
            command: string("command"),
            args: server
                .get("args")
                .and_then(Item::as_array)
                .and_then(|args| {
                    args.iter()
                        .map(|arg| arg.as_str().map(str::to_owned))
                        .collect()
                }),
            cwd: string("cwd"),
            env_state: server
                .get("env")
                .and_then(|env| env.get("AIRC_STATE_DIR"))
                .and_then(Item::as_str)
                .map(str::to_owned),
            disabled: request_disabled(server) || server.get("url").is_some(),
        },
    )
}

fn json_file(path: &Path) -> Result<Value, ()> {
    match read_local_text(path, CONFIG_LIMIT).map_err(|_| ())? {
        Some(text) => serde_json::from_str(&text).map_err(|_| ()),
        None => Ok(Value::Null),
    }
}

fn claude_registration(project: &Path) -> Result<Registration, ()> {
    let home = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|p| !p.is_empty())
        .or_else(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }));
    let personal = home.map(|home| PathBuf::from(home).join(".claude.json"));
    let user = personal
        .as_deref()
        .map(json_file)
        .transpose()?
        .unwrap_or(Value::Null);
    let local = &user["projects"][project.to_string_lossy().as_ref()]["mcpServers"]["airc"];
    let shared = project.join(".mcp.json");
    let (path, server) = if !local.is_null() {
        (personal.unwrap_or_default(), local.clone())
    } else {
        let project_config = json_file(&shared)?;
        let server = &project_config["mcpServers"]["airc"];
        if !server.is_null() {
            (shared, server.clone())
        } else if let Some(personal) = personal {
            (personal, user["mcpServers"]["airc"].clone())
        } else {
            return Ok(Registration::Missing);
        }
    };
    if server.is_null() {
        return Ok(Registration::Missing);
    }
    let string = |key: &str| server[key].as_str().map(str::to_owned);
    Ok(Registration::Configured(
        path,
        Server {
            command: string("command"),
            args: server["args"].as_array().and_then(|args| {
                args.iter()
                    .map(|arg| arg.as_str().map(str::to_owned))
                    .collect()
            }),
            cwd: string("cwd"),
            env_state: server["env"]["AIRC_STATE_DIR"].as_str().map(str::to_owned),
            disabled: !server["url"].is_null()
                || server["type"].as_str().is_some_and(|kind| kind != "stdio"),
        },
    ))
}

fn same_directory(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .is_some_and(|path| right.canonicalize().ok().as_ref() == Some(&path))
}

struct Daemon {
    state: &'static str,
    identity: Option<String>,
    helper: Option<bool>,
}

fn daemon_status(paths: &Paths, acting: Option<&str>) -> Daemon {
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(client::Error::Io)
        .and_then(|runtime| {
            let result = runtime.block_on(async {
                let answer = tokio::time::timeout(
                    Duration::from_secs(2),
                    client::call_as(paths, acting, &api::Request::Status),
                )
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
                serde_json::from_value::<api::Status>(answer).map_err(|_| client::Error::Protocol)
            });
            // A busy Windows named pipe can leave a blocking connect in the transport.
            runtime.shutdown_background();
            result
        });
    if let Ok(status) = result {
        let state = if client::check_version(&status).is_err() {
            "incompatible"
        } else if status
            .sub
            .as_ref()
            .is_some_and(|sub| !sub.member || sub.remaining_ms == 0)
        {
            "identity_unavailable"
        } else {
            "running"
        };
        return Daemon {
            state,
            identity: Some(status.identity),
            helper: Some(status.sub.is_some()),
        };
    }
    let keys = paths.keys();
    let held = keys.is_file();
    let identity = (acting.is_none() && held)
        .then(|| {
            Keys::public(paths)
                .ok()
                .map(|keys| keys.identity.to_string())
        })
        .flatten();
    let state = match result {
        Err(client::Error::NotRunning(_)) if !held => "not_initialized",
        Err(client::Error::NotRunning(_)) => "stopped",
        Err(client::Error::Api(error)) if error.code == airc_api::api::code::UNKNOWN_IDENTITY => {
            "identity_unavailable"
        }
        _ => "unreachable",
    };
    Daemon {
        state,
        identity,
        helper: None,
    }
}

pub(crate) fn check(
    host: Host,
    override_state: Option<PathBuf>,
    acting: Option<String>,
) -> Result<Output, Failure> {
    let (project, _) = project_root()?;
    let (host_name, skill_base) = host.project_skill();
    let skill = project
        .join(skill_base)
        .join("skills/airc-cooperate/SKILL.md");
    let binding =
        read_skill(&skill, &skill).and_then(|text| installed_state(text.as_deref(), &skill));
    let registration = match host {
        Host::Codex => codex_registration(&project),
        Host::Claude => claude_registration(&project).unwrap_or(Registration::Unreadable),
    };
    let mcp = registration.binding(&project);
    let directory = requested_state(override_state, &skill)?
        .or_else(|| binding.as_ref().ok().and_then(Clone::clone))
        .or_else(|| mcp.as_ref().map(|mcp| mcp.directory.clone()))
        .unwrap_or_else(|| project.join(".airc"));
    let skill_status = match binding {
        Ok(Some(path)) if same_directory(&path, &directory) => "matches",
        Ok(Some(_)) => "different_state",
        Ok(None) if skill.is_file() => "unbound",
        Ok(None) => "missing",
        Err(_) => "unreadable",
    };
    let matching = mcp
        .as_ref()
        .filter(|mcp| same_directory(&mcp.directory, &directory));
    let actor = acting
        .as_deref()
        .or_else(|| matching.and_then(|mcp| mcp.identity.token()));
    let daemon_report = daemon_status(&Paths::at(directory.clone()), actor);
    let registration_status = match (&registration, &mcp) {
        (Registration::Missing, _) => "missing",
        (Registration::Unreadable, _) => "unreadable",
        (_, Some(_)) if matching.is_none() => "different_state",
        (_, Some(mcp)) if mcp.matches_identity(acting.as_deref(), &daemon_report) => "matches",
        (_, Some(_)) => "different_identity",
        _ => "unverified",
    };
    let Daemon {
        state: daemon,
        identity,
        ..
    } = daemon_report;
    let ready =
        skill_status == "matches" && registration_status == "matches" && daemon == "running";
    let project_path = project.to_string_lossy();
    let state_path = directory.to_string_lossy();
    let mut lines = vec![
        format!("{host_name} project  {}", label(&project_path)),
        format!("State directory  {}", label(&state_path)),
        format!("Skill  {skill_status}"),
        format!("MCP registration  {registration_status}"),
        format!("Daemon  {daemon}"),
    ];
    if let Some(identity) = &identity {
        lines.push(format!("Identity  {}", label(identity)));
    }
    if skill_status != "matches" {
        lines.push(format!("Review the skill binding and run 'airc {host_name} init' for the intended state directory."));
    }
    if registration_status == "different_identity" {
        lines.push("Align the MCP identity with the identity selected for this check.".into());
    } else if registration_status != "matches" {
        lines.push(
            match host {
                Host::Codex => "Check the airc command, state directory, and enabled tools in .codex/config.toml.",
                Host::Claude => {
                    "Check the airc registration with 'claude mcp get airc' from this project."
                }
            }
            .to_owned(),
        );
    }
    match daemon {
        "not_initialized" => lines.push("Run 'airc init' for the selected state directory.".into()),
        "stopped" => lines.push("Run 'airc daemon run' for the selected state directory.".into()),
        "incompatible" => lines.push("Restart the daemon with a compatible AiRC build.".into()),
        "identity_unavailable" => lines
            .push("Select an identity held by the daemon or renew the registered helper.".into()),
        "unreachable" => lines.push("Check daemon status and the selected identity.".into()),
        _ => {}
    }
    lines.push("Confirm the airc tools appear in the running host session.".into());
    let value = json!({
        "host": host_name, "project": project_path, "state_dir": state_path,
        "identity": identity, "skill": skill_status, "skill_path": skill.to_string_lossy(),
        "mcp_registration": registration_status, "mcp_path": registration.path().map(Path::to_string_lossy),
        "mcp_state_dir": mcp.as_ref().map(|mcp| mcp.directory.to_string_lossy()),
        "daemon": daemon, "ready": ready, "session_verified": false,
    });
    let plain = [
        field(&project_path),
        field(&state_path),
        optional(identity.as_deref()),
        if ready {
            "ready".into()
        } else {
            "needs_attention".into()
        },
    ]
    .join("\t");
    Ok(Output::single(value, plain, lines.join("\n")))
}
