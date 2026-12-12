//! Native reference popups using synthetic daemon replies and a local forge snapshot.

use super::{Forge, Provider, Snapshot, index};
use crate::{
    icons::inspector::{PIXELS_PER_POINT, render},
    message::chat_message,
    participant,
    people::People,
    reference::{
        self,
        local::{self, Key, Value},
    },
    theme, visual_study,
};
use airc_api::api;
use egui::{Context, Response, vec2};
use image::{Rgba, RgbaImage, imageops};
use std::{cell::Cell, sync::Arc};

const AGENT: &str = "0001:8d42e72eb27699335c602ec934bc4a31eb9411799f24e5b3993d5d14c831a671";
const NAME: &str = "Sceptical Nietzsche";
const SHA: &str = "1a1e038452e76fdb54a1dd18a2b2e9fa65a79f37";
const PROJECT: &str = "https://github.com/hugoferreira/airc";

fn conversation(ctx: &Context) {
    const NOON: u64 = 1_797_076_800_000; // 12 December 2026, UTC
    const MINUTE: u64 = 60_000;
    let mut message = chat_message("message", "rosa");
    message.timestamp_ms = NOON + 14 * MINUTE;
    message.text = "Does the invitation still expire if the daemon restarts before the archive finishes arriving? Please check the retry path too.".into();
    let mut request = chat_message("task", "rosa");
    request.kind = api::MessageKind::Request;
    request.timestamp_ms = NOON + 16 * MINUTE;
    request.text = "Check invitation expiry across a daemon restart".into();
    request.mentions.push(AGENT.into());
    let mut report = chat_message("report", AGENT);
    report.kind = api::MessageKind::Progress;
    report.refers_to = Some(request.id.clone());
    report.timestamp_ms = NOON + 32 * MINUTE;
    report.text =
        "Expiry verified. The restart test also passes with archive history pending.".into();
    let task = api::Task {
        task: request.id.clone(),
        channel: "channel".into(),
        request,
        state: api::TaskState::Open,
        progress: 2,
        latest_progress: Some(report),
        deadline_ms: Some(NOON + 120 * MINUTE),
        ended_by: None,
    };
    local::store(
        ctx,
        [
            (
                Key::new("channel", "message", false),
                Value::Message(Arc::new(message), Some(3)),
            ),
            (
                Key::new("channel", "task", true),
                Value::Task(Arc::new(task)),
            ),
        ]
        .into(),
    );
    let glance = participant::Glance {
        name: Some(NAME.into()),
        kind: Some(api::Kind::Agent),
        owner: Some("Hugo".into()),
        ..Default::default()
    };
    let status = api::StatusText {
        text: "Reviewing invitation expiry. Available for follow-up.".into(),
        emoji: None,
        // Keep the example active until 14:00 UTC tomorrow.
        until_ms: Some((airc_api::text::now_ms() / 86_400_000 + 1) * 86_400_000 + 840 * MINUTE),
    };
    People {
        group: Some("channel".into()),
        names: [("rosa".into(), "Rosa".into()), (AGENT.into(), NAME.into())].into(),
        channels: [("channel".into(), "code-review".into())].into(),
        roles: [(AGENT.into(), "Writer")].into(),
        glances: [(AGENT.into(), glance)].into(),
        statuses: [(AGENT.into(), status)].into(),
        ..Default::default()
    }
    .store(ctx);
}

fn snapshot() -> Snapshot {
    serde_json::from_value(serde_json::json!({
        "version":1, "provider":"github", "project":PROJECT, "captured":"2026-12-12T12:31:00Z",
        "default":"master", "revision":SHA, "trees":{}, "blobs":{},
        "commits":{(SHA):{
            "unique":7,"subject":"Verify compact invitation expiry while archive history is pending",
            "author":"AiRC development agent","date":"2026-12-12T12:30:44Z","files":9,"added":206,"removed":39
        }},
        "branches":{"fix/invite-expiry":{"tip":SHA,"ahead":1,"behind":0}},
        "tickets":{
            "issues/172":{
                "title":"Expired invitations can stay pending during archive recovery",
                "state":"Open","author":"Rosa","date":"2026-12-11",
                "description":"When an invitation expires while history is still arriving, the joining device should show “Expired” and stop retrying."
            },
            "pull/184":{
                "title":"Cover invitation expiry during archive recovery",
                "state":"Open","author":"Kai","date":"2026-12-12",
                "description":"Add regression tests for pending history and verify that restarting the daemon preserves the expiry.",
                "source":"fix/invite-expiry","target":"master","head":SHA,
                "checks":{"Build":"passed","Formatting":"passed","Lint":"passed","Tests":"passed"}
            }
        }
    })).unwrap()
}

// Give each popup its own viewport. Focus opens the same popup as pointer dwell.
fn capture(label: &str, show: impl Fn(&Response)) -> RgbaImage {
    let popup = Cell::new(None);
    let image = render(vec2(490., 620.), None, |ui| {
        if popup.get().is_none() {
            ui.ctx()
                .request_discard("Measure the popup before laying out its scroll area");
        }
        ui.ctx()
            .global_style_mut(|style| style.animation_time = 0.001);
        ui.painter()
            .rect_filled(ui.max_rect(), 0., theme::BACKGROUND);
        ui.add_space(10.);
        ui.horizontal(|ui| {
            ui.add_space(16.);
            let response = ui.link(label);
            response.request_focus();
            show(&response);
            popup.set(reference::popup_rect(ui.ctx()));
        });
    });
    let rect = popup
        .get()
        .filter(|rect| rect.is_positive())
        .unwrap_or_else(|| panic!("Missing popup for {label}"));
    assert!(
        rect.left() >= 0. && rect.right() * PIXELS_PER_POINT <= image.width() as f32,
        "Clipped popup for {label}: {rect:?}"
    );
    let height = ((rect.bottom() + 22.) * PIXELS_PER_POINT).ceil() as u32;
    assert!(height <= image.height(), "Clipped popup for {label}");
    imageops::crop_imm(&image, 0, 0, image.width(), height).to_image()
}

#[test]
#[should_panic(expected = "Missing popup for Temporary")]
fn capture_rejects_a_popup_missing_from_the_final_frame() {
    let measured = Cell::new(false);
    capture("Temporary", |response| {
        if response.ctx.cumulative_frame_nr() == 0 {
            reference::hover(response, |ui| {
                ui.label("First frame only");
            });
            measured.set(reference::popup_rect(&response.ctx).is_some());
        } else {
            assert!(measured.get());
        }
    });
}

fn forge() -> Forge {
    Forge::new(&api::Forge {
        provider: Provider::Github,
        base_url: "https://github.com".into(),
        repository: Some("hugoferreira/airc".into()),
    })
    .unwrap()
}

#[test]
fn snapshot_footer_expands_in_place_on_narrow_and_wide_windows() {
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, epaint::Shape};
    let url = format!("{PROJECT}/pull/184");
    let target = forge().preview(&url).unwrap();
    for width in [320., 490.] {
        let ctx = Context::default();
        theme::install(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.001);
        let frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 720.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let link = ui.link("PR");
                    if ctx.cumulative_frame_nr() == 0 {
                        link.request_focus();
                    }
                    target.hover(&link, &url);
                    if ctx.cumulative_frame_nr() >= 2 {
                        let rect = reference::popup_rect(&ctx).unwrap();
                        assert!(
                            rect.left() >= 0. && rect.right() <= width,
                            "{width}: {rect:?}"
                        );
                    }
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|s| {
                    let Shape::Text(text) = &s.shape else {
                        return None;
                    };
                    let center = text.pos + text.galley.rect.center().to_vec2();
                    s.clip_rect
                        .contains(center)
                        .then(|| (text.galley.text().to_owned(), center))
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        frame(vec![]);
        frame(vec![]);
        let missing = frame(vec![]);
        assert!(missing.contains_key("Load preview snapshot…"));
        assert!(!missing.contains_key("4 checks passed"));
        index(&ctx).lock().unwrap().loaded = Some(Arc::new(snapshot()));
        frame(vec![]);
        let labels = frame(vec![]);
        assert!(labels.contains_key("4 checks passed"), "{labels:?}");
        assert!(!labels.contains_key("Forget snapshot"));
        let pos = labels["Cached 12:31 UTC"];
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos)]);
        frame(vec![click(true)]);
        frame(vec![click(false)]);
        frame(vec![]);
        let labels = frame(vec![]);
        for label in [
            format!("Open {url}"),
            format!("Checks for {SHA}"),
            "Tests · passed".into(),
            "Replace snapshot…".into(),
            "Forget snapshot".into(),
        ] {
            assert!(
                labels.contains_key(&label),
                "{label} missing at {width}: {labels:?}"
            );
        }
    }
}

#[test]
#[ignore = "writes the reference preview study"]
fn reference_previews() {
    let local = |label, id, task| {
        capture(label, |response| {
            conversation(&response.ctx);
            local::preview(response, "channel", id, task);
        })
    };
    let conversation = [
        local("Task request", "task", true),
        local("Original message", "message", false),
        capture("Participant", |response| {
            conversation(&response.ctx);
            reference::hover(response, |ui| participant::glance(ui, AGENT, Some(NAME)));
        }),
    ];
    let forge = forge();
    let data = Arc::new(snapshot());
    let [commit, branch, issue, pull] = [
        ("Commit", format!("commit/{SHA}")),
        ("Branch", "tree/fix/invite-expiry".into()),
        ("Issue", "issues/172".into()),
        ("Pull request", "pull/184".into()),
    ]
    .map(|(label, route)| {
        let url = format!("{PROJECT}/{route}");
        let target = forge.preview(&url).unwrap();
        capture(label, |response| {
            index(&response.ctx).lock().unwrap().loaded = Some(data.clone());
            target.hover(response, &url);
        })
    });
    let [task, message, participant] = conversation;
    let left = [task, message, participant, issue];
    let right = [commit, branch, pull];
    let columns = [left.as_slice(), right.as_slice()];
    let height = columns.map(|column| column.iter().map(RgbaImage::height).sum::<u32>());
    let width = (visual_study::WIDTH * PIXELS_PER_POINT) as u32;
    let mut sheet = RgbaImage::from_pixel(
        width,
        height[0].max(height[1]),
        Rgba(theme::BACKGROUND.to_array()),
    );
    for (x, column) in columns.into_iter().enumerate() {
        let mut y = 0;
        for panel in column {
            imageops::replace(&mut sheet, panel, (x as i64 * i64::from(width) / 2) + 10, y);
            y += i64::from(panel.height());
        }
    }
    visual_study::reference(
        &sheet,
        "AIRC_PREVIEWS",
        "airc-previews.png",
        20,
        "Reference previews",
        "Desktop popups with sample conversation data and a local forge snapshot.",
        "LAVENDER",
    );
}
