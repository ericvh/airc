use egui::{Context, Event, Modifiers, OutputCommand, PointerButton, RawInput, Shape};

use super::geometry::glyph_rect;
use super::*;
use crate::theme::{BORDER, SURFACE};

#[test]
fn a_table_wraps_cells_aligns_columns_and_opens_links() {
    let ctx = Context::default();
    theme::install(&ctx);
    let typography = Typography::default();
    let source = "Before\n\n| Name | Notes | Total |\n| :--- | :---: | ---: |\n\
            | Alpha | A longer note with enough words to wrap inside the cell | 1234 |\n\
            | Beta | `ready` | [7](https://example.test) |\n\nAfter";
    let width = 310.0;
    let origin = pos2(12.0, 12.0);
    let mut body = None;
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                let body = body.get_or_insert_with(|| {
                    let layout =
                        markdown::layout_message(&ctx, None, None, source, width, &typography, &[]);
                    BodyLayout::measure(
                        ui,
                        layout.parts,
                        width,
                        width,
                        200.0,
                        &typography,
                        layout.syntax,
                    )
                });
                body.show(ui, Id::unique("table"), origin, "message");
            },
        );
        output.textures_delta.clear();
        output
    };
    let output = draw(Vec::new());
    let cell = |text| {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(cell) if cell.galley.text().starts_with(text) => Some(cell),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected rendered text starting with {text}"))
    };
    let note = cell("A longer note");
    assert!(note.galley.rows.len() > 1);
    assert_eq!(cell("Alpha").pos.x, cell("Beta").pos.x);
    assert_eq!(cell("Notes").pos.x, note.pos.x);
    assert_eq!(cell("Total").pos.x, cell("1234").pos.x);
    assert!(cell("Beta").pos.y >= note.pos.y + note.galley.size().y);
    assert!(cell("After").pos.y > cell("Beta").pos.y);

    let link = cell("7 (");
    let label = link.galley.rows[0].row.glyphs[0].logical_rect();
    let click = link.pos + link.galley.rows[0].pos.to_vec2() + label.center().to_vec2();
    let button = |pressed| Event::PointerButton {
        pos: click,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(vec![Event::PointerMoved(click), button(true)]);
    let output = draw(vec![button(false)]);
    assert!(output.platform_output.commands.iter().any(|command| {
        matches!(command, OutputCommand::OpenUrl(url) if url.url == "https://example.test")
    }));
}

#[test]
fn wrapped_files_keep_their_text_and_link_at_the_start_of_a_line() {
    let ctx = Context::default();
    theme::install(&ctx);
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("team/repo".to_owned()),
    })
    .unwrap();
    let path = "crates/daemon/src/server/join.rs:242-244";
    let source = format!("See `{path}`.\n\nAlso {path}.");
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let view = markdown::layout_message(
            &ctx,
            None,
            Some(&forge),
            &source,
            290.0,
            &Typography::default(),
            &[],
        );
        let [markdown::Part::Text(part)] = view.parts.as_slice() else {
            panic!()
        };
        let text = Text::new(ui, part.clone());
        let galley = &text.galley;
        assert_eq!(galley.text(), part.job.text);
        assert_eq!(
            galley
                .rows
                .iter()
                .filter(|row| row.ends_with_newline)
                .count(),
            2
        );
        assert_eq!(
            galley
                .rows
                .iter()
                .filter(|row| row.text().starts_with("join.rs:242-244"))
                .count(),
            2
        );
        for (byte, _) in galley.text().match_indices("join.rs") {
            let (_, glyph) = glyph_rect(galley, byte).unwrap();
            assert!(
                text.links
                    .iter()
                    .any(|(rect, link)| rect.contains(glyph.center())
                        && link.url.ends_with("join.rs#L242-L244"))
            );
        }
    });
    output.textures_delta.clear();
}

#[test]
fn a_forge_reference_draws_its_icon_and_opens_on_the_forge() {
    let ctx = Context::default();
    theme::install(&ctx);
    let typography = Typography::default();
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("hugoferreira/airc".to_owned()),
    })
    .unwrap();
    let source = "Merged hugoferreira/homebrew-tap#2, see 13f61e9 and `765d0114abcdef1234567890abcdef1234567890`. \
            See `scripts/development-agents/deploy.py:185-201`. \
            `crates/cli/tests/common/mod.rs:154–160,275–292` reuses `--state-dir`. \
            In `crates/cli/tests/cli/versions.rs:128,159–186`, see \
            [Changes](https://github.com/hugoferreira/airc/commit/765d0114abcdef1234567890abcdef1234567890#diff-abc).";
    let origin = pos2(12.0, 12.0);
    let mut body = None;
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                let body = body.get_or_insert_with(|| {
                    let layout = markdown::layout_message(
                        &ctx,
                        None,
                        Some(&forge),
                        source,
                        400.0,
                        &typography,
                        &[],
                    );
                    BodyLayout::measure(
                        ui,
                        layout.parts,
                        400.0,
                        400.0,
                        200.0,
                        &typography,
                        layout.syntax,
                    )
                });
                body.show(ui, Id::unique("forge"), origin, "message");
            },
        );
        output.textures_delta.clear();
        output
    };
    let output = draw(Vec::new());
    let text = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text().starts_with("Merged") => Some(text),
            _ => None,
        })
        .expect("the message text");
    let shown = text.galley.text();
    let reference = format!("{}hugoferreira/homebrew-tap#2", markdown::FORGE_ICON_SPACE);
    let at = shown.find(&reference).expect("the issue reference");
    assert!(shown.contains(&format!("{}13f61e9", markdown::FORGE_ICON_SPACE)));
    // The issue icon is a ring in the space before the reference.
    let space = gap_rect(&text.galley, at)
        .unwrap()
        .translate(text.pos.to_vec2());
    let ring = output.shapes.iter().any(|shape| match &shape.shape {
        Shape::Path(path) if path.closed && !path.points.is_empty() => {
            let sum = path
                .points
                .iter()
                .fold(egui::Vec2::ZERO, |sum, point| sum + point.to_vec2());
            let centre = (sum / path.points.len() as f32).to_pos2();
            space.contains(centre)
                && path.stroke.color == egui::epaint::ColorMode::Solid(theme::accent())
        }
        _ => false,
    });
    assert!(ring, "no icon drawn in {space:?}");

    for (index, destination) in [
        (
            at + reference.len() - 1,
            "https://github.com/hugoferreira/homebrew-tap/issues/2",
        ),
        (
            shown.find("765d0114").unwrap(),
            "https://github.com/hugoferreira/airc/commit/765d0114abcdef1234567890abcdef1234567890",
        ),
        (
            shown.find("Changes").unwrap(),
            "https://github.com/hugoferreira/airc/commit/765d0114abcdef1234567890abcdef1234567890#diff-abc",
        ),
        (
            shown.find("185-201").unwrap(),
            "https://github.com/hugoferreira/airc/blob/HEAD/scripts/development-agents/deploy.py#L185-L201",
        ),
        (
            shown.find("154–160").unwrap(),
            "https://github.com/hugoferreira/airc/blob/HEAD/crates/cli/tests/common/mod.rs#L154-L160",
        ),
        (
            shown.find("275–292").unwrap(),
            "https://github.com/hugoferreira/airc/blob/HEAD/crates/cli/tests/common/mod.rs#L275-L292",
        ),
        (
            shown.find("128,").unwrap(),
            "https://github.com/hugoferreira/airc/blob/HEAD/crates/cli/tests/cli/versions.rs#L128",
        ),
        (
            shown.find("159–186").unwrap(),
            "https://github.com/hugoferreira/airc/blob/HEAD/crates/cli/tests/cli/versions.rs#L159-L186",
        ),
    ] {
        let (_, label) = glyph_rect(&text.galley, index).unwrap();
        let click = text.pos + label.center().to_vec2();
        let button = |pressed| Event::PointerButton {
            pos: click,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(click), button(true)]);
        let output = draw(vec![button(false)]);
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, OutputCommand::OpenUrl(url) if url.url == destination)
        }));
    }

    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let mut right_click = |pos| {
        let button = PointerButton::Secondary;
        let event = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(pos), event(true)]);
        draw(vec![event(false)]);
        draw(vec![])
    };
    let (_, hash) = glyph_rect(&text.galley, shown.find("Changes").unwrap()).unwrap();
    let menu = right_click(text.pos + hash.center().to_vec2());
    let copy = menu
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(item) if item.galley.text() == "Copy commit hash" => {
                Some(item.pos + item.galley.size() * 0.5)
            }
            _ => None,
        })
        .expect("copy action on a commit link");
    let button = |pressed| Event::PointerButton {
        pos: copy,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(vec![Event::PointerMoved(copy), button(true)]);
    let copied = draw(vec![button(false)]);
    assert!(copied.platform_output.commands.iter().any(|command| matches!(command, OutputCommand::CopyText(value) if value=="765d0114abcdef1234567890abcdef1234567890")));
}

const CHECKLIST: &str = "Progress so far:\n\n- [x] Locate the checkout and its state\n\
        - [x] Add a text colour to the accent\n- [~] Build, lint, and re-render\n\
        - [ ] Add tests and update the documents\n  - [ ] A nested item\n- A plain item";

fn checklist(ui: &Ui, width: f32) -> BodyLayout {
    let typography = Typography::default();
    let layout = markdown::layout_message(ui.ctx(), None, None, CHECKLIST, width, &typography, &[]);
    BodyLayout::measure(
        ui,
        layout.parts,
        width,
        width,
        200.0,
        &typography,
        layout.syntax,
    )
}

#[test]
fn a_checklist_paints_one_glyph_per_item_before_its_text() {
    let ctx = Context::default();
    theme::install(&ctx);
    let origin = pos2(12.0, 12.0);
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let body = checklist(ui, 400.0);
        let [_, progress, text] = body.parts.as_slice() else {
            panic!("expected only one progress line and the checklist text");
        };
        let Content::Progress(progress) = &progress.content else {
            panic!("expected one progress line");
        };
        assert_eq!(progress.label.text(), "2 / 4 · 1 in progress");
        let Content::Text(text) = &text.content else {
            panic!("expected text");
        };
        assert!(!text.galley.text().contains(" / "));
        let states = text
            .checks
            .iter()
            .map(|(_, state)| *state)
            .collect::<Vec<_>>();
        use markdown::CheckState::{Active, Done, Open};
        assert_eq!(
            states,
            [
                Some(Done),
                Some(Done),
                Some(Active),
                Some(Open),
                Some(Open),
                None
            ]
        );
        // The bullet of the plain item is under the glyphs of its list.
        assert_eq!(text.checks[5].0.right(), text.checks[3].0.right());
        for (index, (area, _)) in text.checks.iter().enumerate() {
            assert!(area.width() >= area.height() * 0.6, "{area:?}");
            // Each on its own row, below the one before.
            if let Some((before, _)) = index.checked_sub(1).map(|i| &text.checks[i]) {
                assert!(area.top() >= before.bottom() - 1.0);
            }
        }
        // A nested item is indented.
        assert!(text.checks[4].0.left() > text.checks[3].0.left());
        body.show(ui, Id::unique("checklist"), origin, "message");
    });
    output.textures_delta.clear();
    // Two complete discs and the right half of the active item's disc.
    let fills: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Path(path) if path.fill == theme::accent_surface() => {
                Some(Rect::from_points(&path.points))
            }
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 3);
    for disc in &fills[..2] {
        assert!((disc.width() - disc.height()).abs() < 0.25);
    }
    assert!((fills[2].width() * 2.0 - fills[2].height()).abs() < 0.25);
    let marks = |closed| {
        output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, Shape::Path(path)
                        if path.closed == closed
                        && path.stroke.color == egui::epaint::ColorMode::Solid(MUTED))
            })
            .count()
    };
    assert_eq!(marks(true), 5, "each task has a ring");
    assert_eq!(marks(false), 3, "two check marks and the progress divider");
    let bar_width = |fill| {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.fill == fill && rect.rect.height() == 3.0 => {
                    Some(rect.rect.width())
                }
                _ => None,
            })
            .expect("progress bar segment")
    };
    let total = bar_width(BORDER);
    assert!((bar_width(MUTED) - total / 2.0).abs() < 0.1);
    assert!((bar_width(theme::accent()) - total / 4.0).abs() < 0.1);
}

#[test]
fn a_diff_fence_shades_the_rows_it_adds_and_removes() {
    let ctx = Context::default();
    theme::install(&ctx);
    let typography = Typography::default();
    // The removed line is long enough to wrap onto further rows.
    let long = "word ".repeat(40);
    let source =
        format!("```diff\n--- a/one\n+++ b/one\n@@ -1,2 +1,3 @@\n-{long}\n+new\n+more\n keep\n```");
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let layout = markdown::layout_message(&ctx, None, None, &source, 300.0, &typography, &[]);
        let body = BodyLayout::measure(
            ui,
            layout.parts,
            300.0,
            300.0,
            2_000.0,
            &typography,
            layout.syntax,
        );
        let Content::Code(panel) = &body.parts[0].content else {
            panic!("expected a code panel");
        };
        use crate::patch::{Kind, row_fill};
        let count = |kind| {
            let fill = row_fill(kind).unwrap();
            panel.bands.iter().filter(|band| band.1 == fill).count()
        };
        assert!(count(Kind::Remove) > 1, "the long line has several rows");
        assert_eq!(count(Kind::Add), 2);
        // The bands follow one another down the galley without overlap.
        for pair in panel.bands.windows(2) {
            assert!(pair[1].0.min >= pair[0].0.max - 0.5, "{pair:?}");
        }
        body.show(ui, Id::unique("bands"), pos2(12.0, 12.0), "message");
    });
    output.textures_delta.clear();
    let shaded = output
        .shapes
        .iter()
        .filter(|shape| {
            matches!(&shape.shape, Shape::Rect(rect)
                    if Some(rect.fill) == crate::patch::row_fill(crate::patch::Kind::Add))
        })
        .count();
    assert_eq!(shaded, 2);
}

/// Writes a message with a diff fence to a PNG: `AIRC_DIFF` names the
/// file (default `airc-diff.png` in the temporary directory).
///
/// ```sh
/// cargo test -p airc-gui --lib diff_sample -- --ignored --nocapture
/// ```
#[test]
#[ignore = "writes a PNG for visual inspection"]
fn diff_sample() {
    let source = "```diff\n--- a/src/one.rs\n+++ b/src/one.rs\n@@ -1,2 +1,3 @@\n\
            -let old = 1;\n+let new = 1;\n+let more = 2;\n keep();\n\
            --- a/src/two.rs\n+++ b/src/two.rs\n@@ -7 +7 @@\n-gone\n+here\n```";
    let size = vec2(420.0, 230.0);
    let typography = Typography::default();
    let sheet = crate::icons::inspector::render(size, None, |ui| {
        ui.painter().rect_filled(
            Rect::from_min_size(Pos2::ZERO, size),
            0.0,
            theme::BACKGROUND,
        );
        let width = size.x - 32.0;
        let layout =
            markdown::layout_message(ui.ctx(), None, None, source, width, &typography, &[]);
        let body = BodyLayout::measure(
            ui,
            layout.parts,
            width,
            width,
            200.0,
            &typography,
            layout.syntax,
        );
        body.show(ui, Id::unique("sample"), pos2(16.0, 14.0), "message");
    });
    crate::visual_study::reference(
        &sheet,
        "AIRC_DIFF",
        "airc-diff.png",
        14,
        "Diff preview",
        "Message body    /    File headings, additions and deletions",
        "LAVENDER",
    );
}

/// Writes a message with a checklist to a PNG: `AIRC_CHECKLIST` names
/// the file (default `airc-checklist.png` in the temporary directory).
///
/// ```sh
/// cargo test -p airc-gui --lib checklist_sample -- --ignored --nocapture
/// ```
#[test]
#[ignore = "writes a PNG for visual inspection"]
fn checklist_sample() {
    let size = vec2(420.0, 246.0);
    let sheet = crate::icons::inspector::render(size, None, |ui| {
        ui.painter().rect_filled(
            Rect::from_min_size(Pos2::ZERO, size),
            0.0,
            theme::BACKGROUND,
        );
        let body = checklist(ui, size.x - 32.0);
        body.show(ui, Id::unique("sample"), pos2(16.0, 14.0), "message");
    });
    crate::visual_study::reference(
        &sheet,
        "AIRC_CHECKLIST",
        "airc-checklist.png",
        13,
        "Checklist progress",
        "Inline progress    /    The checklist mark alongside its label",
        "LAVENDER",
    );
}

#[test]
fn a_forge_icon_stays_on_the_row_of_its_reference_at_every_width() {
    let ctx = Context::default();
    theme::install(&ctx);
    let typography = Typography::default();
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("hugoferreira/airc".to_owned()),
    })
    .unwrap();
    let source = "Merged hugoferreira/homebrew-tap#2, reviewed hugoferreira/airc!1, \
            built from commit 13f61e9 (see https://example.com).";
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for width in (120..=600).step_by(7) {
            let width = width as f32;
            let layout =
                markdown::layout_message(&ctx, None, Some(&forge), source, width, &typography, &[]);
            let mut parts = layout.parts;
            let (Some(markdown::Part::Text(part)), true) = (parts.pop(), parts.is_empty()) else {
                panic!("expected one text part");
            };
            let text = Text::new(ui, part);
            assert_eq!(text.icons.len(), 3, "at width {width}");
            for (area, _) in &text.icons {
                assert!(
                    area.width() >= area.height() * 0.5,
                    "{area:?} at width {width}"
                );
                // On the row of a label that starts in the space.
                let beside = text.links.iter().any(|(label, _)| {
                    (label.center().y - area.center().y).abs() < area.height() / 2.0
                        && label.left() <= area.right()
                });
                assert!(beside, "icon {area:?} apart from its label at {width}");
            }
        }
    });
    output.textures_delta.clear();
}

#[test]
fn a_fence_draws_one_panel_and_copies_its_text() {
    let ctx = Context::default();
    theme::install(&ctx);
    let typography = Typography::default();
    let code = "\tcommand\n\nsecond line\n";
    let source = format!("Before\n\n```\n{code}```\n\nAfter");
    let width = 300.0;
    let origin = pos2(12.0, 12.0);
    let mut body = None;
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                let body = body.get_or_insert_with(|| {
                    let content = markdown::layout_message(
                        &ctx,
                        None,
                        None,
                        &source,
                        width,
                        &typography,
                        &[],
                    );
                    BodyLayout::measure(
                        ui,
                        content.parts,
                        width,
                        width,
                        200.0,
                        &typography,
                        content.syntax,
                    )
                });
                body.show(ui, Id::unique("fence"), origin, "message");
            },
        );
        output.textures_delta.clear();
        output
    };
    let output = draw(Vec::new());
    let panels = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            Shape::Rect(rect) if rect.fill == SURFACE && rect.rect.width() == width => {
                Some(rect.rect)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [panel] = panels.as_slice() else {
        panic!("expected one full-width code panel, got {panels:?}");
    };
    assert!(panel.height() > HEADER + 2.0 * typography.leading());
    assert!(panel.height() < 200.0);
    let click = pos2(panel.right() - CONTROL * 0.5 - 6.0, panel.top() + 19.0);
    let button = |pressed| Event::PointerButton {
        pos: click,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(vec![Event::PointerMoved(click), button(true)]);
    let output = draw(vec![button(false)]);
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|command| { matches!(command, OutputCommand::CopyText(text) if text == code) })
    );
}
