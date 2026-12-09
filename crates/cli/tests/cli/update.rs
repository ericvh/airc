//! `airc update check` against a local HTTP server. Test builds read the
//! server's address from `AIRC_TEST_UPDATE_URL`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};

use airc_proto::BUILD_VERSION;
use serde_json::{Value, json};

use crate::common::{command_output, parse_answer};

/// A server on the loopback interface that gives `answer` to every
/// request. Returns the address to request.
fn serve(answer: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    format!("http://127.0.0.1:{port}/hugoferreira/airc/releases/latest")
}

fn check(url: &str, mode: &[&str]) -> Output {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin("airc"));
    command
        .env("AIRC_TEST_UPDATE_URL", url)
        .args(mode)
        .args(["update", "check"]);
    command_output(command, None).unwrap()
}

fn json(url: &str) -> (Value, i32) {
    parse_answer(&check(url, &["--json"]))
}

/// Test builds only: a release build ignores `AIRC_TEST_UPDATE_URL`.
fn test_build() -> bool {
    if !cfg!(debug_assertions) {
        eprintln!("skipped: the update address is fixed in release builds");
    }
    cfg!(debug_assertions)
}

const PAGE: &str = "https://github.com/hugoferreira/airc/releases/tag";

#[test]
fn a_redirect_to_a_newer_release_is_reported() {
    if !test_build() {
        return;
    }
    let url = serve(
        "HTTP/1.1 302 Found\r\nLocation: https://github.com/hugoferreira/airc/releases/tag/v99.0.0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    let (value, exit) = json(&url);
    assert_eq!(exit, 0, "{value}");
    assert_eq!(
        value,
        json!({"ok": true, "result": {
            "running": BUILD_VERSION,
            "latest": "99.0.0",
            "tag": "v99.0.0",
            "newer": true,
            "installation": "other",
            "install": null,
            "release_page": format!("{PAGE}/v99.0.0"),
        }})
    );
    let text = check(&url, &[]);
    assert!(text.status.success() && text.stderr.is_empty(), "{text:?}");
    assert_eq!(
        String::from_utf8(text.stdout).unwrap(),
        format!(
            "Running:      {BUILD_VERSION}\nLatest:       99.0.0 (newer)\nInstalled by: another method\nInstall:      download it from the release page\nRelease page: {PAGE}/v99.0.0\n"
        )
    );
    let plain = check(&url, &["--plain"]);
    assert!(plain.status.success(), "{plain:?}");
    assert_eq!(
        String::from_utf8(plain.stdout).unwrap(),
        format!("99.0.0\tyes\tother\t-\t{PAGE}/v99.0.0\n")
    );
}

#[test]
fn the_running_release_is_not_newer() {
    if !test_build() {
        return;
    }
    // Build metadata of the running version does not count.
    let core = BUILD_VERSION.split('+').next().unwrap();
    let answer: &'static str = format!(
        "HTTP/1.1 302 Found\r\nlocation: https://github.com/hugoferreira/airc/releases/tag/v{core}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .leak();
    let url = serve(answer);
    let (value, exit) = json(&url);
    assert_eq!(exit, 0, "{value}");
    assert_eq!(value["result"]["latest"], core);
    assert_eq!(value["result"]["newer"], false);
    let text = check(&url, &[]);
    assert_eq!(
        String::from_utf8(text.stdout).unwrap(),
        format!(
            "Running:      {BUILD_VERSION}\nLatest:       {core} (not newer)\nInstalled by: another method\nRelease page: {PAGE}/v{core}\n"
        )
    );
}

#[test]
fn an_answer_without_a_release_tag_fails() {
    if !test_build() {
        return;
    }
    for (answer, message) in [
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
            "has status 200 and no Location header",
        ),
        (
            // A repository without releases redirects to the list.
            "HTTP/1.1 302 Found\r\nLocation: https://github.com/hugoferreira/airc/releases\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "the redirect names no release tag",
        ),
    ] {
        let url = serve(answer);
        let (value, exit) = json(&url);
        assert_eq!(exit, 1, "{value}");
        assert_eq!(value["error"]["code"], "update_check");
        assert_eq!(value["error"]["retryable"], false);
        assert!(
            value["error"]["message"]
                .as_str()
                .unwrap()
                .contains(message),
            "{value}"
        );
        let text = check(&url, &[]);
        assert_eq!(text.status.code(), Some(1));
        assert!(text.stdout.is_empty(), "{text:?}");
        assert!(
            String::from_utf8(text.stderr)
                .unwrap()
                .starts_with("airc: "),
        );
    }
}

#[test]
fn a_failed_request_fails() {
    if !test_build() {
        return;
    }
    // A server the test holds, which closes each connection without an
    // answer.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });
    let url = format!("http://127.0.0.1:{port}/hugoferreira/airc/releases/latest");
    let (value, exit) = json(&url);
    assert_eq!(exit, 1, "{value}");
    assert_eq!(value["error"]["code"], "update_check");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with(&format!("the request to {url} failed: ")),
        "{value}"
    );
}
