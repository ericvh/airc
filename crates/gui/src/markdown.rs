//! CommonMark presentation. HTML is inert, a link opens only when the reader
//! clicks it, and images are handled only as signed attachments.

use egui::{Align, Color32, FontFamily, FontId, Stroke, TextFormat, text::LayoutJob};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::typography::Typography;
use crate::{identifiers, syntax, theme};
use theme::{INLINE_CODE, MUTED, PROSE, TEXT, accent};

mod plain;
pub(crate) use plain::plain_text;

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES
}

fn split_underline(text: &str) -> Option<(&str, &str, &str)> {
    let (before, marked) = text.split_once("++")?;
    let (value, after) = marked.split_once("++")?;
    (!value.trim().is_empty()).then_some((before, value, after))
}

/// The label of a link in the text of a laid-out message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    /// Bytes of the label in the job's text.
    pub label: std::ops::Range<usize>,
    /// The destination as the author wrote it.
    pub url: String,
    /// For a forge reference, what it names. Its label then starts with
    /// [`FORGE_ICON_SPACE`], where the icon goes.
    pub forge: Option<crate::forge::Kind>,
    pub preview: Option<Box<crate::forge::preview::Target>>,
}

/// The space laid out for an icon painted over the text: two no-break
/// spaces, so that a line never ends between the icon and what follows it.
/// The layout adds letter spacing only between the characters of a
/// section, which a single character would not get.
pub(crate) const ICON_SPACE: &str = "\u{a0}\u{a0}";

/// [`ICON_SPACE`] before a forge reference.
pub(crate) const FORGE_ICON_SPACE: &str = ICON_SPACE;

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
    let view = render(None, None, text, width, typography, addressed);
    (view.job, view.targets)
}

pub(crate) struct MessageLayout {
    pub parts: Vec<Part>,
    pub syntax: syntax::Plan,
}

#[derive(Clone)]
pub(crate) enum Part {
    Text(Text),
    Code(LayoutJob, Code),
    Table(Table),
    Progress(ChecklistProgress, usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChecklistProgress {
    pub done: usize,
    pub active: usize,
    pub total: usize,
}

#[derive(Clone)]
pub(crate) struct Text {
    pub job: LayoutJob,
    pub links: Vec<Link>,
    /// The marks of checklist items in the job's text.
    pub checks: Vec<Check>,
}

/// The mark of an item of a checklist: [`ICON_SPACE`] at byte `at` of the
/// job's text, where the glyph of `state` goes. An item without a state is
/// a plain item among checklist items; its glyph is a bullet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Check {
    pub at: usize,
    pub state: Option<CheckState>,
}

/// How far a checklist item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CheckState {
    /// `[ ]`: not started.
    Open,
    /// `[~]` or `[/]`: in progress.
    Active,
    /// `[x]`: done.
    Done,
}

/// The height of the first line of a checklist item, in body lines: room
/// between the glyphs of adjacent items.
const CHECK_LEADING: f32 = 1.12;

/// The literal text after an item marker for a task in progress.
const ACTIVE_MARKS: [&str; 2] = ["[~] ", "[/] "];

fn active_mark(source: &str, first_text: usize) -> Option<&'static str> {
    // The parser's text range starts after an escape's backslash.
    if source[..first_text].ends_with('\\') {
        return None;
    }
    ACTIVE_MARKS
        .into_iter()
        .find(|mark| source[first_text..].starts_with(mark))
}

#[derive(Clone)]
pub(crate) struct Table {
    /// Horizontal alignment of each column; left unless the source says
    /// otherwise.
    pub alignments: Vec<Align>,
    pub rows: Vec<Vec<Text>>,
}

#[derive(Clone)]
pub(crate) struct Code {
    pub language: String,
    pub text: String,
    pub diff: Option<std::sync::Arc<crate::patch::Diff>>,
}

/// Lays out prose, code and tables separately so the message row can frame each block.
pub(crate) fn layout_message(
    ctx: &egui::Context,
    prior: Option<&syntax::Plan>,
    forge: Option<&crate::forge::Forge>,
    text: &str,
    width: f32,
    typography: &Typography,
    addressed: &[String],
) -> MessageLayout {
    let mut view = render(
        Some((ctx, prior)),
        forge,
        text,
        width,
        typography,
        addressed,
    );
    view.finish_text();
    MessageLayout {
        parts: view.parts,
        syntax: view.plan,
    }
}

fn render<'a>(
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
struct Checklists {
    /// Counts of each list's own checklist items, in opening order.
    lists: Vec<ChecklistProgress>,
    /// The source offset and spelling of each recognized progress mark.
    progress: Vec<(usize, &'static str)>,
}

fn checklists(text: &str, options: Options) -> Checklists {
    let mut found = Checklists::default();
    let mut open = Vec::<usize>::new();
    let mut item_start = false;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        let state = match event {
            Event::Start(Tag::Paragraph) if item_start => continue,
            Event::TaskListMarker(true) => Some(CheckState::Done),
            Event::TaskListMarker(false) => Some(CheckState::Open),
            Event::Text(_) if item_start => active_mark(text, range.start).map(|mark| {
                found.progress.push((range.start, mark));
                CheckState::Active
            }),
            _ => None,
        };
        if let Some(state) = state
            && let Some(&list) = open.last()
        {
            let counts = &mut found.lists[list];
            counts.total += 1;
            counts.done += usize::from(state == CheckState::Done);
            counts.active += usize::from(state == CheckState::Active);
        }
        item_start = matches!(event, Event::Start(Tag::Item));
        match event {
            Event::Start(Tag::List(_)) => {
                open.push(found.lists.len());
                found.lists.push(ChecklistProgress::default());
            }
            Event::End(TagEnd::List(_)) => {
                open.pop();
            }
            _ => {}
        }
    }
    found
}

/// The first web address written bare in `text`, as `linkify` finds it:
/// `http://` or `https://` at the start of a word, then a host. White space,
/// an angle bracket, punctuation after the address, and a closing bracket or
/// quote the address does not open end it.
fn address(text: &str) -> Option<std::ops::Range<usize>> {
    let mut finder = linkify::LinkFinder::new();
    finder.kinds(&[linkify::LinkKind::Url]);
    finder
        .links(text)
        .find(|link| {
            let url = link.as_str();
            let web = ["http://", "https://"].iter().any(|scheme| {
                url.get(..scheme.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            });
            let word = text[..link.start()]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_alphanumeric());
            web && word
        })
        .map(|link| link.start()..link.end())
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
    targets: Vec<Link>,
    /// Words drawn as mentions.
    addressed: &'a [String],
    highlighting: Option<(&'a egui::Context, Option<&'a syntax::Plan>)>,
    forge: Option<&'a crate::forge::Forge>,
    block_code: Option<CodeBlock>,
    plan: syntax::Plan,
    parts: Vec<Part>,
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
                            Alignment::None | Alignment::Left => Align::LEFT,
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::RIGHT,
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

    fn write(&mut self, text: &str, style: TextFormat) {
        self.flush_break();
        identifiers::append(&mut self.job, &theme::literal_text(text, true), &style);
    }

    fn inline_code(&mut self, text: &str) {
        use crate::forge::Kind;

        // A task report may put the commit label inside the backticks.
        // Keep commands, arbitrary snippets and explicit link labels literal.
        if self.links.is_empty()
            && let Some(found) = self.forge.and_then(|forge| forge.first(text))
            && found.range.end == text.len()
            && matches!(found.kind, Kind::Commit | Kind::File)
        {
            let prefix = &text[..found.range.start];
            if !prefix.is_empty() {
                let label = prefix.trim_end();
                if found.kind != Kind::Commit
                    || !(label.eq_ignore_ascii_case("commit")
                        || label.eq_ignore_ascii_case("local commit"))
                {
                    return self.write_code(text);
                }
                self.write_code(label);
                self.write(&prefix[label.len()..], self.style());
            }
            self.write_reference(text, found, &self.code_style());
        } else {
            self.write_code(text);
        }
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

    fn finish_text(&mut self) {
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

    fn inline(&mut self, mut text: &str, progress: Option<&str>, escaped: bool) {
        if let Some(rest) = progress.and_then(|mark| text.strip_prefix(mark)) {
            self.check(CheckState::Active);
            text = rest;
        }
        let style = self.style();
        if !escaped {
            while let Some((before, value, after)) = split_underline(text) {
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
            if let Some(found) = self.forge.and_then(|forge| forge.first(&text[..limit])) {
                let end = found.range.end;
                self.words(&text[..found.range.start], style.clone());
                self.write_reference(text, found, &style);
                text = &text[end..];
            } else if let Some(range) = web {
                self.words(&text[..range.start], style.clone());
                let label = &text[range.clone()];
                let link = self.write_link(label, label.to_owned(), None, &style);
                self.targets.push(link);
                text = &text[range.end..];
            } else {
                break;
            }
        }
        if !text.is_empty() {
            self.words(text, style);
        }
    }

    fn write_reference(&mut self, text: &str, found: crate::forge::Reference, style: &TextFormat) {
        let label = &text[found.range];
        let mut link = self.write_link(label, found.url, Some(found.kind), style);
        // Keep one icon and a continuous code background across all ranges.
        let end = self.job.text.len();
        for (start, url) in found.lines {
            let start = end - label.len() + start;
            link.label.end = start - 1;
            self.targets.push(link);
            link = Link {
                label: start..end,
                preview: self.forge.and_then(|f| f.preview(&url)).map(Box::new),
                url,
                forge: None,
            };
        }
        self.targets.push(link);
    }

    fn write_link(
        &mut self,
        label: &str,
        url: String,
        forge: Option<crate::forge::Kind>,
        style: &TextFormat,
    ) -> Link {
        self.flush_break();
        let offset = self.job.text.len();
        if forge.is_some() {
            // Room for the icon, which the body paints over this space:
            // about one em wide.
            self.write(
                FORGE_ICON_SPACE,
                TextFormat {
                    color: accent(),
                    background: Color32::TRANSPARENT,
                    background_margin: egui::Margin::ZERO,
                    extra_letter_spacing: style.font_id.size * 0.3,
                    ..style.clone()
                },
            );
        }
        let format = TextFormat {
            color: accent(),
            underline: Stroke::new(1.0, accent()),
            ..style.clone()
        };
        if forge == Some(crate::forge::Kind::File) {
            self.job.append(
                label,
                0.0,
                TextFormat {
                    font_id: FontId::monospace(self.typography.code_size()),
                    color: TEXT.lerp_to_gamma(accent(), 0.65),
                    underline: Stroke::new(1.0, accent().gamma_multiply(0.45)),
                    ..format
                },
            );
        } else if forge == Some(crate::forge::Kind::Commit) {
            let hash = label.rsplit('@').next().unwrap_or(label);
            let (visible, suffix) = label.split_at(label.len() - hash.len().saturating_sub(10));
            let mut format = format;
            if !label.contains('/') && format.font_id.family != FontFamily::Monospace {
                format.font_id =
                    FontId::monospace(crate::typography::monospaced(format.font_id.size));
            }
            self.job.append(visible, 0.0, format);
            // Keep the whole hash in egui's selectable text while only
            // the identifying prefix takes space on the line.
            if !suffix.is_empty() {
                self.job.append(
                    suffix,
                    0.0,
                    TextFormat {
                        line_height: style.line_height,
                        ..TextFormat::simple(FontId::monospace(f32::EPSILON), Color32::TRANSPARENT)
                    },
                );
            }
        } else if forge.is_some() && label.contains('/') {
            // Keep a single underline across the repository and issue number.
            self.job.append(&theme::literal(label, true), 0.0, format);
        } else {
            self.write(label, format);
        }
        Link {
            label: offset..self.job.text.len(),
            preview: self.forge.and_then(|f| f.preview(&url)).map(Box::new),
            url,
            forge,
        }
    }

    /// Writes text that holds no link, with each mention in it marked.
    fn words(&mut self, mut text: &str, style: TextFormat) {
        while let Some(found) = crate::mention::first(text, self.addressed) {
            if found.start > 0 {
                self.prose(&text[..found.start], style.clone());
            }
            self.write(&text[found.clone()], self.typography.mention(style.clone()));
            text = &text[found.end..];
        }
        if !text.is_empty() {
            self.prose(text, style);
        }
    }

    /// Keep a measurement on one line. Code, destinations and literal
    /// link labels bypass this substitution.
    fn prose(&mut self, text: &str, style: TextFormat) {
        const UNITS: &[&str] = &[
            "ns", "µs", "μs", "us", "ms", "s", "sec", "min", "h", "B", "kB", "KB", "MB", "GB",
            "TB", "KiB", "MiB", "GiB", "TiB", "Hz", "kHz", "MHz", "GHz", "px", "pt", "%", "°C",
            "°F", "mm", "cm", "m", "km", "g", "kg",
        ];
        let mut start = 0;
        if self.links.is_empty() {
            for (space, _) in text.match_indices(' ') {
                if !text[..space].ends_with(|ch: char| ch.is_ascii_digit()) {
                    continue;
                }
                let next = &text[space + 1..];
                let unit = next
                    .split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '%' | '°' | '_'))
                    .next()
                    .unwrap_or_default();
                if UNITS.contains(&unit) {
                    self.write(&text[start..space], style.clone());
                    self.write("\u{a0}", style.clone());
                    start = space + 1;
                }
            }
        }
        self.write(&text[start..], style);
    }

    fn style(&self) -> TextFormat {
        let level = self.heading.map(|level| match level {
            HeadingLevel::H1 => 1,
            HeadingLevel::H2 => 2,
            _ => 3,
        });
        let mut style = match level {
            Some(level) => self.typography.heading(level, Color32::WHITE),
            None if self.table_header => TextFormat {
                font_id: FontId::new(self.typography.size, theme::bold_family()),
                ..self.typography.body(Color32::WHITE)
            },
            None if self.strong != 0 => self.typography.strong(Color32::WHITE),
            None => self
                .typography
                .body(if self.quote > 0 { MUTED } else { PROSE }),
        };
        style.italics = self.emphasis != 0;
        // The text of a finished checklist item recedes.
        if self.items.last() == Some(&Some(CheckState::Done)) {
            style.color = MUTED;
        }
        if self.strike != 0 {
            style.strikethrough = Stroke::new(1.0_f32, style.color);
        }
        if !self.links.is_empty() {
            style.color = accent();
            style.underline = Stroke::new(1.0_f32, accent());
        }
        style
    }

    fn code_style(&self) -> TextFormat {
        let style = self.style();
        TextFormat {
            font_id: FontId::new(self.typography.code_size(), FontFamily::Monospace),
            background: INLINE_CODE,
            background_margin: egui::Margin::symmetric(3, 0),
            background_corner_radius: egui::CornerRadius::same(3),
            expand_bg: 0.0,
            line_height: Some(self.typography.leading()),
            ..style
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let source =
            "Hey @Ann Lee, and **@Ann**; not x@Ann, @Annie or `@Ann`. See https://a.test/@Ann";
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
}
