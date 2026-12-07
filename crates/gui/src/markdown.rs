//! CommonMark presentation. HTML is inert, a link opens only when the reader
//! clicks it, and images are handled only as signed attachments.

use egui::{Color32, FontFamily, FontId, Stroke, TextFormat, text::LayoutJob};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::typography::Typography;
use crate::{identifiers, syntax, theme};
use theme::{ACCENT, MUTED, SURFACE, TEXT};

/// The label of a link in the text of a laid-out message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    /// Bytes of the label in the job's text.
    pub label: std::ops::Range<usize>,
    /// The destination as the author wrote it.
    pub url: String,
    pub diff: Option<std::sync::Arc<crate::patch::Diff>>,
}

impl Link {
    /// Whether a click opens the destination: web addresses only. Any other
    /// scheme could start a program on the reader's machine.
    pub(crate) fn opens(&self) -> bool {
        ["http://", "https://"].iter().any(|scheme| {
            self.url
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
                && self.url.len() > scheme.len()
        })
    }
}

pub(crate) fn layout(text: &str, width: f32, typography: &Typography) -> LayoutJob {
    layout_with_links(text, width, typography).0
}

/// [`layout`], and where the labels of its links are.
pub(crate) fn layout_with_links(
    text: &str,
    width: f32,
    typography: &Typography,
) -> (LayoutJob, Vec<Link>) {
    layout_addressed(text, width, typography, &[])
}

/// [`layout_with_links`] with each of `addressed`, such as `@Name`, drawn
/// as a mention where it stands as a word.
pub(crate) fn layout_addressed(
    text: &str,
    width: f32,
    typography: &Typography,
    addressed: &[String],
) -> (LayoutJob, Vec<Link>) {
    let (job, links, _) = render(None, None, text, width, typography, addressed);
    (job, links)
}

/// The GUI layout and whether a code fence awaits asynchronous highlighting.
pub(crate) fn layout_message(
    ctx: &egui::Context,
    prior: Option<&syntax::Plan>,
    forge: Option<&crate::forge::Forge>,
    text: &str,
    width: f32,
    typography: &Typography,
    addressed: &[String],
) -> (LayoutJob, Vec<Link>, syntax::Plan) {
    render(
        Some((ctx, prior)),
        forge,
        text,
        width,
        typography,
        addressed,
    )
}

fn render(
    highlighting: Option<(&egui::Context, Option<&syntax::Plan>)>,
    forge: Option<&crate::forge::Forge>,
    text: &str,
    width: f32,
    typography: &Typography,
    addressed: &[String],
) -> (LayoutJob, Vec<Link>, syntax::Plan) {
    let mut view = Renderer {
        highlighting,
        forge,
        typography: *typography,
        addressed,
        ..Renderer::default()
    };
    view.job.wrap.max_width = width;
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    // The parser splits one run of text at characters it considers as
    // markup, such as an underscore or a bracket inside a web address.
    // The pieces are joined before they are written.
    let mut run = (String::new(), false);
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if !matches!(event, Event::Text(_)) || view.block_code.is_some() {
            view.inline(&std::mem::take(&mut run.0), std::mem::take(&mut run.1));
        }
        match event {
            Event::Start(tag) => view.start(tag),
            Event::End(tag) => view.end(tag),
            Event::Text(value) => {
                if let Some(block) = &mut view.block_code {
                    block.text.push_str(&value);
                } else {
                    run.0.push_str(&value);
                    run.1 |= text.get(range).is_some_and(|source| source.contains("\\+"));
                }
            }
            Event::Code(value) => view.write_code(&value),
            Event::SoftBreak | Event::HardBreak => {
                view.line_break(1);
            }
            Event::Html(value) | Event::InlineHtml(value) => view.write(&value, view.style()),
            Event::TaskListMarker(true) => view.write("☑  ", view.style()),
            Event::TaskListMarker(false) => view.write("☐  ", view.style()),
            Event::Rule => {
                view.line_break(2);
                view.write("──────────", view.typography.code(MUTED));
                view.line_break(2);
            }
            Event::InlineMath(value)
            | Event::DisplayMath(value)
            | Event::FootnoteReference(value) => {
                view.write_code(&value);
            }
        }
    }
    view.inline(&run.0, run.1);
    (view.job, view.targets, view.plan)
}

/// The first web address written bare in `text`: `http://` or `https://`
/// at the start of a word, up to white space or an angle bracket. Closing
/// punctuation after the address is not part of it, and neither is a
/// closing bracket the address does not open.
fn address(text: &str) -> Option<std::ops::Range<usize>> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("http") {
        let start = from + found;
        from = start + 4;
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|scheme| lower[start..].starts_with(scheme));
        let word = text[..start]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric());
        let Some(scheme) = scheme.filter(|_| word) else {
            continue;
        };
        let rest = &text[start..];
        let mut end = rest
            .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>'))
            .unwrap_or(rest.len());
        loop {
            let url = &rest[..end];
            let Some(last) = url.chars().next_back() else {
                break;
            };
            let open = match last {
                ')' => Some('('),
                ']' => Some('['),
                '}' => Some('{'),
                _ => None,
            };
            let trailing = match open {
                Some(open) => url.matches(open).count() < url.matches(last).count(),
                None => matches!(
                    last,
                    '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '*' | '_'
                ),
            };
            if !trailing {
                break;
            }
            end -= last.len_utf8();
        }
        if end > scheme.len() {
            return Some(start..start + end);
        }
    }
    None
}

#[derive(Default)]
struct Renderer<'a> {
    typography: Typography,
    job: LayoutJob,
    strong: usize,
    emphasis: usize,
    strike: usize,
    heading: Option<HeadingLevel>,
    quote: usize,
    lists: Vec<Option<u64>>,
    links: Vec<(pulldown_cmark::CowStr<'a>, usize)>,
    /// The links closed so far.
    targets: Vec<Link>,
    /// Words drawn as mentions.
    addressed: &'a [String],
    highlighting: Option<(&'a egui::Context, Option<&'a syntax::Plan>)>,
    forge: Option<&'a crate::forge::Forge>,
    block_code: Option<CodeBlock>,
    plan: syntax::Plan,
    table_header: bool,
    table_cell: usize,
    pending_break: usize,
}

#[derive(Default)]
struct CodeBlock {
    language: String,
    text: String,
}

impl<'a> Renderer<'a> {
    fn start(&mut self, tag: Tag<'a>) {
        match tag {
            Tag::Heading { level, .. } => self.heading = Some(level),
            Tag::BlockQuote(_) => {
                self.line_break(1);
                self.quote += 1;
            }
            Tag::List(start) => {
                self.line_break(1);
                self.lists.push(start);
            }
            Tag::Item => {
                self.line_break(1);
                let indent = "  ".repeat(self.lists.len().saturating_sub(1));
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{indent}{number}.  ");
                        *number = number.saturating_add(1);
                        marker
                    }
                    _ => format!("{indent}•  "),
                };
                self.write(&marker, self.style());
            }
            Tag::CodeBlock(kind) => {
                self.line_break(1);
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.block_code = Some(CodeBlock {
                    language,
                    text: String::new(),
                });
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                self.flush_break();
                self.links.push((dest_url, self.job.text.len()));
            }
            Tag::Image { .. } => self.write("[Image] ", self.style()),
            Tag::TableHead => {
                self.table_header = true;
                self.table_cell = 0;
            }
            Tag::TableRow => self.table_cell = 0,
            Tag::TableCell => {
                if self.table_cell != 0 {
                    self.write("  │  ", self.typography.body(MUTED));
                }
                self.table_cell += 1;
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) => {
                self.heading = None;
                self.line_break(2);
            }
            TagEnd::Paragraph => {
                self.line_break(if self.lists.is_empty() && self.quote == 0 {
                    2
                } else {
                    1
                });
            }
            TagEnd::BlockQuote(_) => {
                self.quote -= 1;
                self.line_break(1);
            }
            TagEnd::List(_) => {
                self.lists.pop();
                self.line_break(1);
            }
            TagEnd::CodeBlock => {
                if let Some(block) = self.block_code.take() {
                    self.write_block(block);
                }
                self.line_break(2);
            }
            TagEnd::Emphasis => self.emphasis -= 1,
            TagEnd::Strong => self.strong -= 1,
            TagEnd::Strikethrough => self.strike -= 1,
            TagEnd::Link => {
                let Some((url, offset)) = self.links.pop() else {
                    return;
                };
                if offset < self.job.text.len() {
                    self.targets.push(Link {
                        label: offset..self.job.text.len(),
                        url: url.to_string(),
                        diff: None,
                    });
                }
                if self.job.text.get(offset..) != Some(url.as_ref()) {
                    let style = TextFormat {
                        font_id: FontId::proportional(self.typography.link_target_size()),
                        ..self.typography.body(MUTED)
                    };
                    self.write(" (", style.clone());
                    self.write(&url, style.clone());
                    self.write(")", style);
                }
            }
            TagEnd::TableHead => {
                self.table_header = false;
                self.line_break(1);
            }
            TagEnd::Item | TagEnd::TableRow | TagEnd::Table => self.line_break(1),
            _ => {}
        }
    }

    fn line_break(&mut self, count: usize) {
        self.pending_break = self.pending_break.max(count);
    }

    fn flush_break(&mut self) {
        let count = std::mem::take(&mut self.pending_break);
        if !self.job.text.is_empty() {
            let trailing = self
                .job
                .text
                .bytes()
                .rev()
                .take_while(|byte| *byte == b'\n')
                .count();
            // The first break ends the line. A further one is the space
            // between two paragraphs.
            for breaks in trailing..count {
                let style = if breaks == 0 {
                    self.style()
                } else {
                    self.typography.paragraph_break()
                };
                self.job.append("\n", 0.0, style);
            }
        }
        if self.quote != 0 && (self.job.text.is_empty() || self.job.text.ends_with('\n')) {
            let marker = "│  ".repeat(self.quote);
            self.job.append(&marker, 0.0, self.typography.body(MUTED));
        }
    }

    fn write(&mut self, text: &str, style: TextFormat) {
        self.flush_break();
        identifiers::append(&mut self.job, &theme::literal(text, true), &style);
    }

    fn write_code(&mut self, text: &str) {
        let style = self.code_style();
        if text.contains('\t') {
            self.write(&text.replace('\t', "    "), style);
        } else {
            self.write(text, style);
        }
    }

    fn write_block(&mut self, block: CodeBlock) {
        if matches!(
            block.language.to_ascii_lowercase().as_str(),
            "diff" | "patch"
        ) && let Some(diff) = crate::patch::parse(&block.text)
        {
            self.write_diff(diff);
            return;
        }
        const PER_MESSAGE: usize = 6;
        let Some((ctx, prior)) = self
            .highlighting
            .filter(|_| self.plan.tickets.len() < PER_MESSAGE)
        else {
            self.write_code(&block.text);
            return;
        };
        let display = theme::literal(&block.text.replace('\t', "    "), true);
        let index = self.plan.tickets.len();
        let ticket = prior
            .and_then(|plan| plan.tickets.get(index))
            .cloned()
            .unwrap_or_else(|| syntax::request(ctx, &block.language, &display));
        self.plan.tickets.push(ticket.clone());
        let Some(ticket) = ticket else {
            self.write_code(&display);
            return;
        };
        match ticket.result() {
            Some(Some(spans)) => self.write_colored(&display, spans),
            Some(None) => self.write_code(&display),
            None => {
                self.plan.pending.push(ticket);
                self.write_code(&display);
            }
        }
    }

    fn write_diff(&mut self, diff: crate::patch::Diff) {
        self.flush_break();
        let style = self.code_style();
        let file = &diff.files[0];
        let heading = crate::patch::path(file);
        self.job.append(&format!("{heading}\n"), 0.0, style.clone());
        if file.binary {
            self.job.append("Binary patch\n", 0.0, style.clone());
        } else {
            for line in file.lines.iter().take(18) {
                let text = crate::patch::display(&line.text);
                let cells = crate::patch::numbers(line);
                self.job.append(
                    &format!("{cells}{text}\n"),
                    0.0,
                    TextFormat {
                        color: crate::patch::color(line.kind),
                        ..style.clone()
                    },
                );
            }
        }
        if self.highlighting.is_none() {
            return;
        }
        let offset = self.job.text.len();
        let mut link = self.typography.body(ACCENT);
        link.underline = Stroke::new(1.0, ACCENT);
        self.job.append("Open patch", 0.0, link);
        self.targets.push(Link {
            label: offset..self.job.text.len(),
            url: String::new(),
            diff: Some(std::sync::Arc::new(diff)),
        });
    }

    fn write_colored(&mut self, text: &str, spans: &[syntax::Span]) {
        self.flush_break();
        let style = self.code_style();
        for span in spans {
            self.job.append(
                &text[span.bytes.clone()],
                0.0,
                TextFormat {
                    color: span.color,
                    ..style.clone()
                },
            );
        }
    }

    fn inline(&mut self, mut text: &str, escaped: bool) {
        let style = self.style();
        if !escaped {
            while let Some((before, marked)) = text.split_once("++")
                && let Some((value, after)) = marked.split_once("++")
                && !value.trim().is_empty()
            {
                self.plain(before, style.clone());
                self.write(
                    value,
                    TextFormat {
                        underline: Stroke::new(1.0_f32, style.color),
                        ..style.clone()
                    },
                );
                text = after;
            }
        }
        if !text.is_empty() {
            self.plain(text, style);
        }
    }

    /// Writes bare web addresses and configured forge references as links.
    fn plain(&mut self, mut text: &str, style: TextFormat) {
        while self.links.is_empty() {
            let web = address(text);
            let limit = web.as_ref().map_or(text.len(), |range| range.start);
            let next = self
                .forge
                .and_then(|forge| forge.first(&text[..limit]))
                .or_else(|| web.map(|range| (range.clone(), text[range].to_owned())));
            let Some((range, url)) = next else { break };
            if range.start > 0 {
                self.words(&text[..range.start], style.clone());
            }
            self.flush_break();
            let offset = self.job.text.len();
            self.write(
                &text[range.clone()],
                TextFormat {
                    color: ACCENT,
                    underline: Stroke::new(1.0, ACCENT),
                    ..style.clone()
                },
            );
            self.targets.push(Link {
                label: offset..self.job.text.len(),
                url,
                diff: None,
            });
            text = &text[range.end..];
        }
        if !text.is_empty() {
            self.words(text, style);
        }
    }

    /// Writes text that holds no link, with each mention in it marked.
    fn words(&mut self, mut text: &str, style: TextFormat) {
        loop {
            let next = self
                .addressed
                .iter()
                .filter(|word| !word.is_empty())
                .filter_map(|word| {
                    text.match_indices(word.as_str())
                        .map(|(at, _)| at)
                        .find(|&at| {
                            let bound = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
                            bound(text[..at].chars().next_back())
                                && bound(text[at + word.len()..].chars().next())
                        })
                        .map(|at| (at, word.len()))
                })
                // The first in the text, and of those the longest.
                .min_by_key(|&(at, len)| (at, std::cmp::Reverse(len)));
            let Some((at, len)) = next else {
                break;
            };
            if at > 0 {
                self.write(&text[..at], style.clone());
            }
            self.write(
                &text[at..at + len],
                TextFormat {
                    color: ACCENT,
                    background: theme::SELECTED,
                    ..style.clone()
                },
            );
            text = &text[at + len..];
        }
        if !text.is_empty() {
            self.write(text, style);
        }
    }

    fn style(&self) -> TextFormat {
        let level = self.heading.map(|level| match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            _ => 3,
        });
        let mut style = match level {
            Some(level) => self.typography.heading(level, Color32::WHITE),
            None if self.strong != 0 || self.table_header => self.typography.strong(Color32::WHITE),
            None => self
                .typography
                .body(if self.quote > 0 { MUTED } else { TEXT }),
        };
        style.italics = self.emphasis != 0;
        if self.strike != 0 {
            style.strikethrough = Stroke::new(1.0_f32, style.color);
        }
        if !self.links.is_empty() {
            style.color = ACCENT;
            style.underline = Stroke::new(1.0_f32, ACCENT);
        }
        style
    }

    fn code_style(&self) -> TextFormat {
        let style = self.style();
        TextFormat {
            font_id: FontId::new(self.typography.code_size(), FontFamily::Monospace),
            background: SURFACE,
            line_height: Some(self.typography.leading()),
            ..style
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coloring_a_quoted_fence_preserves_its_text_and_link_offsets() {
        let source = "previous\n";
        let text = theme::literal("let café = 3;\n// \u{202e} control\n", true);
        let boundary = text.find('\n').unwrap() + 1;
        let spans = [
            syntax::Span {
                bytes: 0..boundary,
                color: theme::ACCENT,
            },
            syntax::Span {
                bytes: boundary..text.len(),
                color: theme::MUTED,
            },
        ];
        let view = || Renderer {
            quote: 1,
            pending_break: 1,
            ..Renderer::default()
        };
        let mut plain = view();
        let mut colored = view();
        for view in [&mut plain, &mut colored] {
            view.job.text.push_str(source);
        }
        plain.write_code(&text);
        colored.write_colored(&text, &spans);
        assert_eq!(plain.job.text, colored.job.text);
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
        assert_eq!(section.format.color, ACCENT);
        assert_eq!(address("see http://a.test."), Some(4..17));
        assert_eq!(address("http://"), None);
    }

    #[test]
    fn addressed_names_are_marked_where_they_stand_as_words() {
        let addressed = ["@Ann".to_owned(), "@Ann Lee".to_owned()];
        let source =
            "Hey @Ann Lee, and **@Ann**; not x@Ann, @Annie or `@Ann`. See https://a.test/@Ann";
        let (job, links) = layout_addressed(source, 600.0, &Typography::default(), &addressed);
        let marked: Vec<_> = job
            .sections
            .iter()
            .filter(|section| section.format.background == theme::SELECTED)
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
                .any(|section| section.format.underline.color == ACCENT)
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
}
