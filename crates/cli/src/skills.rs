//! Install the bundled cooperation skill in a project.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use airc_crypto::{Suite, suites::Classic};
use serde_json::json;

use crate::files::write_new;
use crate::output::{Failure, Output, failure, field, label};

const SKILL: &str = include_str!("../skills/airc-cooperate/SKILL.md");
// Record the Classic suite digest of each outgoing template so an untouched
// install can be upgraded without accepting a locally edited skill.
const PREVIOUS_SKILL_DIGESTS: &[&str] = &[
    "0001:d362687ff448060fb7ce914e76d724b016755487442918e26c7d302fe33bce1b",
    "0001:88705fd9ea32a3346725562fd6b4ece3418d98bc908562b58e225a3890b8c53c",
    "0001:453cf5962affa863432ba6a1bd4905934f632df1a3e16e9f2ea118e779e3002d",
    "0001:7564cbf86219c516d40c263acb00be779a52cb0411eb16cdf5d850c01c92fcb6",
    "0001:33aae69d4fe5b59fd46fbb68d412ad307e5a21a2ff887d53654cc357257484e3",
    "0001:c257d564245b9b2cfe629be9444062ca619ae1dfff50f5eebf8ea17b12ef224e",
    "0001:9a7dd8d217073aab4f737156ce1fdb5b87adb574b212c542b5433d384d607c3d",
    "0001:feb40223bb8487e483b4784aebc469a9f3fe3e9644712fa041c713ab99c7da5b",
    "0001:5c1464a57d3ef0daa6b2930a52f422eb7eda31f699e4d5444d68f75f79b8b91c",
    "0001:1056885705277349215890671ea31d31b1975b6f0c2902933e4aac16fad8888a",
    "0001:04c8884a22037ff17dc1c075d2721f5e656ce94ccc76eea4197cba2f7958a8e3",
    "0001:06e6e74c863fec794ec38f1d058156e28a264911f5862d2c97747c70787ad2ba",
    "0001:d9298b6c8413b9ee0ea162a3d057765b38487ac46d34c2224b6352e629cf48bf",
    "0001:2384f0c493291e21d2957f6b2e88c573f75fa42b63d0d6f92518ec674b1b7e90",
    "0001:d6c1d17a673974e57ef4f9cecdd2364925359de880ed4bd43ee21d09c08bbf49",
    "0001:8d717675ed85c70aefb572a0fa90be6f9f9c9c01661f89ee0a1593bb89d4cad1",
    "0001:b1d1fcfbf307c4199d751c51f787d512edf110b1ff1d5fd872e81dd218fd5b0b",
    "0001:3d2429410efa911e17373b20dddcc35955fe475c91087d54799864c1f8a23e01",
];
const STATE_BINDING: &str = concat!(
    "\n## State directory selected by the installer\n\n",
    "Use the path below for this project's AiRC identity. Pass it as one ",
    "argument to `--state-dir` on every AiRC CLI invocation in this skill. ",
    "For Claude Code's MCP registration, use the same path. The code block ",
    "holds a JSON string. Decode it as a path.\n\n    ",
);

mod check;
mod codex;
pub(crate) use check::check;

/// Host that discovers the installed skill.
#[derive(Clone, Copy)]
pub(crate) enum Host {
    /// Claude Code discovers project skills under `.claude/skills`.
    Claude,
    /// Codex discovers project skills under `.agents/skills`.
    Codex,
}

impl Host {
    fn project_skill(self) -> (&'static str, &'static str) {
        match self {
            Self::Claude => ("claude", ".claude"),
            Self::Codex => ("codex", ".agents"),
        }
    }
}

fn project_root() -> Result<(PathBuf, PathBuf), Failure> {
    let cwd = std::env::current_dir().map_err(|error| io_failure(Path::new("."), error))?;
    let project = cwd
        .ancestors()
        .find(|directory| {
            let marker = directory.join(".git");
            // Linked worktrees and submodules use a .git file.
            marker.is_dir() || marker.is_file()
        })
        .unwrap_or(&cwd);
    let root = project
        .canonicalize()
        .map_err(|error| io_failure(project, error))?;
    Ok((root, project.to_owned()))
}

fn requested_state(
    state_dir: Option<PathBuf>,
    destination: &Path,
) -> Result<Option<PathBuf>, Failure> {
    state_dir
        .or_else(|| {
            std::env::var_os("AIRC_STATE_DIR")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| io_failure(destination, error))
}

/// Install for the selected host in the nearest Git checkout or current directory.
pub(crate) fn install(host: Host, state_dir: Option<PathBuf>) -> Result<Output, Failure> {
    let (host_name, skill_base) = host.project_skill();
    let (root, project) = project_root()?;
    let (directory, destination) =
        project_directory(&root, &project, &[skill_base, "skills", "airc-cooperate"])?;
    // Keep the skill and Codex registration together across installer runs.
    let _lock = airc_state::upgrade::lock(&directory.join(".airc-install.lock"))?;
    let destination = destination.join("SKILL.md");
    let skill_file = directory.join("SKILL.md");
    let original = read_skill(&skill_file, &destination)?;
    let installed_state = installed_state(original.as_deref(), &destination)?;
    let requested_state = requested_state(state_dir, &destination)?;
    let default_state = root.join(".airc");
    let selected_state = requested_state
        .as_deref()
        .or(installed_state.as_deref())
        .unwrap_or(&default_state);
    // Resolve configuration conflicts before creating the skill file.
    let config = match host {
        Host::Claude => None,
        Host::Codex => {
            let (directory, destination) = project_directory(&root, &project, &[".codex"])?;
            Some(codex::Config::prepare(
                directory,
                destination,
                &root,
                selected_state,
                requested_state.is_some(),
            )?)
        }
    };
    let state = config
        .as_ref()
        .map_or(selected_state, codex::Config::state_dir);
    let state = state
        .to_str()
        .ok_or_else(|| failure("skill_install", "the state directory must be valid UTF-8"))?
        .to_owned();
    let encoded = serde_json::to_string(&state).expect("a path string serializes");
    let updated = format!("{SKILL}{STATE_BINDING}{encoded}\n");
    let config = config.map(codex::Config::save).transpose()?;
    let changed = publish(
        &skill_file,
        original.as_deref(),
        &updated,
        || read_skill(&skill_file, &destination),
        |error| io_failure(&destination, error),
        || skill_conflict(&destination),
    )?;
    let installed = original.is_none() && changed;

    let status = if installed {
        "Installed"
    } else if changed {
        "Updated"
    } else {
        "Already installed"
    };
    let path = destination.to_string_lossy();
    let mut output = Output {
        text: format!(
            "{status} airc-cooperate at {}\nAiRC will use {} for this project.",
            label(&path),
            label(&state),
        ),
        plain: Some(field(&path)),
        value: json!({ "host": host_name, "path": path, "installed": installed, "state_dir": state }),
    };
    if let Some((path, changed)) = config {
        output.value["config_path"] = json!(path.to_string_lossy());
        output.value["config_changed"] = json!(changed);
        let status = if changed {
            "Configured"
        } else {
            "Already configured"
        };
        output.text.push_str(&format!(
            "\n{status} airc MCP at {} (request preapproved)",
            path_label(&path)
        ));
    }
    Ok(output)
}

fn project_directory(
    root: &Path,
    project: &Path,
    components: &[&str],
) -> Result<(PathBuf, PathBuf), Failure> {
    let mut directory = root.to_path_buf();
    let mut destination = project.to_path_buf();
    for component in components {
        destination.push(component);
        let child = directory.join(component);
        match fs::create_dir(&child) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_failure(&destination, error)),
        }
        directory = child
            .canonicalize()
            .map_err(|error| io_failure(&destination, error))?;
        if !directory.starts_with(root) || !directory.is_dir() {
            return Err(failure(
                "skill_install",
                format!(
                    "{} must be a directory inside the project",
                    path_label(&destination)
                ),
            ));
        }
    }
    Ok((directory, destination))
}

fn publish(
    path: &Path,
    original: Option<&str>,
    updated: &str,
    read: impl FnOnce() -> Result<Option<String>, Failure>,
    io_failure: impl Fn(io::Error) -> Failure,
    conflict: impl FnOnce() -> Failure,
) -> Result<bool, Failure> {
    if original == Some(updated) {
        return Ok(false);
    }
    if original.is_none() {
        return match write_new(path, updated.as_bytes()) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if read()?.as_deref() == Some(updated) {
                    Ok(false)
                } else {
                    Err(conflict())
                }
            }
            Err(error) => Err(io_failure(error)),
        };
    }
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().expect("project file has a directory"))
            .map_err(&io_failure)?;
    file.write_all(updated.as_bytes()).map_err(&io_failure)?;
    let current = read()?;
    if current.as_deref() == Some(updated) {
        return Ok(false);
    }
    if current.as_deref() != original {
        return Err(conflict());
    }
    let permissions = fs::metadata(path).map_err(&io_failure)?.permissions();
    file.as_file()
        .set_permissions(permissions)
        .map_err(&io_failure)?;
    file.persist(path)
        .map_err(|error| io_failure(error.error))?;
    Ok(true)
}

fn read_skill(path: &Path, destination: &Path) -> Result<Option<String>, Failure> {
    read_local_text(path, 64 * 1024).map_err(|error| {
        if error.kind() == io::ErrorKind::InvalidData {
            skill_conflict(destination)
        } else {
            io_failure(destination, error)
        }
    })
}

/// Reads a bounded UTF-8 document from a regular local file.
fn read_local_text(path: &Path, limit: usize) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected a regular file",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let bytes = airc_api::attachment::read_bounded(path, limit).map_err(|error| match error {
        airc_api::attachment::ReadError::Io(error) => error,
        error @ airc_api::attachment::ReadError::TooLarge { .. } => {
            io::Error::new(io::ErrorKind::InvalidData, error)
        }
    })?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn installed_state(original: Option<&str>, destination: &Path) -> Result<Option<PathBuf>, Failure> {
    let Some(original) = original else {
        return Ok(None);
    };
    let (skill, binding) = original
        .rsplit_once(STATE_BINDING)
        .map_or((original, None), |(skill, binding)| (skill, Some(binding)));
    if skill != SKILL {
        let digest = Classic.hash(&[skill.as_bytes()]).to_string();
        if !PREVIOUS_SKILL_DIGESTS.contains(&digest.as_str()) {
            return Err(skill_conflict(destination));
        }
    }
    let Some(binding) = binding else {
        return Ok(None);
    };
    binding
        .strip_suffix('\n')
        .and_then(|binding| serde_json::from_str::<String>(binding).ok())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(Some)
        .ok_or_else(|| skill_conflict(destination))
}

fn skill_conflict(destination: &Path) -> Failure {
    failure(
        "skill_conflict",
        format!(
            "{} differs from the bundled skill. Move it aside to install the bundled copy.",
            path_label(destination)
        ),
    )
}

fn io_failure(path: &Path, error: io::Error) -> Failure {
    failure(
        "skill_install",
        format!("cannot install the skill at {} ({error})", path_label(path)),
    )
}

fn path_label(path: &Path) -> String {
    label(&path.to_string_lossy())
}
