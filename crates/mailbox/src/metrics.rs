//! A bounded, opt-in scrape endpoint for process-wide mailbox gauges.
use std::fmt::Write as _;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

const MAX_CONNECTIONS: usize = 8;
const DEADLINE: Duration = Duration::from_secs(3);
const MAX_REQUEST: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    pub bytes: u64,
    pub limit: u64,
    pub stalled_since: Option<u64>,
    pub last_commit: Option<u64>,
}

impl Snapshot {
    fn encode(self) -> String {
        let mut body = String::new();
        for (name, help, value) in [
            (
                "storage_bytes",
                "Journal and write-ahead log bytes.",
                self.bytes,
            ),
            (
                "storage_limit_bytes",
                "Configured journal storage ceiling in bytes.",
                self.limit,
            ),
            (
                "storage_stalled",
                "Whether new entries are refused at the storage ceiling.",
                u64::from(self.stalled_since.is_some()),
            ),
        ] {
            writeln!(body, "# HELP airc_mailbox_{name} {help}\n# TYPE airc_mailbox_{name} gauge\nairc_mailbox_{name} {value}")
                .expect("writing to a String cannot fail");
        }
        for (name, help, value) in [
            (
                "storage_stalled_since_timestamp_seconds",
                "Unix time when the current storage stall began.",
                self.stalled_since,
            ),
            (
                "last_commit_timestamp_seconds",
                "Unix time of the last observed commit of journal entries.",
                self.last_commit,
            ),
        ] {
            if let Some(ms) = value {
                writeln!(body, "# HELP airc_mailbox_{name} {help}\n# TYPE airc_mailbox_{name} gauge\nairc_mailbox_{name} {}.{:03}", ms / 1000, ms % 1000)
                    .expect("writing to a String cannot fail");
            }
        }
        body
    }
}

pub(crate) struct Exporter {
    updates: watch::Sender<Snapshot>,
    task: JoinHandle<()>,
}

impl Exporter {
    pub async fn bind(address: SocketAddr, snapshot: Snapshot) -> io::Result<Self> {
        let listener = TcpListener::bind(address).await?;
        tracing::info!(address = %listener.local_addr()?, "mailbox metrics listening");
        Ok(Self::start(listener, snapshot))
    }

    fn start(listener: TcpListener, snapshot: Snapshot) -> Self {
        let (updates, receive) = watch::channel(snapshot);
        let task = tokio::spawn(serve(listener, receive));
        Self { updates, task }
    }

    pub fn update(&self, snapshot: Snapshot) {
        self.updates.send_replace(snapshot);
    }
}

impl Drop for Exporter {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(listener: TcpListener, receive: watch::Receiver<Snapshot>) {
    let mut requests = JoinSet::new();
    loop {
        tokio::select! {
            _ = requests.join_next(), if !requests.is_empty() => {}
            accepted = listener.accept(), if requests.len() < MAX_CONNECTIONS => {
                match accepted {
                    Ok((socket, _)) => {
                        let receive = receive.clone();
                        requests.spawn(async move {
                            let _ = tokio::time::timeout(DEADLINE, respond(socket, receive)).await;
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "mailbox metrics accept failed");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }
    }
}

async fn respond(mut socket: TcpStream, receive: watch::Receiver<Snapshot>) -> io::Result<()> {
    let mut bytes = [0; MAX_REQUEST];
    let mut length = 0;
    let status = loop {
        if length == bytes.len() {
            break "431 Request Header Fields Too Large";
        }
        let count = socket.read(&mut bytes[length..]).await?;
        if count == 0 {
            return Ok(());
        }
        length += count;
        let mut headers = [httparse::EMPTY_HEADER; 24];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&bytes[..length]) {
            Ok(httparse::Status::Partial) => {}
            Ok(httparse::Status::Complete(_)) => {
                break match (request.method, request.path) {
                    (Some("GET"), Some("/metrics")) => "200 OK",
                    (Some("GET"), _) => "404 Not Found",
                    _ => "405 Method Not Allowed",
                };
            }
            Err(httparse::Error::TooManyHeaders) => break "431 Request Header Fields Too Large",
            Err(_) => break "400 Bad Request",
        }
    };
    let body = if status == "200 OK" {
        receive.borrow().encode()
    } else {
        String::new()
    };
    let length = body.len();
    let allow = if status.starts_with("405") {
        "Allow: GET\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {length}\r\n{allow}Connection: close\r\n\r\n"
    );
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(body.as_bytes()).await?;
    socket.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn scrape(address: SocketAddr, request: &[u8]) -> String {
        let mut socket = TcpStream::connect(address).await.unwrap();
        socket.write_all(request).await.unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn scrapes_only_the_current_gauges_and_bounds_requests() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = Snapshot {
            bytes: 15,
            limit: 20,
            stalled_since: None,
            last_commit: None,
        };
        let exporter = Exporter::start(listener, state);
        let get = b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let initial = scrape(address, get).await;
        assert!(initial.starts_with("HTTP/1.1 200 OK"));
        assert!(initial.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8"));
        assert!(initial.contains("airc_mailbox_storage_bytes 15\n"));
        assert!(!initial.contains("timestamp_seconds"));
        exporter.update(Snapshot {
            bytes: 20,
            stalled_since: Some(2543),
            last_commit: Some(2540),
            ..state
        });
        let stalled = scrape(address, get).await;
        assert!(stalled.contains("airc_mailbox_storage_stalled 1\n"));
        assert!(stalled.contains("airc_mailbox_storage_stalled_since_timestamp_seconds 2.543\n"));
        assert!(stalled.contains("airc_mailbox_last_commit_timestamp_seconds 2.540\n"));
        exporter.update(Snapshot {
            last_commit: Some(2540),
            ..state
        });
        let resumed = scrape(address, get).await;
        assert!(resumed.contains("airc_mailbox_storage_stalled 0\n"));
        assert!(!resumed.contains("stalled_since"));
        assert!(resumed.contains("last_commit_timestamp_seconds 2.540\n"));
        let post = scrape(
            address,
            b"POST /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await;
        assert!(post.starts_with("HTTP/1.1 405"));
        let mut request = b"GET /metrics HTTP/1.1\r\nX-Fill: ".to_vec();
        request.resize(MAX_REQUEST, b'a');
        assert!(scrape(address, &request).await.starts_with("HTTP/1.1 431"));
    }
}
