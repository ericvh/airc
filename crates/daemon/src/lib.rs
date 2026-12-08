//! Headless node daemon.
//!
//! The daemon owns one node, its iroh endpoint, and its state directory, and
//! serves a local API on a Unix socket in that directory. Frontends use
//! [`client`] and the types in [`api`].
//!
//! See `docs/daemon.md`.

pub mod api;
pub mod client;
pub mod discovery;
#[cfg(test)]
mod fixtures;
pub mod identity;
mod local;
mod server;
pub mod settings;
pub mod state;
pub mod text;

pub use server::{Error, Options, check_owner_contacts, run};

/// Registers process shutdown handlers. Await the result for an interrupt,
/// or for termination on a Unix host.
pub fn shutdown_signal() -> std::io::Result<impl Future<Output = std::io::Result<()>>> {
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    Ok(async move {
        #[cfg(unix)]
        {
            tokio::select! {
                result = tokio::signal::ctrl_c() => result,
                _ = terminate.recv() => Ok(()),
            }
        }
        #[cfg(not(unix))]
        tokio::signal::ctrl_c().await
    })
}
