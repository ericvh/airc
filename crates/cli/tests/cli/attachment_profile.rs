//! End-to-end transfer and contention workloads for ADR 0084.

use std::collections::BTreeSet;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use airc_api::api::{self, DaemonEventKind, Request};
use airc_api::{attachment, limits, text};
use airc_crypto::suites::{Classic, Hybrid};

use crate::common::{Party, WAIT, invite_writer, process::LineProcess};

/// Optional external counter reader. The reader stays outside the measured processes.
fn counters(parties: &[&Party]) -> Option<LineProcess> {
    let pids = parties
        .iter()
        .map(|party| {
            let status: api::Status = party.call(&Request::Status);
            status.pid.to_string()
        })
        .collect::<Vec<_>>();
    let mut command = Command::new(std::env::var_os("AIRC_BENCH_PROBE")?);
    command
        .stdin(Stdio::piped())
        .arg(std::process::id().to_string());
    command.args(pids);
    let mut reader = LineProcess::spawn(command);
    assert_eq!(reader.read_before(Instant::now() + WAIT).unwrap(), "ready");
    Some(reader)
}

// Match attempts and completions even when the activity spans multiple pages.
fn check_drain(party: &Party, mut after: u64, deadline: Instant) -> (u64, usize) {
    let mut sending = BTreeSet::new();
    let mut failures = 0;
    loop {
        assert!(
            Instant::now() < deadline,
            "outstanding sends: {}",
            sending.len()
        );
        let page: api::DaemonActivity =
            party.call(&Request::DaemonActivity(api::op::DaemonActivity {
                after: Some(after),
                participants: None,
            }));
        assert!(page.dropped_through <= after);
        for row in page.events {
            match row.event {
                DaemonEventKind::Sending(_) => {
                    sending.insert(row.sequence);
                }
                DaemonEventKind::Finished {
                    sending: seq,
                    success,
                } => {
                    assert!(sending.remove(&seq));
                    failures += usize::from(!success);
                }
                _ => {}
            }
            after = row.sequence;
        }
        if after == page.latest {
            if sending.is_empty() {
                return (after, failures);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn page(party: &Party, channel: &str, after: u64) -> api::Messages {
    party.call(&Request::MessageRead(api::op::MessageRead {
        channel: channel.into(),
        sub: None,
        after: Some(after),
        limit: None,
        wait_ms: 1000,
        ack: false,
        max_bytes: None,
        include_ignored: false,
    }))
}

pub(super) fn receive(
    party: &Party,
    channel: &str,
    id: &str,
    input: &[u8],
    start: Instant,
    interrupt: bool,
) -> Duration {
    let mut after = 0;
    loop {
        assert!(start.elapsed() < WAIT, "attachment not observed");
        let entries = page(party, channel, after);
        after = entries.next;
        if let Some(item) = entries.items.iter().find(|item| item.id == id) {
            let visible = start.elapsed();
            let fetch = Request::AttachmentGet(api::op::AttachmentGet {
                channel: channel.into(),
                message: id.into(),
                blob: item.attachments[0].blob.clone(),
                wait_ms: Some(20_000),
            });
            if interrupt {
                // Abandon a response after its first bytes, then retry on a
                // new connection. Only the complete response can be used.
                use std::io::{Read, Write};
                let paths = airc_state::Paths::at(&party.dir);
                let mut stream = airc_api::local::connect_blocking(&paths).unwrap();
                #[cfg(unix)]
                stream.set_read_timeout(Some(WAIT)).unwrap();
                serde_json::to_writer(&mut stream, &fetch).unwrap();
                stream.write_all(b"\n").unwrap();
                let mut prefix = [0; 10];
                stream.read_exact(&mut prefix).unwrap();
                assert_eq!(&prefix, br#"{"ok":true"#);
            }
            let file: api::AttachmentData = party.call(&fetch);
            let fetched = start.elapsed();
            let bytes = text::unhex(&file.data).unwrap();
            assert!(bytes == input, "retrieved file differs");
            let verified = start.elapsed();
            println!(
                "receipt visible_us={} fetched_us={} verified_us={}",
                visible.as_micros(),
                fetched.as_micros(),
                verified.as_micros()
            );
            return verified;
        }
    }
}

// Keep the offered schedule fixed. A slow sender incurs latency for the
// requests it holds up. The receiving connection reads independently.
fn text_stream(sender: &Party, reader: &Party, channel: &str, start: Instant) {
    const COUNT: usize = 100;
    thread::scope(|scope| {
        let sending = scope.spawn(|| {
            (0..COUNT)
                .map(|index| {
                    let due = start + Duration::from_millis(10 * index as u64);
                    thread::sleep(due.saturating_duration_since(Instant::now()));
                    let sent: api::Written =
                        sender.call(&Request::MessageSend(api::op::MessageSend {
                            channel: channel.into(),
                            text: format!("probe {index}"),
                            mentions: vec![],
                            sub: None,
                            reply_to: None,
                            idem: None,
                        }));
                    (sent.id, due)
                })
                .collect::<Vec<_>>()
        });
        let mut arrivals = std::collections::BTreeMap::new();
        let mut after = 0;
        while arrivals.len() < COUNT {
            assert!(start.elapsed() < WAIT, "missing text probes");
            let entries = page(reader, channel, after);
            let now = Instant::now();
            after = entries.next;
            for msg in entries.items {
                if msg.text.starts_with("probe ") {
                    assert!(arrivals.insert(msg.id, now).is_none());
                }
            }
        }
        let mut times = sending
            .join()
            .unwrap()
            .into_iter()
            .map(|(id, due)| {
                arrivals
                    .remove(&id)
                    .unwrap()
                    .duration_since(due)
                    .as_micros()
            })
            .collect::<Vec<_>>();
        times.sort_unstable();
        println!(
            "text count={COUNT} p50_us={} p99_us={} max_us={}",
            times[49], times[98], times[99]
        );
    });
}

#[test]
#[ignore = "release loopback attachment transfer, see docs/rust-development.md"]
fn benchmark_attachment_delivery() {
    let suite = std::env::var("AIRC_BENCH_SUITE").unwrap_or_else(|_| "classic".into());
    let id = match suite.as_str() {
        "classic" => Classic::ID,
        "hybrid" => Hybrid::ID,
        _ => panic!("unknown suite"),
    };
    let mode = std::env::var("AIRC_BENCH_MODE").unwrap_or_else(|_| "direct".into());
    assert!(matches!(
        mode.as_str(),
        "direct" | "fanout" | "text" | "mixed" | "retry"
    ));
    let size =
        std::env::var("AIRC_BENCH_BYTES").map_or(limits::MAX_BLOB_BYTES, |n| n.parse().unwrap());
    assert!((1..=limits::MAX_BLOB_BYTES).contains(&size));
    let mut sender = Party::new_with_suite("send", id);
    let mut first = Party::new_with_suite("read", id);
    let mut second = (mode == "fanout").then(|| Party::new_with_suite("other", id));
    sender.start();
    first.start();
    let channel = crate::common::text(&sender.json(&["channel", "create", "profile"]), "channel");
    invite_writer(&sender, &first, &channel);
    if let Some(other) = &mut second {
        other.start();
        invite_writer(&sender, other, &channel);
    }
    let mut parties = vec![&sender, &first];
    parties.extend(second.iter());
    let path = sender.dir.join("payload");
    let input: Vec<_> = (0..size).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &input).unwrap();
    let mut probe = counters(&parties);
    let start = Instant::now();
    thread::scope(|scope| {
        if matches!(mode.as_str(), "text" | "mixed") {
            scope.spawn(|| text_stream(&sender, &first, &channel, start));
        }
        if mode == "text" {
            return;
        }
        let make_request = || {
            attachment::Attachment {
                channel: channel.clone(),
                text: "payload".into(),
                idem: Some("00000000000000000000000000000001".into()),
                ..Default::default()
            }
            .request(&attachment::read(&path).unwrap())
        };
        let request = make_request();
        let prepared = start.elapsed();
        let sent: api::Written = sender.call(&request);
        drop(request);
        let reply = start.elapsed();
        if mode == "retry" {
            let repeated: api::Written = sender.call(&make_request());
            assert_eq!(repeated.id, sent.id);
        }
        let mut completions = thread::scope(|receivers| {
            parties[1..]
                .iter()
                .map(|reader| {
                    receivers.spawn(|| {
                        receive(reader, &channel, &sent.id, &input, start, mode == "retry")
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|job| job.join().unwrap())
                .collect::<Vec<_>>()
        });
        completions.sort_unstable();
        let last = *completions.last().unwrap();
        println!(
            "transfer prepared_us={} reply_us={} first_us={} last_us={} bytes_per_s={:.0}",
            prepared.as_micros(),
            reply.as_micros(),
            completions[0].as_micros(),
            last.as_micros(),
            (size * completions.len()) as f64 / last.as_secs_f64()
        );
    });
    let elapsed = start.elapsed();
    if let Some(probe) = &mut probe {
        probe
            .write_before(b"stop\n", Instant::now() + WAIT)
            .unwrap();
    }
    // A datagram awaiting a send slot is invisible to the activity API.
    // Require a quiet interval across all endpoints after observed sends finish.
    let deadline = Instant::now() + WAIT;
    let mut positions = vec![0; parties.len()];
    let mut failures = 0;
    loop {
        let mut quiet = true;
        for (party, after) in parties.iter().zip(&mut positions) {
            let (latest, failed) = check_drain(party, *after, deadline);
            quiet &= *after == latest;
            *after = latest;
            failures += failed;
        }
        if quiet {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!("drain failed_attempts={failures}");
    if let Some(mut probe) = probe {
        probe
            .write_before(b"drained\n", Instant::now() + WAIT)
            .unwrap();
        println!(
            "counters {}",
            probe.read_before(Instant::now() + WAIT).unwrap()
        );
        assert!(probe.wait().unwrap().success());
    }
    println!(
        "completed suite={suite} mode={mode} bytes={size} elapsed_us={}",
        elapsed.as_micros()
    );
}

#[test]
#[ignore = "release time to confirmed membership over loopback"]
fn benchmark_invitation_delivery() {
    for compact in [false, true, true, false] {
        let mut issuer = Party::new_with_suite("issue", Hybrid::ID);
        let mut holder = Party::new_with_suite("join", Hybrid::ID);
        issuer.start();
        holder.start();
        let channel =
            crate::common::text(&issuer.json(&["channel", "create", "invite"]), "channel");
        let mut args = vec!["channel", "invite", &channel];
        if compact {
            args.push("--compact");
        }
        let start = Instant::now();
        let invitation = crate::common::text(&issuer.json(&args), "invite");
        let issue = start.elapsed();
        let length = invitation.len();
        assert_eq!(invitation.starts_with("invite:v4."), compact);
        let _: api::Channel = holder.call(&Request::ChannelJoin(api::op::ChannelJoin {
            channel: invitation,
        }));
        loop {
            let list: serde_json::Value = holder.call(&Request::ChannelList);
            if list["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["channel"] == channel && row["member"] == true)
            {
                break;
            }
            assert!(start.elapsed() < WAIT);
            thread::sleep(Duration::from_millis(2));
        }
        println!(
            "compact={compact} length={length} issue_us={} member_us={}",
            issue.as_micros(),
            start.elapsed().as_micros()
        );
    }
}

#[test]
#[ignore = "release history and search workload"]
fn benchmark_local_history() {
    let mut party = Party::new("history");
    let cold = Instant::now();
    party.start();
    let _: api::Status = party.call(&Request::Status);
    println!("start_empty_us={}", cold.elapsed().as_micros());
    let channel = crate::common::text(&party.json(&["channel", "create", "profile"]), "channel");
    for depth in [80, 800] {
        for i in (if depth == 80 { 0 } else { 80 })..depth {
            let _: api::Written = party.call(&Request::MessageSend(api::op::MessageSend {
                channel: channel.clone(),
                text: format!("Café {i} {}", if i == 42 { "naïve" } else { "" }),
                mentions: vec![],
                sub: None,
                reply_to: None,
                idem: None,
            }));
        }
        for (query, expected, more) in [
            ("absent", 0, false),
            ("NAÏVE", 1, false),
            ("CAFÉ", 10, true),
        ] {
            let request = Request::MessageSearch(api::op::MessageSearch {
                query: query.into(),
                include_ignored: false,
                limit: Some(10),
            });
            let mut times = Vec::new();
            for _ in 0..31 {
                let start = Instant::now();
                let result: api::SearchResults = party.call(&request);
                times.push(start.elapsed().as_micros());
                assert_eq!(
                    (result.items.len(), result.more, result.omitted),
                    (expected, more, 0)
                );
            }
            times.remove(0);
            times.sort_unstable();
            println!(
                "depth={depth} query={query} p50_us={} p95_us={}",
                times[14], times[28]
            );
        }
    }
    let stopping = Instant::now();
    party.stop();
    let stopped = stopping.elapsed();
    let restarting = Instant::now();
    party.start();
    assert!(
        page(&party, &channel, 0)
            .items
            .iter()
            .any(|item| item.text.contains("naïve"))
    );
    println!(
        "stop_us={} restart_through_read_us={}",
        stopped.as_micros(),
        restarting.elapsed().as_micros()
    );
}
