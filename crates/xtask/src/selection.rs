//! Pick the rule patches affected by a change. No source is edited during selection.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use super::{Outcome, mutate, run, test_package};

fn changed(root: &Path, base: &str) -> Result<BTreeSet<String>, String> {
    let mut paths = BTreeSet::new();
    for args in [
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            "--end-of-options",
            base,
            "--",
        ][..],
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned());
        }
        let names = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
        paths.extend(names.split_terminator('\0').map(str::to_owned));
    }
    Ok(paths)
}

fn selected(changes: &BTreeSet<String>, owner: &str, patch: &str, contents: &str) -> bool {
    let tests = format!("crates/{owner}/tests/");
    let patches = format!("{tests}mutations/");
    let source = format!("crates/{owner}/src/");
    let build = format!("crates/{owner}/build.rs");
    let manifest = format!("crates/{owner}/Cargo.toml");
    changes.contains(patch)
        || changes.iter().any(|p| {
            p == &manifest
                || p == &build
                || (p.starts_with(&tests) && !p.starts_with(&patches))
                || p.starts_with("crates/testing/")
                || p.starts_with("crates/xtask/")
                || matches!(
                    p.as_str(),
                    "Cargo.lock"
                        | "Cargo.toml"
                        | ".cargo/config.toml"
                        | ".github/workflows/mutations.yml"
                )
                || p.starts_with(&source)
        })
        || contents
            .lines()
            .filter_map(|line| line.strip_prefix("--- a/"))
            .any(|source| changes.contains(source))
}

pub(super) fn run_changed(root: &Path, package: &str, base: &str) -> Result<(), String> {
    let owner = package
        .strip_prefix("airc-")
        .filter(|name| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
        })
        .ok_or_else(|| format!("invalid package {package}"))?;
    let changes = changed(root, base)?;
    let directory = format!("crates/{owner}/tests/mutations");
    let mut patches = Vec::new();
    for item in fs::read_dir(root.join(&directory)).map_err(|e| format!("{directory}: {e}"))? {
        let item = item.map_err(|e| e.to_string())?;
        let path = item.path();
        if path.extension().is_none_or(|ext| ext != "patch") {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .ok_or("invalid patch name")?
            .to_owned();
        let contents = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut check = Command::new("git");
        check
            .current_dir(root)
            .args(["apply", "--check", "--"])
            .arg(&path);
        run(check)?;
        if selected(&changes, owner, &relative, &contents) {
            patches.push(relative);
        }
    }
    if patches.is_empty() {
        println!("{package}: no matching patch");
        return Ok(());
    }
    patches.sort();
    if let Outcome::Failed(lines) = test_package(root, package)? {
        return Err(format!(
            "{package}: baseline failed before applying any patch\n{}",
            lines.join("\n")
        ));
    }
    let paths = patches.iter().map(String::as_str).collect::<Vec<_>>();
    mutate(root, root, package, &paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_owner_inputs_shared_runners_and_external_patch_targets() {
        let selects = |path: &str| {
            selected(
                &BTreeSet::from([path.to_owned()]),
                "runtime",
                "crates/runtime/tests/mutations/a.patch",
                "--- a/crates/node/src/channel.rs\n+++ b/crates/node/src/channel.rs\n",
            )
        };
        for path in [
            "crates/runtime/src/driver.rs",
            "crates/runtime/tests/features/journal/restart.feature",
            "crates/runtime/tests/mutations/a.patch",
            "crates/runtime/Cargo.toml",
            "crates/runtime/build.rs",
            "crates/node/src/channel.rs",
            "crates/testing/src/lib.rs",
            "crates/xtask/src/main.rs",
            "Cargo.toml",
            "Cargo.lock",
            ".github/workflows/mutations.yml",
        ] {
            assert!(selects(path), "{path}");
        }
        for path in [
            "docs/roadmap.md",
            "crates/node/src/other.rs",
            "crates/runtime/tests/mutations/b.patch",
            "crates/runtime-extra/src/lib.rs",
        ] {
            assert!(!selects(path), "{path}");
        }
    }
}
