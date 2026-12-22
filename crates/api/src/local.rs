//! Platform-specific endpoints for the JSON-lines local API.

use std::fs::{self, File};
use std::io;

use futures_core::Stream as _;
use tokio_util::bytes::{Bytes, BytesMut};
use tokio_util::codec::{AnyDelimiterCodec, AnyDelimiterCodecError, Decoder, FramedRead};

use airc_state::{Paths, upgrade::open_lock};

/// Takes the daemon lock of `paths` without waiting. Fails with
/// `AddrInUse` while another process holds it.
pub fn claim_daemon(paths: &Paths) -> io::Result<File> {
    let lock = open_lock(&paths.dir.join("daemon.lock"))?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => io::ErrorKind::AddrInUse.into(),
        fs::TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}

/// Holds the daemon lock and checks for a listener from before locking.
pub fn claim_stopped_daemon(paths: &Paths) -> io::Result<File> {
    let lock = claim_daemon(paths)?;
    if platform::connect_blocking(paths).is_ok() {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    Ok(lock)
}

#[cfg(unix)]
mod platform {
    use std::fs;
    use std::io;
    use std::os::unix::fs::FileTypeExt;
    use std::path::PathBuf;

    use super::claim_daemon;
    use airc_state::Paths;

    pub use std::os::unix::net::UnixStream as BlockingStream;
    pub use tokio::net::UnixStream as Stream;

    /// Connects to the daemon of `paths`, blocking.
    pub fn connect_blocking(paths: &Paths) -> io::Result<BlockingStream> {
        BlockingStream::connect(paths.socket())
    }

    /// Connects to the daemon of `paths`.
    pub async fn connect(paths: &Paths) -> io::Result<Stream> {
        Stream::connect(paths.socket()).await
    }

    /// The daemon's end of the local API. Holds the daemon lock; dropping
    /// it removes the endpoint.
    pub struct Listener {
        endpoint: Endpoint,
        lock: std::sync::Arc<fs::File>,
    }

    /// Where a listener takes its connections from.
    enum Endpoint {
        Socket {
            inner: tokio::net::UnixListener,
            path: PathBuf,
        },
        /// The process the daemon is embedded in, through [`Connector`].
        Process(tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Stream>>),
    }

    /// Connections accepted from the embedding process but not yet served.
    const PENDING_CONNECTIONS: usize = 16;

    /// Opens connections to a daemon embedded in this process. Nothing
    /// outside the process can connect to such a daemon.
    #[derive(Clone)]
    pub struct Connector(tokio::sync::mpsc::Sender<Stream>);

    impl Connector {
        /// Connects to the daemon. Fails with `ConnectionRefused` once the
        /// daemon has stopped.
        pub async fn connect(&self) -> io::Result<Stream> {
            let (client, daemon) = Stream::pair()?;
            let refused = |_| io::Error::from(io::ErrorKind::ConnectionRefused);
            self.0.send(daemon).await.map_err(refused)?;
            Ok(client)
        }
    }

    /// Takes the daemon lock of `paths` for a daemon that serves only this
    /// process. No socket is created: the path of an application container
    /// on iOS is longer than a socket address can hold. Fails with
    /// `AddrInUse` while another daemon serves the directory.
    pub fn embedded(paths: &Paths) -> io::Result<(Listener, Connector)> {
        let lock = std::sync::Arc::new(claim_daemon(paths)?);
        let (connector, connections) = tokio::sync::mpsc::channel(PENDING_CONNECTIONS);
        let endpoint = Endpoint::Process(tokio::sync::Mutex::new(connections));
        Ok((Listener { endpoint, lock }, Connector(connector)))
    }

    impl Listener {
        /// Takes the daemon lock of `paths` and listens there. Fails with
        /// `AddrInUse` while another daemon serves the directory.
        pub fn bind(paths: &Paths) -> io::Result<Self> {
            let lock = claim_daemon(paths)?;
            let socket = paths.socket();
            match fs::symlink_metadata(&socket) {
                Ok(metadata) if metadata.file_type().is_socket() => {
                    // Older daemons served this socket without a lock file.
                    match BlockingStream::connect(&socket) {
                        Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
                        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                            fs::remove_file(&socket)?;
                        }
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let inner = tokio::net::UnixListener::bind(&socket)?;
            Ok(Self {
                endpoint: Endpoint::Socket {
                    inner,
                    path: socket,
                },
                lock: std::sync::Arc::new(lock),
            })
        }

        /// Retains the state lock after the listener closes.
        pub fn state_lock(&self) -> std::sync::Arc<fs::File> {
            std::sync::Arc::clone(&self.lock)
        }

        /// The next client connection.
        pub async fn accept(&self) -> io::Result<Stream> {
            match &self.endpoint {
                Endpoint::Socket { inner, .. } => inner.accept().await.map(|(stream, _)| stream),
                Endpoint::Process(connections) => match connections.lock().await.recv().await {
                    Some(stream) => Ok(stream),
                    // The process gave up its connector. Nobody can connect
                    // any more, and the daemon runs until it is stopped.
                    None => std::future::pending().await,
                },
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            if let Endpoint::Socket { path, .. } = &self.endpoint {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    use airc_crypto::{Entropy, OsEntropy};
    use interprocess::local_socket::tokio::prelude::*;
    use interprocess::local_socket::{
        ConnectOptions, GenericNamespaced, ListenerOptions, Name, ToNsName,
    };
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;
    use widestring::u16cstr;

    use super::claim_daemon;
    use airc_state::{self, Paths};

    pub use interprocess::local_socket::Stream as BlockingStream;
    pub use interprocess::local_socket::tokio::Stream;

    fn pipe_name(token: &str) -> io::Result<Name<'static>> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        format!("airc-{token}").to_ns_name::<GenericNamespaced>()
    }

    fn locate(paths: &Paths) -> io::Result<Name<'static>> {
        pipe_name(&fs::read_to_string(paths.dir.join("daemon.pipe"))?)
    }

    /// Connects to the daemon of `paths`, blocking.
    pub fn connect_blocking(paths: &Paths) -> io::Result<BlockingStream> {
        ConnectOptions::new().name(locate(paths)?).connect_sync()
    }

    /// Connects to the daemon of `paths`.
    pub async fn connect(paths: &Paths) -> io::Result<Stream> {
        ConnectOptions::new()
            .name(locate(paths)?)
            .connect_tokio()
            .await
    }

    /// The daemon's end of the local API. Holds the daemon lock; dropping
    /// it removes the endpoint.
    pub struct Listener {
        inner: interprocess::local_socket::tokio::Listener,
        locator: PathBuf,
        lock: std::sync::Arc<fs::File>,
    }

    impl Listener {
        /// Takes the daemon lock of `paths` and listens there. Fails with
        /// `AddrInUse` while another daemon serves the directory.
        pub fn bind(paths: &Paths) -> io::Result<Self> {
            let lock = claim_daemon(paths)?;
            let mut random = [0u8; 32];
            OsEntropy.fill(&mut random).map_err(io::Error::other)?;
            let token = hex::encode(random);
            let security =
                SecurityDescriptor::deserialize(u16cstr!("D:P(A;;GA;;;OW)(A;;GA;;;SY)"))?;
            let inner = ListenerOptions::new()
                .name(pipe_name(&token)?)
                .security_descriptor(security)
                .create_tokio()?;
            let locator = paths.dir.join("daemon.pipe");
            state::replace(&locator, token.as_bytes()).map_err(io::Error::other)?;
            Ok(Self {
                inner,
                locator,
                lock: std::sync::Arc::new(lock),
            })
        }

        /// Retains the state lock after the listener closes.
        pub fn state_lock(&self) -> std::sync::Arc<fs::File> {
            std::sync::Arc::clone(&self.lock)
        }

        /// The next client connection.
        pub async fn accept(&self) -> io::Result<Stream> {
            self.inner.accept().await
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.locator);
        }
    }
}

pub use platform::*;

/// Longest request line, newline included: the largest hexadecimal
/// attachment and its JSON metadata.
pub const MAX_REQUEST_LINE: usize = 2 * airc_proto::limits::MAX_BLOB_BYTES + 1024 * 1024;

/// Longest response line a client reads, newline included. A `limit` or
/// `max_bytes` keeps a large page under it.
pub const MAX_RESPONSE_LINE: usize = 256 * 1024 * 1024;

/// Local API lines of at most a set length, newline included. A line over
/// the length is an error that ends the stream: the reader does not skip
/// to the next newline.
pub struct Lines {
    codec: AnyDelimiterCodec,
    /// Whether a final line without a newline is a line. Otherwise it is
    /// dropped as the remains of an interrupted write.
    unterminated: bool,
    refusal: &'static str,
}

impl Lines {
    /// Request lines of at most [`MAX_REQUEST_LINE`] bytes. A final line
    /// without a newline is read if it would fit with one. `refusal`
    /// describes a line over the length.
    pub fn requests(refusal: &'static str) -> Self {
        Self::new(MAX_REQUEST_LINE, true, refusal)
    }

    /// Response lines of at most [`MAX_RESPONSE_LINE`] bytes. A final line
    /// without a newline is dropped.
    pub fn responses() -> Self {
        Self::new(
            MAX_RESPONSE_LINE,
            false,
            "the daemon's response exceeds the local API line limit",
        )
    }

    fn new(max_line: usize, unterminated: bool, refusal: &'static str) -> Self {
        Self {
            // The codec's length leaves out the newline.
            codec: AnyDelimiterCodec::new_with_max_length(b"\n".to_vec(), Vec::new(), max_line - 1),
            unterminated,
            refusal,
        }
    }

    fn error(&self, error: AnyDelimiterCodecError) -> io::Error {
        match error {
            AnyDelimiterCodecError::MaxChunkLengthExceeded => {
                io::Error::new(io::ErrorKind::InvalidData, self.refusal)
            }
            AnyDelimiterCodecError::Io(error) => error,
        }
    }
}

impl Decoder for Lines {
    type Item = Bytes;
    type Error = io::Error;

    fn decode(&mut self, buffer: &mut BytesMut) -> io::Result<Option<Bytes>> {
        let line = self.codec.decode(buffer);
        line.map_err(|error| self.error(error))
    }

    fn decode_eof(&mut self, buffer: &mut BytesMut) -> io::Result<Option<Bytes>> {
        if let Some(line) = self.decode(buffer)? {
            return Ok(Some(line));
        }
        // What remains has no newline and fits the length without one.
        let rest = self.codec.decode_eof(buffer);
        let rest = rest.map_err(|error| self.error(error))?;
        Ok(rest.filter(|_| self.unterminated))
    }
}

/// The next line without its newline, or `None` at the end of input.
/// Cancelling the future loses no input.
pub async fn next_line<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut FramedRead<R, Lines>,
) -> io::Result<Option<Bytes>> {
    std::future::poll_fn(|context| std::pin::Pin::new(&mut *reader).poll_next(context))
        .await
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read_all(input: &[u8], lines: Lines) -> Vec<io::Result<Option<Bytes>>> {
        let mut reader = FramedRead::new(input, lines);
        let mut read = Vec::new();
        loop {
            let line = next_line(&mut reader).await;
            let end = !matches!(line, Ok(Some(_)));
            read.push(line);
            if end {
                return read;
            }
        }
    }

    fn line(length: usize) -> Vec<u8> {
        vec![b' '; length]
    }

    fn length(read: &io::Result<Option<Bytes>>) -> Option<usize> {
        read.as_ref().unwrap().as_ref().map(Bytes::len)
    }

    #[tokio::test]
    async fn a_closed_listener_retains_the_state_lock_for_an_active_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::at(directory.path().to_owned());
        let listener = Listener::bind(&paths).unwrap();
        let snapshot_lock = listener.state_lock();
        drop(listener);
        assert!(connect_blocking(&paths).is_err());
        assert_eq!(
            claim_stopped_daemon(&paths).unwrap_err().kind(),
            io::ErrorKind::AddrInUse,
        );
        drop(snapshot_lock);
        // A child that another test forks in this moment holds a copy of
        // the lock's descriptor, and so the lock, until it execs.
        let mut attempts = 0;
        while claim_stopped_daemon(&paths).is_err() {
            attempts += 1;
            assert!(
                attempts < 200,
                "the lock outlived the listener and the snapshot"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn a_request_line_of_the_limit_is_read() {
        let mut input = line(MAX_REQUEST_LINE - 1);
        input.push(b'\n');
        input.extend_from_slice(b"{}");
        let read = read_all(&input, Lines::requests("over")).await;
        assert_eq!(read.len(), 3);
        assert_eq!(length(&read[0]), Some(MAX_REQUEST_LINE - 1));
        assert_eq!(length(&read[1]), Some(2));
        assert_eq!(length(&read[2]), None);
    }

    #[tokio::test]
    async fn a_request_line_over_the_limit_ends_the_stream() {
        let mut input = line(MAX_REQUEST_LINE);
        input.extend_from_slice(b"\n{}\n");
        let read = read_all(&input, Lines::requests("over")).await;
        assert_eq!(read.len(), 1);
        let error = read[0].as_ref().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "over");
    }

    #[tokio::test]
    async fn a_final_request_line_without_a_newline_must_fit_with_one() {
        let read = read_all(&line(MAX_REQUEST_LINE - 1), Lines::requests("over")).await;
        assert_eq!(length(&read[0]), Some(MAX_REQUEST_LINE - 1));
        let read = read_all(&line(MAX_REQUEST_LINE), Lines::requests("over")).await;
        assert!(read[0].is_err());
    }

    #[tokio::test]
    async fn a_response_cut_off_by_the_end_of_input_is_dropped() {
        let read = read_all(b"{\"ok\":true}\n{\"ok\":", Lines::responses()).await;
        assert_eq!(read.len(), 2);
        assert_eq!(length(&read[0]), Some(11));
        assert_eq!(length(&read[1]), None);
    }
}
