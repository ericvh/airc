//! Blocking client of the local API.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use serde::de::DeserializeOwned;

use crate::api::{self, Request, Response};
use crate::state::Paths;

/// Client failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No daemon is listening in the state directory.
    #[error("no daemon is running for {0}")]
    NotRunning(std::path::PathBuf),
    /// The connection failed.
    #[error("connection to the daemon failed: {0}")]
    Io(#[from] std::io::Error),
    /// The daemon's answer was not understood.
    #[error("unexpected answer from the daemon")]
    Protocol,
    /// The daemon refused the request.
    #[error(transparent)]
    Api(#[from] api::Error),
}

/// A connection to a daemon.
pub struct Client {
    stream: BufReader<UnixStream>,
}

impl Client {
    /// Connects to the daemon of a state directory.
    pub fn connect(paths: &Paths) -> Result<Self, Error> {
        let stream = UnixStream::connect(paths.socket())
            .map_err(|_| Error::NotRunning(paths.dir.clone()))?;
        Ok(Self {
            stream: BufReader::new(stream),
        })
    }

    /// A second handle on the connection. Shutting it down from another
    /// thread ends a call that is waiting for its answer.
    pub fn handle(&self) -> std::io::Result<UnixStream> {
        self.stream.get_ref().try_clone()
    }

    /// Sends a request and returns its result as JSON.
    pub fn call(&mut self, request: &Request) -> Result<serde_json::Value, Error> {
        let mut line = serde_json::to_vec(request).map_err(|_| Error::Protocol)?;
        line.push(b'\n');
        self.stream.get_mut().write_all(&line)?;
        let mut answer = String::new();
        if self.stream.read_line(&mut answer)? == 0 {
            return Err(Error::Protocol);
        }
        let response: Response = serde_json::from_str(&answer).map_err(|_| Error::Protocol)?;
        match (response.ok, response.result, response.error) {
            (true, Some(result), _) => Ok(result),
            (false, _, Some(error)) => Err(error.into()),
            _ => Err(Error::Protocol),
        }
    }

    /// Sends a request and decodes its result.
    pub fn call_as<T: DeserializeOwned>(&mut self, request: &Request) -> Result<T, Error> {
        serde_json::from_value(self.call(request)?).map_err(|_| Error::Protocol)
    }
}
