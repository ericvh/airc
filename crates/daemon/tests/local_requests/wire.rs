//! A persistent local socket for scenarios that split requests from replies.

use std::time::Duration;

use airc_api::{api, local};
use airc_state::Paths;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::time;

pub(super) const SOCKET_DEADLINE: Duration = Duration::from_secs(10);
const PENDING_WINDOW: Duration = Duration::from_millis(75);

pub(super) struct Socket {
    stream: BufReader<local::Stream>,
    line: Vec<u8>,
}

impl std::fmt::Debug for Socket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Socket").finish_non_exhaustive()
    }
}

impl Socket {
    pub(super) async fn bind(&mut self, identity: &str) {
        let response = self
            .call(json!({"op":"sub_bind","identity":identity}))
            .await
            .unwrap();
        let sub: api::Sub = serde_json::from_value(response).unwrap();
        assert_eq!(sub.identity, identity);
        assert!(sub.member);
    }

    pub(super) async fn connect(paths: &Paths) -> Self {
        let stream = time::timeout(SOCKET_DEADLINE, local::connect(paths))
            .await
            .expect("the local socket opened")
            .unwrap();
        Self {
            stream: BufReader::new(stream),
            line: Vec::new(),
        }
    }

    pub(super) async fn send(&mut self, request: Value) {
        let line = format!("{request}\n");
        time::timeout(
            SOCKET_DEADLINE,
            self.stream.get_mut().write_all(line.as_bytes()),
        )
        .await
        .expect("the local request was written")
        .unwrap();
    }

    async fn receive(&mut self) -> Option<Result<Value, api::Error>> {
        // read_until retains consumed bytes in line if its future is
        // cancelled, so a pending check cannot lose part of a reply.
        if self.stream.read_until(b'\n', &mut self.line).await.unwrap() == 0 {
            assert!(self.line.is_empty(), "the daemon left a partial response");
            return None;
        }
        assert!(self.line.ends_with(b"\n"), "unterminated response");
        let response = serde_json::from_slice::<api::Response>(&self.line).unwrap();
        self.line.clear();
        Some(response.into_result().unwrap())
    }

    pub(super) async fn reply(&mut self) -> Result<Value, api::Error> {
        time::timeout(SOCKET_DEADLINE, self.receive())
            .await
            .expect("the daemon replied over the socket")
            .expect("the socket stayed open")
    }

    pub(super) async fn call(&mut self, request: Value) -> Result<Value, api::Error> {
        self.send(request).await;
        self.reply().await
    }

    pub(super) async fn assert_closed(&mut self) {
        let reply = time::timeout(SOCKET_DEADLINE, self.receive())
            .await
            .expect("the daemon closed the socket");
        assert!(
            reply.is_none(),
            "the daemon replied before closing: {reply:?}"
        );
    }

    pub(super) async fn assert_pending(&mut self) {
        let reply = time::timeout(PENDING_WINDOW, self.receive()).await;
        assert!(reply.is_err(), "the request already finished: {reply:?}");
    }
}
