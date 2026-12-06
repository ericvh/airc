//! Headless node daemon.
//!
//! The daemon owns one node, its iroh endpoint, and its state directory, and
//! serves a local API on a Unix socket in that directory. Frontends use
//! [`client`] and the types in [`api`].
//!
//! See `docs/daemon.md`.

pub mod api;
pub mod client;
pub mod identity;
mod server;
pub mod state;
pub mod text;

pub use server::{Error, Options, run};
