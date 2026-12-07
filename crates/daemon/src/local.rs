//! Platform-specific endpoints for the JSON-lines local API.

use std::fs::{self, File};
use std::io;

use crate::state::{Paths, upgrade::open_lock};

pub(crate) fn claim_daemon(paths: &Paths) -> io::Result<File> {
    let lock = open_lock(&paths.dir.join("daemon.lock"))?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => io::ErrorKind::AddrInUse.into(),
        fs::TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}

/// Holds the daemon lock and checks for a listener from before locking.
pub(crate) fn claim_stopped_daemon(paths: &Paths) -> io::Result<File> {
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
    use crate::state::Paths;

    pub(crate) use std::os::unix::net::UnixStream as BlockingStream;
    pub(crate) use tokio::net::UnixStream as Stream;

    pub(crate) fn connect_blocking(paths: &Paths) -> io::Result<BlockingStream> {
        BlockingStream::connect(paths.socket())
    }

    pub(crate) async fn connect(paths: &Paths) -> io::Result<Stream> {
        Stream::connect(paths.socket()).await
    }

    pub(crate) struct Listener {
        inner: tokio::net::UnixListener,
        socket: PathBuf,
        _lock: fs::File,
    }

    impl Listener {
        pub(crate) fn bind(paths: &Paths) -> io::Result<Self> {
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
                inner,
                socket,
                _lock: lock,
            })
        }

        pub(crate) async fn accept(&self) -> io::Result<Stream> {
            self.inner.accept().await.map(|(stream, _)| stream)
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.socket);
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
    use crate::state::{self, Paths};

    pub(crate) use interprocess::local_socket::Stream as BlockingStream;
    pub(crate) use interprocess::local_socket::tokio::Stream;

    fn pipe_name(token: &str) -> io::Result<Name<'static>> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        format!("airc-{token}").to_ns_name::<GenericNamespaced>()
    }

    fn locate(paths: &Paths) -> io::Result<Name<'static>> {
        pipe_name(&fs::read_to_string(paths.dir.join("daemon.pipe"))?)
    }

    pub(crate) fn connect_blocking(paths: &Paths) -> io::Result<BlockingStream> {
        ConnectOptions::new().name(locate(paths)?).connect_sync()
    }

    pub(crate) async fn connect(paths: &Paths) -> io::Result<Stream> {
        ConnectOptions::new()
            .name(locate(paths)?)
            .connect_tokio()
            .await
    }

    pub(crate) struct Listener {
        inner: interprocess::local_socket::tokio::Listener,
        locator: PathBuf,
        _lock: fs::File,
    }

    impl Listener {
        pub(crate) fn bind(paths: &Paths) -> io::Result<Self> {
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
                _lock: lock,
            })
        }

        pub(crate) async fn accept(&self) -> io::Result<Stream> {
            self.inner.accept().await
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.locator);
        }
    }
}

pub(crate) use platform::*;

// Allows the largest hexadecimal attachment and its JSON metadata.
const MAX_HELPER_LINE: u64 = (2 * airc_proto::limits::MAX_BLOB_BYTES + 1024 * 1024) as u64;

pub(crate) async fn read_helper_line(
    input: &mut (impl tokio::io::AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> std::io::Result<usize> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};

    let bytes = input
        .take(MAX_HELPER_LINE + 1)
        .read_until(b'\n', line)
        .await?;
    // A final line without a newline must also have room for the delimiter.
    if bytes as u64 > MAX_HELPER_LINE || (bytes as u64 == MAX_HELPER_LINE && !line.ends_with(b"\n"))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the helper request exceeds the local API line limit",
        ));
    }
    Ok(bytes)
}
