//! What a process that drives a node shares, whether it serves the local
//! API (the daemon) or stores ciphertext for others (the mailbox): the
//! journal the node is recorded in, the driver that records and sends
//! after each event, and the shutdown signal.

pub mod driver;
#[cfg(any(test, feature = "test-utils"))]
pub mod fixtures;
mod journal;

pub use journal::{IntroductionPage, Journal, JournalContents, LifecycleReceiptOutcome, Rehearsal};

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
