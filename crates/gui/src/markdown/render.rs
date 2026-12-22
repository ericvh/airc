//! The renderer's block structure: headings, quotes, lists and their
//! checklist marks, tables, and code blocks.

use egui::{Align, FontId, TextFormat, text::LayoutJob};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Parser, Tag, TagEnd};

use crate::typography::Typography;
use crate::{syntax, theme};
use theme::{MUTED, TEXT};

use super::checklist::{Checklists, checklists};
use super::{
    Check, CheckState, ChecklistProgress, Code, ICON_SPACE, Link, Part, Table, Text, options,
};

mod inline;

/// The height of the first line of a checklist item, in body lines: room
/// between the glyphs of adjacent items.
const CHECK_LEADING: f32 = 1.12;

pub(super) fn render<'a>(
    highlighting: Option<(&'a egui::Context, Option<&'a syntax::Plan>)>,
    forge: Option<&'a crate::forge::Forge>,
    text: &'a str,
    width: f32,
    typography: &Typography,
    addressed: &'a [String],
) -> Renderer<'a> {
    let options = options();
    let checklists = if highlighting.is_some() && text.contains('[') {
        checklists(text, options)
    } else {
        Checklists::default()
    };
    let mut progress = checklists.progress.into_iter().peekable();
    let mut view = Renderer {
        checklists: checklists.lists,
        highlighting,
        forge,
        typography: *typography,
        addressed,
        ..Renderer::default()
    };
    view.job.wrap.max_width = width;
    // The parser splits one run of text at characters it considers as
    // markup, such as an underscore or a bracket inside a web address.
    // The pieces are joined before they are written.
    let mut run = TextRun::default();
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if !matches!(event, Event::Text(_)) || view.block_code.is_some() {
            run.flush(&mut view);
        }
        match event {
            Event::Start(tag) => view.start(tag),
            Event::End(tag) => view.end(tag),
            Event::Text(value) => {
                if let Some(block) = &mut view.block_code {
                    block.text.push_str(&value);
                } else {
                    let mark = progress
                        .next_if(|(start, _)| *start == range.start)
                        .map(|(_, mark)| mark);
                    run.push(&value, text.get(range).unwrap_or_default(), mark);
                }
            }
            Event::Code(value) => view.inline_code(&value),
            Event::SoftBreak => view.paragraph_break(),
            Event::HardBreak => view.line_break(1),
            Event::Html(value) | Event::InlineHtml(value) => view.write(&value, view.style()),
            Event::TaskListMarker(true) => view.check(CheckState::Done),
            Event::TaskListMarker(false) => view.check(CheckState::Open),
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
    run.flush(&mut view);
    view
}

#[derive(Default)]
struct TextRun {
    text: String,
    active_mark: Option<&'static str>,
    escaped_underline: bool,
}

impl TextRun {
    fn push(&mut self, value: &str, source: &str, active_mark: Option<&'static str>) {
        self.text.push_str(value);
        self.active_mark = self.active_mark.or(active_mark);
        self.escaped_underline |= source.contains("\\+");
    }

    fn flush(&mut self, view: &mut Renderer<'_>) {
        view.inline(
            &self.text,
            self.active_mark.take(),
            std::mem::take(&mut self.escaped_underline),
        );
        self.text.clear();
    }
}

#[derive(Default)]
pub(super) struct Renderer<'a> {
    typography: Typography,
    pub(super) job: LayoutJob,
    strong: usize,
    emphasis: usize,
    strike: usize,
    heading: Option<HeadingLevel>,
    quote: usize,
    lists: Vec<Option<u64>>,
    /// Checklist counts in opening order. Empty where marks are characters.
    checklists: Vec<ChecklistProgress>,
    /// The lists opened so far.
    opened: usize,
    /// For each open list, innermost last, its entry of `checklists`.
    checklist: Vec<bool>,
    /// The open list items, innermost last, each with its checklist state.
    items: Vec<Option<CheckState>>,
    /// The bullet or number of the item just opened, written before the
    /// item's first text unless a checklist mark replaces it.
    marker: Option<(String, TextFormat)>,
    /// The checklist marks in the job's text.
    checks: Vec<Check>,
    links: Vec<(pulldown_cmark::CowStr<'a>, usize)>,
    /// The links closed so far.
    pub(super) targets: Vec<Link>,
    /// Words drawn as mentions.
    addressed: &'a [String],
    highlighting: Option<(&'a egui::Context, Option<&'a syntax::Plan>)>,
    forge: Option<&'a crate::forge::Forge>,
    block_code: Option<CodeBlock>,
    pub(super) plan: syntax::Plan,
    pub(super) parts: Vec<Part>,
    table: Option<Table>,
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
                let counts = self
                    .checklists
                    .get(self.opened)
                    .copied()
                    .unwrap_or_default();
                if counts.total >= 2 {
                    if self.marker.is_some() {
                        self.flush_break();
                    }
                    self.finish_text();
                    self.parts.push(Part::Progress(counts, self.lists.len()));
                }
                self.lists.push(start);
                self.checklist.push(counts.total > 0);
                self.opened += 1;
            }
            Tag::Item => {
                self.line_break(1);
                self.items.push(None);
                let indent = self.item_indent();
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{indent}{number}.  ");
                        *number = number.saturating_add(1);
                        marker
                    }
                    _ => format!("{indent}•  "),
                };
                self.marker = Some((marker, self.style()));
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
            Tag::Table(alignments) if self.highlighting.is_some() => {
                self.finish_text();
                self.pending_break = 0;
                self.table = Some(Table {
                    alignments: alignments
                        .into_iter()
                        .map(|alignment| match alignment {
                            Alignment::None => None,
                            Alignment::Left => Some(Align::LEFT),
                            Alignment::Center => Some(Align::Center),
                            Alignment::Right => Some(Align::RIGHT),
                        })
                        .collect(),
                    rows: Vec::new(),
                });
            }
            Tag::TableHead => {
                self.table_header = true;
                self.start_table_row();
            }
            Tag::TableRow => self.start_table_row(),
            Tag::TableCell if self.table.is_none() => {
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
            TagEnd::Paragraph => self.paragraph_break(),
            TagEnd::BlockQuote(_) => {
                self.quote -= 1;
                self.line_break(1);
            }
            TagEnd::List(_) => {
                self.lists.pop();
                self.checklist.pop();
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
                        preview: self.forge.and_then(|f| f.preview(&url)).map(Box::new),
                        url: url.to_string(),
                        forge: None,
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
            TagEnd::TableCell if self.table.is_some() => {
                let cell = self.take_text();
                self.pending_break = 0;
                if let Some(row) = self.table.as_mut().and_then(|table| table.rows.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table if self.table.is_some() => {
                if let Some(table) = self.table.take() {
                    self.parts.push(Part::Table(table));
                }
                self.line_break(1);
            }
            TagEnd::Item => {
                // An item without text still shows its bullet.
                if self.marker.is_some() {
                    self.flush_break();
                }
                self.items.pop();
                self.line_break(1);
            }
            TagEnd::TableRow | TagEnd::Table => self.line_break(1),
            _ => {}
        }
    }

    fn start_table_row(&mut self) {
        self.table_cell = 0;
        if let Some(table) = &mut self.table {
            self.pending_break = 0;
            table.rows.push(Vec::new());
        }
    }

    fn paragraph_break(&mut self) {
        let prose = self.lists.is_empty()
            && self.quote == 0
            && self.heading.is_none()
            && self.links.is_empty();
        self.line_break(if prose { 2 } else { 1 });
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
        if self.quote != 0
            && self.table.is_none()
            && (self.job.text.is_empty() || self.job.text.ends_with('\n'))
        {
            let marker = "│  ".repeat(self.quote);
            self.job.append(&marker, 0.0, self.typography.body(MUTED));
        }
        if let Some((marker, style)) = self.marker.take() {
            // A bullet among checklist items stands where their glyphs do.
            if self.lists.last() == Some(&None) && self.checklist.last() == Some(&true) {
                self.mark(None);
            } else {
                self.job.append(&marker, 0.0, style);
            }
        }
    }

    fn item_indent(&self) -> String {
        "  ".repeat(self.lists.len().saturating_sub(1))
    }

    /// Marks the item just opened as a checklist item in `state`. Where the
    /// message row paints over the text, the mark replaces the item's bullet
    /// or number with room for a glyph. Elsewhere it is a character after
    /// the bullet.
    fn check(&mut self, state: CheckState) {
        if let Some(item) = self.items.last_mut() {
            *item = Some(state);
        }
        if self.highlighting.is_none() {
            let mark = if state == CheckState::Done {
                "☑  "
            } else {
                "☐  "
            };
            self.write(mark, self.style());
            return;
        }
        self.marker = None;
        self.flush_break();
        self.mark(Some(state));
    }

    /// Writes the indent of the open item and the space of its glyph.
    fn mark(&mut self, state: Option<CheckState>) {
        let style = self.typography.body(MUTED);
        self.job.append(&self.item_indent(), 0.0, style.clone());
        self.checks.push(Check {
            at: self.job.text.len(),
            state,
        });
        // About 1.2 em: the glyph, as tall as a capital and a half.
        self.job.append(
            ICON_SPACE,
            0.0,
            TextFormat {
                extra_letter_spacing: style.font_id.size * 0.7,
                ..style.clone()
            },
        );
        // The taller line is set on the gap, whose characters show nothing:
        // the glyph's space and the text keep the place of a body line.
        self.job.append(
            "  ",
            0.0,
            TextFormat {
                line_height: Some((self.typography.leading() * CHECK_LEADING).round()),
                ..style
            },
        );
    }

    fn write_block(&mut self, block: CodeBlock) {
        let diff = matches!(
            block.language.to_ascii_lowercase().as_str(),
            "diff" | "patch"
        )
        .then(|| crate::patch::parse(&block.text))
        .flatten();
        let Some((ctx, prior)) = self.highlighting else {
            if let Some(diff) = diff {
                self.flush_break();
                let style = self.code_style();
                append_diff(&mut self.job, &diff, &style);
            } else {
                self.write_code(&block.text);
            }
            return;
        };
        self.finish_text();
        let text = theme::code_text(&block.text);
        let expanded = text.replace('\t', "    ");
        let display = expanded.strip_suffix('\n').unwrap_or(&expanded);
        let mut job = LayoutJob::default();
        let style = self.typography.code(TEXT);
        if let Some(diff) = &diff {
            append_diff(&mut job, diff, &style);
        } else {
            let ticket = self.block_ticket(ctx, prior, &block.language, &expanded);
            if let Some(Some(spans)) = ticket.as_ref().and_then(syntax::Ticket::result) {
                for span in spans.iter() {
                    if span.bytes.start >= display.len() {
                        break;
                    }
                    job.append(
                        &display[span.bytes.start..span.bytes.end.min(display.len())],
                        0.0,
                        TextFormat {
                            color: span.color,
                            ..style.clone()
                        },
                    );
                }
            } else {
                job.append(display, 0.0, style);
            }
        }
        self.parts.push(Part::Code(
            job,
            Code {
                language: language_label(&block.language),
                text,
                diff: diff.map(std::sync::Arc::new),
            },
        ));
    }

    fn block_ticket(
        &mut self,
        ctx: &egui::Context,
        prior: Option<&syntax::Plan>,
        language: &str,
        display: &str,
    ) -> Option<syntax::Ticket> {
        const PER_MESSAGE: usize = 6;
        let index = self.plan.tickets.len();
        if index >= PER_MESSAGE {
            return None;
        }
        let ticket = prior
            .and_then(|plan| plan.tickets.get(index))
            .cloned()
            .unwrap_or_else(|| syntax::request(ctx, language, display));
        self.plan.tickets.push(ticket.clone());
        if let Some(ticket) = &ticket
            && ticket.result().is_none()
        {
            self.plan.pending.push(ticket.clone());
        }
        ticket
    }

    pub(super) fn finish_text(&mut self) {
        if !self.job.text.is_empty() {
            let text = self.take_text();
            self.parts.push(Part::Text(text));
        }
    }

    fn take_text(&mut self) -> Text {
        let job = std::mem::take(&mut self.job);
        self.job.wrap.max_width = job.wrap.max_width;
        Text {
            job,
            links: std::mem::take(&mut self.targets),
            checks: std::mem::take(&mut self.checks),
        }
    }
}

fn append_diff(job: &mut LayoutJob, diff: &crate::patch::Diff, style: &TextFormat) {
    let file = &diff.files[0];
    // The file's name, apart from the lines of the diff by its font. Each
    // line after it starts with its line break, so the text does not end
    // with an empty line.
    let heading = crate::patch::path(file);
    job.append(
        &heading,
        0.0,
        TextFormat {
            font_id: FontId::new(style.font_id.size, theme::bold_family()),
            color: MUTED,
            ..style.clone()
        },
    );
    if file.binary {
        job.append("\nBinary patch", 0.0, style.clone());
    } else {
        // As in the review dialog: the numbers and the sign of a line in
        // the colour of its kind, and its text in that colour only for a
        // hunk range or a note. The code panel shades the rows.
        let lines = crate::patch::preview(file);
        let numbers = crate::patch::LineNumbers::for_preview(lines);
        for line in lines {
            let kind = TextFormat {
                color: crate::patch::color(line.kind),
                ..style.clone()
            };
            job.append(&format!("\n{}", numbers.prefix(line)), 0.0, kind.clone());
            let text = crate::patch::display(&line.text);
            if matches!(
                line.kind,
                crate::patch::Kind::Hunk | crate::patch::Kind::Note
            ) {
                job.append(&text, 0.0, kind);
            } else {
                job.append(&text, 0.0, style.clone());
            }
        }
    }
}

fn language_label(language: &str) -> String {
    let name = syntax::language_name(language);
    theme::literal(&name.chars().take(32).collect::<String>(), false)
}
