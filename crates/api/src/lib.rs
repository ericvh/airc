//! The contract between the daemon and its clients: the requests and
//! answers of the local API, the client that sends them, the local socket
//! or named pipe that carries them, the registry of running daemons, and
//! the text forms of keys, channels, and addresses.
//!
//! The CLI, the MCP server, and the desktop depend on this crate and not on
//! the daemon. See `docs/daemon.md`.

pub mod api;
pub mod attachment;
pub mod client;
pub mod discovery;
pub mod limits;
pub mod local;
pub mod presentation;
pub mod text;
