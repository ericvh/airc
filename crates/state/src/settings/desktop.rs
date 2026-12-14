//! Desktop settings shared by the desktop, daemon reclamation, and backup.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use super::{
    Mapping, Upgrade, Value, decode, document, encode, read, refused, try_write_lock, write,
};
use crate::{Error, Paths, files, io_at, staging};

/// Current version of `gui.yaml`.
pub const VERSION: u32 = 16;

const KEEP: Upgrade = |_| {};

/// Version 10 removes the line-length setting. Other additions have defaults.
pub const UPGRADES: &[Upgrade] = &[
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    |settings| {
        if let Some(typography) = settings
            .get_mut("typography")
            .and_then(Value::as_mapping_mut)
        {
            typography.remove("measure");
        }
    },
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP,
    KEEP, // Optional GitHub preview preferences.
];

/// Records local tombstones and removes the desktop records whose channel
/// they name. The settings lock also covers edits by the desktop.
pub fn reclaim(
    paths: &Paths,
    deleted: &BTreeSet<String>,
    is_deleted: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    let path = paths.gui_settings();
    let _lock = try_write_lock(&path)?;
    staging::discard(files::parent(&path), staging::DESKTOP)?;
    let file = read(&path, VERSION, UPGRADES)?;
    let mut settings: Mapping = decode(&path, file.as_ref(), VERSION, UPGRADES)?;
    let mut changed = remove_history(&mut settings, &paths.dir, &is_deleted)
        .map_err(|reason| refused(&path, reason))?;
    let mut remembered: BTreeSet<String> = settings
        .get("deleted_local_channels")
        .cloned()
        .map(serde_yaml_ng::from_value)
        .transpose()
        .map_err(|error| refused(&path, error))?
        .unwrap_or_default();
    let before = remembered.len();
    remembered.extend(deleted.iter().cloned());
    changed |= remembered.len() != before;
    if changed {
        settings.insert("version".into(), VERSION.into());
        let remembered =
            serde_yaml_ng::to_value(remembered).map_err(|error| refused(&path, error))?;
        settings.insert("deleted_local_channels".into(), remembered);
        write(&path, VERSION, file, &encode(&path, &settings)?)?;
    }
    Ok(())
}

/// Desktop settings as captured for a backup.
pub enum Snapshot {
    /// The bytes read once from the source file, or no file.
    Ready(Option<Vec<u8>>),
    /// The captured file still contains records from a deleted local channel.
    Pending,
}

/// Captures the same bytes that admission checks. A concurrent desktop edit
/// can replace the original file after admission without affecting these bytes.
pub fn snapshot(
    paths: &Paths,
    check_deletion: bool,
    is_deleted: impl Fn(&str) -> bool,
) -> Result<Snapshot, Error> {
    let path = paths.gui_settings();
    if check_deletion && !staging::pending(files::parent(&path), staging::DESKTOP)?.is_empty() {
        return Ok(Snapshot::Pending);
    }
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Snapshot::Ready(None)),
        Err(error) => return Err(io_at(&path)(error)),
    };
    if check_deletion {
        let text = std::str::from_utf8(&bytes).map_err(|error| refused(&path, error))?;
        let file = document(&path, VERSION, UPGRADES, text.to_owned())?;
        let mut settings: Mapping = decode(&path, Some(&file), VERSION, UPGRADES)?;
        if remove_history(&mut settings, &paths.dir, &is_deleted)
            .map_err(|reason| refused(&path, reason))?
        {
            return Ok(Snapshot::Pending);
        }
    }
    Ok(Snapshot::Ready(Some(bytes)))
}

fn remove_history(
    settings: &mut Mapping,
    directory: &Path,
    is_deleted: &impl Fn(&str) -> bool,
) -> Result<bool, &'static str> {
    let mut changed = remove_rows(settings, "countdowns", is_deleted)?;
    changed |= remove_rows(settings, "muted", is_deleted)?;
    if let Some(imports) = settings.get_mut("mute_imports") {
        let imports = imports
            .as_sequence_mut()
            .ok_or("mute imports must be a list")?;
        let canonical = directory.canonicalize().ok();
        for import in imports {
            let location = import
                .get("target")
                .and_then(|target| target.get("location"));
            let local = location
                .filter(|location| location.get("kind").and_then(Value::as_str) == Some("local"))
                .and_then(|location| location.get("directory"))
                .and_then(Value::as_str)
                .map(Path::new);
            if local.is_some_and(|dir| {
                dir == directory
                    || canonical.as_ref().is_some_and(|canonical| {
                        dir.canonicalize().is_ok_and(|dir| &dir == canonical)
                    })
            }) {
                let import = import
                    .as_mapping_mut()
                    .ok_or("mute import must be a mapping")?;
                changed |= remove_rows(import, "handled", is_deleted)?;
            }
        }
    }
    Ok(changed)
}

fn remove_rows(
    settings: &mut Mapping,
    key: &str,
    is_deleted: &impl Fn(&str) -> bool,
) -> Result<bool, &'static str> {
    let Some(value) = settings.get_mut(key) else {
        return Ok(false);
    };
    let rows = value
        .as_sequence_mut()
        .ok_or("desktop channel records must be a list")?;
    if rows.iter().any(|row| !row.is_mapping()) {
        return Err("desktop channel record must be a mapping");
    }
    let before = rows.len();
    rows.retain(|row| {
        !row.get("channel")
            .and_then(Value::as_str)
            .is_some_and(is_deleted)
    });
    Ok(before != rows.len())
}
