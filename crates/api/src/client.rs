//! Blocking client of the local API.

use serde::de::DeserializeOwned;
use std::io::{BufRead, BufReader, Read, Write};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio_util::bytes::Bytes;
use tokio_util::codec::FramedRead;

use crate::api::{self, Operation, Request, Response, op};
use crate::local::{self, BlockingStream};
use airc_state::Paths;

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
    /// The daemon speaks another version of the local API.
    #[error(
        "the daemon speaks local API version {daemon}; this program speaks {}",
        api::API_VERSION
    )]
    Version {
        /// The daemon's `api_version`.
        daemon: u32,
    },
}

/// Fails unless `status` comes from a daemon of this build's local API
/// version. A client calls it once per daemon before relying on any other
/// answer.
pub fn check_version(status: &api::Status) -> Result<(), Error> {
    if status.api_version == api::API_VERSION {
        Ok(())
    } else {
        Err(Error::Version {
            daemon: status.api_version,
        })
    }
}

impl Error {
    /// Whether the daemon rejected the operation name while decoding the request.
    pub fn unknown_operation(&self, operation: &str) -> bool {
        matches!(
            self,
            Self::Api(error) if error.code == crate::api::code::INVALID_REQUEST
                && error.message.strip_prefix("unknown variant `")
                    .and_then(|detail| detail.split_once("`, expected "))
                    .is_some_and(|(variant, _)| variant == operation)
        )
    }
}

/// Checks the portable proof and returns the action signed for this exact group.
/// The daemon still checks the proof against its latest local authority evidence.
pub fn lifecycle_proof_action(
    channel: &airc_proto::ChannelId,
    bytes: &[u8],
) -> Result<airc_proto::lifecycle::LifecycleAction, api::Error> {
    let proof = airc_proto::lifecycle::LifecycleProof::from_bytes(
        bytes,
        channel,
        &airc_crypto::Registry::default(),
    )
    .map_err(|error| api::Error::invalid(error.to_string()))?;
    Ok(proof.statement().action().clone())
}

/// A connection to a daemon.
pub struct Client {
    stream: BufReader<BlockingStream>,
    /// Identity the requests act as. The daemon's own when absent.
    acting: Option<String>,
}

impl Client {
    /// Submits a signed lifecycle proof in bounded local API requests.
    /// The final response reports the selected decision and local purge state.
    pub fn submit_lifecycle_proof(
        &mut self,
        channel: airc_proto::ChannelId,
        proof: &[u8],
    ) -> Result<serde_json::Value, Error> {
        use airc_proto::lifecycle::LifecycleProofRef;
        use airc_proto::limits::LIFECYCLE_PAGE_BYTES;

        if proof.is_empty() {
            return Err(api::Error::argument("lifecycle proof").into());
        }
        let reference = LifecycleProofRef::new(channel, proof, &airc_crypto::Registry::default())
            .map_err(|error| api::Error::invalid(error.to_string()))?;
        let channel = crate::text::channel(&reference.channel);
        let digest = crate::text::hex(&reference.digest.bytes);
        let total_bytes = u32::try_from(proof.len()).expect("protocol proof limit fits u32");
        let mut offset = 0;
        while offset < total_bytes {
            let start = offset as usize;
            let end = (start + LIFECYCLE_PAGE_BYTES).min(proof.len());
            let part = &proof[start..end];
            let value = self.call(&Request::ChannelLifecycleSubmit(
                op::ChannelLifecycleSubmit {
                    channel: channel.clone(),
                    digest: digest.clone(),
                    total_bytes,
                    offset,
                    part: crate::text::hex(part),
                },
            ))?;
            let response: api::LifecycleSubmission =
                serde_json::from_value(value.clone()).map_err(|_| Error::Protocol)?;
            if (response.received as usize) < end || response.received > total_bytes {
                return Err(Error::Protocol);
            }
            if let Some(status) = response.status {
                if response.disposition.is_none()
                    || response.received != total_bytes
                    || status.channel != channel
                {
                    return Err(Error::Protocol);
                }
                return Ok(value);
            }
            offset = response.received;
        }
        Err(Error::Protocol)
    }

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
        let mut answer = Vec::new();
        let limit = local::MAX_RESPONSE_LINE as u64;
        let read = (&mut self.stream)
            .take(limit)
            .read_until(b'\n', &mut answer)?;
        if read as u64 == limit && !answer.ends_with(b"\n") {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "the daemon's response exceeds the local API line limit",
            )));
        }
        response_value(&answer, request.operation())
    }

    /// Sends a request and decodes its result.
    pub fn call_as<T: DeserializeOwned>(&mut self, request: &Request) -> Result<T, Error> {
        serde_json::from_value(self.call(request)?).map_err(|_| Error::Protocol)
    }

    /// Asks for the daemon's status and checks its local API version with
    /// [`check_version`].
    pub fn check_version(&mut self) -> Result<api::Status, Error> {
        let status: api::Status = self.call_as(&Request::Status)?;
        check_version(&status)?;
        Ok(status)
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
    let answer = exchange(&mut stream, request, identity).await?;
    async_response(answer, request.operation())
}

/// Binds a connection to a currently admitted helper and sends one request
/// over it. A daemon that cannot bind the helper never receives the request.
pub async fn call_helper(
    paths: &Paths,
    identity: &str,
    request: &Request,
) -> Result<serde_json::Value, Error> {
    let mut stream = bind_helper(paths, identity).await?;
    async_response(
        exchange(&mut stream, request, None).await?,
        request.operation(),
    )
}

/// An asynchronous connection. The buffered reader lets a relay watch for
/// input without taking a line.
type Connection = FramedRead<tokio::io::BufReader<local::Stream>, local::Lines>;

fn framed(stream: local::Stream) -> Connection {
    FramedRead::new(tokio::io::BufReader::new(stream), local::Lines::responses())
}

/// [`call`] over a connection that is already open, such as one to a daemon
/// embedded in this process. The connection ends with the request.
pub async fn call_on(stream: local::Stream, request: &Request) -> Result<serde_json::Value, Error> {
    let answer = exchange(&mut framed(stream), request, None).await?;
    async_response(answer, request.operation())
}

async fn async_connection(paths: &Paths) -> Result<Connection, Error> {
    local::connect(paths)
        .await
        .map(framed)
        .map_err(|_| Error::NotRunning(paths.dir.clone()))
}

/// Sends a request and reads its response line, or `None` if the daemon
/// closed the connection before a complete line.
async fn exchange(
    stream: &mut Connection,
    request: &Request,
    acting: Option<&str>,
) -> Result<Option<Bytes>, Error> {
    stream
        .get_mut()
        .get_mut()
        .write_all(&request_line(request, acting)?)
        .await?;
    Ok(local::next_line(stream).await?)
}

fn async_response(answer: Option<Bytes>, operation: Operation) -> Result<serde_json::Value, Error> {
    let Some(answer) = answer else {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "the daemon closed the connection before replying",
        )));
    };
    response_value(&answer, operation)
}

async fn bind_helper(paths: &Paths, identity: &str) -> Result<Connection, Error> {
    let mut stream = async_connection(paths).await?;
    let bind = Request::SubBind(op::SubBind {
        identity: identity.to_owned(),
    });
    let bound: api::Sub = serde_json::from_value(async_response(
        exchange(&mut stream, &bind, None).await?,
        bind.operation(),
    )?)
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
    input: impl AsyncBufRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<(), Error> {
    let mut stream = bind_helper(paths, identity).await?;
    let mut input = FramedRead::new(
        input,
        local::Lines::requests("the helper request exceeds the local API line limit"),
    );
    loop {
        let mut line = tokio::select! {
            biased;
            ended = relay_end(&mut stream) => return ended,
            line = local::next_line(&mut input) => match line? {
                Some(line) => Vec::from(line),
                None => return Ok(()),
            },
        };
        line.push(b'\n');
        stream.get_mut().get_mut().write_all(&line).await?;
        let Some(answer) = local::next_line(&mut stream).await? else {
            // Expiry can interrupt a daemon write. Forward only complete replies.
            return Ok(());
        };
        let mut answer = Vec::from(answer);
        answer.push(b'\n');
        tokio::select! {
            biased;
            ended = relay_end(&mut stream) => return ended,
            written = async {
                output.write_all(&answer).await?;
                output.flush().await
            } => written?,
        }
    }
}

/// A bound daemon sends nothing until the relay forwards a request.
async fn relay_end(stream: &mut Connection) -> Result<(), Error> {
    if stream.read_buffer().is_empty() && stream.get_mut().fill_buf().await?.is_empty() {
        Ok(())
    } else {
        Err(Error::Protocol)
    }
}

fn request_line(request: &Request, acting: Option<&str>) -> Result<Vec<u8>, Error> {
    // Borrow both fields of Call. Going through a Value would duplicate
    // every string, including the full attachment, before writing the line.
    #[derive(serde::Serialize)]
    struct BorrowedCall<'a> {
        #[serde(rename = "as", skip_serializing_if = "Option::is_none")]
        acting: Option<&'a str>,
        #[serde(flatten)]
        request: &'a Request,
    }
    let mut line =
        serde_json::to_vec(&BorrowedCall { acting, request }).map_err(|_| Error::Protocol)?;
    line.push(b'\n');
    Ok(line)
}

fn response_value(answer: &[u8], operation: Operation) -> Result<serde_json::Value, Error> {
    let response: Response = serde_json::from_slice(answer).map_err(|_| Error::Protocol)?;
    match response
        .into_result()
        .ok_or(Error::Protocol)?
        .map_err(Error::Api)
    {
        Err(error)
            if matches!(
                operation,
                Operation::ChannelGuide | Operation::ChannelGuideSet
            ) && error.unknown_operation(operation.as_str()) =>
        {
            Err(Error::Api(api::Error {
                code: "unsupported_daemon".into(),
                message: "this daemon does not support channel guides".into(),
                retryable: false,
            }))
        }
        answer => answer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_request_line_round_trips_with_or_without_an_override() {
        let upload = crate::attachment::Attachment {
            channel: "channel".into(),
            text: "quoted \"text\"\n".into(),
            ..Default::default()
        }
        .request(&[0, 10, 255]);
        for request in [Request::Status, upload] {
            for acting in [None, Some("helper")] {
                let line = request_line(&request, acting).unwrap();
                assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
                assert_eq!(line.last(), Some(&b'\n'));
                let call: api::Call = serde_json::from_slice(&line).unwrap();
                assert_eq!(call.acting.as_deref(), acting);
                assert_eq!(call.request, request);
            }
        }
    }

    fn test_socket() -> (tempfile::TempDir, Paths, local::Listener) {
        #[cfg(unix)]
        let temporary = tempfile::tempdir_in("/tmp").unwrap();
        #[cfg(not(unix))]
        let temporary = tempfile::tempdir().unwrap();
        let paths = Paths::at(temporary.path());
        let listener = local::Listener::bind(&paths).unwrap();
        (temporary, paths, listener)
    }

    fn status(api_version: u32) -> api::Status {
        serde_json::from_value(serde_json::json!({
            "api_version": api_version, "pid": 1, "endpoint": "00", "identity": "i",
            "owner": "o", "contact": "c", "addr": "a", "relays": [],
            "connected": 0, "channels": 0,
        }))
        .unwrap()
    }

    #[test]
    fn only_a_daemon_of_the_same_api_version_passes_the_check() {
        assert!(check_version(&status(api::API_VERSION)).is_ok());
        let error = check_version(&status(api::API_VERSION + 1)).unwrap_err();
        assert!(matches!(error, Error::Version { daemon } if daemon == api::API_VERSION + 1));
        let expected = format!("version {}", api::API_VERSION + 1);
        assert!(error.to_string().contains(&expected), "{error}");
    }

    #[test]
    fn pre_guide_daemons_report_the_missing_operation_as_unsupported() {
        for guide in [Operation::ChannelGuide, Operation::ChannelGuideSet] {
            let response = serde_json::json!({
                "ok": false,
                "error": {
                    "code": crate::api::code::INVALID_REQUEST,
                    "message": format!("unknown variant `{}`, expected `status`", guide.as_str()),
                    "retryable": false,
                }
            })
            .to_string();
            let error = response_value(response.as_bytes(), guide).unwrap_err();
            assert!(
                matches!(error, Error::Api(error) if error.code == "unsupported_daemon"
                    && error.message == "this daemon does not support channel guides"
                    && !error.retryable)
            );
            let unrelated = response_value(response.as_bytes(), Operation::Status).unwrap_err();
            assert!(unrelated.unknown_operation(guide.as_str()));
        }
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
