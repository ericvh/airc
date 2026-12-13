use egui::{Color32, FontFamily};

use super::*;
use crate::theme::{self, INLINE_CODE, MUTED, PROSE, accent};

const CHECKLIST: &str = "- [x] Locate the checkout\n- [~] Build and lint\n\
        - [/] Render\n- [ ] Publish\n- A plain item\n  - Nested and plain\n1. [x] Numbered\n\
        2. A number";

#[test]
fn a_checklist_item_has_a_mark_in_place_of_its_bullet() {
    let ctx = egui::Context::default();
    let layout = layout_message(
        &ctx,
        None,
        None,
        CHECKLIST,
        400.0,
        &Typography::default(),
        &[],
    );
    let [Part::Progress(counts, 0), Part::Text(text)] = layout.parts.as_slice() else {
        panic!("expected checklist progress and text");
    };
    assert_eq!(
        *counts,
        ChecklistProgress {
            done: 1,
            active: 2,
            total: 4
        }
    );
    let lines = text.job.text.lines().collect::<Vec<_>>();
    let item = |label: &str| format!("{ICON_SPACE}  {label}");
    assert_eq!(
        lines,
        [
            item("Locate the checkout"),
            item("Build and lint"),
            item("Render"),
            item("Publish"),
            item("A plain item"),
            "  •  Nested and plain".to_owned(),
            item("Numbered"),
            "2.  A number".to_owned(),
        ]
    );
    let states = text
        .checks
        .iter()
        .map(|check| {
            assert!(text.job.text[check.at..].starts_with(ICON_SPACE));
            check.state
        })
        .collect::<Vec<_>>();
    use CheckState::{Active, Done, Open};
    assert_eq!(
        states,
        [
            Some(Done),
            Some(Active),
            Some(Active),
            Some(Open),
            // A bullet among checklist items stands with their glyphs.
            None,
            Some(Done)
        ]
    );
    // The text of a finished item is muted, of any other it is not.
    let color = |label: &str| {
        let at = text.job.text.find(label).unwrap();
        let section = text
            .job
            .sections
            .iter()
            .find(|section| section.byte_range.contains(&egui::text::ByteIndex(at)))
            .unwrap();
        section.format.color
    };
    assert_eq!(color("Locate"), MUTED);
    assert_eq!(color("Numbered"), MUTED);
    assert_eq!(color("Build"), PROSE);
    assert_eq!(color("Publish"), PROSE);
    assert_eq!(color("A plain"), PROSE);
}

#[test]
fn nested_checklist_progress_counts_only_its_own_items() {
    let ctx = egui::Context::default();
    let source = "- [x] First\n- Parent\n  - [~] Nested\n  - [ ] Other nested\n- [ ] Last";
    let render =
        |source| layout_message(&ctx, None, None, source, 400.0, &Typography::default(), &[]);
    let layout = render(source);
    let [
        Part::Progress(parent, 0),
        Part::Text(before),
        Part::Progress(nested, 1),
        Part::Text(after),
    ] = layout.parts.as_slice()
    else {
        panic!("expected separate progress for the outer and nested lists");
    };
    assert_eq!(
        *parent,
        ChecklistProgress {
            done: 1,
            active: 0,
            total: 2
        }
    );
    assert_eq!(
        *nested,
        ChecklistProgress {
            done: 0,
            active: 1,
            total: 2
        }
    );
    assert!(before.job.text.contains("Parent"));
    assert!(after.job.text.contains("Last"));
    assert!(!after.job.text.contains(" / "));

    let edited = source.replace("[~] Nested", "[x] Nested");
    let edited = render(&edited);
    assert!(matches!(
        edited.parts[2],
        Part::Progress(
            ChecklistProgress {
                done: 1,
                active: 0,
                total: 2
            },
            1
        )
    ));
}

#[test]
fn a_mark_of_progress_outside_the_start_of_an_item_is_text() {
    let ctx = egui::Context::default();
    let source = "[~] A paragraph\n\n- An item [~] with a mark inside\n- `code` [~] after";
    let layout = layout_message(&ctx, None, None, source, 400.0, &Typography::default(), &[]);
    let [Part::Text(text)] = layout.parts.as_slice() else {
        panic!("expected one text part");
    };
    assert!(text.checks.is_empty());
    assert_eq!(text.job.text.matches("[~]").count(), 3);
}

#[test]
fn a_mark_of_progress_must_be_literal_in_the_source() {
    let ctx = egui::Context::default();
    let source = r"- \[~] escaped opening
- [/\] escaped closing
- &#91;~] entity opening
- [/&#93; entity closing
- *[~] emphasized marker*

Another list:

- [~] literal progress
- \[/] still text";
    let layout = layout_message(&ctx, None, None, source, 400.0, &Typography::default(), &[]);
    let [Part::Text(text)] = layout.parts.as_slice() else {
        panic!("expected one text part");
    };
    assert_eq!(
        text.job.text.lines().take(5).collect::<Vec<_>>(),
        [
            "•  [~] escaped opening",
            "•  [/] escaped closing",
            "•  [~] entity opening",
            "•  [/] entity closing",
            "•  [~] emphasized marker",
        ]
    );
    assert_eq!(
        text.checks
            .iter()
            .map(|check| check.state)
            .collect::<Vec<_>>(),
        [Some(CheckState::Active), None]
    );
    assert!(text.job.text.ends_with("[/] still text"));
}

#[test]
fn a_checklist_in_a_single_job_keeps_its_bullets_and_marks_as_characters() {
    let job = layout(CHECKLIST, 400.0, &Typography::default());
    let lines = job.text.lines().collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "•  ☑  Locate the checkout",
            "•  [~] Build and lint",
            "•  [/] Render",
            "•  ☐  Publish",
            "•  A plain item",
            "  •  Nested and plain",
            "1.  ☑  Numbered",
            "2.  A number",
        ]
    );
}

#[test]
fn an_item_without_text_keeps_its_bullet_on_its_own_line() {
    let job = layout(
        "- first\n-\n- third\n\nAfter",
        400.0,
        &Typography::default(),
    );
    let lines = job.text.lines().collect::<Vec<_>>();
    assert_eq!(lines[..3], ["•  first", "•  ", "•  third"]);
    assert_eq!(lines.last(), Some(&"After"));
}

#[test]
fn measurements_wrap_together_in_prose_only() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let job = layout(
            "Wait for 100 ms. 1.5 MiB, 3 messages. `20 ms` [10 ms](https://example.org)",
            90.0,
            &Typography::default(),
        );
        let galley = ui.painter().layout_job(job);
        assert!(
            galley
                .rows
                .iter()
                .any(|row| row.text().contains("100\u{a0}ms"))
        );
        assert!(
            galley
                .text()
                .contains("1.5\u{a0}MiB, 3 messages. 20 ms 10 ms")
        );
    });
    output.textures_delta.clear();
}

#[test]
fn file_ranges_share_an_icon_and_have_individual_destinations() {
    let ctx = egui::Context::default();
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("team/repo".to_owned()),
    })
    .unwrap();
    let path = "src/main.rs:158-164,238-250,260";
    for source in [format!("See {path}."), format!("See `{path}`.")] {
        let view = layout_message(
            &ctx,
            None,
            Some(&forge),
            &source,
            400.0,
            &Typography::default(),
            &[],
        );
        let [Part::Text(text)] = view.parts.as_slice() else {
            panic!()
        };
        assert_eq!(text.job.text, format!("See {FORGE_ICON_SPACE}{path}."));
        assert_eq!(text.links.len(), 3);
        for (link, (label, anchor)) in text.links.iter().zip([
            ("src/main.rs:158-164", "L158-L164"),
            ("238-250", "L238-L250"),
            ("260", "L260"),
        ]) {
            assert_eq!(text.job.text[link.label.clone()].trim(), label);
            assert_eq!(
                link.url,
                format!("https://github.com/team/repo/blob/HEAD/src/main.rs#{anchor}")
            );
        }
    }
    for (source, anchors) in [
        ("src/main.rs:42,48９", &["L42"][..]),
        ("src/main.rs:42,48。", &["L42", "L48"][..]),
    ] {
        let view = layout_message(
            &ctx,
            None,
            Some(&forge),
            source,
            400.0,
            &Typography::default(),
            &[],
        );
        let [Part::Text(text)] = view.parts.as_slice() else {
            panic!()
        };
        assert_eq!(text.job.text, format!("{FORGE_ICON_SPACE}{source}"));
        assert_eq!(text.links.len(), anchors.len(), "{source}");
        for (link, anchor) in text.links.iter().zip(anchors) {
            assert!(link.url.ends_with(&format!("#{anchor}")));
        }
    }
}

#[test]
fn commit_prefix_preserves_the_full_hash_for_selection() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("team/repo".to_owned()),
    })
    .unwrap();
    let hash = "3537f52a543a4e3c75eb27fa8bb03c3a4c8b24dd";
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let draw = |hash: &str| {
            let view = layout_message(
                &ctx,
                None,
                Some(&forge),
                hash,
                600.0,
                &Typography::default(),
                &[],
            );
            let [Part::Text(text)] = view.parts.as_slice() else {
                panic!()
            };
            assert_eq!(text.links.len(), 1);
            assert!(text.links[0].url.ends_with(hash));
            ui.painter().layout_job(text.job.clone())
        };
        let full = draw(hash);
        assert!(full.text().ends_with(hash));
        assert_eq!(full.size(), draw(&hash[..10]).size());
    });
    output.textures_delta.clear();
}

#[test]
fn a_repository_reference_keeps_one_font_and_a_bare_hash_its_identifier_font() {
    let ctx = egui::Context::default();
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("hugoferreira/airc".to_owned()),
    })
    .unwrap();
    let source = "landed as hugoferreira/airc@13f61e9 and 35a602e.";
    let layout = layout_message(
        &ctx,
        None,
        Some(&forge),
        source,
        400.0,
        &Typography::default(),
        &[],
    );
    let [Part::Text(text)] = layout.parts.as_slice() else {
        panic!("expected one text part");
    };
    let families = |link: &Link| {
        let label = link.label.start + FORGE_ICON_SPACE.len()..link.label.end;
        text.job
            .sections
            .iter()
            .filter(|s| s.byte_range.start.0 < label.end && label.start < s.byte_range.end.0)
            .map(|s| s.format.font_id.family.clone())
            .collect::<Vec<_>>()
    };
    let [repository, bare] = text.links.as_slice() else {
        panic!("expected two references");
    };
    assert_eq!(families(repository), [egui::FontFamily::Proportional]);
    assert_eq!(families(bare), [egui::FontFamily::Monospace]);
}

#[test]
fn inline_forge_links_require_a_whole_reference_and_a_forge() {
    let ctx = egui::Context::default();
    let forge = crate::forge::Forge::new(&airc_api::api::Forge {
        provider: airc_api::api::ForgeProvider::Github,
        base_url: "https://github.com".to_owned(),
        repository: Some("hugoferreira/airc".to_owned()),
    })
    .unwrap();
    let source = "Trace proof receipt from `765d0114`. `git show 765d0114` `765d0114.` \
            `Commit 7eca0f50d` `local commit 7eca0f50d --amend` `commit src/lib.rs:9` \
            `12345678` `https://example.org` `src/lib.rs:9` `cat src/lib.rs:9` \
            [`local commit e59783e50` and `src/lib.rs:9`](https://explicit.test)";
    for setting in [None, Some(&forge)] {
        let layout = layout_message(
            &ctx,
            None,
            setting,
            source,
            500.0,
            &Typography::default(),
            &[],
        );
        let [Part::Text(text)] = layout.parts.as_slice() else {
            panic!("expected a single text part");
        };
        let (explicit, inferred) = text.links.split_last().unwrap();
        assert_eq!(explicit.url, "https://explicit.test");
        if setting.is_some() {
            let [commit, labeled, file] = inferred else {
                panic!("expected two commits and a file link")
            };
            assert_eq!(
                labeled.url,
                "https://github.com/hugoferreira/airc/commit/7eca0f50d"
            );
            assert_eq!(
                &text.job.text[labeled.label.clone()],
                format!("{FORGE_ICON_SPACE}7eca0f50d")
            );
            assert_eq!(file.forge, Some(crate::forge::Kind::File));
            assert_eq!(
                file.url,
                "https://github.com/hugoferreira/airc/blob/HEAD/src/lib.rs#L9"
            );
            assert_eq!(
                &text.job.text[file.label.clone()],
                format!("{FORGE_ICON_SPACE}src/lib.rs:9")
            );
            assert_eq!(
                commit.url,
                "https://github.com/hugoferreira/airc/commit/765d0114"
            );
            assert_eq!(commit.forge, Some(crate::forge::Kind::Commit));
            assert_eq!(
                &text.job.text[commit.label.clone()],
                format!("{FORGE_ICON_SPACE}765d0114")
            );
        } else {
            assert!(inferred.is_empty());
        }
    }
}

#[test]
fn fences_separate_prose_and_keep_links_and_peer_text_inert() {
    let ctx = egui::Context::default();
    let source = "[Before](https://before.test) and `inline`.\n\n\
            > ```rust\n> \tlet café = 3;\n> // \u{202e} https://example.test\n> ```\n\n\
            [After](https://after.test).";
    let layout = layout_message(&ctx, None, None, source, 400.0, &Typography::default(), &[]);
    let [
        Part::Text(before),
        Part::Code(fence, code),
        Part::Text(after),
    ] = layout.parts.as_slice()
    else {
        panic!("expected prose, one code panel, and prose");
    };
    for (part, label) in [(before, "Before"), (after, "After")] {
        let link = &part.links[0];
        assert_eq!(&part.job.text[link.label.clone()], label);
    }
    assert!(
        before
            .job
            .sections
            .iter()
            .any(|s| s.format.background == INLINE_CODE)
    );
    assert_eq!(code.language, "Rust");
    assert_eq!(code.text, "\tlet café = 3;\n// � https://example.test\n");
    assert_eq!(fence.text, "    let café = 3;\n// � https://example.test");
    assert!(
        fence
            .sections
            .iter()
            .all(|s| s.format.background == Color32::TRANSPARENT)
    );
}

#[test]
fn links_name_their_labels_and_only_web_addresses_open() {
    let source = "See the [build](https://example.test/a), <HTTPS://b.test>, \
                      [file](file:///etc/passwd), [script](javascript:alert(1)), \
                      [mail](mailto:a@b.test), [bare](https://) and [none]().";
    let (job, links) = layout_with_links(source, 600.0, &Typography::default());
    let found: Vec<(&str, &str, bool)> = links
        .iter()
        .map(|link| {
            (
                &job.text[link.label.clone()],
                link.url.as_str(),
                link.opens(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("build", "https://example.test/a", true),
            ("HTTPS://b.test", "HTTPS://b.test", true),
            ("file", "file:///etc/passwd", false),
            ("script", "javascript:alert(1)", false),
            ("mail", "mailto:a@b.test", false),
            ("bare", "https://", false),
            ("none", "", false),
        ]
    );
}

#[test]
fn bare_web_addresses_are_links_labelled_by_the_address() {
    let source = "Read https://example.test/a_b?q=1#top, then (http://b.test/x_(y)). \
                      HTTPS://C.test! Not xhttps://d.test, https:// or `https://e.test`; \
                      [named](https://f.test) and <https://g.test> stay as written.";
    let (job, links) = layout_with_links(source, 400.0, &Typography::default());
    let seen: Vec<_> = links
        .iter()
        .map(|link| {
            (
                &job.text[link.label.clone()],
                link.url.as_str(),
                link.opens(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "https://example.test/a_b?q=1#top",
                "https://example.test/a_b?q=1#top",
                true
            ),
            ("http://b.test/x_(y)", "http://b.test/x_(y)", true),
            ("HTTPS://C.test", "HTTPS://C.test", true),
            ("named", "https://f.test", true),
            ("https://g.test", "https://g.test", true),
        ]
    );
    assert!(
        job.text
            .contains("Not xhttps://d.test, https:// or https://e.test;")
    );
    // An address is underlined in the accent colour like a named link.
    let section = job
        .sections
        .iter()
        .find(|section| section.byte_range.start == egui::text::ByteIndex(links[0].label.start))
        .unwrap();
    assert_eq!(section.format.color, accent());
    assert_eq!(address("see http://a.test."), Some(4..17));
    assert_eq!(address("http://"), None);
    let found = |text: &'static str| address(text).map(|range| &text[range]);
    assert_eq!(
        found("éhttps://a.test or http://b.test"),
        Some("http://b.test")
    );
    assert_eq!(
        found("\"https://a.test/it's\""),
        Some("https://a.test/it's")
    );
    assert_eq!(found("https://a.test/[x]] and"), Some("https://a.test/[x]"));
    assert_eq!(found("x<https://a.test>y"), Some("https://a.test"));
    assert_eq!(
        found("https://bücher.test/x."),
        Some("https://bücher.test/x")
    );
    assert_eq!(found("https://[::1]:8080/x"), Some("https://[::1]:8080/x"));
    assert_eq!(found("https://a.test/!/"), Some("https://a.test/!/"));
    // A host that is not one is no address.
    assert_eq!(found("https://a..test"), None);
}

#[test]
fn a_wrapped_mention_keeps_its_text_and_line_spacing() {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let typography = Typography::default();
        let name = "@Surprised Pascal";
        let (job, _) = layout_addressed(name, 100.0, &typography, &[name.to_owned()]);
        let format = &job.sections[0].format;
        assert_ne!(format.background_corner_radius, egui::CornerRadius::ZERO);
        assert!(format.background_margin.left > 0 && format.background_margin.right > 0);
        let galley = ui.painter().layout_job(job);
        assert_eq!(galley.text(), name);
        assert_eq!(galley.rows.len(), 2);
        assert!((galley.size().y - 2.0 * typography.leading()).abs() <= 1.0);
    });
    output.textures_delta.clear();
}

#[test]
fn addressed_names_are_marked_where_they_stand_as_words() {
    let addressed = ["@Ann".to_owned(), "@Ann Lee".to_owned()];
    let source = "Hey @Ann Lee, and **@Ann**; not x@Ann, @Annie or `@Ann`. See https://a.test/@Ann";
    let (job, links) = layout_addressed(source, 600.0, &Typography::default(), &addressed);
    let marked: Vec<_> = job
        .sections
        .iter()
        .filter(|section| section.format.background == theme::selected_fill())
        .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0])
        .collect();
    assert_eq!(marked, ["@Ann Lee", "@Ann"]);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].url, "https://a.test/@Ann");
}

#[test]
fn renders_nested_emphasis_lists_code_and_link_destinations() {
    let source = "> **review *now*** the [build](https://example.test)\n\n3. First\n4. Second\n\n~~~rust\na * b\n~~~";
    let job = layout(source, 300.0, &Typography::default());
    assert!(
        job.text
            .contains("│  review now the build (https://example.test)")
    );
    assert!(job.text.contains("3.  First\n4.  Second"));
    assert!(job.text.contains("a * b"));
    assert!(job.sections.iter().any(|section| section.format.italics));
    assert!(
        job.sections
            .iter()
            .any(|section| section.format.underline.color == accent())
    );
    assert!(
        job.sections
            .iter()
            .any(|section| section.format.font_id.family == FontFamily::Monospace)
    );
}

#[test]
fn preserves_literal_html_and_only_renders_markdown_images_as_labels() {
    let job = layout(
        "++underlined++ ![preview](https://example.test/external.png)\n\n<b>literal</b> &rlm;",
        320.0,
        &Typography::default(),
    );
    assert!(job.text.contains("underlined [Image] preview"));
    assert!(job.text.contains("<b>literal</b>"));
    assert!(!job.text.contains('\u{200f}'));
    assert!(!job.text.contains("external.png"));
}
