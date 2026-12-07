//! Stamps AiRC binaries with the workspace version and checkout revision.

use std::path::Path;
use std::process::Command;

fn main() {
    let base = env!("CARGO_PKG_VERSION");
    let root = Path::new("../..");
    for path in ["Cargo.toml", "Cargo.lock", "crates"] {
        watch(&root.join(path));
    }
    let version = checkout_version(root, base).unwrap_or_else(|| base.to_owned());
    println!("cargo::rustc-env=AIRC_BUILD_VERSION={version}");
}

fn checkout_version(root: &Path, base: &str) -> Option<String> {
    let marker = root.join(".git");
    if marker.is_file() {
        watch(&marker);
    } else if !marker.is_dir() {
        return None;
    }
    // HEAD covers checkout and detached commits. A branch can advance with
    // the same HEAD and index, for example when committing an empty change.
    for name in ["HEAD", "index", "refs/heads", "packed-refs"] {
        if let Some(path) = git(root, &["rev-parse", "--git-path", name]) {
            watch(&root.join(path.trim_end()));
        }
    }
    let revision = git(root, &["rev-parse", "--short=12", "HEAD"])?;
    let revision = revision.trim_end();
    if revision.is_empty() || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let status = git(
        root,
        &[
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--",
            "Cargo.toml",
            "Cargo.lock",
            "crates",
        ],
    )?;
    let separator = if base.contains('+') { '.' } else { '+' };
    let dirty = if status.is_empty() { "" } else { ".dirty" };
    Some(format!("{base}{separator}g{revision}{dirty}"))
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn watch(path: &Path) {
    if path.exists() {
        println!("cargo::rerun-if-changed={}", path.display());
    }
}
