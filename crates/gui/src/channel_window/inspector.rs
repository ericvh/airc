//! Channel window inspector: renders the window to a PNG, once per pane,
//! with a sample group view and without a daemon.
//!
//! ```sh
//! cargo test -p airc-gui --lib channel_inspector -- --ignored --nocapture
//! ```
//!
//! `AIRC_CHANNEL` names the output file (default `airc-channel.png` in the
//! temporary directory).

use std::collections::BTreeSet;

use airc_api::api::{ChannelPolicy, Forge, ForgeProvider, History, Member, Role, Subchannel};
use egui::{Pos2, Rect, vec2};

use super::{ChannelWindow, Pane, Shown};
use crate::daemon::{Group, Stream};
use crate::theme::BACKGROUND;

/// Size of the frame each window is rendered in.
const FRAME: egui::Vec2 = vec2(836.0, 656.0);
/// Windows in one line of the sheet.
const COLUMNS: u32 = 3;

fn member(identity: &str, role: Role, me: bool, issuer: Option<&str>) -> Member {
    Member {
        identity: identity.repeat(64 / identity.len()),
        owner: identity.repeat(64 / identity.len()),
        kind: None,
        role,
        history: History::New,
        permanent: me,
        me,
        issuer: issuer.map(|issuer| issuer.repeat(64 / issuer.len())),
        expires_ms: issuer.map(|_| airc_api::text::now_ms() + 100 * 60_000),
    }
}

fn subchannel(id: &str, name: &str, description: &str, archived: bool) -> Subchannel {
    Subchannel {
        id: id.to_owned(),
        parent: None,
        name: name.to_owned(),
        path: Some(name.to_owned()),
        description: description.to_owned(),
        archived,
        forge: None,
    }
}

fn sample() -> Group {
    Group {
        members: vec![
            member("a1", Role::Admin, true, None),
            member("b2", Role::Operator, false, None),
            member("c3", Role::Writer, false, None),
            member("d4", Role::Writer, false, Some("a1")),
        ],
        renewable_helpers: Ok(BTreeSet::from(["d4".repeat(32)])),
        cards: Vec::new(),
        statuses: Vec::new(),
        subchannels: vec![
            subchannel("msg:1", "build", "Pipeline results", false),
            subchannel("msg:2", "release-notes", "Drafts for each release", false),
            subchannel("msg:3", "design.review", "", false),
            subchannel("msg:4", "old-planning", "", true),
        ],
        subscriptions: airc_api::api::Subscriptions {
            patterns: ["msg:1", "msg:2", "project.*"].map(str::to_owned).into(),
        },
        pending: None,
        policy: Some(ChannelPolicy {
            channel: "ch:0123456789abcd".into(),
            edits: true,
            operator_retraction: false,
        }),
    }
}

#[test]
#[ignore = "writes a PNG for visual inspection"]
fn channel_inspector() {
    logicraft_ui::set_accent(crate::accent::controls(crate::theme::palette()));
    let group = sample();
    let forge = Forge {
        provider: ForgeProvider::Gitlab,
        base_url: "https://gitlab.com".into(),
        repository: Some("platform/airc".into()),
    };
    let panes: Vec<Pane> = Pane::GROUPS
        .iter()
        .flat_map(|(_, panes)| panes.iter().copied())
        .collect();
    let scale = crate::icons::inspector::PIXELS_PER_POINT;
    let (width, height) = ((FRAME.x * scale) as u32, (FRAME.y * scale) as u32);
    let lines = (panes.len() as u32).div_ceil(COLUMNS);
    // A cell no pane fills shows the backdrop, as the panes do.
    let mut sheet = image::RgbaImage::from_pixel(
        width * COLUMNS,
        height * lines,
        image::Rgba(BACKGROUND.to_array()),
    );
    for (index, pane) in panes.into_iter().enumerate() {
        let window = std::cell::RefCell::new(ChannelWindow::new(
            Stream::main("ch:0123456789abcd".into()),
            "engineering".into(),
            &group,
            Some(&forge),
            pane,
        ));
        if pane == Pane::Guide {
            let mut window = window.borrow_mut();
            window.reading_guide(1);
            window.read_guide(
                1,
                Ok(airc_api::api::ChannelGuide {
                    channel: "ch:0123456789abcd".into(),
                    status: airc_api::api::ChannelGuideStatus::Available,
                    revision: Some("msg:8f31746d34b1e607829c2250d1f1892e5dcc1012d119acae70e3b8aab82b9e14".into()),
                    author: Some("a1".repeat(32)),
                    owner: Some("a1".repeat(32)),
                    markdown: Some("# Engineering\n\nPost review requests in #build. Include the checks you ran.".into()),
                }),
                std::time::Instant::now(),
            );
        }
        let frame = crate::icons::inspector::render(FRAME, None, |ui| {
            let ctx = ui.ctx().clone();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            ui.painter()
                .rect_filled(Rect::from_min_size(Pos2::ZERO, FRAME), 0.0, BACKGROUND);
            let shown = Shown {
                group: Some(&group),
                forge: Some(&forge),
                muted: false,
                mute_listed: false,
                pending: false,
                archived: false,
            };
            window.borrow_mut().show(&ctx, &shown);
        });
        let index = index as u32;
        image::imageops::replace(
            &mut sheet,
            &frame,
            i64::from(index % COLUMNS * width),
            i64::from(index / COLUMNS * height),
        );
    }
    crate::visual_study::reference(
        &sheet,
        "AIRC_CHANNEL",
        "airc-channel.png",
        12,
        "Channel window",
        "Current panes    /    Channel details, membership and controls",
        "LAVENDER",
    );
}
