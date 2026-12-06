//! The daemon as a service of the login session.

#[cfg(target_os = "macos")]
mod launchd;

#[cfg(target_os = "macos")]
pub(crate) use launchd::execute;

/// Fails: only launchd is supported.
#[cfg(not(target_os = "macos"))]
pub(crate) fn execute(
    _paths: &airc_daemon::state::Paths,
    _command: crate::args::ServiceCommand,
    _passphrase_file: impl FnOnce() -> Result<Option<std::path::PathBuf>, crate::output::Failure>,
) -> Result<crate::output::Output, crate::output::Failure> {
    Err(crate::output::failure(
        "service_unsupported",
        "'airc service' manages a launchd service and is available on macOS only",
    ))
}
