use std::collections::HashMap;

use airc_api::api::{Forwarded, Message, MessageKind};
use egui::{Context, RawInput};
use jiff::tz::TimeZone;

use super::{Row, RowLayout, chat_message};

use crate::forward::{self, Original};

#[test]
fn only_chat_with_visible_text_can_be_promoted() {
    let mut message = chat_message("msg:a", "peer");
    assert!(!super::can_promote(&message));
    message.text = "Do this".into();
    message.refers_to = Some("msg:root".into());
    assert!(super::can_promote(&message));
    message.ignored = true;
    assert!(!super::can_promote(&message));
    message.ignored = false;
    for kind in [
        MessageKind::Request,
        MessageKind::Retracted,
        MessageKind::Forward,
    ] {
        message.kind = kind;
        assert!(!super::can_promote(&message));
    }
}

#[test]
fn a_forward_shows_its_original_once_it_is_read() {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    let message = Message {
        kind: MessageKind::Forward,
        text: "for review".into(),
        forwarded: Some(Forwarded {
            channel: "ch:source".into(),
            message: "msg:original".into(),
        }),
        ..chat_message("msg:forward", "0001:aa")
    };
    let key = ("ch:source".to_owned(), "msg:original".to_owned());
    let names = HashMap::new();
    let options = RowLayout {
        width: 600.0,
        docked_thread: false,
        fence_width: 480.0,
        max_fence_height: 200.0,
        continued: false,
        zone: &TimeZone::UTC,
        prior_syntax: None,
        lease: None,
        channel: None,
    };
    let mut cached: Option<Row> = None;
    let mut layout = |ctx: &Context| {
        let mut out = None;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            if let Some(row) = &mut cached {
                let galley = row.body_galley().clone();
                row.mark_layout(&message, None, super::LayoutUpdate::Original(&key));
                row.refresh_layout(ui, &message, &names, options, None);
                assert!(std::sync::Arc::ptr_eq(&galley, row.body_galley()));
            }
            let row = cached
                .get_or_insert_with(|| Row::layout(ui, &message, Some("Alice"), &names, options));
            let (body, target) = row.quote.as_ref().unwrap().rendered();
            out = Some((row.height, body, target));
        });
        output.textures_delta.clear();
        out.unwrap()
    };
    let (loading_height, text, target) = layout(&ctx);
    assert_eq!(
        (text.as_str(), target),
        ("Loading the forwarded message…", None)
    );

    forward::store(
        &ctx,
        key.clone(),
        Original::Held {
            author: "Bob".into(),
            location: "#secret".into(),
            timestamp_ms: 0,
            text: "the **plan**\n\nin two paragraphs".into(),
        },
    );
    let (held_height, text, target) = layout(&ctx);
    // The heading names author, conversation, and time; the text is
    // Markdown as rendered, without its markers.
    assert!(text.starts_with("Bob  #secret  ·  "), "{text}");
    assert!(
        text.contains("\nthe plan") && text.contains("in two paragraphs"),
        "{text}"
    );
    assert!(!text.contains("**"));
    assert_eq!(target, Some(key.clone()));
    assert!(held_height > loading_height);

    forward::store(&ctx, key.clone(), Original::Unreadable);
    let (_, text, target) = layout(&ctx);
    assert_eq!(
        (text.as_str(), target),
        ("Forwarded from a conversation you cannot read", None)
    );
}

#[test]
fn a_saved_message_says_so_above_its_author() {
    use airc_api::api::{LaterItem, LaterList};

    let ctx = Context::default();
    crate::theme::install(&ctx);
    let message = |id: &str| Message {
        text: "hello".into(),
        ..chat_message(id, "0001:aa")
    };
    let item = |id: &str, remind_ms: Option<u64>, due: bool| LaterItem {
        channel: "ch:a".into(),
        message: id.into(),
        saved_ms: 1,
        remind_ms,
        due,
        entry: None,
    };
    let mut later = crate::later::Later::default();
    let changed = later.receive(
        &ctx,
        Ok(LaterList {
            items: vec![
                item("msg:due", Some(5), true),
                item("msg:kept", None, false),
            ],
            more: false,
        }),
    );
    assert!(!changed.is_empty());
    let layout = |id: &str| {
        let mut out = None;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let row = Row::layout(
                ui,
                &message(id),
                Some("Alice"),
                &HashMap::new(),
                RowLayout {
                    width: 600.0,
                    docked_thread: false,
                    fence_width: 480.0,
                    max_fence_height: 200.0,
                    continued: false,
                    zone: &TimeZone::UTC,
                    prior_syntax: None,
                    lease: None,
                    channel: None,
                },
            );
            out = Some((
                row.height,
                row.saved.map(|(galley, _)| galley.text().to_owned()),
            ));
        });
        output.textures_delta.clear();
        out.unwrap()
    };
    let (plain, none) = layout("msg:other");
    let (due_height, due) = layout("msg:due");
    let (_, kept) = layout("msg:kept");
    assert_eq!(
        (none, due.as_deref(), kept.as_deref()),
        (None, Some("Reminder due"), Some("Saved for later"))
    );
    assert_eq!(due_height, plain + super::SAVED_HEIGHT);
}

#[test]
fn a_body_laid_out_again_from_kept_parts_matches_a_fresh_layout() {
    let message = Message {
        text: "Ask @Bob about **0001:89abcdef** at https://example.com/a_b\n\nThen *go*.".into(),
        mentions: vec!["0001:bb".into()],
        ..chat_message("msg:a", "0001:aa")
    };
    let body = |ctx: &Context, width: f32, names: &HashMap<String, String>| {
        let mut out = None;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let row = Row::layout(
                ui,
                &message,
                Some("Alice"),
                names,
                RowLayout {
                    width,
                    docked_thread: false,
                    fence_width: 480.0,
                    max_fence_height: 200.0,
                    continued: false,
                    zone: &TimeZone::UTC,
                    prior_syntax: None,
                    lease: None,
                    channel: None,
                },
            );
            let galley = row.body_galley();
            out = Some(((*galley.job).clone(), galley.rect, row.height));
        });
        output.textures_delta.clear();
        out.unwrap()
    };
    let context = || {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        ctx
    };
    let names = HashMap::from([("0001:bb".to_owned(), "Bob".to_owned())]);
    let warm = context();
    body(&warm, 600.0, &names);
    for width in [300.0, 600.0] {
        assert_eq!(body(&warm, width, &names), body(&context(), width, &names));
    }
    // A participant's new name is a different source.
    let renamed = HashMap::from([("0001:bb".to_owned(), "Robert".to_owned())]);
    let (job, _, _) = body(&warm, 600.0, &renamed);
    assert_eq!(job, body(&context(), 600.0, &renamed).0);
    assert_ne!(job, body(&warm, 600.0, &names).0);
}

#[test]
fn revising_follows_the_channel_kind_policy_and_role() {
    use airc_api::api::{ChannelPolicy, Role};

    use super::Revising;

    let revising = |edit, retract, moderate| Revising {
        edit,
        retract,
        moderate,
    };
    // A direct channel: one's own, once the daemon is known to edit.
    assert_eq!(Revising::of(false, false, None, None), Revising::default());
    assert_eq!(
        Revising::of(false, true, None, Some(Role::Admin)),
        revising(true, true, false)
    );
    // A group channel whose policy was not read offers nothing.
    assert_eq!(
        Revising::of(true, true, None, Some(Role::Admin)),
        Revising::default()
    );
    let policy = |edits, operator_retraction| ChannelPolicy {
        channel: "ch:a".into(),
        edits,
        operator_retraction,
    };
    for (policy, role, expected) in [
        (policy(true, false), Some(Role::Writer), (true, true, false)),
        (policy(false, false), Some(Role::Admin), (false, true, true)),
        (
            policy(true, false),
            Some(Role::Operator),
            (true, true, false),
        ),
        (policy(true, true), Some(Role::Operator), (true, true, true)),
        (policy(true, true), None, (true, true, false)),
    ] {
        assert_eq!(
            Revising::of(true, false, Some(&policy), role),
            revising(expected.0, expected.1, expected.2)
        );
    }
}

#[test]
fn only_the_thread_side_pane_uses_the_full_width_beside_the_avatar() {
    use super::{CARD_PADDING, INSET, TEXT_LEFT, text_width, usable_width};
    for width in [400.0, 880.0, 1600.0] {
        for (card, padding) in [(false, 0.0), (true, CARD_PADDING)] {
            let usable = usable_width(width, card);
            assert_eq!(usable, width - TEXT_LEFT - INSET - padding);
            assert_eq!(text_width(usable, true), usable);
            assert!((text_width(usable, false) - usable * 0.9).abs() < 0.01);
        }
    }
    // A pane too narrow for the avatar still gives the text some width.
    assert_eq!(text_width(usable_width(60.0, false), false), 40.0);
}
