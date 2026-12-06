use std::time::Instant;

use airc_daemon::api::Message;
use egui::{Context, Event, Modifiers, MouseWheelUnit, RawInput, Rect, pos2, vec2};

use super::*;
use crate::theme;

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
        cursor: 0,
        older: true,
        items: (1..=count).map(|position| {
            let kind = KINDS[position as usize % KINDS.len()];
            let para = "The worker completed a local check and recorded the review.                 The runner is publishing its summary while the release task waits for the lease.";
            Message {
                position, id: format!("message-{position}"), author: "0001:7a3a780b".to_owned(),
                owner: "0001:4b719c24".to_owned(), sub: None,
                author_kind: Some("agent".to_owned()), timestamp_ms: 1_785_000_000_000,
                kind: kind.to_string(),
                text: if position % 5 == 0 { format!("{para}\n{}", para.repeat(6)) } else { para.to_owned() },
                refers_to: (position > 1 && !matches!(kind, "membership" | "card" | "sealed")).then(|| format!("message-{}", position - 1)),
                mentions: Vec::new(),
                attachments: Vec::new(), addressed: position % 7 == 0, hops: 0,
            }
        }).collect(),
    }
}

fn frame(ctx: &Context, timeline: &mut Timeline, index: usize, wheel: f32) {
    let events = if wheel == 0.0 {
        Vec::new()
    } else {
        vec![
            Event::PointerMoved(pos2(300.0, 300.0)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, wheel),
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let output = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, 525.0))),
            time: Some(index as f64 / 60.0),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                timeline.show(ui, &HashMap::new(), true);
            });
        },
    );
    std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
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
    let first = timeline.state.unwrap().offset.y;
    frame(&ctx, &mut timeline, 25, 0.0);
    let next = timeline.state.unwrap().offset.y;
    assert!(
        next > 0.0 && next < first,
        "jump interpolates from {first} to {next}"
    );
    for i in 26..99 {
        frame(&ctx, &mut timeline, i, 0.0);
    }
    assert!(timeline.rows.contains_key(&1));
    assert!(timeline.state.unwrap().offset.y < ESTIMATE);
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
    for eager in [true, false] {
        for _ in 0..3 {
            let ctx = Context::default();
            theme::install(&ctx);
            let mut timeline = Timeline {
                eager,
                ..Default::default()
            };
            timeline.accept(fixture(80));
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
