//! Blocking client of the local API.

use serde::de::DeserializeOwned;
use std::io::{BufRead, BufReader, Write};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::api::{self, Request, Response};
use crate::local::{self, BlockingStream};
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

impl Error {
    /// Whether the daemon rejected the operation name while decoding the request.
    pub fn unknown_operation(&self, operation: &str) -> bool {
        matches!(
            self,
            Self::Api(error) if error.code == "invalid_request"
                && error.message.strip_prefix("unknown variant `")
                    .and_then(|detail| detail.split_once("`, expected "))
                    .is_some_and(|(variant, _)| variant == operation)
        )
    }
}

/// A connection to a daemon.
pub struct Client {
    stream: BufReader<BlockingStream>,
    /// Identity the requests act as. The daemon's own when absent.
    acting: Option<String>,
}

impl Client {
    /// Connects to the daemon of a state directory.
    pub fn connect(paths: &Paths) -> Result<Self, Error> {
        let stream =
            local::connect_blocking(paths).map_err(|_| Error::NotRunning(paths.dir.clone()))?;
        Ok(Self {
            stream: BufReader::new(stream),
            acting: None,
        })
    }

    /// Makes every later request act as `identity`: the token of the
    /// daemon's own identity or of a sub-identity it holds.
    #[must_use]
    pub fn acting(mut self, identity: Option<String>) -> Self {
        self.acting = identity;
        self
    }

    /// A second handle on the connection. Shutting it down from another
    /// thread ends a call that is waiting for its answer.
    #[cfg(unix)]
    pub fn handle(&self) -> std::io::Result<std::os::unix::net::UnixStream> {
        self.stream.get_ref().try_clone()
    }

    /// Sends a request and returns its result as JSON.
    pub fn call(&mut self, request: &Request) -> Result<serde_json::Value, Error> {
        let line = request_line(request, self.acting.as_deref())?;
        self.stream.get_mut().write_all(&line)?;
        let mut answer = String::new();
        self.stream.read_line(&mut answer)?;
        response_value(&answer)
    }

    /// Sends a request and decodes its result.
    pub fn call_as<T: DeserializeOwned>(&mut self, request: &Request) -> Result<T, Error> {
        serde_json::from_value(self.call(request)?).map_err(|_| Error::Protocol)
    }
}

/// Opens a connection for one asynchronous request. Dropping the future
/// closes the connection, including while waiting on the daemon.
pub async fn call(paths: &Paths, request: &Request) -> Result<serde_json::Value, Error> {
    call_as(paths, None, request).await
}

/// [`call`] acting as `identity`: the token of the daemon's own identity or
/// of a sub-identity it holds.
pub async fn call_as(
    paths: &Paths,
    identity: Option<&str>,
    request: &Request,
) -> Result<serde_json::Value, Error> {
    let mut stream = async_connection(paths).await?;
    response_value(&exchange(&mut stream, request, identity).await?)
}

/// Binds a connection to a currently admitted helper and sends one request
/// over it. A daemon that cannot bind the helper never receives the request.
pub async fn call_helper(
    paths: &Paths,
    identity: &str,
    request: &Request,
) -> Result<serde_json::Value, Error> {
    let mut stream = bind_helper(paths, identity).await?;
    bound_response(&exchange(&mut stream, request, None).await?)
}

async fn async_connection(paths: &Paths) -> Result<tokio::io::BufReader<local::Stream>, Error> {
    local::connect(paths)
        .await
        .map(tokio::io::BufReader::new)
        .map_err(|_| Error::NotRunning(paths.dir.clone()))
}

async fn exchange(
    stream: &mut tokio::io::BufReader<local::Stream>,
    request: &Request,
    acting: Option<&str>,
) -> Result<String, Error> {
    stream
        .get_mut()
        .write_all(&request_line(request, acting)?)
        .await?;
    let mut answer = String::new();
    stream.read_line(&mut answer).await?;
    Ok(answer)
}

fn bound_response(answer: &str) -> Result<serde_json::Value, Error> {
    if !answer.ends_with('\n') {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "the daemon closed the connection before replying",
        )));
    }
    response_value(answer)
}

async fn bind_helper(
    paths: &Paths,
    identity: &str,
) -> Result<tokio::io::BufReader<local::Stream>, Error> {
    let mut stream = async_connection(paths).await?;
    let bind = Request::SubBind {
        identity: identity.to_owned(),
    };
    let bound: api::Sub =
        serde_json::from_value(bound_response(&exchange(&mut stream, &bind, None).await?)?)
            .map_err(|_| Error::Protocol)?;
    let canonical = crate::text::parse_identity(identity).map(|key| crate::text::identity(&key));
    if canonical.as_deref() != Some(&bound.identity) || !bound.member {
        return Err(Error::Protocol);
    }
    Ok(stream)
}

/// Binds a trusted daemon connection to `identity` before reading any
/// requests from `input`. Relays local API JSON lines until input ends or
/// the bound connection closes. Request-level refusals are response lines.
pub async fn relay_helper(
    paths: &Paths,
    identity: &str,
    mut input: impl AsyncBufRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<(), Error> {
    let mut stream = bind_helper(paths, identity).await?;
    let mut answer = String::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        tokio::select! {
            biased;
            ended = relay_end(&mut stream) => return ended,
            count = local::read_helper_line(&mut input, &mut line) => {
                if count? == 0 {
                    return Ok(());
                }
            }
        }
        if !line.ends_with(b"\n") {
            line.push(b'\n');
        }
        stream.get_mut().write_all(&line).await?;
        answer.clear();
        stream.read_line(&mut answer).await?;
        if !answer.ends_with('\n') {
            // Expiry can interrupt a daemon write. Forward only complete replies.
            return Ok(());
        }
        tokio::select! {
            biased;
            ended = relay_end(&mut stream) => return ended,
            written = async {
                output.write_all(answer.as_bytes()).await?;
                output.flush().await
            } => written?,
        }
    }
}

/// A bound daemon sends nothing until the relay forwards a request.
async fn relay_end(stream: &mut (impl AsyncBufRead + Unpin)) -> Result<(), Error> {
    if stream.fill_buf().await?.is_empty() {
        Ok(())
    } else {
        Err(Error::Protocol)
    }
}

fn request_line(request: &Request, acting: Option<&str>) -> Result<Vec<u8>, Error> {
    let mut value = serde_json::to_value(request).map_err(|_| Error::Protocol)?;
    if let (Some(identity), Some(object)) = (acting, value.as_object_mut()) {
        object.insert("as".to_owned(), identity.into());
    }
    let mut line = serde_json::to_vec(&value).map_err(|_| Error::Protocol)?;
    line.push(b'\n');
    Ok(line)
}

fn response_value(answer: &str) -> Result<serde_json::Value, Error> {
    let response: Response = serde_json::from_str(answer).map_err(|_| Error::Protocol)?;
    match (response.ok, response.result, response.error) {
        (true, Some(result), _) => Ok(result),
        (false, _, Some(error)) => Err(error.into()),
        _ => Err(Error::Protocol),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_socket() -> (tempfile::TempDir, Paths, local::Listener) {
        #[cfg(unix)]
        let temporary = tempfile::tempdir_in("/tmp").unwrap();
        #[cfg(not(unix))]
        let temporary = tempfile::tempdir().unwrap();
        let paths = Paths::at(temporary.path());
        let listener = local::Listener::bind(&paths).unwrap();
        (temporary, paths, listener)
    }

    #[tokio::test]
    async fn helper_relay_never_forwards_input_when_binding_is_unsupported() {
        let (_directory, paths, listener) = test_socket();
        let helper = format!("0001:{}", "11".repeat(32));
        let received = async {
            let mut daemon = tokio::io::BufReader::new(listener.accept().await.unwrap());
            let mut line = String::new();
            daemon.read_line(&mut line).await.unwrap();
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(
                request,
                serde_json::json!({"op": "sub_bind", "identity": helper})
            );
            daemon.get_mut().write_all(b"{\"ok\":false,\"error\":{\"code\":\"invalid_request\",\"message\":\"unknown variant `sub_bind`, expected `status`\",\"retryable\":false}}\n").await.unwrap();
            line.clear();
            assert_eq!(daemon.read_line(&mut line).await.unwrap(), 0, "{line}");
        };
        let mut output = Vec::new();
        let relay = relay_helper(
            &paths,
            &helper,
            b"{\"op\":\"status\"}\n".as_slice(),
            &mut output,
        );
        let (outcome, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(relay, received)
        })
        .await
        .unwrap();
        assert!(outcome.unwrap_err().unknown_operation("sub_bind"));
        assert!(output.is_empty());
    }

    #[tokio::test]
    async fn helper_relay_discards_a_reply_interrupted_by_connection_close() {
        let (_directory, paths, listener) = test_socket();
        let helper = format!("0001:{}", "11".repeat(32));
        let daemon = async {
            let mut stream = tokio::io::BufReader::new(listener.accept().await.unwrap());
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let result = api::Sub {
                identity: helper.clone(),
                channel: "ch:fixture".into(),
                issuer: helper.clone(),
                expires_ms: 60_000,
                remaining_ms: 60_000,
                member: true,
            };
            let response = serde_json::json!({"ok": true, "result": result});
            stream
                .get_mut()
                .write_all(format!("{response}\n").as_bytes())
                .await
                .unwrap();
            line.clear();
            stream.read_line(&mut line).await.unwrap();
            let request: Request = serde_json::from_str(&line).unwrap();
            assert!(matches!(request, Request::Status));
            stream.get_mut().write_all(b"{\"ok\":true,").await.unwrap();
        };
        let mut output = Vec::new();
        let relay = relay_helper(
            &paths,
            &helper,
            b"{\"op\":\"status\"}\n".as_slice(),
            &mut output,
        );
        let (outcome, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(relay, daemon)
        })
        .await
        .unwrap();
        outcome.unwrap();
        assert!(output.is_empty());
    }
}
