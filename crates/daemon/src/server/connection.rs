//! Trusted and helper-bound local API connections.

use std::sync::Arc;
use std::time::Duration;

use airc_proto::ChannelId;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{OwnedSemaphorePermit, watch};
use tokio::task::JoinSet;
use tokio_util::codec::FramedRead;

use super::{Answer, Request, Shared, api, local, node_error, now, result};
use api::{Call, Response};

/// How long to try writing the last reply before closing a connection.
const FINAL_REPLY_WAIT: Duration = Duration::from_secs(1);

/// Local connections served at once, trusted and bound alike. A connection
/// accepted beyond them takes a place in the reserve.
pub const MAX_LOCAL_CONNECTIONS: usize = 64;
/// Connections accepted beyond [`MAX_LOCAL_CONNECTIONS`] that answer
/// `status` and `stop` only. Beyond them a connection is closed at once.
pub(super) const RESERVED_CONNECTIONS: usize = 4;
/// Requests a reserved connection reads before it closes.
const RESERVED_REQUESTS: usize = 8;
/// How long a reserved connection waits for each request line.
const RESERVED_IDLE: Duration = Duration::from_secs(2);
/// How long a connection of the budget waits for its first request line.
/// A connection that sends none gives its place back.
pub(super) const FIRST_REQUEST_WAIT: Duration = Duration::from_secs(5);
/// Bound connections one helper holds at once, out of the budget.
pub(super) const MAX_BOUND_PER_HELPER: usize = 4;

/// Whether the daemon accepts local connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Accepting {
    /// New connections are served.
    Open,
    /// A restart began: new connections fail, those open go on.
    Draining,
    /// The daemon stops: every connection ends.
    Closed,
}

/// The failure of a request on a reserved connection other than `status`
/// and `stop`.
fn connection_limit() -> api::Error {
    api::Error {
        code: "connection_limit".to_owned(),
        message: format!(
            "the daemon serves its limit of {MAX_LOCAL_CONNECTIONS} local connections; \
             this connection answers only status and stop"
        ),
        retryable: true,
    }
}

/// Accepts local connections until `accepting` is closed, within the
/// connection budget: [`MAX_LOCAL_CONNECTIONS`] served in full, then
/// [`RESERVED_CONNECTIONS`] that answer `status` and `stop`, then none.
/// Every connection ends when this returns.
pub(super) async fn accept(
    shared: Arc<Shared>,
    listener: local::Listener,
    mut accepting: watch::Receiver<Accepting>,
) {
    let reserve = Arc::new(tokio::sync::Semaphore::new(RESERVED_CONNECTIONS));
    let mut connections = JoinSet::new();
    let mut listener = Some(listener);
    loop {
        tokio::select! {
            connection = async { listener.as_ref().expect("listening").accept().await },
                if listener.is_some() => {
                let Ok(stream) = connection else { continue };
                let budget = Arc::clone(&shared.local_connections);
                if let Ok(permit) = budget.try_acquire_owned() {
                    connections.spawn(Arc::clone(&shared).serve_counted(stream, permit));
                } else if let Ok(permit) = Arc::clone(&reserve).try_acquire_owned() {
                    connections.spawn(Arc::clone(&shared).serve_reserved(stream, permit));
                } else {
                    tracing::debug!("local connection closed: budget and reserve used up");
                }
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
            changed = accepting.changed() => {
                let state = *accepting.borrow_and_update();
                if changed.is_err() || state == Accepting::Closed {
                    break;
                }
                if state == Accepting::Draining {
                    listener = None;
                }
            }
        }
    }
    drop(listener);
    connections.shutdown().await;
}

struct Connection {
    /// The buffered reader lets a bound connection watch for input
    /// without taking a line.
    stream: FramedRead<BufReader<local::Stream>, local::Lines>,
    bound: bool,
}

struct Bound {
    actor: Arc<Shared>,
    channel: ChannelId,
    expires: watch::Receiver<u64>,
    sub: Value,
    _place: BoundPlace,
}

/// One of a helper's [`MAX_BOUND_PER_HELPER`] bound connections, held
/// until dropped.
struct BoundPlace {
    inner: Arc<super::Inner>,
    helper: airc_crypto::PublicKey,
}

impl Drop for BoundPlace {
    fn drop(&mut self) {
        let mut bound = self.inner.bound.lock().expect("bound connections");
        if let Some(count) = bound.get_mut(&self.helper) {
            *count -= 1;
            if *count == 0 {
                bound.remove(&self.helper);
            }
        }
    }
}

impl Connection {
    async fn write_bound(
        &mut self,
        admission: &watch::Receiver<u64>,
        outcome: Result<Answer, api::Error>,
    ) -> bool {
        tokio::select! {
            biased;
            () = admission_ended(admission.clone()) => false,
            written = self.write(outcome) => written.is_ok(),
        }
    }

    fn new(stream: local::Stream) -> Self {
        Self {
            stream: FramedRead::new(
                BufReader::new(stream),
                local::Lines::requests("the request exceeds the local API line limit"),
            ),
            bound: false,
        }
    }

    /// The next request, or `None` at the end of input or after a line
    /// over [`local::MAX_REQUEST_LINE`], which ends the connection.
    async fn read(&mut self) -> Option<Result<Call, api::Error>> {
        let line = local::next_line(&mut self.stream).await.ok()??;
        Some(
            serde_json::from_slice(&line)
                .map_err(|error| api::Error::new(api::code::INVALID_REQUEST, error.to_string())),
        )
    }

    async fn write(&mut self, outcome: Result<Answer, api::Error>) -> std::io::Result<()> {
        let stream = self.stream.get_mut().get_mut();
        // Keep small replies in one write. A large pre-encoded result can
        // cross the socket without copying it into another line buffer.
        if let Ok(Answer::Text(text, identities)) = outcome {
            if text.len() >= 64 * 1024 {
                stream.write_all(RESULT_PREFIX).await?;
                stream.write_all(&text).await?;
                stream.write_all(&line_end(identities.as_deref())).await?;
            } else {
                stream
                    .write_all(&text_line(&text, identities.as_deref()))
                    .await?;
            }
            super::sorted_json::give_back(text);
            return Ok(());
        }
        stream.write_all(&response_line(outcome)).await
    }

    /// Completes when the client sends anything or closes the connection.
    async fn input_arrives(&mut self) {
        if self.stream.read_buffer().is_empty() {
            let _ = self.stream.get_mut().fill_buf().await;
        }
    }
}

#[cfg(windows)]
impl Drop for Connection {
    fn drop(&mut self) {
        if self.bound {
            // Disconnect even if the helper is holding unread replies.
            let local::Stream::NamedPipe(pipe) = self.stream.get_ref().get_ref();
            pipe.inner().assume_flushed();
        }
    }
}

const RESULT_PREFIX: &[u8] = br#"{"ok":true,"result":"#;

/// The response line for `outcome`, with its newline. JSON text of a
/// result is placed where `Response` serializes its value.
fn response_line(outcome: Result<Answer, api::Error>) -> Vec<u8> {
    let mut bytes = match outcome {
        Ok(Answer::Text(text, identities)) => return text_line(&text, identities.as_deref()),
        Ok(Answer::Value(value)) => {
            serde_json::to_vec(&Response::from(Ok(value))).expect("response serializes")
        }
        Err(error) => serde_json::to_vec(&Response::from(Err(error))).expect("response serializes"),
    };
    bytes.push(b'\n');
    bytes
}

/// The response line, with its newline, of a result given as JSON text
/// and the identities it names.
fn text_line(text: &[u8], identities: Option<&[String]>) -> Vec<u8> {
    let end = line_end(identities);
    let mut bytes = Vec::with_capacity(RESULT_PREFIX.len() + text.len() + end.len());
    bytes.extend_from_slice(RESULT_PREFIX);
    bytes.extend_from_slice(text);
    bytes.extend_from_slice(&end);
    bytes
}

/// What follows a result's text on its line: the table of identities it
/// names, if any, the end of the response and the newline.
fn line_end(identities: Option<&[String]>) -> Vec<u8> {
    let mut end = Vec::new();
    if let Some(identities) = identities {
        end.extend_from_slice(br#","identities":"#);
        end.extend(serde_json::to_vec(identities).expect("strings serialize"));
    }
    end.extend_from_slice(b"}\n");
    end
}

/// Completes at expiry or when the daemon forgets the admission. Renewal
/// moves the deadline without granting a new connection or identity.
pub(super) async fn admission_ended(mut expires: watch::Receiver<u64>) {
    loop {
        let remaining = expires.borrow_and_update().saturating_sub(now());
        if remaining == 0 {
            return;
        }
        tokio::select! {
            biased;
            changed = expires.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = tokio::time::sleep(Duration::from_millis(remaining)) => {}
        }
    }
}

/// A request in progress that a restart lets finish. Counted in
/// `Inner::requests` until dropped.
pub(super) struct InProgress(Arc<super::Inner>);

impl Drop for InProgress {
    fn drop(&mut self) {
        self.0.requests.send_modify(|requests| requests.count -= 1);
    }
}

impl Shared {
    /// Counts a request as in progress until the guard is dropped.
    fn in_progress(&self) -> InProgress {
        self.requests.send_modify(|requests| requests.count += 1);
        InProgress(Arc::clone(&self.inner))
    }

    /// Counts a request just read as in progress, unless a restart began:
    /// then `None`, and the request is dropped without effect. Counting and
    /// the check are one step, so that a restart either sees the request
    /// in progress or the request sees the restart.
    fn admitted(&self) -> Option<InProgress> {
        let mut admitted = false;
        self.requests.send_if_modified(|requests| {
            admitted = !requests.draining;
            requests.count += usize::from(admitted);
            admitted
        });
        admitted.then(|| InProgress(Arc::clone(&self.inner)))
    }

    /// Counts `request`, `admitted` as read, as in progress from its
    /// dispatch, unless it may wait for an entry or a change: a restart
    /// ends such a wait as `stop` does. [`Self::answering`] counts it once
    /// its dispatch returns.
    fn dispatching(&self, request: &Request, admitted: InProgress) -> Option<InProgress> {
        (!request.waits()).then_some(admitted)
    }

    /// Counts a request whose dispatch returned as in progress until its
    /// answer is written.
    fn answering(&self, busy: Option<InProgress>) -> InProgress {
        busy.unwrap_or_else(|| self.in_progress())
    }

    fn bind(self: &Arc<Self>, identity: &str) -> Result<Bound, api::Error> {
        let actor = self.as_identity(Some(identity))?;
        let mut core = actor.core();
        let held = actor.active_helper(&mut core)?;
        let channel = held.channel.clone();
        let expires = held.admission.subscribe();
        let sub = result(actor.sub_out(&mut core, &actor.me).expect("active helper"))?;
        drop(core);
        let mut bound = self.bound.lock().expect("bound connections");
        let count = bound.entry(actor.me.clone()).or_default();
        if *count >= MAX_BOUND_PER_HELPER {
            return Err(api::Error {
                code: "connection_limit".to_owned(),
                message: format!(
                    "the helper holds its limit of {MAX_BOUND_PER_HELPER} bound connections"
                ),
                retryable: true,
            });
        }
        *count += 1;
        drop(bound);
        let place = BoundPlace {
            inner: Arc::clone(&self.inner),
            helper: actor.me.clone(),
        };
        Ok(Bound {
            actor,
            channel,
            expires,
            sub,
            _place: place,
        })
    }

    async fn reply(
        self: &Arc<Self>,
        connection: &mut Connection,
        outcome: Result<Answer, api::Error>,
        stop: bool,
    ) -> bool {
        let outcome = self.flush_outcome(outcome);
        if stop {
            let _ = tokio::time::timeout(FINAL_REPLY_WAIT, connection.write(outcome)).await;
            self.stop.notify_one();
            return false;
        }
        connection.write(outcome).await.is_ok()
    }

    fn flush_outcome(
        self: &Arc<Self>,
        outcome: Result<Answer, api::Error>,
    ) -> Result<Answer, api::Error> {
        if self.flush()
            || outcome
                .as_ref()
                .is_err_and(|error| error.code == super::compact::JOURNAL_FAILED)
        {
            outcome
        } else {
            Err(super::journal_failed())
        }
    }

    fn binding_active(&self, admission: &watch::Receiver<u64>) -> bool {
        let mut core = self.core();
        admission.has_changed().is_ok() && self.active_helper(&mut core).is_ok()
    }

    async fn serve_bound(
        self: Arc<Self>,
        connection: &mut Connection,
        admission: &watch::Receiver<u64>,
        channel: &ChannelId,
        sub: Value,
    ) {
        let outcome = self.flush_outcome(Ok(sub.into()));
        if !self.binding_active(admission) || !connection.write_bound(admission, outcome).await {
            return;
        }
        loop {
            let call = tokio::select! {
                biased;
                () = admission_ended(admission.clone()) => return,
                call = connection.read() => call,
            };
            let Some(call) = call else { return };
            let Some(admitted) = self.admitted() else {
                return;
            };
            if !self.binding_active(admission) {
                return;
            }
            let mut busy = None;
            let outcome = match call {
                Ok(Call {
                    acting: Some(_), ..
                }) => Err(api::Error::new(
                    api::code::INVALID_REQUEST,
                    "a helper connection cannot override its identity",
                )),
                Ok(Call {
                    request:
                        Request::MessageRead(api::op::MessageRead {
                            limit: Some(limit), ..
                        })
                        | Request::MessageWait(api::op::MessageWait {
                            limit: Some(limit), ..
                        }),
                    ..
                }) if limit > api::MAX_PAGE => Err(api::Error::argument("limit")),
                Ok(call) => {
                    let group_wait = matches!(call.request,
                        Request::MessageRead(api::op::MessageRead { wait_ms, .. }) if wait_ms > 0);
                    let dispatching = self.dispatching(&call.request, admitted);
                    let outcome = tokio::select! {
                        biased;
                        outcome = self.dispatch(call.request) => outcome,
                        () = admission_ended(admission.clone()) => {
                            if !group_wait {
                                return;
                            }
                            match self.core().node.require_lifecycle_writable(channel) {
                                Err(error) => Err(node_error(error)),
                                Ok(()) => return,
                            }
                        }
                        // A bound request and response are sequential. EOF or
                        // an unsolicited request during a wait ends the
                        // connection.
                        () = connection.input_arrives() => return,
                    };
                    busy = Some(self.answering(dispatching));
                    outcome
                }
                Err(error) => Err(error),
            };
            let outcome = self.flush_outcome(outcome);
            let active = self.binding_active(admission);
            let terminal = outcome.as_ref().is_err_and(|error| {
                matches!(
                    error.code.as_str(),
                    api::code::ARCHIVED_CHANNEL | api::code::DELETED_CHANNEL
                )
            });
            // An already authorized request may receive the decision that
            // ended the binding. Returning data requires current admission.
            if terminal && !active {
                let _ = tokio::time::timeout(FINAL_REPLY_WAIT, connection.write(outcome)).await;
                return;
            }
            if !active || !connection.write_bound(admission, outcome).await {
                return;
            }
            drop(busy);
        }
    }

    /// [`Self::serve`], holding a place of the connection budget until the
    /// connection ends.
    async fn serve_counted(self: Arc<Self>, stream: local::Stream, place: OwnedSemaphorePermit) {
        self.serve(stream).await;
        drop(place);
    }

    /// Serves a connection accepted while the budget is used up, holding a
    /// place of the reserve: up to [`RESERVED_REQUESTS`] requests, each
    /// read within [`RESERVED_IDLE`]. `status` and `stop` are answered,
    /// every other request fails with `connection_limit`.
    async fn serve_reserved(self: Arc<Self>, stream: local::Stream, place: OwnedSemaphorePermit) {
        let mut connection = Connection::new(stream);
        for _ in 0..RESERVED_REQUESTS {
            let Ok(Some(call)) = tokio::time::timeout(RESERVED_IDLE, connection.read()).await
            else {
                break;
            };
            let Some(admitted) = self.admitted() else {
                break;
            };
            let mut stop = false;
            let outcome = match call {
                Ok(call) if matches!(call.request, Request::Status | Request::Stop) => {
                    match self.as_identity(call.acting.as_deref()) {
                        Ok(actor) => {
                            let stopping = matches!(call.request, Request::Stop);
                            let outcome = actor.dispatch(call.request).await;
                            stop = stopping && outcome.is_ok();
                            outcome
                        }
                        Err(error) => Err(error),
                    }
                }
                Ok(_) => Err(connection_limit()),
                Err(error) => Err(error),
            };
            let replied = self.reply(&mut connection, outcome, stop).await;
            drop(admitted);
            if !replied {
                break;
            }
        }
        drop(place);
    }

    async fn serve(self: Arc<Self>, stream: local::Stream) {
        let mut connection = Connection::new(stream);
        let mut first = true;
        loop {
            // A connection that sends no request gives its place back.
            let call = if std::mem::take(&mut first) {
                match tokio::time::timeout(FIRST_REQUEST_WAIT, connection.read()).await {
                    Ok(call) => call,
                    Err(_) => return,
                }
            } else {
                connection.read().await
            };
            let Some(call) = call else {
                return;
            };
            // Read after a restart began: the connection ends unanswered.
            let Some(admitted) = self.admitted() else {
                return;
            };
            let mut stop = false;
            let mut busy = None;
            let outcome = match call {
                Ok(Call {
                    acting,
                    request: Request::SubBind(api::op::SubBind { identity }),
                }) => match if acting.is_none() {
                    self.bind(&identity)
                } else {
                    Err(api::Error::new(
                        api::code::INVALID_REQUEST,
                        "sub_bind requires a trusted connection without as",
                    ))
                } {
                    Ok(Bound {
                        actor,
                        channel,
                        expires,
                        sub,
                        _place,
                    }) => {
                        // A bound connection is not a request in progress.
                        drop(admitted);
                        connection.bound = true;
                        actor
                            .serve_bound(&mut connection, &expires, &channel, sub)
                            .await;
                        return;
                    }
                    Err(error) => {
                        self.reply(&mut connection, Err(error), false).await;
                        return;
                    }
                },
                Ok(call) => match self.as_identity(call.acting.as_deref()) {
                    Ok(actor) => {
                        let dispatching = self.dispatching(&call.request, admitted);
                        let stopping = matches!(call.request, Request::Stop);
                        let cancel_on_input = matches!(call.request,
                            Request::InboxWait(api::op::InboxWait { wait_ms, .. }) | Request::ChannelArchivePreview(api::op::ChannelArchivePreview { wait_ms, .. })
                            if wait_ms > 0);
                        let outcome = tokio::select! {
                            biased;
                            outcome = actor.dispatch(call.request) => outcome,
                            () = connection.input_arrives(), if cancel_on_input => return,
                        };
                        busy = Some(self.answering(dispatching));
                        stop = stopping && outcome.is_ok();
                        outcome
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            let replied = self.reply(&mut connection, outcome, stop).await;
            drop(busy);
            if !replied {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Answer, Response, api, response_line};

    #[cfg(unix)]
    #[tokio::test]
    async fn consecutive_results_across_the_split_write_boundary() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let (socket, peer) = tokio::net::UnixStream::pair().unwrap();
        let mut connection = super::Connection::new(socket);
        let mut reader = BufReader::new(peer);
        for size in [65_535, 65_536, 65_537, 8] {
            let value = json!("a".repeat(size - 2));
            let text = serde_json::to_vec(&value).unwrap();
            let mut line = Vec::new();
            let (written, read) = tokio::join!(
                connection.write(Ok(Answer::Text(text, None))),
                reader.read_until(b'\n', &mut line)
            );
            written.unwrap();
            read.unwrap();
            assert_eq!(line, response_line(Ok(Answer::Value(value))));
        }
    }

    #[test]
    fn a_result_as_text_gives_the_line_of_its_value() {
        let value = json!({ "b": [1, 2.5, null], "a": "\u{1}" });
        let mut line = serde_json::to_vec(&Response::from(Ok(value.clone()))).unwrap();
        line.push(b'\n');
        let text = serde_json::to_vec(&value).unwrap();
        assert_eq!(response_line(Ok(Answer::Text(text, None))), line);
        assert_eq!(response_line(Ok(Answer::Value(value))), line);
        let error = api::Error::argument("limit");
        assert!(response_line(Err(error)).starts_with(br#"{"ok":false,"error":"#));
    }
}
