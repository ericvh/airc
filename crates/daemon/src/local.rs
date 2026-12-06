//! Platform-specific endpoints for the JSON-lines local API.

#[cfg(unix)]
mod platform {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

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
    }

    impl Listener {
        pub(crate) fn bind(paths: &Paths) -> io::Result<Self> {
            let socket = paths.socket();
            if BlockingStream::connect(&socket).is_ok() {
                return Err(io::ErrorKind::AddrInUse.into());
            }
            match fs::remove_file(&socket) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let inner = tokio::net::UnixListener::bind(&socket)?;
            Ok(Self { inner, socket })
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
            let lock = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(paths.dir.join("daemon.lock"))?;
            lock.try_lock().map_err(|error| match error {
                fs::TryLockError::WouldBlock => io::ErrorKind::AddrInUse.into(),
                fs::TryLockError::Error(error) => error,
            })?;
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
