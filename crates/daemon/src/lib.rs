//! Headless node daemon.
//!
//! The daemon owns one node, its iroh endpoint, and its state directory, and
//! serves a local API on a Unix socket in that directory. Frontends use
//! [`client`] and the types in [`api`].
//!
//! See `docs/daemon.md`.

pub(crate) use airc_api::{api, discovery, local, text};
mod backup;
mod check;
mod history_files;
pub mod identity;
pub mod introduction;
mod owner_contacts;
pub mod owner_history;
mod program;
mod server;
pub use airc_state::settings;
pub mod state;

pub use backup::{Backup, BackupError, backup};
pub use check::{CheckError, check};
pub use owner_contacts::check_owner_contacts;
pub use program::ProgramCheck;
#[cfg(unix)]
pub use server::run_embedded;
pub use server::{Ended, Error, Options, run, run_with_browser};

pub use airc_runtime::{driver, shutdown_signal};
