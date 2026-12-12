//! Regular files and directories created by the daemon.
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{fs, path::Path};

pub(super) fn private(path: &Path, directory: bool) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(
        if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        },
        "unexpected file type at {}",
        path.display()
    );
    #[cfg(unix)]
    {
        let mode = if directory { 0o700 } else { 0o600 };
        assert_eq!(
            metadata.permissions().mode() & 0o777,
            mode,
            "{}",
            path.display()
        );
    }
}
