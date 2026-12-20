//! ADR 0084 local representation experiments. No new daemon operations.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::io::{self, Read};
#[cfg(unix)]
use std::io::{BufRead, Write};
use std::time::Instant;

use airc_api::{limits, text};
use airc_crypto::{PublicKey, suites::Hybrid};
use airc_proto::{decode_strict, encode};
#[cfg(unix)]
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

fn read_body(mut input: impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if size > limits::MAX_BLOB_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; size];
    input.read_exact(&mut body)?;
    Ok(body)
}

#[test]
fn bounded_body_refuses_truncation_and_excess_before_payload() {
    let max = limits::MAX_BLOB_BYTES as u32;
    for (size, error) in [
        (max + 1, io::ErrorKind::InvalidData),
        (3, io::ErrorKind::UnexpectedEof),
    ] {
        let mut buf = size.to_be_bytes().to_vec();
        buf.extend([0, 1]);
        let mut bytes = &buf[..];
        assert_eq!(read_body(&mut bytes).unwrap_err().kind(), error);
        if size > max {
            assert_eq!(bytes, &[0, 1]);
        }
    }
    assert!(read_body(&[0, 0, 1][..]).is_err());
    let mut two = &[0, 0, 0, 2, 10, 0, 0, 0, 0, 0][..];
    assert_eq!(read_body(&mut two).unwrap(), [10, 0]);
    assert!(read_body(&mut two).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn cancelling_a_slow_binary_reader_releases_the_writer() {
    use std::os::unix::net::UnixStream;
    let (mut writer, reader) = UnixStream::pair().unwrap();
    writer.set_nonblocking(true).unwrap();
    let payload = vec![0; limits::MAX_BLOB_BYTES];
    loop {
        match Format::Borrowed.write(&mut writer, &payload) {
            Ok(()) => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => panic!("{e}"),
        }
    }
    drop(reader);
    assert!(matches!(
        Format::Borrowed
            .write(&mut writer, &payload)
            .unwrap_err()
            .kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
    ));
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug)]
enum Format {
    ValueHex,
    Hex,
    Base64,
    Owned,
    Borrowed,
}

#[cfg(unix)]
impl Format {
    fn write(self, mut stream: impl Write, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Owned | Self::Borrowed => {
                stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
                stream.write_all(bytes)
            }
            _ => {
                let data = if matches!(self, Self::Base64) {
                    URL_SAFE_NO_PAD.encode(bytes)
                } else {
                    text::hex(bytes)
                };
                let line = if matches!(self, Self::ValueHex) {
                    serde_json::to_vec(&serde_json::to_value(&data)?)?
                } else {
                    serde_json::to_vec(&data)?
                };
                stream.write_all(&line)?;
                stream.write_all(b"\n")
            }
        }
    }

    fn read(self, mut stream: impl io::BufRead) -> Vec<u8> {
        match self {
            Self::Owned | Self::Borrowed => read_body(stream).unwrap(),
            _ => {
                let mut line = Vec::new();
                stream
                    .by_ref()
                    .take((2 * limits::MAX_BLOB_BYTES + 4) as u64)
                    .read_until(b'\n', &mut line)
                    .unwrap();
                assert_eq!(line.last(), Some(&b'\n'));
                let data: String = serde_json::from_slice(&line).unwrap();
                if matches!(self, Self::Base64) {
                    URL_SAFE_NO_PAD.decode(data).unwrap()
                } else {
                    text::unhex(&data).unwrap()
                }
            }
        }
    }
}

#[cfg(unix)]
#[test]
#[ignore = "release socket round trips with synthetic payloads"]
fn benchmark_payload_formats() {
    use Format::*;
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    const ROUNDS: usize = 8;
    for size in [
        limits::MAX_AVATAR_BYTES,
        1024 * 1024,
        limits::MAX_BLOB_BYTES,
    ] {
        let bytes = (0..size).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        for format in [ValueHex, Hex, Base64, Owned, Borrowed] {
            let (client, server) = UnixStream::pair().unwrap();
            for socket in [&client, &server] {
                let timeout = Some(Duration::from_secs(10));
                socket.set_read_timeout(timeout).unwrap();
                socket.set_write_timeout(timeout).unwrap();
            }
            let mut client = BufReader::new(client);
            let mut server = BufReader::new(server);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    for _ in 0..=ROUNDS {
                        let body = format.read(&mut server);
                        let chunks = body.chunks(airc_proto::limits::BLOB_CHUNK_BYTES);
                        if matches!(format, Owned) {
                            for piece in chunks {
                                black_box(piece.to_vec());
                            }
                        } else {
                            for piece in chunks {
                                black_box(piece);
                            }
                        }
                        format.write(server.get_mut(), &body).unwrap();
                    }
                });
                let mut times = Vec::new();
                for run in 0..=ROUNDS {
                    let start = Instant::now();
                    format.write(client.get_mut(), &bytes).unwrap();
                    assert!(format.read(&mut client) == bytes);
                    if run != 0 {
                        times.push(start.elapsed().as_micros());
                    }
                }
                times.sort_unstable();
                println!("bytes={size} format={format:?} roundtrip_us={times:?}");
            });
        }
    }
}

// Reconstruct the same owned author and owner strings expected by API v1 clients.
fn table_page(keys: &[PublicKey]) -> (usize, Vec<String>) {
    let mut indices = BTreeMap::new();
    let mut unique = Vec::new();
    let mut refs = Vec::new();
    for key in keys {
        let index = indices.entry(key).or_insert_with(|| {
            unique.push(key);
            u8::try_from(unique.len() - 1).unwrap()
        });
        refs.push(*index);
    }
    let bytes = encode(&(unique, refs)).unwrap();
    let (table, refs): (Vec<PublicKey>, Vec<u8>) = decode_strict(&bytes).unwrap();
    let tokens = table.iter().map(text::identity).collect::<Vec<_>>();
    (
        bytes.len(),
        refs.into_iter()
            .map(|i| tokens[usize::from(i)].clone())
            .collect(),
    )
}

fn hex_page(keys: &[PublicKey]) -> (usize, Vec<String>) {
    let tokens = keys.iter().map(text::identity).collect::<Vec<_>>();
    let bytes = serde_json::to_vec(&tokens).unwrap();
    (bytes.len(), serde_json::from_slice(&bytes).unwrap())
}

#[test]
#[ignore = "release author/owner columns with synthetic hybrid-width keys"]
fn benchmark_identity_pages() {
    for count in [1, 4, 160] {
        let keys = (0..160)
            .map(|n| {
                let index = if count == 160 { n } else { n / 2 % count };
                PublicKey::new(Hybrid::ID, vec![index; 2049])
            })
            .collect::<Vec<_>>();
        let expected = keys.iter().map(text::identity).collect::<Vec<_>>();
        for (name, roundtrip) in [
            ("hex", hex_page as fn(&[PublicKey]) -> (usize, Vec<String>)),
            ("table", table_page),
        ] {
            let (size, page) = roundtrip(&keys);
            assert_eq!(page, expected);
            let start = Instant::now();
            for _ in 0..100 {
                black_box(roundtrip(black_box(&keys)));
            }
            println!(
                "distinct={count} format={name} bytes={size} us_per_page={:.1}",
                start.elapsed().as_secs_f64() * 1e4
            );
        }
    }
}
