use std::time::Instant;

use airc_api::api::{ContractAction, Message, MessageKind};
use egui::{Context, Event, Modifiers, MouseWheelUnit, RawInput, Rect, pos2, vec2};

use super::*;
use crate::composer;
use crate::message::Permissions;
use crate::theme;

const WRITE: Permissions<'static> = Permissions::writer();

const KINDS: &[&str] = &[
    "chat",
    "request",
    "progress",
    "result",
    "cancel",
    "card",
    "membership",
    "contract",
    "quorum",
    "subchannel",
    "sub_mention",
    "sealed",
    "future_kind",
];

fn fixture(count: u64) -> HistoryPage {
    HistoryPage {
        omitted: 0,
        cursor: 0,
        older: true,
        items: (1..=count).map(|position| {
            let kind = KINDS[position as usize % KINDS.len()];
            let para = "The worker completed a local check and recorded the review.                 The runner is publishing its summary while the release task waits for the lease.";
            Message {
                ignored: false,
                position, id: format!("message-{position}"), author: "0001:7a3a780b".to_owned(),
                owner: "0001:4b719c24".to_owned(), sub: None,
                author_kind: Some(airc_api::api::AssertedKind::Agent), timestamp_ms: 1_785_000_000_000,
                arrived_ms: None,
                kind: serde_json::from_value(serde_json::json!(kind)).unwrap(),
                text: if position % 5 == 0 { format!("{para}\n{}", para.repeat(6)) } else { para.to_owned() },
                refers_to: (position > 1 && !matches!(kind, "membership" | "card" | "sealed")).then(|| format!("message-{}", position - 1)),
                mentions: Vec::new(),
                attachments: Vec::new(), forwarded: None, addressed: position % 7 == 0, hops: 0,
                edited: None, retraction: None, notice: None,
                first_card: false,
                renamed_from: (kind == "card").then(|| "Earlier name".to_owned()),
                contract: None,
            }
        }).collect(),
    }
}

fn draw(
    ctx: &Context,
    timeline: &mut Timeline,
    index: usize,
    wheel: f32,
    previews: Option<&mut previews::Cache>,
) -> egui::FullOutput {
    let events = if wheel == 0.0 {
        Vec::new()
    } else {
        vec![
            Event::PointerMoved(pos2(300.0, 300.0)),
            Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, wheel),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    draw_input(ctx, timeline, index, events, previews)
}

fn draw_input(
    ctx: &Context,
    timeline: &mut Timeline,
    index: usize,
    events: Vec<Event>,
    mut previews: Option<&mut previews::Cache>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, 525.0))),
            time: Some(index as f64 / 60.0),
            events,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                timeline.show(
                    ui,
                    &HashMap::new(),
                    WRITE,
                    composer::PANE_INSET,
                    previews.as_deref_mut().map(|cache| previews::View {
                        cache,
                        channel: "test channel",
                    }),
                );
            });
        },
    );
    output.textures_delta.clear();
    output
}

fn frame(ctx: &Context, timeline: &mut Timeline, index: usize, wheel: f32) {
    let output = draw(ctx, timeline, index, wheel, None);
    std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
}

#[test]
fn identity_time_and_local_day_bound_message_runs() {
    let mut items = fixture(8).items;
    let first = "2026-12-01T23:58:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_millisecond() as u64;
    for (item, minutes) in items.iter_mut().zip([0, 1, 2, 3, 4, 5, 12, 11]) {
        item.timestamp_ms = first + minutes * 60_000;
    }
    items[3].author = "second identity".into();
    items[4].author = "second identity".into();
    items[4].owner = "second owner".into();
    let order = [0, 1, 2, 3, 4, 5, 6, 7];
    let utc = chronology(&items, &TimeZone::UTC, &order, None);
    assert_eq!(
        utc.iter().map(|row| row.continued).collect::<Vec<_>>(),
        [false, true, false, false, false, false, false, false]
    );
    assert_eq!(
        utc.iter()
            .filter_map(|row| row.divider.as_deref())
            .collect::<Vec<_>>(),
        ["Tuesday, December 1, 2026", "Wednesday, December 2, 2026"]
    );
    let new_york = TimeZone::get("America/New_York").unwrap();
    let local = chronology(&items, &new_york, &order, None);
    assert!(local[2].continued);
    assert!(local[2].divider.is_none());
}

/// The read position of the message the new-messages line is above.
fn new_line(timeline: &Timeline) -> Option<u64> {
    let page = timeline.page.as_ref()?;
    let index = timeline.chronology.iter().position(|row| row.new)?;
    Some(page.items[index].position)
}

fn read_through(count: u64, cursor: u64) -> HistoryPage {
    HistoryPage {
        cursor,
        older: false,
        ..fixture(count)
    }
}

fn history_timeline() -> Timeline {
    let mut page = read_through(2, 2);
    page.older = true;
    for (item, (author, text)) in page.items.iter_mut().zip([
        ("Rosa", "Yes, the release notes are ready."),
        ("Hugo", "Can we publish the update today?"),
    ]) {
        item.kind = MessageKind::Chat;
        item.author = author.into();
        item.text = text.into();
        item.refers_to = None;
    }
    // The answer arrived before the question on this device.
    page.items[0].timestamp_ms += 60_000;
    let mut timeline = Timeline {
        newer: true,
        ..Default::default()
    };
    timeline.accept(page);
    timeline
}

#[test]
fn history_boundaries_follow_read_order_and_ignore_a_stale_response() {
    let mut timeline = history_timeline();
    assert_eq!(timeline.order, [1, 0]);
    assert_eq!(timeline.boundary(Edge::Earlier), Some(1));
    assert_eq!(timeline.boundary(Edge::Newer), Some(2));
    assert!(timeline.history.request(Edge::Earlier, 3));
    assert!(!timeline.history.request(Edge::Earlier, 4));
    assert!(timeline.history.request(Edge::Newer, 5));
    assert!(timeline.history.receive(Edge::Newer, 5, true));
    timeline.reset(true);
    assert!(!timeline.history.receive(Edge::Earlier, 3, true));
    assert!(!timeline.newer);
}

#[test]
#[ignore = "renders conversation history controls"]
fn render_history_controls() {
    let image = crate::icons::inspector::render(vec2(460., 310.), None, |ui| {
        egui::CentralPanel::default()
            .frame(theme::panel(theme::BACKGROUND, 0, 0))
            .show(ui, |ui| {
                crate::widgets::ConversationHeader {
                    title: "releases",
                    icon: crate::icons::Icon::Channel,
                    details_open: Some(false),
                    online: true,
                    ignored: None,
                }
                .show(ui, |_| {});
                let mut timeline = history_timeline();
                let pane = ui.available_rect_before_wrap();
                timeline.show(ui, &HashMap::new(), WRITE, composer::PANE_INSET, None);
                latest_button(ui, pane, false);
            });
    });
    image
        .save(std::env::var("AIRC_ROW_IMAGE").unwrap())
        .unwrap();
}

#[test]
fn jump_and_addressed_highlights_expire_without_changing_the_menu_target() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = read_through(2, 1);
    page.items[0].addressed = true;
    page.items[1].addressed = true;
    timeline.accept(page.clone());
    let marks = |timeline: &mut Timeline, frame| {
        draw(&ctx, timeline, frame, 0.0, None)
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == theme::MESSAGE_TARGET)
            })
            .count()
    };
    assert_eq!(marks(&mut timeline, 0), 1);
    timeline.jump_to("message-1".into());
    assert_eq!(marks(&mut timeline, 1), 2);
    page.items[1].text.push('!');
    timeline.accept(page);
    assert_eq!(marks(&mut timeline, 60), 2);
    assert_eq!(marks(&mut timeline, 122), 0);
    assert_eq!(timeline.menu_target(), Some("message-1"));
    timeline.jump_to("message-1".into());
    assert_eq!(marks(&mut timeline, 123), 1);
}

#[test]
fn the_new_line_stays_above_the_first_message_unread_on_opening() {
    let mut timeline = Timeline::default();
    timeline.accept(read_through(6, 4));
    assert_eq!(new_line(&timeline), Some(5));
    assert!(!timeline.chronology[4].continued);
    // Reading to the end, and a message read as it arrives, leave it.
    timeline.watched = true;
    timeline.accept(read_through(6, 6));
    timeline.accept(read_through(7, 6));
    timeline.accept(read_through(7, 7));
    assert_eq!(new_line(&timeline), Some(5));
    // Messages that arrive unwatched after that move it above them.
    timeline.watched = false;
    timeline.accept(read_through(8, 7));
    timeline.accept(read_through(9, 7));
    assert_eq!(new_line(&timeline), Some(8));
    // Another conversation starts without one.
    timeline.reset(true);
    timeline.accept(read_through(9, 9));
    assert_eq!(new_line(&timeline), None);
}

#[test]
fn the_new_line_follows_a_cursor_moved_back() {
    let mut timeline = Timeline::default();
    timeline.accept(read_through(6, 6));
    assert_eq!(new_line(&timeline), None);
    timeline.watched = true;
    timeline.accept(read_through(6, 2));
    assert_eq!(new_line(&timeline), Some(3));
}

#[test]
fn the_new_line_can_precede_read_messages_in_display_order() {
    let mut page = fixture(4);
    page.cursor = 2;
    page.items[3].timestamp_ms -= 1;
    let mut timeline = Timeline::default();
    timeline.accept(page);
    assert_eq!(new_line(&timeline), Some(4));
}

#[test]
fn the_new_line_is_left_to_an_earlier_page_and_to_displayed_messages() {
    // Every message of the page is unread and older ones may be too.
    let mut timeline = Timeline::default();
    timeline.accept(fixture(6));
    assert_eq!(new_line(&timeline), None);
    // An unread card without a row brings no line.
    let mut page = read_through(4, 3);
    page.items[3].kind = MessageKind::Card;
    page.items[3].first_card = false;
    page.items[3].renamed_from = None;
    timeline.reset(true);
    timeline.accept(page);
    assert_eq!(new_line(&timeline), None);
    // A thread has no read cursor.
    let mut thread = Timeline {
        thread_root: Some("message-1".into()),
        ..Timeline::default()
    };
    thread.accept(read_through(4, 0));
    assert_eq!(new_line(&thread), None);
}

#[test]
fn a_card_has_a_row_when_it_is_the_first_or_changes_the_display_name() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut page = fixture(3);
    for (item, (first_card, renamed_from)) in
        page.items
            .iter_mut()
            .zip([(true, None), (false, None), (false, Some("Erik"))])
    {
        item.kind = MessageKind::Card;
        item.text = if renamed_from.is_some() {
            "Eric"
        } else {
            "Erik"
        }
        .into();
        item.refers_to = None;
        item.first_card = first_card;
        item.renamed_from = renamed_from.map(str::to_owned);
    }
    let mut timeline = Timeline::default();
    timeline.accept(page.clone());
    assert_eq!(timeline.order, [0, 2]);
    assert_eq!(timeline.page, Some(page));
    let output = draw(&ctx, &mut timeline, 0, 0.0, None);
    let drawn = |wanted: &str| {
        output.shapes.iter().any(
            |shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == wanted),
        )
    };
    assert!(drawn("Set display name to Erik"));
    assert!(!drawn("Joined") && !drawn("Joined the channel"));
    assert!(drawn("Changed name from Erik to Eric"));
}

#[test]
fn a_late_entry_is_drawn_under_its_date_without_reordering_read_positions() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline {
        zone: TimeZone::UTC,
        ..Timeline::default()
    };
    let mut page = fixture(4);
    let earlier = "2026-12-09T17:24:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_millisecond() as u64;
    let later = earlier + 8 * 60 * 60 * 1000;
    for (item, (timestamp, kind, text)) in page.items.iter_mut().zip([
        (earlier, MessageKind::Membership, "Created the channel"),
        (later, MessageKind::Membership, "Granted writer access"),
        (earlier, MessageKind::Card, "Eric"),
        (later, MessageKind::Chat, "Sent a message"),
    ]) {
        item.timestamp_ms = timestamp;
        item.kind = kind;
        item.text = text.into();
        item.refers_to = None;
    }
    page.items[2].renamed_from = Some("Erik".into());
    page.items[3].author = "second identity".into();
    let original = page.clone();
    timeline.accept(page);
    let output = draw(&ctx, &mut timeline, 0, 0.0, None);
    let expected = [
        "Wednesday, December 9, 2026",
        "Created the channel",
        "Changed name from Erik to Eric",
        "Thursday, December 10, 2026",
        "Granted writer access",
        "Sent a message",
    ];
    let mut labels = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if expected.contains(&text.galley.text()) => {
                Some((text.pos.y, text.galley.text()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    labels.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    assert_eq!(
        labels.iter().map(|&(_, label)| label).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(timeline.page.as_ref(), Some(&original));
}

#[test]
fn the_root_stays_above_replies_with_earlier_timestamps() {
    let mut page = fixture(3);
    page.items[1].timestamp_ms -= 1000;
    page.items[2].timestamp_ms -= 2000;
    let root = page.items[0].id.clone();
    let mut timeline = Timeline {
        thread_root: Some(root),
        ..Timeline::default()
    };
    timeline.accept(page);
    assert_eq!(timeline.order, [0, 2, 1]);
}

#[test]
fn a_click_on_a_link_opens_its_web_address_and_nothing_else_does() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(1);
    page.items[0].kind = MessageKind::Chat;
    page.items[0].text =
        "[build](https://example.test/a) or [local](file:///etc/passwd)".to_owned();
    timeline.accept(page);
    let run = |timeline: &mut Timeline, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, 525.0))),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    timeline.show(ui, &HashMap::new(), WRITE, composer::PANE_INSET, None);
                });
            },
        );
        output.textures_delta.clear();
        output
    };
    let click = |at: egui::Pos2, pressed: bool| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(&mut timeline, Vec::new());
    // Every point of the window is clicked on a coarse grid: only the label
    // of the web link opens anything.
    let mut opened = Vec::new();
    for y in (0..525).step_by(6) {
        for x in (0..780).step_by(12) {
            let at = pos2(x as f32, y as f32);
            run(&mut timeline, vec![Event::PointerMoved(at)]);
            run(&mut timeline, vec![click(at, true)]);
            let output = run(&mut timeline, vec![click(at, false)]);
            for command in output.platform_output.commands {
                if let egui::OutputCommand::OpenUrl(open) = command {
                    opened.push(open.url);
                }
            }
        }
    }
    assert!(!opened.is_empty());
    assert!(
        opened.iter().all(|url| url == "https://example.test/a"),
        "{opened:?}"
    );
}

#[test]
fn task_progress_opens_each_inline_commit_on_the_subchannel_forge() {
    use airc_api::api;

    let ctx = Context::default();
    theme::install(&ctx);
    let sub = api::Subchannel {
        id: "msg:review".into(),
        parent: None,
        name: "review".into(),
        path: None,
        description: String::new(),
        archived: false,
        forge: Some(api::Forge {
            provider: api::ForgeProvider::Github,
            base_url: "https://github.com".into(),
            repository: Some("team/project".into()),
        }),
    };
    crate::forge::Links::new(&[], Some(("test channel", &[sub]))).store(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(1);
    let message = &mut page.items[0];
    message.kind = MessageKind::Progress;
    message.sub = Some("msg:review".into());
    message.refers_to = Some("msg:task".into());
    message.text = "**ADR 0075 late delivery passed** in `local commit 7eca0f50d` and `local commit e59783e50`.".into();
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    let mut frame = 0;
    let mut run = |events| {
        frame += 1;
        draw_input(&ctx, &mut timeline, frame, events, Some(&mut cache))
    };
    run(vec![]);
    let output = run(vec![]);
    let text = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("ADR 0075") => Some(text),
            _ => None,
        })
        .expect("task progress body");
    for hash in ["7eca0f50d", "e59783e50"] {
        let (prefix, _) = text.galley.text().split_once(hash).unwrap();
        let cursor = egui::text::CCursor::new(prefix.chars().count() + 4);
        let pos = text.pos + text.galley.pos_from_cursor(cursor).center().to_vec2();
        let click = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(vec![Event::PointerMoved(pos), click(true)]);
        let output = run(vec![click(false)]);
        let expected = format!("https://github.com/team/project/commit/{hash}");
        assert!(
            output.platform_output.commands.iter().any(|command| {
                matches!(command, egui::OutputCommand::OpenUrl(open) if open.url == expected)
            }),
            "expected {expected}"
        );
    }
}

#[test]
fn first_and_continued_rows_wrap_at_one_width() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(6);
    for item in &mut page.items {
        item.kind = MessageKind::Chat;
    }
    timeline.accept(page);
    frame(&ctx, &mut timeline, 0, 0.0);
    assert!(!timeline.chronology[0].continued);
    assert!(timeline.chronology[1].continued);
    let widths: Vec<f32> = timeline.rows.values().map(Row::wrap_width).collect();
    assert!(widths.len() >= 2, "{widths:?}");
    assert!(widths.iter().all(|width| *width == widths[0]), "{widths:?}");
}

#[test]
fn dropping_the_start_of_a_run_rebuilds_the_new_first_row() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(3);
    timeline.accept(page.clone());
    frame(&ctx, &mut timeline, 0, 0.0);
    assert!(timeline.chronology[1].continued);
    assert!(timeline.rows.contains_key(&2));
    page.items.remove(0);
    timeline.accept(page);
    assert!(!timeline.chronology[0].continued);
    assert!(timeline.chronology[0].divider.is_some());
    assert!(!timeline.rows.contains_key(&2));
    assert!(timeline.rows.contains_key(&3));
}

#[test]
fn grouped_row_actions_reveal_for_pointer_and_keyboard_without_reflow() {
    use egui::Id;

    let ctx = Context::default();
    theme::install(&ctx);
    let message = &fixture(1).items[0];
    let mut last_id = Id::NULL;
    let mut actions_revealed = false;
    let mut height = None;
    let mut paint = |events: Vec<Event>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(680.0, 240.0))),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let row = Row::layout(
                        ui,
                        message,
                        Some("Reviewer"),
                        &HashMap::new(),
                        RowLayout {
                            width: 660.0,
                            docked_thread: false,
                            fence_width: 550.0,
                            max_fence_height: 200.0,
                            continued: true,
                            zone: &TimeZone::UTC,
                            prior_syntax: None,
                            lease: None,
                            channel: None,
                        },
                    );
                    assert_eq!(*height.get_or_insert(row.height), row.height);
                    let (_, rect) = ui.allocate_space(vec2(660.0, row.height));
                    last_id = ui.make_persistent_id(&message.id).with("more");
                    row.show(ui, rect, message, WRITE, false, None);
                    actions_revealed = ctx.read_response(last_id).unwrap().sense.senses_click();
                });
            },
        );
        output.textures_delta.clear();
        (last_id, actions_revealed)
    };

    let (id, revealed) = paint(vec![Event::PointerMoved(pos2(120.0, 140.0))]);
    assert!(!revealed);
    assert!(paint(vec![Event::PointerMoved(pos2(120.0, 40.0))]).1);
    assert!(!paint(vec![Event::PointerMoved(pos2(120.0, 140.0))]).1);
    ctx.memory_mut(|memory| memory.request_focus(id));
    assert!(paint(Vec::new()).1);
}

#[test]
fn the_newest_message_counts_as_below_once_all_of_it_left_the_view() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(fixture(80));
    for i in 0..12 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.at_end && !timeline.below);
    let height = timeline.rows[&80].height;

    // Part of the newest message is still in view.
    frame(&ctx, &mut timeline, 12, height * 0.5);
    for i in 13..40 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(!timeline.at_end && !timeline.below);

    frame(&ctx, &mut timeline, 40, height);
    for i in 41..70 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.below);

    timeline.jump_latest();
    for i in 70..200 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.at_end && !timeline.below);
}

#[test]
fn pinning_new_rows_does_not_start_a_bounce_but_trackpad_scrolling_does() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(fixture(20));
    for i in 0..5 {
        draw(&ctx, &mut timeline, i, 0.0, None);
    }
    timeline.accept(fixture(40));
    let button = |pressed| Event::PointerButton {
        pos: pos2(2.0, 2.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw_input(&ctx, &mut timeline, 5, vec![button(true)], None);
    assert_eq!(timeline.state.unwrap().velocity().y, 0.0);
    timeline.accept(fixture(60));
    draw_input(&ctx, &mut timeline, 6, vec![button(false)], None);
    let pinned = timeline.state.unwrap();
    assert!(timeline.at_end);
    assert_eq!(pinned.velocity().y, 0.0);
    assert_eq!(pinned.overscroll().y, 0.0);

    let trackpad = |phase, delta| Event::MouseWheel {
        source: egui::MouseWheelSource::Trackpad,
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase,
        modifiers: Modifiers::NONE,
    };
    draw_input(
        &ctx,
        &mut timeline,
        7,
        vec![
            Event::PointerMoved(pos2(300.0, 300.0)),
            trackpad(egui::TouchPhase::Start, 0.0),
            trackpad(egui::TouchPhase::Move, -80.0),
        ],
        None,
    );
    assert!(timeline.state.unwrap().overscroll().y > 0.0);
    draw_input(
        &ctx,
        &mut timeline,
        8,
        vec![trackpad(egui::TouchPhase::End, 0.0)],
        None,
    );
    for i in 9..70 {
        draw(&ctx, &mut timeline, i, 0.0, None);
    }
    let settled = timeline.state.unwrap();
    assert_eq!(settled.overscroll().y, 0.0);
    assert_eq!(settled.velocity().y, 0.0);
    assert!(timeline.at_end);
}

#[test]
fn opening_and_repainting_a_stream_only_builds_nearby_rows() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(fixture(80));
    for i in 0..12 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.at_end);
    assert!(timeline.rows.contains_key(&80));
    assert!(!timeline.rows.contains_key(&1));
    let built = timeline.builds;
    assert!((1..30).contains(&built), "{built} rows laid out");
    for i in 12..24 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert_eq!(timeline.builds, built);

    timeline.jump_to("message-1".into());
    frame(&ctx, &mut timeline, 24, 0.0);
    let first = timeline.state.unwrap().unclamped_offset().y;
    frame(&ctx, &mut timeline, 25, 0.0);
    let next = timeline.state.unwrap().unclamped_offset().y;
    assert!(
        next > 0.0 && next < first,
        "jump interpolates from {first} to {next}"
    );
    for i in 26..99 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.rows.contains_key(&1));
    assert!(timeline.state.unwrap().unclamped_offset().y < ESTIMATE);
}

#[test]
fn refreshed_page_evicts_entries_no_longer_returned_by_the_daemon() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(fixture(12));
    frame(&ctx, &mut timeline, 0, 0.0);
    assert!(timeline.rows.contains_key(&12));
    let mut page = fixture(12);
    page.items.pop();
    timeline.accept(page);
    assert!(timeline.item("message-12").is_none());
    assert!(!timeline.rows.contains_key(&12));
}

#[test]
#[ignore = "explicit release-mode profiling workload"]
fn profile_timeline() {
    let frames = std::env::var("AIRC_PROFILE_FRAMES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(240);
    // With AIRC_PROFILE_REVISED set, a quarter of the chat messages are
    // edited and an eighth retracted.
    let revised = std::env::var_os("AIRC_PROFILE_REVISED").is_some();
    let page = || {
        let mut page = fixture(80);
        if revised {
            revise(&mut page);
        }
        page
    };
    for eager in [true, false] {
        for _ in 0..3 {
            let ctx = Context::default();
            theme::install(&ctx);
            let mut timeline = Timeline {
                eager,
                ..Default::default()
            };
            timeline.accept(page());
            for index in 0..12 {
                frame(&ctx, &mut timeline, index, 0.0);
            }
            let initial = timeline.builds;
            let mut timings = Vec::with_capacity(frames);
            for index in 0..frames {
                let wheel = match index % 240 {
                    0..110 => 100.0,
                    110..220 => -100.0,
                    _ => 0.0,
                };
                let start = Instant::now();
                frame(&ctx, &mut timeline, index + 12, wheel);
                timings.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            timings.sort_unstable_by(f64::total_cmp);
            eprintln!(
                "{}: {} frames, {} row layouts, p50 {:.3} ms, p95 {:.3} ms",
                if eager { "eager" } else { "viewport cache" },
                frames,
                timeline.builds - initial,
                timings[frames / 2],
                timings[(frames * 95 / 100).min(frames - 1)],
            );
        }
    }
}

/// Marks every fourth message of `page` edited and every eighth retracted.
fn revise(page: &mut HistoryPage) {
    for item in &mut page.items {
        if item.position % 4 == 1 {
            item.kind = MessageKind::Chat;
            item.edited = Some(airc_api::api::Edited {
                revision: format!("edit-{}", item.position),
                timestamp_ms: item.timestamp_ms + 60_000,
                edits: 2,
            });
        }
        if item.position % 8 == 3 {
            item.kind = MessageKind::Retracted;
            item.text.clear();
            item.retraction = Some(airc_api::api::Retraction {
                id: format!("retraction-{}", item.position),
                by: item.author.clone(),
                kind: airc_api::api::RetractionKind::SelfRetraction,
                visibility: airc_api::api::Visibility::Shown,
                reason: None,
            });
        }
    }
}

/// Draws a frame and returns where text containing `needle` was painted:
/// the top of its first line, if it is on screen.
fn painted_at(
    ctx: &Context,
    timeline: &mut Timeline,
    index: usize,
    needle: &str,
    previews: Option<&mut previews::Cache>,
) -> Option<f32> {
    painted_y(&draw(ctx, timeline, index, 0.0, previews), needle)
}

fn painted_y(output: &egui::FullOutput, needle: &str) -> Option<f32> {
    fn find(shape: &egui::Shape, needle: &str) -> Option<f32> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text.contains(needle) => Some(text.pos.y),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, needle)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|clipped| find(&clipped.shape, needle))
}

#[test]
fn docking_a_thread_gives_unboxed_tasks_and_replies_the_same_insets() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut page = fixture(2);
    page.items[0].kind = MessageKind::Request;
    page.items[0].text = "Review this change.\n\n```\nexample\n```".into();
    page.items[1].kind = MessageKind::Chat;
    page.items[1].text = "A reply in the same pane.".into();
    let mut thread = Timeline {
        thread_root: Some(page.items[0].id.clone()),
        ..Timeline::default()
    };
    thread.accept(page);
    for docked in [false, true, false] {
        thread.set_docked_thread(docked);
        let mut pane = Rect::NOTHING;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(340.0, 500.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    pane = ui.available_rect_before_wrap();
                    thread.show(ui, &HashMap::new(), WRITE, 9, None);
                });
            },
        );
        output.textures_delta.clear();
        let mut frames = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.fill == theme::SURFACE => Some(rect.rect),
            _ => None,
        });

        let code = frames.next().unwrap();
        let usable = pane.right() - crate::message::INSET - code.left();
        assert!(frames.next().is_none(), "only the code fence is boxed");
        let share = if docked { 1.0 } else { 0.9 };
        assert!((thread.rows[&2].wrap_width() - usable * share).abs() < 1.0);
        assert_eq!(thread.rows[&1].wrap_width(), thread.rows[&2].wrap_width());
        if docked {
            assert!((code.width() - usable).abs() < 1.0);
        }
    }
}

#[test]
fn fence_width_uses_the_messages_pane_and_respects_the_composer_edge() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(1);
    page.items[0].kind = MessageKind::Chat;
    page.items[0].text = "Prose above the panel\n\n```\ncode line\n```".into();
    timeline.accept(page);

    for (width, inset) in [
        (1200.0, composer::PANE_INSET),
        (480.0, composer::PANE_INSET),
        (340.0, 9),
    ] {
        let mut pane = Rect::NOTHING;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 500.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    pane = ui.available_rect_before_wrap();
                    timeline.show(ui, &HashMap::new(), WRITE, inset, None);
                });
            },
        );
        output.textures_delta.clear();
        let panel = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == theme::SURFACE => Some(rect.rect),
                _ => None,
            })
            .unwrap();
        let composer_right = pane.right() - f32::from(inset);
        let target = (0.9 * pane.width()).min(composer_right - panel.left());
        assert!(panel.right() <= composer_right);
        assert!((panel.width() - target).abs() < 1.0);
        assert!(panel.width() > timeline.rows[&1].wrap_width());
    }
}

#[test]
fn a_long_fence_scrolls_within_one_third_of_the_messages_pane() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let mut page = fixture(20);
    let message = &mut page.items[0];
    message.kind = MessageKind::Chat;
    message.text = format!("```\n{}```", "Scrollable text\n".repeat(100));
    timeline.accept(page);

    let mut frame = 0;
    let mut draw = |timeline: &mut Timeline, height, events| {
        frame += 1;
        let mut pane_height = 0.0;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, height))),
                time: Some(f64::from(frame) / 60.0),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    pane_height = ui.available_height();
                    timeline.show(ui, &HashMap::new(), WRITE, composer::PANE_INSET, None);
                });
            },
        );
        let fence = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Scrollable text") => {
                Some((shape.clip_rect, text.pos.y))
            }
            _ => None,
        });
        output.textures_delta.clear();
        (pane_height, fence)
    };
    let (pane_height, before) = draw(&mut timeline, 540.0, Vec::new());
    let (clip, y) = before.unwrap();
    let row_height = timeline.rows[&1].height;
    assert!(clip.height() < pane_height / 3.0);
    assert!(row_height < pane_height / 2.0);

    draw(
        &mut timeline,
        540.0,
        vec![
            Event::PointerMoved(clip.center()),
            Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, -110.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let (_, after) = draw(&mut timeline, 540.0, Vec::new());
    let (after_clip, after_y) = after.unwrap();
    assert_eq!(after_clip, clip);
    assert!(after_y < y, "the wheel must move the text inside the fence");
    assert_eq!(timeline.state.unwrap().unclamped_offset().y, 0.0);

    let (shorter_pane, resized) = draw(&mut timeline, 360.0, vec![Event::PointerGone]);
    let (new_clip, _) = resized.unwrap();
    assert!(new_clip.height() < shorter_pane / 3.0);
    let row_shrink = row_height - timeline.rows[&1].height;
    assert!((row_shrink - (pane_height - shorter_pane) / 3.0).abs() <= 1.0);

    timeline.jump_to("message-12".into());
    for _ in 0..40 {
        draw(&mut timeline, 360.0, Vec::new());
    }
    assert!(timeline.jump.is_none());
    assert!(timeline.state.unwrap().unclamped_offset().y > 0.0);
}

#[test]
fn an_arriving_message_is_drawn_at_its_final_place_from_its_first_frame() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(40);
    timeline.accept(page.clone());
    for i in 0..12 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.at_end);

    let mut arrived = page.items.last().unwrap().clone();
    arrived.position += 1;
    arrived.id = "message-arrived".into();
    arrived.author = "another identity".into();
    arrived.text = "A long report line.\n".repeat(6);
    page.items.push(arrived);
    // The page keeps the latest entries: the oldest leaves its top.
    page.items.remove(0);
    timeline.accept(page);
    let places: Vec<Option<f32>> = (12..20)
        .map(|i| painted_at(&ctx, &mut timeline, i, "A long report line.", None))
        .collect();
    assert!(timeline.at_end);
    assert!(
        places[0].is_some(),
        "the new message is on screen: {places:?}"
    );
    assert!(
        places.windows(2).all(|pair| pair[0] == pair[1]),
        "the new message moved after its first frame: {places:?}"
    );
}

fn image_page(image_index: usize) -> (HistoryPage, Message) {
    let mut page = fixture(40);
    for item in &mut page.items {
        item.kind = MessageKind::Chat;
        item.text = item.id.clone();
        item.refers_to = None;
    }
    page.items[image_index]
        .attachments
        .push(airc_api::api::AttachmentRef {
            blob: "test blob".into(),
            size: 1,
            media_type: "image/png".into(),
            name: None,
        });
    let image = page.items[image_index].clone();
    (page, image)
}

#[test]
fn image_disclosure_changes_row_height_per_attachment_and_survives_relayout() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let (mut page, image) = image_page(1);
    page.items[1].attachments.push(image.attachments[0].clone());
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    cache.seed(&ctx, "test channel", &image);
    draw(&ctx, &mut timeline, 0, 0.0, Some(&mut cache));
    let expanded_height = timeline.rows[&image.position].height;
    let probe = previews::disclosure_probe(&image.id, 0);
    let id = ctx.data(|data| data.get_temp::<egui::Id>(probe)).unwrap();
    let click = |timeline: &mut Timeline, cache: &mut previews::Cache, frame: usize| {
        let button = ctx.read_response(id).unwrap();
        let position = pos2(button.rect.right() - 9.0, button.rect.center().y);
        for (delta, pressed) in [(0, true), (1, false)] {
            draw_input(
                &ctx,
                timeline,
                frame + delta,
                vec![
                    Event::PointerMoved(position),
                    Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                Some(cache),
            );
        }
        draw(&ctx, timeline, frame + 2, 0.0, Some(cache));
        draw(&ctx, timeline, frame + 3, 0.0, Some(cache));
    };
    click(&mut timeline, &mut cache, 1);
    let collapsed_height = timeline.rows[&image.position].height;
    assert_eq!(expanded_height - collapsed_height, 60.0);
    assert!(ctx.read_response(id.with("view")).is_none());
    let other_probe = previews::disclosure_probe(&image.id, 1);
    let other = ctx
        .data(|data| data.get_temp::<egui::Id>(other_probe))
        .unwrap();
    assert!(ctx.read_response(other.with("view")).is_some());

    timeline.invalidate_layout();
    draw(&ctx, &mut timeline, 5, 0.0, Some(&mut cache));
    assert_eq!(timeline.rows[&image.position].height, collapsed_height);
    click(&mut timeline, &mut cache, 6);
    assert_eq!(timeline.rows[&image.position].height, expanded_height);
    assert!(ctx.read_response(id.with("view")).is_some());
    assert!(cache.ready_for_message(&image.id));
}

#[test]
fn a_preview_above_the_viewport_keeps_the_scroll_anchor_in_place() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let (page, image) = image_page(1);
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    let needle = "message-3";
    painted_at(&ctx, &mut timeline, 0, needle, Some(&mut cache));
    timeline.next_offset = Some(timeline.row_top(2));
    let before = painted_at(&ctx, &mut timeline, 1, needle, Some(&mut cache)).unwrap();
    let old_height = timeline.rows[&2].height;
    cache.seed(&ctx, "test channel", &image);
    let first = painted_at(&ctx, &mut timeline, 2, needle, Some(&mut cache))
        .expect("image completion must not paint the anchor off screen");
    let settled = painted_at(&ctx, &mut timeline, 3, needle, Some(&mut cache)).unwrap();

    assert!(timeline.rows[&2].height < old_height);
    assert!(
        (first - before).abs() < 1.0,
        "anchor jumped from {before} to {first}"
    );
    assert!(
        (settled - first).abs() < 1.0,
        "anchor moved again to {settled}"
    );

    let fitted_height = timeline.rows[&2].height;
    cache.evict_preview("test channel", &image);
    assert!(!cache.ready_for_message(&image.id));
    painted_at(&ctx, &mut timeline, 4, needle, Some(&mut cache));
    assert_eq!(timeline.rows[&2].height, fitted_height);
    // Rebuilding the row still uses the known size.
    timeline.invalidate_layout();
    timeline.next_offset = Some(0.0);
    painted_at(&ctx, &mut timeline, 5, needle, Some(&mut cache));
    assert_eq!(timeline.rows[&2].height, fitted_height);
}

#[test]
fn a_late_preview_does_not_cancel_a_wheel_event() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let (page, image) = image_page(1);
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    draw(&ctx, &mut timeline, 0, 0.0, Some(&mut cache));
    timeline.next_offset = Some(timeline.row_top(2));
    draw(&ctx, &mut timeline, 1, 0.0, Some(&mut cache));

    cache.seed(&ctx, "test channel", &image);
    draw(&ctx, &mut timeline, 2, -100.0, Some(&mut cache));
    let offset = timeline
        .next_offset
        .expect("a resized row above needs correction");
    assert!(
        offset > timeline.row_top(2),
        "the wheel movement must be carried forward"
    );
}

#[test]
fn loading_a_preview_under_the_viewport_keeps_following_text_in_place() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let (page, image) = image_page(1);
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    let following = "message-3";
    draw(&ctx, &mut timeline, 0, 0.0, Some(&mut cache));

    // The reader has scrolled into the loading image. The next message
    // is visible below the placeholder.
    let height = timeline.rows[&image.position].height;
    timeline.next_offset = Some(timeline.row_top(2) - 90.0);
    let before = painted_at(&ctx, &mut timeline, 1, following, Some(&mut cache)).unwrap();
    cache.seed(&ctx, "test channel", &image);
    let loaded = draw(&ctx, &mut timeline, 2, -24.0, Some(&mut cache));
    let after = painted_y(&loaded, following).unwrap();
    assert!(
        (after - before).abs() < 1.0,
        "text jumped from {before} to {after}"
    );
    assert_eq!(timeline.rows[&image.position].height, height);
    let scrolled = painted_at(&ctx, &mut timeline, 3, following, Some(&mut cache)).unwrap();
    assert!(scrolled < after, "the wheel must still scroll the timeline");

    // Off screen, the row can adopt the fitted height. It keeps that
    // compact height when the reader scrolls back to it.
    timeline.next_offset = Some(timeline.row_top(2));
    draw(&ctx, &mut timeline, 4, 0.0, Some(&mut cache));
    let compact = timeline.rows[&image.position].height;
    assert!(compact < height);
    timeline.next_offset = Some(0.0);
    draw(&ctx, &mut timeline, 5, 0.0, Some(&mut cache));
    assert_eq!(timeline.rows[&image.position].height, compact);
}

#[test]
fn a_late_preview_keeps_the_timeline_pinned_to_the_end() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let (page, image) = image_page(38);
    timeline.accept(page);
    let mut cache = previews::Cache::default();
    let needle = "message-40";
    let before = painted_at(&ctx, &mut timeline, 0, needle, Some(&mut cache)).unwrap();
    cache.seed(&ctx, "test channel", &image);
    let after = painted_at(&ctx, &mut timeline, 1, needle, Some(&mut cache)).unwrap();
    assert!(timeline.at_end);
    assert!(
        (before - after).abs() < 1.0,
        "latest row moved from {before} to {after}"
    );
}

#[test]
fn saved_and_activity_changes_keep_the_body_and_scroll_anchor() {
    use std::sync::Arc;

    use airc_api::api::{LaterItem, LaterList};

    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    timeline.reset(false);
    let (page, _) = image_page(1);
    timeline.accept(page.clone());
    let needle = "message-3";
    painted_at(&ctx, &mut timeline, 0, needle, None);
    timeline.next_offset = Some(timeline.row_top(2));
    let before = painted_at(&ctx, &mut timeline, 1, needle, None).unwrap();
    let body = timeline.rows[&2].body_galley().clone();
    let anchor_body = timeline.rows[&3].body_galley().clone();
    let old_height = timeline.rows[&2].height;

    let changed = crate::later::Later::default().receive(
        &ctx,
        Ok(LaterList {
            items: vec![LaterItem {
                channel: "test channel".into(),
                message: "message-2".into(),
                saved_ms: 1,
                remind_ms: None,
                due: false,
                entry: None,
            }],
            more: false,
        }),
    );
    timeline.mark_layout(LayoutUpdate::Saved(&changed));
    timeline.accept_with_activity(
        page,
        vec![MessageActivity {
            message: "message-2".into(),
            root: None,
            replies: 1,
            last_reply_ms: None,
            participants: Vec::new(),
            reactions: Vec::new(),
            watched: None,
        }],
    );
    assert_eq!(timeline.rows[&2].height, old_height);
    let first = painted_at(&ctx, &mut timeline, 2, needle, None).unwrap();

    assert!(timeline.rows[&2].height > old_height);
    assert!(Arc::ptr_eq(&body, timeline.rows[&2].body_galley()));
    assert!(Arc::ptr_eq(&anchor_body, timeline.rows[&3].body_galley()));
    assert!(
        (first - before).abs() < 1.0,
        "anchor jumped from {before} to {first}"
    );
}

#[test]
fn a_profile_rename_refreshes_its_header_and_mentions_without_rebuilding_unrelated_bodies() {
    use std::sync::Arc;

    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = fixture(2);
    page.items[0].kind = MessageKind::Chat;
    page.items[0].author = "alice".into();
    page.items[0].text = "```\nfn main() {}\n```".into();
    page.items[1].kind = MessageKind::Chat;
    page.items[1].author = "bob".into();
    page.items[1].text = "Review this, @Ally.".into();
    page.items[1].mentions = vec!["alice".into()];
    timeline.accept(page);

    let frame = |timeline: &mut Timeline, names: &HashMap<String, String>| {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            timeline.show(ui, names, WRITE, composer::PANE_INSET, None);
        });
        output.textures_delta.clear();
        output.shapes
    };
    let before = HashMap::from([
        ("alice".into(), "Alice".into()),
        ("bob".into(), "Bob".into()),
    ]);
    frame(&mut timeline, &before);
    let builds = timeline.builds;
    let code = timeline.rows[&1].body_galley().clone();
    let mention = timeline.rows[&2].body_galley().clone();
    let mut after = before.clone();
    after.insert("alice".into(), "Ally".into());
    timeline.mark_layout(LayoutUpdate::Names {
        before: &before,
        after: &after,
    });
    let shapes = frame(&mut timeline, &after);

    assert!(shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == "Ally")
    }));
    assert_eq!(timeline.builds, builds);
    assert!(Arc::ptr_eq(&code, timeline.rows[&1].body_galley()));
    let updated = timeline.rows[&2].body_galley();
    assert!(updated.job.sections.iter().any(|section| {
        section.format.background == theme::selected_fill()
            && &updated.text()[section.byte_range.start.0..section.byte_range.end.0] == "@Ally"
    }));
    assert_ne!(mention.job.sections, updated.job.sections);
}

fn reference_rows(ctx: &Context) -> (HistoryPage, HashMap<String, String>, Message) {
    let mut page = fixture(2);
    page.older = false;
    let progress = &mut page.items[0];
    progress.kind = MessageKind::Progress;
    progress.refers_to = Some("request".into());
    progress.text="**Late delivery passed** in both runs. The journal replayed the original request after restart and kept the earlier deadline.".into();
    let notice = &mut page.items[1];
    notice.kind = MessageKind::SubMention;
    notice.author = "pascal".into();
    notice.sub = Some("review".into());
    notice.refers_to = Some("reply".into());
    notice.text = "Notice metadata".into();
    let mut reply = notice.clone();
    reply.id = "reply".into();
    reply.kind = MessageKind::Chat;
    reply.refers_to = Some("original thread".into());
    reply.text="@Hugo Could you check whether the invitation still expires after a restart? The test passes locally, even with archive history pending.".into();
    reply.mentions = vec!["reader".into()];
    let names = HashMap::from([
        ("0001:7a3a780b".into(), "Sleepy Gauss".into()),
        ("pascal".into(), "Surprised Pascal".into()),
        ("reader".into(), "Hugo".into()),
    ]);
    crate::people::People {
        names: names.clone(),
        group: Some("test channel".into()),
        paths: HashMap::from([("review".into(), "code-review".into())]),
        ..Default::default()
    }
    .store(ctx);
    (page, names, reply)
}

#[test]
fn a_mention_renders_only_its_current_visible_source_without_changing_the_notice() {
    use crate::reference::local::{self, Key, Value};
    let ctx = Context::default();
    theme::install(&ctx);
    let (page, _, mut reply) = reference_rows(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(page.clone());
    let mut previews = previews::Cache::default();
    let key = Key::new("test channel", "reply", false);
    let mut render = |index, value| {
        local::store(&ctx, [(key.clone(), value)].into());
        draw(&ctx, &mut timeline, index, 0., Some(&mut previews));
        assert_eq!(timeline.page.as_ref().unwrap().items, page.items);
        let (wanted, load) = local::poll(&ctx);
        assert!(wanted.contains(&key) && load.is_none());
        timeline.rows[&2].body_galley().text().to_owned()
    };
    assert!(render(1, Value::Missing).contains("locally"));
    assert!(render(2, Value::Message(reply.clone().into(), None)).contains("invitation"));
    reply.text = "**Changed**".into();
    assert_eq!(
        render(3, Value::Message(reply.clone().into(), None)),
        "Changed"
    );
    reply.sub = Some("other".into());
    assert_eq!(
        render(4, Value::Message(reply.clone().into(), None)),
        "Message unavailable"
    );
    reply.sub = Some("review".into());
    reply.kind = MessageKind::Retracted;
    assert_eq!(
        render(5, Value::Message(reply.into(), None)),
        "Message retracted"
    );
    assert_eq!(render(6, Value::Unavailable), "Message unavailable");
}

#[test]
#[ignore]
fn render_reference_rows() {
    use crate::reference::local::{self, Key, Value};
    let image = crate::icons::inspector::render(vec2(735., 282.), None, |ui| {
        let (page, names, reply) = reference_rows(ui.ctx());
        local::store(
            ui.ctx(),
            [(
                Key::new("test channel", "reply", false),
                Value::Message(reply.into(), None),
            )]
            .into(),
        );
        let mut timeline = Timeline::default();
        timeline.accept(page);
        egui::CentralPanel::default().show(ui, |ui| {
            timeline.show(
                ui,
                &names,
                WRITE,
                composer::PANE_INSET,
                Some(previews::View {
                    cache: &mut previews::Cache::default(),
                    channel: "test channel",
                }),
            );
        });
    });
    image
        .save(std::env::var("AIRC_ROW_IMAGE").unwrap())
        .unwrap();
}

fn lease_history() -> HistoryPage {
    let mut page = read_through(4, 4);
    for (item, (author, action, text)) in page.items.iter_mut().zip([
        (
            "hugo",
            ContractAction::Declare,
            "declared contract 'Work assignments': 1 per token, leases of 300 s, arbiter hugo",
        ),
        (
            "rosa",
            ContractAction::Request,
            "asked for 'roadmap.open-adrs'",
        ),
        ("hugo", ContractAction::Grant, "granted"),
        ("hugo", ContractAction::EndExpired, "ended: expired"),
    ]) {
        item.kind = MessageKind::Contract;
        item.contract = Some(action);
        item.author = author.into();
        item.text = text.into();
        item.timestamp_ms = 1_797_094_620_000 + item.position * 300_000;
    }
    page
}

#[test]
fn lease_expiry_follows_the_grant_and_request_across_pages() {
    use crate::reference::local::{self, Key, Value};
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut page = lease_history();
    let mut history = page.items.drain(..3).collect::<Vec<_>>();
    timeline.accept(page.clone());
    let mut previews = previews::Cache::default();
    let mut render = |index, items: &[Message]| {
        local::store(
            &ctx,
            items
                .iter()
                .map(|item| {
                    (
                        Key::new("test channel", &item.id, false),
                        Value::Message(item.clone().into(), None),
                    )
                })
                .collect(),
        );
        let output = draw(&ctx, &mut timeline, index, 0., Some(&mut previews));
        assert_eq!(timeline.page.as_ref().unwrap().items, page.items);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Text(t) if t.galley.text().starts_with("Lease expired"))));
        let (_, load) = local::poll(&ctx);
        assert!(load.is_none());
        timeline.rows[&4].body_galley().text().to_owned()
    };
    assert_eq!(render(1, &[]), "Grant message-3");
    assert_eq!(render(2, &history), "“roadmap.open-adrs” · Held by @rosa");
    history[1].ignored = true;
    assert_eq!(render(3, &history), "Grant message-3");
    history[1].ignored = false;
    history[2].author = "other".into();
    assert_eq!(render(4, &history), "Grant message-3");
}

#[test]
#[ignore = "renders a lease expiry with synthetic local history"]
fn render_lease_expiry() {
    use crate::reference::local::{self, Key, Value};
    let image = crate::icons::inspector::render(vec2(555., 100.), None, |ui| {
        let mut page = lease_history();
        let people = lease_people();
        people.clone().store(ui.ctx());
        local::store(
            ui.ctx(),
            page.items
                .drain(..3)
                .map(|item| {
                    (
                        Key::new("test channel", &item.id, false),
                        Value::Message(item.into(), None),
                    )
                })
                .collect(),
        );
        let mut timeline = Timeline::default();
        timeline.accept(page);
        egui::CentralPanel::default().show(ui, |ui| {
            timeline.show(
                ui,
                &people.names,
                WRITE,
                composer::PANE_INSET,
                Some(previews::View {
                    cache: &mut previews::Cache::default(),
                    channel: "test channel",
                }),
            );
        });
    });
    image
        .save(std::env::var("AIRC_ROW_IMAGE").unwrap())
        .unwrap();
}

fn lease_people() -> crate::people::People {
    crate::people::People {
        names: HashMap::from([
            ("hugo".into(), "Hugo".into()),
            ("rosa".into(), "Sleepy Gauss".into()),
            ("other".into(), "Sleepy Gauss".into()),
        ]),
        group: Some("test channel".into()),
        paths: HashMap::from([("msg:roadmap".into(), "roadmap.open-adrs".into())]),
        subchannels: HashMap::from([("roadmap.open-adrs".into(), "msg:roadmap".into())]),
        ..Default::default()
    }
}

#[test]
fn lease_expiry_links_identify_the_grant_participant_and_subchannel() {
    let ctx = Context::default();
    theme::install(&ctx);
    let people = lease_people();
    people.clone().store(&ctx);
    let mut timeline = Timeline::default();
    timeline.accept(lease_history());
    let mut paint = |events| {
        let mut action = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(680., 530.))),
                events,
                ..Default::default()
            },
            |ui| {
                action = timeline.show(
                    ui,
                    &people.names,
                    WRITE,
                    composer::PANE_INSET,
                    Some(previews::View {
                        cache: &mut previews::Cache::default(),
                        channel: "test channel",
                    }),
                );
            },
        );
        output.textures_delta.clear();
        (action, output)
    };
    paint(vec![]);
    let (_, output) = paint(vec![]);
    let body = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t)
                if t.galley.text() == "#roadmap.open-adrs · Held by @Sleepy Gauss" =>
            {
                Some(t)
            }
            _ => None,
        })
        .expect("lease body");
    let point = |label: &str| {
        let (before, _) = body.galley.text().split_once(label).unwrap();
        let cursor = egui::text::CCursor::new(before.chars().count() + 3);
        body.pos + body.galley.pos_from_cursor(cursor).center().to_vec2()
    };
    let mut activate = |pos| {
        let click = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        paint(vec![Event::PointerMoved(pos), click(true)]);
        paint(vec![click(false)]).0
    };
    assert!(matches!(activate(point("@Sleepy")), Some(Action::Participant(id)) if id == "rosa"));
    assert!(
        matches!(activate(point("#roadmap")), Some(Action::Subchannel(s)) if s.channel == "test channel" && s.sub.as_deref() == Some("msg:roadmap"))
    );
    let probe = egui::Id::unique(("view-task-probe", "message-4"));
    let pos = ctx
        .read_response(ctx.data(|data| data.get_temp(probe)).unwrap())
        .unwrap()
        .rect
        .center();
    assert!(matches!(activate(pos), Some(Action::Reference { id }) if id == "message-3"));
    assert!(
        people
            .subchannel("other channel", "roadmap.open-adrs")
            .is_none()
    );
    assert!(people.subchannel("test channel", "open-adrs").is_none());
    assert_eq!(
        people.subchannel("test channel", "msg:roadmap"),
        people.subchannel("test channel", "#roadmap.open-adrs")
    );
}

#[test]
fn merging_an_exclusive_page_preserves_the_painted_row_and_read_cursor() {
    use crate::daemon::Page;
    let ctx = Context::default();
    theme::install(&ctx);
    let mut timeline = Timeline::default();
    let mut source = fixture(145);
    // Keep the read order different from the rendered order near the join.
    source.items[60].timestamp_ms += 2_000;
    source.items[62].timestamp_ms -= 2_000;
    let mut history = source.clone();
    history.items = source.items[65..].to_vec();
    history.cursor = 120;
    timeline.refresh_history(
        Page {
            history,
            newer: false,
            activity: vec![],
        },
        true,
    );
    frame(&ctx, &mut timeline, 0, 0.0);
    assert!(timeline.painted_end);
    timeline.at_end = false;
    timeline.next_offset = Some(19.0);
    frame(&ctx, &mut timeline, 1, 0.0);
    let visible = timeline.painted_top;
    let index = timeline.index_at(visible);
    let id = timeline.page.as_ref().unwrap().items[timeline.order[index]]
        .id
        .clone();
    let before = timeline.row_top(index) - visible;
    source.items.truncate(65);
    source.cursor = 100;
    source.older = false;
    timeline.extend_history(
        Page {
            history: source,
            newer: true,
            activity: vec![],
        },
        Edge::Earlier,
        66,
        false,
        2,
    );
    frame(&ctx, &mut timeline, 2, 0.0);
    let retained = timeline.page.as_ref().unwrap();
    assert_eq!(retained.cursor, 120);
    assert_eq!(retained.items.len(), 145);
    let index = timeline
        .order
        .iter()
        .position(|&item| retained.items[item].id == id)
        .unwrap();
    let after = timeline.row_top(index) - timeline.painted_top;
    assert!((before - after).abs() <= 1.0, "{before} -> {after}");
    assert!(timeline.history.retained().is_some());
}

#[test]
fn a_hidden_page_stops_prefetch_and_leaves_the_window_and_cursor_available() {
    use crate::daemon::Page;
    let mut timeline = history_timeline();
    let mut hidden = fixture(0);
    hidden.omitted = crate::daemon::PAGE_SIZE;
    hidden.older = true;
    timeline.extend_history(
        Page {
            history: hidden,
            newer: true,
            activity: vec![],
        },
        Edge::Newer,
        2,
        true,
        9,
    );
    assert_eq!(timeline.boundary(Edge::Newer), Some(2));
    assert_eq!(
        timeline.history.notice(Edge::Newer),
        Some(history::Notice::Gap)
    );
    assert!(!timeline.history.request(Edge::Newer, 99));
}

#[test]
fn the_retained_window_evicts_the_far_edge_and_can_reload_it() {
    use crate::daemon::Page;
    let whole = fixture(800);
    let page = |start, end, older, newer| {
        let items = whole.items[start..end].to_vec();
        Page {
            history: HistoryPage {
                items,
                older,
                cursor: 390,
                omitted: 0,
            },
            newer,
            activity: vec![],
        }
    };
    let mut timeline = Timeline::default();
    timeline.refresh_history(page(720, 800, true, false), true);
    timeline.at_end = false;
    for (serial, start) in (0..720).step_by(80).rev().enumerate() {
        timeline.next_offset = Some(0.0);
        timeline.extend_history(
            page(start, start + 80, start > 0, true),
            Edge::Earlier,
            start as u64 + 81,
            false,
            serial as u64 + 1,
        );
        assert!(timeline.page.as_ref().unwrap().items.len() <= 400);
    }
    assert_eq!(timeline.boundary(Edge::Earlier), Some(1));
    assert_eq!(timeline.boundary(Edge::Newer), Some(400));
    assert!(timeline.history.browsing && timeline.newer);
    timeline.next_offset = Some(timeline.total() - 1.0);
    timeline.extend_history(page(400, 480, true, true), Edge::Newer, 400, false, 99);
    assert_eq!(timeline.boundary(Edge::Earlier), Some(81));
    assert_eq!(timeline.boundary(Edge::Newer), Some(480));
    assert_eq!(timeline.page.as_ref().unwrap().cursor, 390);
}
