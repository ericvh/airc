//! Blocking connections to a daemon: the local endpoint of a state
//! directory, or one pinned to an expected primary identity, and a
//! connection kept between requests that reopens after a transport
//! failure.

use std::time::Duration;

use airc_state::Paths;

use crate::api::{self, Request};
use crate::client::{Client, Error};

/// Where a client reaches a daemon, and the identity it expects there.
#[derive(Clone, Debug)]
pub struct Endpoint {
    paths: Paths,
    identity: Option<String>,
}

impl Endpoint {
    /// The daemon of the state directory `paths`, acting as its primary
    /// identity.
    pub fn local(paths: Paths) -> Self {
        Self {
            paths,
            identity: None,
        }
    }

    /// The daemon at `paths` that must answer as the primary identity
    /// `identity` with this crate's API version, as a forwarded socket of a
    /// remote host must. Requests act as that identity.
    pub fn pinned(paths: Paths, identity: String) -> Self {
        Self {
            paths,
            identity: Some(identity),
        }
    }

    /// The state directory whose socket this endpoint connects to.
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Opens a connection whose reads and writes each wait at most
    /// `limit`. A pinned endpoint checks the daemon's primary identity and
    /// API version first: another identity is
    /// [`std::io::ErrorKind::PermissionDenied`].
    pub fn connect(&self, limit: Duration) -> Result<Client, Error> {
        let mut client = timeout(Client::connect(&self.paths)?, limit)?;
        if let Some(expected) = &self.identity {
            let status: api::Status = client.call_as(&Request::Status)?;
            if status.identity != *expected || status.sub.is_some() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "The SSH daemon's primary identity differs from the saved identity.",
                )
                .into());
            }
            crate::client::check_version(&status)?;
            client = client.acting(Some(expected.clone()));
        }
        Ok(client)
    }
}

/// Bounds each read and write on the connection by `limit`.
#[cfg_attr(not(unix), allow(unused_variables))]
fn timeout(client: Client, limit: Duration) -> Result<Client, Error> {
    // Unix streams support blocking I/O timeouts. The Windows local
    // transport provides its own named-pipe implementation.
    #[cfg(unix)]
    {
        let socket = client.handle()?;
        let timeout = Some(limit);
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
    }
    Ok(client)
}

/// A connection to the daemon that one thread keeps between requests. It
/// is opened when first needed and again after it fails.
pub struct Connection {
    endpoint: Endpoint,
    limit: Duration,
    client: Option<Client>,
}

impl Connection {
    /// A connection to `endpoint`, not yet open, whose reads and writes
    /// each wait at most `limit`.
    pub fn new(endpoint: Endpoint, limit: Duration) -> Self {
        Self {
            endpoint,
            limit,
            client: None,
        }
    }

    /// The open connection, or a new one.
    pub fn client(&mut self) -> Result<&mut Client, Error> {
        if self.client.is_none() {
            self.client = Some(self.endpoint.connect(self.limit)?);
        }
        Ok(self.client.as_mut().expect("connected above"))
    }

    /// Closes the connection; the next request opens a new one.
    pub fn reset(&mut self) {
        self.client = None;
    }

    /// Runs `call` on the connection. After a transport failure the
    /// connection is closed, since its stream may hold half an answer.
    pub fn call<T>(
        &mut self,
        call: impl FnOnce(&mut Client) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let result = self.client().and_then(call);
        if matches!(
            result,
            Err(Error::Io(_) | Error::Protocol | Error::NotRunning(_))
        ) {
            self.client = None;
        }
        result
    }
}
