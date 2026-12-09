//! Trusted and helper-bound local API connections.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::watch;
use tokio_util::codec::FramedRead;

use super::{Answer, Request, Shared, api, local, now, result};
use api::{Call, Response};

/// How long to try replying before shutting down for a local stop request.
const STOP_REPLY_WAIT: Duration = Duration::from_secs(1);

struct Connection {
    /// The buffered reader lets a bound connection watch for input
    /// without taking a line.
    stream: FramedRead<BufReader<local::Stream>, local::Lines>,
    bound: bool,
}

struct Bound {
    actor: Arc<Shared>,
    expires: watch::Receiver<u64>,
    sub: Value,
}

impl Connection {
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
                .map_err(|error| api::Error::new("invalid_request", error.to_string())),
        )
    }

    async fn write(&mut self, outcome: Result<Answer, api::Error>) -> std::io::Result<()> {
        let bytes = response_line(outcome);
        self.stream.get_mut().get_mut().write_all(&bytes).await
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

/// The response line for `outcome`, with its newline. JSON text of a
/// result is placed where `Response` serializes its value.
fn response_line(outcome: Result<Answer, api::Error>) -> Vec<u8> {
    let mut bytes = match outcome {
        Ok(Answer::Text(text)) => {
            let mut bytes = Vec::with_capacity(text.len() + 24);
            bytes.extend_from_slice(br#"{"ok":true,"result":"#);
            bytes.extend_from_slice(&text);
            bytes.push(b'}');
            bytes
        }
        Ok(Answer::Value(value)) => {
            serde_json::to_vec(&Response::from(Ok(value))).expect("response serializes")
        }
        Err(error) => serde_json::to_vec(&Response::from(Err(error))).expect("response serializes"),
    };
    bytes.push(b'\n');
    bytes
}

/// Completes at expiry or when the daemon forgets the admission. Renewal
/// moves the deadline without granting a new connection or identity.
async fn admission_ended(mut expires: watch::Receiver<u64>) {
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
        let waits =
            request.waits() || matches!(request, Request::Changes { wait_ms, .. } if *wait_ms > 0);
        (!waits).then_some(admitted)
    }

    /// Counts a request whose dispatch returned as in progress until its
    /// answer is written.
    fn answering(&self, busy: Option<InProgress>) -> InProgress {
        busy.unwrap_or_else(|| self.in_progress())
    }

    fn bind(self: &Arc<Self>, identity: &str) -> Result<Bound, api::Error> {
        let actor = self.as_identity(Some(identity))?;
        let mut core = actor.core();
        let expires = actor.active_helper(&mut core)?.admission.subscribe();
        let sub = result(actor.sub_out(&mut core, &actor.me).expect("active helper"))?;
        drop(core);
        Ok(Bound {
            actor,
            expires,
            sub,
        })
    }

    async fn dispatch(self: &Arc<Self>, mut request: Request) -> Result<Answer, api::Error> {
        let local = super::requests::classify(&mut request).changes_local_state;
        let reminder_changed = matches!(request, Request::MessageSave { .. });
        let outcome = self.handle(request).await;
        if local && outcome.is_ok() {
            self.touch();
            if reminder_changed {
                self.publish_addresses([self.me.clone()]);
            }
        }
        outcome
    }

    async fn reply(
        self: &Arc<Self>,
        connection: &mut Connection,
        outcome: Result<Answer, api::Error>,
        stop: bool,
    ) -> bool {
        let outcome = self.flush_outcome(outcome);
        if stop {
            let _ = tokio::time::timeout(STOP_REPLY_WAIT, connection.write(outcome)).await;
            self.stop.notify_one();
            return false;
        }
        connection.write(outcome).await.is_ok()
    }

    fn flush_outcome(
        self: &Arc<Self>,
        outcome: Result<Answer, api::Error>,
    ) -> Result<Answer, api::Error> {
        if self.flush() {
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
        sub: Value,
    ) {
        let outcome = self.flush_outcome(Ok(sub.into()));
        if !self.binding_active(admission) || connection.write(outcome).await.is_err() {
            return;
        }
        while let Some(call) = connection.read().await {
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
                    "invalid_request",
                    "a helper connection cannot override its identity",
                )),
                Ok(Call {
                    request:
                        Request::MessageRead {
                            limit: Some(limit), ..
                        }
                        | Request::MessageWait {
                            limit: Some(limit), ..
                        },
                    ..
                }) if limit > super::DEFAULT_LIMIT => Err(api::Error::argument("limit")),
                Ok(call) => {
                    let dispatching = self.dispatching(&call.request, admitted);
                    let outcome = tokio::select! {
                        biased;
                        outcome = self.dispatch(call.request) => outcome,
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
            if !self.binding_active(admission) || connection.write(outcome).await.is_err() {
                return;
            }
            drop(busy);
        }
    }

    pub(super) async fn serve(self: Arc<Self>, stream: local::Stream) {
        let mut connection = Connection::new(stream);
        while let Some(call) = connection.read().await {
            // Read after a restart began: the connection ends unanswered.
            let Some(admitted) = self.admitted() else {
                return;
            };
            let mut stop = false;
            let mut busy = None;
            let outcome = match call {
                Ok(Call {
                    acting,
                    request: Request::SubBind { identity },
                }) => match if acting.is_none() {
                    self.bind(&identity)
                } else {
                    Err(api::Error::new(
                        "invalid_request",
                        "sub_bind requires a trusted connection without as",
                    ))
                } {
                    Ok(Bound {
                        actor,
                        expires,
                        sub,
                    }) => {
                        // A bound connection is not a request in progress.
                        drop(admitted);
                        connection.bound = true;
                        tokio::select! {
                            biased;
                            () = admission_ended(expires.clone()) => {},
                            () = actor.serve_bound(&mut connection, &expires, sub) => {},
                        }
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
                        let outcome = actor.dispatch(call.request).await;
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

    #[test]
    fn a_result_as_text_gives_the_line_of_its_value() {
        let value = json!({ "b": [1, 2.5, null], "a": "\u{1}" });
        let mut line = serde_json::to_vec(&Response::from(Ok(value.clone()))).unwrap();
        line.push(b'\n');
        let text = serde_json::to_vec(&value).unwrap();
        assert_eq!(response_line(Ok(Answer::Text(text))), line);
        assert_eq!(response_line(Ok(Answer::Value(value))), line);
        let error = api::Error::argument("limit");
        assert!(response_line(Err(error)).starts_with(br#"{"ok":false,"error":"#));
    }
}
