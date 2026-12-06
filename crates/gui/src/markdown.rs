//! CommonMark presentation. HTML is inert, a link opens only when the reader
//! clicks it, and images are handled only as signed attachments.

use egui::{Color32, FontFamily, FontId, Stroke, TextFormat, text::LayoutJob};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::typography::Typography;
use crate::{identifiers, theme};
use theme::{ACCENT, MUTED, SURFACE, TEXT};

/// The label of a link in the text of a laid-out message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    /// Bytes of the label in the job's text.
    pub label: std::ops::Range<usize>,
    /// The destination as the author wrote it.
    pub url: String,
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
    let mut view = Renderer {
        typography: *typography,
        ..Renderer::default()
    };
    view.job.wrap.max_width = width;
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(tag) => view.start(tag),
            Event::End(tag) => view.end(tag),
            Event::Text(value) => {
                if view.block_code {
                    view.write_code(&value);
                } else {
                    view.inline(
                        &value,
                        text.get(range).is_some_and(|source| source.contains("\\+")),
                    );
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
    (view.job, view.targets)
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
    block_code: bool,
    table_header: bool,
    table_cell: usize,
    pending_break: usize,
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
            Tag::CodeBlock(_) => {
                self.line_break(1);
                self.block_code = true;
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
                self.block_code = false;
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

    fn inline(&mut self, mut text: &str, escaped: bool) {
        let style = self.style();
        if !escaped {
            while let Some((before, marked)) = text.split_once("++")
                && let Some((value, after)) = marked.split_once("++")
                && !value.trim().is_empty()
            {
                self.write(before, style.clone());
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
