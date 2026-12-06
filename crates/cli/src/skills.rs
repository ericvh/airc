//! Install the bundled cooperation skill in a project.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::output::{Failure, Output, failure, field, label};

const SKILL: &[u8] = include_bytes!("../skills/airc-cooperate/SKILL.md");

mod codex;

/// Host that discovers the installed skill.
pub(crate) enum Host<'a> {
    /// Claude Code discovers project skills under `.claude/skills`.
    Claude,
    /// Codex discovers project skills under `.agents/skills`.
    Codex {
        /// The daemon state directory selected during setup, when supplied.
        state_dir: Option<&'a Path>,
    },
}

/// Install for the selected host in the nearest Git checkout or current directory.
pub(crate) fn install(host: Host<'_>) -> Result<Output, Failure> {
    let (host_name, skill_base) = match host {
        Host::Claude => ("claude", ".claude"),
        Host::Codex { .. } => ("codex", ".agents"),
    };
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
    let (directory, destination) =
        project_directory(&root, project, &[skill_base, "skills", "airc-cooperate"])?;
    let destination = destination.join("SKILL.md");
    let skill_file = directory.join("SKILL.md");
    let already_installed = identical_skill(&skill_file, &destination)?;
    // Resolve configuration conflicts before creating the skill file.
    let config = match host {
        Host::Claude => None,
        Host::Codex { state_dir } => {
            let (directory, destination) = project_directory(&root, project, &[".codex"])?;
            Some(codex::Config::prepare(directory, destination, state_dir)?)
        }
    };

    let installed = !already_installed && write_skill(&skill_file, &destination)?;
    let status = if installed {
        "Installed"
    } else {
        "Already installed"
    };
    let path = destination.to_string_lossy();
    let mut output = Output {
        text: format!("{status} airc-cooperate at {}", label(&path)),
        plain: Some(field(&path)),
        value: json!({ "host": host_name, "path": path, "installed": installed }),
    };
    if let Some(config) = config {
        let (path, changed) = config.save()?;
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

fn write_skill(path: &Path, destination: &Path) -> Result<bool, Failure> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().expect("skill has a directory"))
        .map_err(|error| io_failure(destination, error))?;
    file.write_all(SKILL)
        .map_err(|error| io_failure(destination, error))?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(true),
        Err(error)
            if error.error.kind() == io::ErrorKind::AlreadyExists
                && identical_skill(path, destination)? =>
        {
            Ok(false)
        }
        Err(error) => Err(io_failure(destination, error.error)),
    }
}

fn identical_skill(path: &Path, destination: &Path) -> Result<bool, Failure> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(io_failure(destination, error)),
    };
    if metadata.is_file()
        && metadata.len() == SKILL.len() as u64
        && fs::read(path).map_err(|error| io_failure(destination, error))? == SKILL
    {
        return Ok(true);
    }
    Err(failure(
        "skill_conflict",
        format!(
            "{} differs from the bundled skill. Move it aside to install the bundled copy.",
            path_label(destination)
        ),
    ))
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
