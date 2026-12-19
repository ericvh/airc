use super::*;

#[test]
fn ten_thousand_messages_keep_a_bounded_page_and_preserve_the_selection() {
    let ids: Vec<_> = (1..=10000).collect();
    let mut position = Position::default();
    assert_eq!(grid::Grid::new(390., Size::Auto, 84).capacity(), 84);
    let capacity = grid::Grid::new(390., Size::Auto, 85).capacity();
    assert_eq!(capacity, 180);
    assert_eq!(position.start(&ids, capacity, false), 9820);
    position.first = Some(9000);
    position.selected = Some(9175);
    assert_eq!(position.start(&ids, capacity, false), 8999);
    let small = grid::Grid::new(240., Size::Large, 10000).capacity();
    let start = position.start(&ids, small, false);
    assert!(ids[start..start + small].contains(&9175));
}

fn sample_page() -> api::DaemonActivity {
    use api::{DaemonEvent, MessageKind as K, PacketInfo};
    let mut events = Vec::new();
    let at = 1_797_084_000_000_u64;
    for i in 0..78_u64 {
        let seq = events.len() as u64 + 1;
        let time = at - 27_000 + ((i * i * 27_000) / (77 * 77));
        let kind = [
            K::Request,
            K::Chat,
            K::Status,
            K::Chat,
            K::Reaction,
            K::Chat,
            K::Request,
            K::Reaction,
            K::Chat,
            K::Status,
            K::Chat,
        ][((i * 7 + i * i / 5) % 11) as usize];
        let packet = PacketInfo {
            peer: format!("{:016x}", (i % 4 + 1) * 0x123456789abcdeff),
            frame: ["envelopes", "sync", "envelopes", "history", "fetch"][(i % 5) as usize].into(),
            version: Some(10),
            bytes: 640,
            carried: Vec::new(),
            carried_truncated: false,
        };
        events.push(DaemonEvent {
            sequence: seq,
            at_ms: time,
            event: Event::Received(if i.is_multiple_of(3) {
                packet.clone()
            } else {
                PacketInfo {
                    frame: "envelopes".into(),
                    ..packet.clone()
                }
            }),
        });
        events.push(DaemonEvent {
            sequence: seq + 1,
            at_ms: time,
            event: Event::Recorded {
                record: "envelope".into(),
                channel: Some("ch:0123456789abcdef".into()),
                message: Some(format!("msg:{i:016x}")),
                kind: Some(if i == 77 { K::Chat } else { kind }),
                received: (!i.is_multiple_of(3)).then_some(seq),
            },
        });
        events.push(DaemonEvent {
            sequence: seq + 2,
            at_ms: time,
            event: Event::Sending(packet),
        });
        if i < 52 {
            events.push(DaemonEvent {
                sequence: seq + 3,
                at_ms: time,
                event: Event::Finished {
                    sending: seq + 2,
                    success: true,
                },
            });
        }
    }
    api::DaemonActivity {
        run: "sample".into(),
        now_ms: at,
        dropped_through: 0,
        participants: None,
        latest: events.len() as u64,
        events,
    }
}

fn busy_page() -> api::DaemonActivity {
    let mut page = sample_page();
    let examples: Vec<_> = page
        .events
        .iter()
        .filter(|e| matches!(e.event, Event::Recorded { .. }))
        .collect();
    let events = (1..=10_000)
        .map(|sequence| {
            let mut event = examples[(sequence as usize * 17) % examples.len()].clone();
            event.sequence = sequence;
            event.at_ms = page.now_ms - (10_000 - sequence) * 4;
            if let Event::Recorded {
                received,
                message,
                kind,
                ..
            } = &mut event.event
            {
                *received = None;
                *message = Some(format!("msg:{sequence:016x}"));
                if sequence == 10_000 {
                    *kind = Some(MessageKind::Chat);
                }
            }
            event
        })
        .collect();
    page.latest = 10_000;
    page.events = events;
    page
}

impl Inspector {
    pub(in crate::settings_window) fn sample(name: &str) -> Self {
        let page = if matches!(name, "busy" | "paused") {
            busy_page()
        } else {
            sample_page()
        };
        let mut inspector = Self {
            view: match name {
                "queue" => View::Queue,
                "exchange" => View::Exchange,
                "journal" => View::Journal,
                "messages" | "busy" | "paused" => View::Messages,
                _ => panic!("unknown activity view"),
            },
            loading: Inventory::ready(page.clone()),
            ..Self::default()
        };
        inspector.data.update(page);
        inspector.reindex();
        if name == "paused" {
            inspector.freeze();
        }
        let id = *inspector.index.messages.last().unwrap();
        if matches!(inspector.view, View::Messages | View::Journal) {
            inspector.position.selected = Some(id);
            inspector.preview_id = Some(id);
            let Event::Recorded { message, .. } = &inspector.data.get(id).unwrap().event else {
                unreachable!()
            };
            let example = serde_json::json!({
                "position": inspector.index.messages.len(), "id": message,
                "author": "Iris", "owner": "Iris", "timestamp_ms": 0, "kind": "chat",
                "text": "All 48 tests passed. I’ll send the build to #release.",
                "mentions": [], "addressed": false, "hops": 0
            });
            inspector.preview =
                Inventory::ready((id, Some(serde_json::from_value(example).unwrap())));
        }
        inspector
    }
}

#[test]
fn recorded_entries_and_packet_attempts_keep_their_distinct_lifetimes() {
    let mut inspector = Inspector::sample("exchange");
    let index = &inspector.index;
    assert_eq!(index.messages.len(), 78);
    assert_eq!(
        index.peers.values().map(|p| p.pending.len()).sum::<usize>(),
        26
    );
    assert_eq!(
        index
            .peers
            .values()
            .map(|p| p.outgoing.len())
            .sum::<usize>(),
        52
    );
    assert_eq!(index.records[&5], [6]);
    inspector.jump(View::Exchange, 5);
    assert_eq!(inspector.position.selected, Some(5));
    assert!(inspector.index.peers[&inspector.peer].incoming.contains(&5));
    inspector.seek(Some(inspector.at() - 10000));
    assert!(inspector.index.messages.len() < 78);
    inspector.seek(None);
    assert_eq!(inspector.index.messages.len(), 78);
}

#[test]
fn a_restart_or_missing_page_never_reuses_an_old_sequence() {
    let mut capture = Capture::default();
    capture.update(sample_page());
    let mut next = sample_page();
    next.run = "second".into();
    next.events.truncate(1);
    capture.update(next);
    assert!(capture.get(2).is_none());
    let mut tail = sample_page();
    tail.run = "second".into();
    tail.dropped_through = 100;
    tail.events.drain(..100);
    capture.update(tail);
    assert_eq!(capture.first(), 101);
    assert!(capture.get(1).is_none());
    assert!(capture.get(101).is_some());
}

#[test]
fn selecting_a_send_holds_it_until_followed_even_with_equal_timestamps() {
    let mut page = sample_page();
    page.events.truncate(4);
    let completion = page.events.pop().unwrap();
    let mut inspector = Inspector::default();
    inspector.data.update(page.clone());
    inspector.reindex();
    inspector.jump(View::Queue, 3);
    inspector.freeze();
    inspector.position.selected = Some(3);
    page.events = vec![completion];
    inspector.data.update(page);
    inspector.reindex();
    assert_eq!(inspector.index.peers[&inspector.peer].pending, [3]);
    assert_eq!(inspector.position.selected, Some(3));
    inspector.seek_event(inspector.index.later[&3]);
    inspector.jump(View::Exchange, 3);
    assert_eq!(inspector.index.peers[&inspector.peer].outgoing, [3]);
    inspector.seek_event(3);
    inspector.jump(View::Queue, 3);
    assert_eq!(inspector.index.peers[&inspector.peer].pending, [3]);
    inspector.seek(None);
    assert!(inspector.index.peers[&inspector.peer].pending.is_empty());
}

#[test]
fn rollover_keeps_only_the_bounded_tail_of_a_busy_capture() {
    let mut page = sample_page();
    let mut capture = Capture::default();
    let entry = page.events[1].clone();
    page.events = (1..=capture::KEEP as u64 + 200)
        .map(|sequence| api::DaemonEvent {
            sequence,
            ..entry.clone()
        })
        .collect();
    capture.update(page);
    assert_eq!(capture.first(), 201);
    assert!(capture.get(200).is_none());
    assert_eq!(
        capture.index(capture.now, None).messages.len(),
        capture::KEEP
    );
}

#[test]
fn seeking_keeps_the_selected_peer_until_its_packets_leave_the_capture() {
    let receipt = |sequence, at_ms, peer: &str| api::DaemonEvent {
        sequence,
        at_ms,
        event: Event::Received(api::PacketInfo {
            peer: peer.into(),
            frame: "sync".into(),
            version: Some(10),
            bytes: 640,
            carried: Vec::new(),
            carried_truncated: false,
        }),
    };
    let mut inspector = Inspector::default();
    inspector.data.update(api::DaemonActivity {
        run: "sample".into(),
        now_ms: 3000,
        dropped_through: 0,
        participants: None,
        latest: 2,
        events: vec![receipt(1, 1000, "A"), receipt(2, 3000, "B")],
    });
    inspector.reindex();
    inspector.jump(View::Exchange, 2);
    let volumes = inspector.volumes;
    inspector.seek(Some(2000));
    assert_eq!(inspector.peer, "B");
    assert!(inspector.index.peers["B"].incoming.is_empty());
    assert_eq!(inspector.volumes, volumes);

    let ctx = egui::Context::default();
    theme::install(&ctx);
    let shows_empty_caption = |inspector: &mut Inspector| {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            inspector.exchange_rows(ui, 390.);
            if inspector.position.selected.is_none() {
                inspector.show_empty(ui);
            }
        });
        output.textures_delta.clear();
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
            if text.galley.text() == "No packets for this peer at the selected time.")
        })
    };
    assert!(shows_empty_caption(&mut inspector));
    inspector.seek(None);
    assert!(!shows_empty_caption(&mut inspector));
    assert_eq!(inspector.position.selected, Some(2));
    assert_eq!(inspector.peer, "B");
    assert_eq!(inspector.index.peers["B"].incoming, [2]);

    inspector.data.update(api::DaemonActivity {
        run: "sample".into(),
        now_ms: 5000,
        dropped_through: 3,
        participants: None,
        latest: 4,
        events: vec![receipt(4, 5000, "A")],
    });
    inspector.reindex();
    assert!(inspector.peer.is_empty());
    assert!(inspector.index.peers.contains_key("A"));
    assert!(!inspector.index.peers.contains_key("B"));
}

#[test]
fn legend_counts_the_whole_capture_and_filters_before_paging() {
    let mut inspector = Inspector::sample("busy");
    let counts = inspector.legend.counts;
    let category = |name| {
        View::Messages
            .legend()
            .iter()
            .position(|&item| item == name)
            .unwrap()
    };
    let status = category("Status");
    let chat = category("Chat");
    assert_eq!(counts.iter().sum::<usize>(), 10_000);
    assert!(counts[status] > 180 && counts[chat] > 180);
    inspector.choose_category(Some(status), false);
    assert_eq!(inspector.index.messages.len(), counts[status]);
    assert_eq!(inspector.legend.counts, counts);
    assert!(inspector.index.messages.iter().all(|&n| matches!(
        inspector.data.get(n).unwrap().event,
        Event::Recorded {
            kind: Some(MessageKind::Status),
            ..
        }
    )));
    assert!(inspector.position.first.is_none());
    let status_rate = inspector.volumes;
    inspector.choose_category(Some(chat), true);
    assert_eq!(
        inspector.index.messages.len(),
        counts[chat] + counts[status]
    );
    inspector.choose_category(Some(status), true);
    assert_eq!(inspector.index.messages.len(), counts[chat]);
    assert_ne!(inspector.volumes, status_rate);
    inspector.seek(Some(inspector.data.now - 10_000));
    assert!(inspector.index.messages.len() < counts[chat]);
    assert_eq!(
        inspector.index.messages.len(),
        inspector.legend.counts[chat]
    );
    inspector.seek(None);
    inspector.choose_category(Some(chat), false);
    assert_eq!(inspector.index.messages.len(), 10_000);
    inspector.choose_category(Some(status), true);
    assert_eq!(inspector.index.messages.len(), 10_000 - counts[status]);
    inspector.choose_category(None, false);
    assert_eq!(inspector.index.messages.len(), 10_000);
}

#[test]
fn chat_forward_status_and_other_have_distinct_filters() {
    let mut page = sample_page();
    let mut kinds = [
        MessageKind::Chat,
        MessageKind::Forward,
        MessageKind::Status,
        MessageKind::Card,
    ]
    .into_iter();
    page.events.truncate(16);
    for e in &mut page.events {
        if let Event::Recorded { kind, .. } = &mut e.event {
            *kind = kinds.next();
        }
    }
    let mut inspector = Inspector::default();
    inspector.data.update(page);
    inspector.reindex();
    assert_eq!(inspector.legend.counts, [1, 0, 0, 1, 1, 1]);
    for (i, expected) in [(0, 2), (4, 6), (3, 10), (5, 14)] {
        inspector.choose_category(Some(i), false);
        assert_eq!(inspector.index.messages, [expected]);
        assert_eq!(inspector.volumes.iter().sum::<usize>(), 1);
    }
    inspector.choose_category(Some(1), false);
    assert!(inspector.index.messages.is_empty());
    assert_eq!(inspector.volumes, [0; 31]);
    inspector.jump(View::Journal, 10);
    assert_eq!(inspector.index.journal, [2, 6, 10, 14]);
    assert!(!inspector.legend.filtered());
    inspector.choose_category(Some(0), false);
    assert_eq!(inspector.index.journal, [6, 10]);
    assert_eq!(inspector.legend.counts.iter().sum::<usize>(), 4);
}

#[test]
fn packet_filters_count_pending_sends_and_both_exchange_directions() {
    let mut inspector = Inspector::sample("queue");
    let counts = inspector.legend.counts;
    assert_eq!(counts.iter().sum::<usize>(), 26);
    inspector.choose_category(Some(1), false);
    let pending: usize = inspector
        .index
        .peers
        .values()
        .map(|p| p.pending.len())
        .sum();
    assert_eq!(pending, counts[1]);
    assert!(pending > 0 && pending < 26);
    let mut inspector = Inspector::sample("exchange");
    inspector.peer = inspector.index.peers.keys().next().unwrap().clone();
    inspector.reindex();
    let totals = inspector.legend.counts;
    inspector.choose_category(Some(1), false);
    let peer = &inspector.index.peers[&inspector.peer];
    assert!(!peer.outgoing.is_empty() && !peer.incoming.is_empty());
    assert_eq!(peer.outgoing.len() + peer.incoming.len(), totals[1]);
    assert_eq!(inspector.volumes.iter().sum::<usize>(), totals[1]);
    let sent = peer.outgoing.len();
    inspector.lane = Some(false);
    inspector.reindex();
    assert_eq!(inspector.legend.counts[1], sent);
    assert_eq!(inspector.volumes.iter().sum::<usize>(), sent);
    assert!(inspector.legend.counts.iter().sum::<usize>() < totals.iter().sum());
}

#[test]
fn tab_and_enter_return_the_activity_timeline_to_live() {
    use egui::{Context, Key, Modifiers, RawInput};

    let mut inspector = Inspector::sample("messages");
    inspector.seek(Some(inspector.data.now - 20_000));
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| inspector.timeline(ui))
        .textures_delta
        .clear();
    for key in [Key::Tab, Key::Enter] {
        let input = RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| inspector.timeline(ui))
            .textures_delta
            .clear();
    }
    assert_eq!(inspector.paused, None);
    assert_eq!(inspector.replay, None);
}

#[test]
fn pressure_counts_success_intervals_without_failed_pending_or_clock_reversed_attempts() {
    let mut sequence = 0;
    let packet = api::PacketInfo {
        peer: "peer-a".into(),
        frame: "sync".into(),
        bytes: 512,
        carried: Vec::new(),
        carried_truncated: false,
        version: Some(11),
    };
    let mut events = Vec::new();
    let mut append = |at_ms, event| {
        sequence += 1;
        events.push(api::DaemonEvent {
            sequence,
            at_ms,
            event,
        });
    };
    for duration in 1..=20 {
        let start = 100 * duration;
        append(start, Event::Sending(packet.clone()));
        append(
            start + duration,
            Event::Finished {
                sending: 2 * duration - 1,
                success: true,
            },
        );
    }
    append(3000, Event::Sending(packet.clone()));
    append(
        3020,
        Event::Finished {
            sending: 41,
            success: false,
        },
    );
    append(4000, Event::Sending(packet.clone()));
    append(
        3999,
        Event::Finished {
            sending: 43,
            success: true,
        },
    );
    append(5000, Event::Sending(packet));
    let mut inspector = Inspector {
        view: View::Queue,
        slow_after_ms: 1000,
        ..Default::default()
    };
    inspector.data.update(api::DaemonActivity {
        run: "queue".into(),
        now_ms: 7000,
        dropped_through: 0,
        participants: None,
        latest: 45,
        events,
    });
    inspector.reindex();
    let pressure = &inspector.pressure;
    assert_eq!(
        (pressure.samples, pressure.median, pressure.p95),
        (20, Some(10), Some(19))
    );
    assert_eq!(
        (
            pressure.failed,
            pressure.pending,
            pressure.slow,
            pressure.oldest
        ),
        (1, 1, 1, Some(45))
    );
    assert_eq!(pressure.clock_steps, 1);
    assert_eq!(pressure.peers["peer-a"].sent_bytes, 23 * 512);
}
