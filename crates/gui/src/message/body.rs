//! Layout and interaction for prose, code panels and tables in a message.

mod table;

use std::collections::HashMap;
use std::sync::Arc;

use airc_api::api::Message;
use egui::{
    Galley, Id, Label, Pos2, Rect, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use crate::icons::{Control, FormatIcon, Icon, checklist};
use crate::theme::{self, BORDER, MUTED, SURFACE, TEXT, literal};
use crate::typography::Typography;
use crate::{identifiers, markdown, syntax};

use super::RowLayout;
use super::kind::{Kind, RowStyle};

pub(super) struct BodyLayout {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) syntax: syntax::Plan,
    gap: f32,
    fence_width: f32,
    max_fence_height: f32,
    parts: Vec<Part>,
}

struct Part {
    top: f32,
    content: Content,
}

enum Content {
    Text(Text),
    Code(CodePanel),
    Table(table::Table),
    Progress(Progress),
}

struct Text {
    galley: Arc<Galley>,
    links: Vec<(Rect, markdown::Link)>,
    references: Vec<(Rect, Inline)>,
    /// The space before each forge reference and the icon painted there.
    icons: Vec<(Rect, Icon)>,
    /// The space of each checklist mark and the state painted there.
    checks: Vec<(Rect, Option<markdown::CheckState>)>,
}

enum Inline {
    Mention(String),
    Lease(super::lease::Link),
}

struct Progress {
    label: Arc<Galley>,
    counts: markdown::ChecklistProgress,
    indent: f32,
    height: f32,
}

struct CodePanel {
    galley: Arc<Galley>,
    title: Arc<Galley>,
    text: String,
    diff: Option<Arc<crate::patch::Diff>>,
    /// For a diff, the rows of the lines it adds and removes: where each is
    /// in the galley, from top to bottom, and its shade.
    bands: Vec<(egui::Rangef, egui::Color32)>,
}

/// What the parts of a message body depend on, other than the width.
struct Source<'a> {
    text: &'a str,
    markdown: bool,
    event: bool,
    addressed: &'a [String],
    forge: Option<&'a Arc<crate::forge::Forge>>,
    typography: &'a Typography,
}

impl Source<'_> {
    /// A collision costs a layout, never a wrong one: an entry is used only
    /// when everything it was laid out from matches.
    fn key(&self) -> u64 {
        egui::util::hash((self.text, self.markdown, self.event, self.addressed))
    }
}

/// A body's parts, kept with what they were laid out from.
#[derive(Clone)]
struct ParsedBody {
    text: String,
    markdown: bool,
    event: bool,
    addressed: Vec<String>,
    /// Held so that its address names the same settings while the entry
    /// lives.
    forge: Option<Arc<crate::forge::Forge>>,
    typography: Typography,
    parts: Arc<Vec<markdown::Part>>,
}

/// Bodies laid out before, so that a row laid out again, such as after a
/// change of width, skips parsing, escaping, and the identifier scan.
#[derive(Clone, Default)]
struct Parsed {
    bodies: HashMap<u64, ParsedBody>,
    bytes: usize,
}

impl Parsed {
    /// Bytes of body text kept before the cache starts again.
    const LIMIT: usize = 4 << 20;

    fn id() -> Id {
        Id::unique("message-bodies")
    }

    fn get(&self, source: &Source<'_>) -> Option<Arc<Vec<markdown::Part>>> {
        let body = self.bodies.get(&source.key())?;
        (body.text == source.text
            && body.markdown == source.markdown
            && body.event == source.event
            && body.addressed == source.addressed
            && match (&body.forge, source.forge) {
                (None, None) => true,
                (Some(kept), Some(forge)) => Arc::ptr_eq(kept, forge),
                _ => false,
            }
            && body.typography == *source.typography)
            .then(|| body.parts.clone())
    }

    fn insert(&mut self, source: &Source<'_>, parts: Arc<Vec<markdown::Part>>) {
        if self.bytes > Self::LIMIT {
            self.bodies.clear();
            self.bytes = 0;
        }
        self.bytes += source.text.len();
        let body = ParsedBody {
            text: source.text.to_owned(),
            markdown: source.markdown,
            event: source.event,
            addressed: source.addressed.to_vec(),
            forge: source.forge.cloned(),
            typography: *source.typography,
            parts,
        };
        if let Some(replaced) = self.bodies.insert(source.key(), body) {
            self.bytes -= replaced.text.len();
        }
    }
}

const PADDING: f32 = 12.0;
const HEADER: f32 = 40.0;
const CONTROL: f32 = 28.0;

impl BodyLayout {
    pub(super) fn new(
        ui: &Ui,
        message: &Message,
        names: &HashMap<String, String>,
        typography: &Typography,
        layout: RowLayout<'_>,
        text_width: f32,
        mention: Option<&super::mention::Mention>,
    ) -> Self {
        let message = mention
            .and_then(super::mention::Mention::source)
            .unwrap_or(message);
        let kind = Kind::of(message);
        let fence_width = if layout.docked_thread {
            text_width
        } else {
            layout.fence_width
        };
        if let Some(lease) = layout.lease {
            let mut job = lease.job(typography);
            job.wrap.max_width = text_width;
            let mut body = Self::measure(
                ui,
                [markdown::Part::Text(markdown::Text {
                    job,
                    links: Vec::new(),
                    checks: Vec::new(),
                })],
                text_width,
                fence_width,
                layout.max_fence_height,
                typography,
                syntax::Plan::default(),
            );
            if let Content::Text(text) = &mut body.parts[0].content {
                for (range, link) in &lease.links {
                    text.references.extend(
                        label_rects(&text.galley, range.clone())
                            .into_iter()
                            .map(|area| (area, Inline::Lease(link.clone()))),
                    );
                }
            }
            return body;
        }
        let (presentation, mut body) = kind.present(message, names);
        if kind == Kind::Mention
            && let Some(mention) = mention
        {
            body = mention.fallback().into();
        } else if mention.is_some()
            && let Some(warning) = crate::reference::local::original_warning(message)
        {
            body = format!("**{warning}**\n\n{body}").into();
        }
        if message.ignored {
            body = if body.is_empty() {
                "Ignored message".into()
            } else {
                format!("[Ignored]\n\n{body}").into()
            };
        }
        let event = matches!(presentation.style, RowStyle::Event);
        let markdown = kind.uses_markdown();
        let (addressed, forge) = if markdown {
            let addressed = message
                .mentions
                .iter()
                .filter_map(|identity| names.get(identity))
                .map(|name| format!("@{name}"))
                .collect::<Vec<_>>();
            let forge = layout.channel.and_then(|channel| {
                crate::forge::Links::get(ui.ctx(), channel, message.sub.as_deref())
            });
            (addressed, forge)
        } else {
            (Vec::new(), None)
        };
        let source = Source {
            text: &body,
            markdown,
            event,
            addressed: &addressed,
            forge: forge.as_ref(),
            typography,
        };
        let cached = ui.ctx().data_mut(|data| {
            data.get_temp_mut_or_default::<Parsed>(Parsed::id())
                .get(&source)
        });
        if let Some(parts) = cached {
            let parts = parts.iter().cloned().map(|mut part| {
                if let markdown::Part::Text(text) = &mut part {
                    text.job.wrap.max_width = text_width;
                }
                part
            });
            return Self::measure(
                ui,
                parts,
                text_width,
                fence_width,
                layout.max_fence_height,
                typography,
                syntax::Plan::default(),
            )
            .with_people(message, names);
        }
        let content = if markdown {
            markdown::layout_message(
                ui.ctx(),
                layout.prior_syntax,
                forge.as_deref(),
                &body,
                text_width,
                typography,
                &addressed,
            )
        } else {
            let format = if event {
                typography.event(MUTED)
            } else {
                typography.body(TEXT)
            };
            let mut job = egui::text::LayoutJob::default();
            identifiers::append(&mut job, &body, &format);
            job.wrap.max_width = text_width;
            markdown::MessageLayout {
                parts: vec![markdown::Part::Text(markdown::Text {
                    job,
                    links: Vec::new(),
                    checks: Vec::new(),
                })],
                syntax: syntax::Plan::default(),
            }
        };
        // Highlighting of a code block arrives later, so a body with one
        // is laid out anew each time.
        if content.syntax.tickets.is_empty() {
            let parts = Arc::new(content.parts.clone());
            ui.ctx().data_mut(|data| {
                data.get_temp_mut_or_default::<Parsed>(Parsed::id())
                    .insert(&source, parts);
            });
        }
        Self::measure(
            ui,
            content.parts,
            text_width,
            fence_width,
            layout.max_fence_height,
            typography,
            content.syntax,
        )
        .with_people(message, names)
    }

    fn with_people(mut self, message: &Message, names: &HashMap<String, String>) -> Self {
        if message.mentions.is_empty() {
            return self;
        }
        let resolve = |text: &mut Text| {
            let galley = &text.galley;
            for section in &galley.job.sections {
                if section.format.background != theme::selected_fill() {
                    continue;
                }
                let range = section.byte_range.start.0..section.byte_range.end.0;
                let Some(name) = galley.text()[range.clone()].strip_prefix('@') else {
                    continue;
                };
                let mut ids = message
                    .mentions
                    .iter()
                    .filter(|id| names.get(*id).is_some_and(|n| n == name));
                if let Some(id) = ids.next()
                    && ids.next().is_none()
                {
                    text.references.extend(
                        label_rects(galley, range)
                            .into_iter()
                            .map(|area| (area, Inline::Mention(id.clone()))),
                    );
                }
            }
        };
        for part in &mut self.parts {
            match &mut part.content {
                Content::Text(text) => resolve(text),
                Content::Table(table) => table.each_cell(resolve),
                _ => {}
            }
        }
        self
    }

    fn measure(
        ui: &Ui,
        parts: impl IntoIterator<Item = markdown::Part>,
        width: f32,
        fence_width: f32,
        max_fence_height: f32,
        typography: &Typography,
        syntax: syntax::Plan,
    ) -> Self {
        let parts = parts
            .into_iter()
            .map(|part| Part {
                top: 0.0,
                content: match part {
                    markdown::Part::Text(text) => Content::Text(Text::new(ui, text)),
                    markdown::Part::Code(mut job, code) => {
                        job.wrap.max_width = (fence_width - 2.0 * PADDING).max(1.0);
                        let galley = ui.painter().layout_job(job);
                        Content::Code(CodePanel::new(ui, galley, code, fence_width, typography))
                    }
                    markdown::Part::Progress(counts, depth) => {
                        Content::Progress(Progress::new(ui, counts, depth, width, typography))
                    }
                    markdown::Part::Table(table) => {
                        Content::Table(table::Table::new(ui, table, width, typography.leading()))
                    }
                },
            })
            .collect();
        let mut body = Self {
            width,
            height: 0.0,
            syntax,
            gap: (typography.leading() * typography.paragraph_gap).max(5.0),
            fence_width,
            max_fence_height,
            parts,
        };
        body.position_parts();
        body
    }

    fn position_parts(&mut self) {
        let mut height = 0.0;
        let mut gap_before = 0.0;
        for part in &mut self.parts {
            height += gap_before;
            part.top = height;
            height += part.content.height(self.max_fence_height);
            gap_before = if matches!(part.content, Content::Progress(_)) {
                0.0
            } else {
                self.gap
            };
        }
        self.height = height;
    }

    pub(super) fn needs_fit(&self, height: f32) -> bool {
        self.max_fence_height != height
    }

    pub(super) fn fit_fences(&mut self, max_fence_height: f32) -> f32 {
        if self.max_fence_height == max_fence_height {
            return 0.0;
        }
        let previous = self.height;
        self.max_fence_height = max_fence_height;
        self.position_parts();
        self.height - previous
    }

    #[cfg(test)]
    pub(super) fn first_galley(&self) -> &Arc<Galley> {
        self.parts
            .iter()
            .find_map(|part| match &part.content {
                Content::Text(text) => Some(&text.galley),
                Content::Code(code) => Some(&code.galley),
                Content::Table(_) | Content::Progress(_) => None,
            })
            .expect("the body contains text")
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        start: Pos2,
        message: &str,
    ) -> Option<super::Action> {
        let mut action = None;
        for (index, part) in self.parts.iter().enumerate() {
            let id = id.with(index);
            let top = start + vec2(0.0, part.top);
            let height = part.content.height(self.max_fence_height);
            let width = if matches!(part.content, Content::Code(_)) {
                self.fence_width
            } else {
                self.width
            };
            let rect = Rect::from_min_size(top, vec2(width, height));
            if width <= 0.0 || !ui.is_rect_visible(rect) {
                continue;
            }
            match &part.content {
                Content::Text(text) => action = text.show(ui, id, top).or(action),
                Content::Code(code) => {
                    if let Some(opened) = code.show(ui, id, rect, message) {
                        action = Some(super::Action::Patch(opened));
                    }
                }
                Content::Table(table) => table.show(ui, id, rect),
                Content::Progress(progress) => progress.show(ui, rect),
            }
        }
        action
    }
}

impl Content {
    fn height(&self, max_fence_height: f32) -> f32 {
        match self {
            Self::Text(text) => text.galley.size().y,
            Self::Code(code) => code.height(max_fence_height),
            Self::Table(table) => table.height(),
            Self::Progress(progress) => progress.height,
        }
    }
}

impl Progress {
    fn new(
        ui: &Ui,
        counts: markdown::ChecklistProgress,
        depth: usize,
        width: f32,
        typography: &Typography,
    ) -> Self {
        let mut label = format!("{} / {}", counts.done, counts.total);
        if counts.active != 0 {
            label.push_str(&format!(" · {} in progress", counts.active));
        }
        let font = typography.event(MUTED).font_id;
        let indent = (depth as f32 * font.size / 2.0).min(width * 0.25);
        Self {
            label: theme::single_line(ui, &label, font, MUTED, width - indent),
            counts,
            indent,
            height: typography.leading(),
        }
    }

    fn show(&self, ui: &Ui, rect: Rect) {
        let left = rect.left() + self.indent;
        let label_size = self.label.size();
        let span = (rect.right() - left - label_size.x - 8.0).clamp(0.0, 90.0);
        if span > 0.0 {
            let bar = Rect::from_min_size(pos2(left, rect.center().y - 1.5), vec2(span, 3.0));
            let position = |items: usize| left + span * (items as f32 / self.counts.total as f32);
            let done = position(self.counts.done);
            let active = position(self.counts.done + self.counts.active);
            ui.painter().rect_filled(bar, 0.0, BORDER);
            ui.painter().rect_filled(bar.with_max_x(done), 0.0, MUTED);
            ui.painter().rect_filled(
                bar.with_min_x(done).with_max_x(active),
                0.0,
                theme::accent(),
            );
        }
        let label_left = left + if span > 0.0 { span + 8.0 } else { 0.0 };
        ui.painter().galley(
            pos2(label_left, rect.center().y - label_size.y / 2.0),
            self.label.clone(),
            MUTED,
        );
    }
}

/// egui prefers breaking at a hyphen or the last punctuation mark, even
/// inside a filename or line range. For paths wider than a whole line,
/// wrap at directory boundaries first. Only the layout sees these breaks.
fn layout_prose(ui: &Ui, job: egui::text::LayoutJob, links: &[markdown::Link]) -> Arc<Galley> {
    let mut breaks = Vec::new();
    for link in links
        .iter()
        .filter(|link| link.forge == Some(crate::forge::Kind::File))
    {
        // A file and all its ranges share one monospaced section.
        let start = link.label.start + markdown::FORGE_ICON_SPACE.len();
        let Ok(index) = job
            .sections
            .binary_search_by_key(&start, |s| s.byte_range.start.0)
        else {
            continue;
        };
        let section = &job.sections[index];
        let path = &job.text[start..section.byte_range.end.0];
        let font = &section.format.font_id;
        let cell = ui.fonts_mut(|fonts| fonts.glyph_width(font, '/'));
        let width = job.wrap.max_width - section.format.background_margin.sum().x;
        let mut room = width - font.size * 1.5; // the file icon
        let mut offset = start;
        for part in path.split_inclusive('/') {
            let advance = part.len() as f32 * cell;
            if advance > room && offset > start {
                breaks.push(offset);
                room = width;
            }
            room -= advance;
            offset += part.len();
        }
    }
    if breaks.is_empty() {
        return ui.painter().layout_job(job);
    }
    let mut wrapped = job.clone();
    wrapped.text.clear();
    let mut last = 0;
    for &at in &breaks {
        wrapped.text.push_str(&job.text[last..at]);
        wrapped.text.push('\n');
        last = at;
    }
    wrapped.text.push_str(&job.text[last..]);
    let mut count = 0;
    for section in &mut wrapped.sections {
        section.byte_range.start.0 += count;
        while breaks
            .get(count)
            .is_some_and(|&at| at < section.byte_range.end.0)
        {
            count += 1;
        }
        section.byte_range.end.0 += count;
    }
    let mut galley = ui.painter().layout_job(wrapped);
    let layout = Arc::make_mut(&mut galley);
    // Restore soft wraps for selection, copying and link hit testing.
    let mut soft = breaks
        .into_iter()
        .enumerate()
        .map(|(i, at)| at + i)
        .peekable();
    let rows = layout.rows.iter_mut().filter(|row| row.ends_with_newline);
    for (row, (at, _)) in rows.zip(layout.job.text.match_indices('\n')) {
        row.ends_with_newline = soft.next_if_eq(&at).is_none();
    }
    layout.job = Arc::new(job);
    galley
}

impl Text {
    fn new(ui: &Ui, text: markdown::Text) -> Self {
        let galley = layout_prose(ui, text.job, &text.links);
        let icons = text
            .links
            .iter()
            .filter_map(|link| {
                let kind = link.forge?;
                Some((gap_rect(&galley, link.label.start)?, kind.icon()))
            })
            .collect();
        let checks = text
            .checks
            .iter()
            .filter_map(|check| Some((gap_rect(&galley, check.at)?, check.state)))
            .collect();
        Self {
            links: link_rects(&galley, text.links),
            references: Vec::new(),
            icons,
            checks,
            galley,
        }
    }

    fn show(&self, ui: &mut Ui, id: Id, top: Pos2) -> Option<super::Action> {
        let rect = Rect::from_min_size(top, self.galley.size());
        let response = ui.push_id(id, |ui| {
            ui.put(rect, Label::new(self.galley.clone()).selectable(true))
        });
        let rect = response.inner.rect;
        let anchor = pos2(
            self.galley
                .job
                .halign
                .align_size_within_range(0.0, rect.x_range())
                .min,
            rect.top(),
        );
        for (area, icon) in &self.icons {
            let area = area.translate(anchor.to_vec2());
            // A little room on the reference's side, and the icon a point
            // nearer the word before.
            let room = area.with_max_x(area.right() - 2.0);
            let size = (area.height() * 0.68).min(room.width());
            let center = room.center() - egui::vec2(1.0, 0.0);
            icon.paint(ui.painter(), center, size, theme::accent());
        }
        for (area, state) in &self.checks {
            let area = area.translate(anchor.to_vec2());
            if !ui.is_rect_visible(area) {
                continue;
            }
            let size = area.width().min(area.height() * 0.8);
            // Against the item's text: the space is wider after an indent.
            let center = pos2(area.right() - size / 2.0, area.center().y);
            checklist::paint(ui.painter(), center, size, *state);
        }
        let mut action = None;
        for (index, (area, target)) in self.references.iter().enumerate() {
            let area = area.translate(anchor.to_vec2());
            let who = match target {
                Inline::Mention(who) => who,
                Inline::Lease(link) => {
                    let response =
                        ui.interact(area, id.with(("lease", index, link)), egui::Sense::click());
                    action = link.interact(response).or(action);
                    continue;
                }
            };
            let response =
                ui.interact(area, id.with(("mention", index, who)), egui::Sense::click());
            crate::reference::hover(&response, |ui| {
                let people = crate::people::People::get(ui.ctx());
                crate::participant::glance(ui, who, people.names.get(who).map(String::as_str));
            });
        }
        for (index, (area, link)) in self.links.iter().enumerate() {
            let response = ui.interact(
                area.translate(anchor.to_vec2()),
                id.with(("link", index, &link.url)),
                egui::Sense::click(),
            );
            link_response(ui, response, link);
        }
        action
    }
}

impl CodePanel {
    fn height(&self, max_fence_height: f32) -> f32 {
        let text_height = self.galley.size().y;
        // Keep one line usable when the pane is too short to fit the header
        // and text within one third of its height.
        let first_line = self
            .galley
            .rows
            .first()
            .map_or(0.0, |row| row.rect().height());
        let chrome = HEADER + PADDING;
        (chrome + text_height).min(max_fence_height.max(chrome + first_line))
    }

    /// The shade of each row of a line a diff adds or removes, for the
    /// galley of a diff's preview: its first line is the file's name, and
    /// a line that wraps has several rows.
    fn bands(galley: &Galley, diff: &crate::patch::Diff) -> Vec<(egui::Rangef, egui::Color32)> {
        let lines = crate::patch::preview(&diff.files[0]);
        let mut line = 0_usize;
        let mut bands = Vec::new();
        for row in &galley.rows {
            let fill = line
                .checked_sub(1)
                .and_then(|index| lines.get(index))
                .and_then(|line| crate::patch::row_fill(line.kind));
            if let Some(fill) = fill {
                let top = row.pos.y;
                bands.push((egui::Rangef::new(top, top + row.rect().height()), fill));
            }
            line += usize::from(row.ends_with_newline);
        }
        bands
    }

    /// Paints the bands across the panel, inside its border, for a galley
    /// whose top is at `top`.
    fn show_bands(&self, painter: &egui::Painter, panel: Rect, top: f32) {
        for (rows, fill) in &self.bands {
            let band =
                Rect::from_x_y_ranges(panel.x_range().shrink(1.0), rows.min + top..=rows.max + top);
            painter.rect_filled(band, 0.0, *fill);
        }
    }

    fn show_text(&self, ui: &mut Ui, id: Id, panel: Rect) {
        let top = panel.min + vec2(PADDING, HEADER);
        let label = Label::new(self.galley.clone()).selectable(true);
        let chrome = HEADER + PADDING;
        if panel.height() >= chrome + self.galley.size().y {
            self.show_bands(ui.painter(), panel, top.y);
            ui.push_id(id, |ui| {
                ui.put(Rect::from_min_size(top, self.galley.size()), label);
            });
            return;
        }

        // Leave the right padding available to the floating scrollbar. The
        // viewport starts at the panel's left side, so that the bands of a
        // diff reach it; the text keeps its padding.
        let text_height = panel.height() - chrome;
        let rect = Rect::from_min_max(
            pos2(panel.left() + 1.0, top.y),
            pos2(panel.right() - 1.0, top.y + text_height),
        );
        if ui.is_rect_visible(rect) {
            let mut viewport = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
            viewport.set_clip_rect(rect.intersect(ui.clip_rect()));
            viewport.style_mut().spacing.scroll.dormant_handle_opacity = 0.35;
            ScrollArea::vertical()
                .max_height(text_height)
                .min_scrolled_height(0.0)
                .auto_shrink([false, false])
                .show(&mut viewport, |ui| {
                    let start = ui.cursor().top();
                    self.show_bands(ui.painter(), panel, start);
                    ui.put(
                        Rect::from_min_size(pos2(top.x, start), self.galley.size()),
                        label,
                    );
                });
        }
    }

    fn new(
        ui: &Ui,
        galley: Arc<Galley>,
        code: markdown::Code,
        width: f32,
        typography: &Typography,
    ) -> Self {
        let controls = if code.diff.is_some() { 2.0 } else { 1.0 };
        let font = egui::FontId::new(typography.label_size() + 1.0, theme::bold_family());
        let room = (width - 2.0 * PADDING - controls * CONTROL - 24.0).max(0.0);
        // A diff is titled by its changed lines, other code by its language.
        let title = match &code.diff {
            Some(diff) => {
                let mut job = crate::patch::summary(diff, font);
                job.wrap.max_width = room.max(1.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                ui.painter().layout_job(job)
            }
            None => theme::single_line(ui, &code.language, font, TEXT, room),
        };
        let bands = code
            .diff
            .as_ref()
            .map_or_else(Vec::new, |diff| Self::bands(&galley, diff));
        Self {
            galley,
            title,
            text: code.text,
            diff: code.diff,
            bands,
        }
    }

    fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        message: &str,
    ) -> Option<Arc<crate::patch::Diff>> {
        let patch = self.show_frame(ui, id, rect, message);
        self.show_text(ui, id, rect);
        patch
    }

    fn show_frame(
        &self,
        ui: &Ui,
        id: Id,
        rect: Rect,
        _message: &str,
    ) -> Option<Arc<crate::patch::Diff>> {
        ui.painter().rect(
            rect,
            10.0,
            SURFACE,
            Stroke::new(1.0, BORDER),
            StrokeKind::Inside,
        );
        let middle = rect.top() + 19.0;
        if self.title.size().x > 0.0 {
            let x = rect.left() + PADDING;
            let icon = if self.diff.is_some() {
                Icon::Diff
            } else {
                Icon::Formatting(FormatIcon::Code)
            };
            icon.paint(ui.painter(), pos2(x + 8.0, middle), 16.0, MUTED);
            let title = pos2(x + 24.0, middle - self.title.size().y / 2.0);
            ui.painter().galley(title, self.title.clone(), TEXT);
        }
        let copy = Rect::from_center_size(
            pos2(rect.right() - CONTROL * 0.5 - 6.0, middle),
            vec2(CONTROL, CONTROL),
        );
        if Icon::Copy
            .control(
                ui,
                copy,
                Control {
                    id: id.with("copy-code"),
                    label: "Copy code",
                    visible: true,
                    selected: false,
                },
            )
            .clicked()
        {
            ui.ctx().copy_text(self.text.clone());
        }
        let diff = self.diff.as_ref()?;
        let response = Icon::Expand.control(
            ui,
            copy.translate(vec2(-CONTROL, 0.0)),
            Control {
                id: id.with("open-patch"),
                label: "Open patch",
                visible: true,
                selected: false,
            },
        );
        #[cfg(test)]
        ui.ctx()
            .data_mut(|data| data.insert_temp(Id::unique(("patch-probe", _message)), response.id));
        response.clicked().then(|| Arc::clone(diff))
    }
}

fn link_response(ui: &Ui, response: egui::Response, link: &markdown::Link) {
    let url = literal(&link.url, false);
    let opens = link.opens();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, opens, &url));
    if opens {
        if let Some(target) = &link.preview {
            target.hover(&response, &link.url);
        } else if link.forge == Some(crate::forge::Kind::Commit)
            && let Some((_, hash)) = link.url.rsplit_once('/')
        {
            response.context_menu(|ui| {
                if Icon::Copy.menu_item(ui, "Copy commit hash").clicked() {
                    ui.ctx().copy_text(hash.to_owned());
                    ui.close();
                }
            });
        }
        if link.preview.is_none() {
            response.clone().on_hover_text(format!("Open {url}"));
        }
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
        }
    } else {
        response.on_hover_text(format!(
            "{url} is not opened: only http and https addresses are",
        ));
    }
}

/// The row and area of the character at byte `at` of the galley's text.
fn glyph_rect(galley: &Galley, at: usize) -> Option<(usize, Rect)> {
    let (number, offset, glyph) = glyph_at(galley, at)?;
    Some((number, glyph.logical_rect().translate(offset)))
}

/// The row of the character at byte `at`, that row's offset in the galley,
/// and the character's glyph.
fn glyph_at(galley: &Galley, at: usize) -> Option<(usize, egui::Vec2, &egui::epaint::text::Glyph)> {
    let mut index = galley.text().get(..at)?.chars().count();
    for (number, placed) in galley.rows.iter().enumerate() {
        let row = &placed.row;
        let count = row.glyphs.len() + usize::from(placed.ends_with_newline);
        if index >= count {
            index -= count;
            continue;
        }
        return Some((number, placed.pos.to_vec2(), row.glyphs.get(index)?));
    }
    None
}

/// The area of the icon space laid out at byte `at`, before a forge
/// reference or the text of a checklist item: from the end of the character
/// before it on its row to the first character after it. The layout puts letter spacing before each of its
/// characters, so the space starts where that character ends.
fn gap_rect(galley: &Galley, at: usize) -> Option<Rect> {
    let end = at + markdown::ICON_SPACE.len();
    let (row, first) = glyph_rect(galley, at)?;
    let before = galley.text()[..at]
        .chars()
        .next_back()
        .and_then(|previous| glyph_rect(galley, at - previous.len_utf8()));
    let left = match before {
        Some((previous_row, previous)) if previous_row == row => previous.right(),
        _ => first.left(),
    };
    let right = match glyph_rect(galley, end) {
        Some((label_row, label)) if label_row == row => label.left(),
        _ => glyph_rect(galley, end - 1)?.1.right(),
    };
    // Centred on the middle of the capitals, about 0.3 of the font's height
    // above the baseline, which the line spacing below the text does not
    // move.
    let (_, offset, glyph) = glyph_at(galley, at)?;
    let middle = offset.y + glyph.pos.y - glyph.font_height * 0.3;
    Some(Rect::from_x_y_ranges(
        left..=right.max(first.right()),
        middle - first.height() / 2.0..=middle + first.height() / 2.0,
    ))
}

/// The area of each link's label in `galley`, one rectangle per line the
/// label is on.
fn link_rects(
    galley: &Galley,
    links: Vec<crate::markdown::Link>,
) -> Vec<(Rect, crate::markdown::Link)> {
    links
        .into_iter()
        .flat_map(|link| {
            label_rects(galley, link.label.clone())
                .into_iter()
                .map(move |rect| (rect, link.clone()))
        })
        .collect()
}

fn label_rects(galley: &Galley, range: std::ops::Range<usize>) -> Vec<Rect> {
    use egui::text::CCursor;
    let mut areas = Vec::new();
    let text = galley.text();
    if let Some(label) = text.get(range.clone()) {
        let before = &text[..range.start];
        let first = before.chars().count();
        let mut line: Option<Rect> = None;
        for index in first..first + label.chars().count() {
            let from = galley.pos_from_cursor(CCursor {
                prefer_next_row: true,
                ..CCursor::new(index)
            });
            let to = galley.pos_from_cursor(CCursor::new(index + 1));
            // Hidden characters of a shortened hash take no space.
            if to.top() != from.top() || to.left() <= from.left() {
                continue;
            }
            let glyph = Rect::from_min_max(from.left_top(), to.left_bottom());
            match &mut line {
                Some(area) if area.top() == glyph.top() => *area = area.union(glyph),
                _ => {
                    if let Some(area) = line.replace(glyph) {
                        areas.push(area);
                    }
                }
            }
        }
        if let Some(area) = line {
            areas.push(area);
        }
    }
    areas
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, OutputCommand, PointerButton, RawInput, Shape};

    use super::*;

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
                        let layout = markdown::layout_message(
                            &ctx,
                            None,
                            None,
                            source,
                            width,
                            &typography,
                            &[],
                        );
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
        let layout =
            markdown::layout_message(ui.ctx(), None, None, CHECKLIST, width, &typography, &[]);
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
        let source = format!(
            "```diff\n--- a/one\n+++ b/one\n@@ -1,2 +1,3 @@\n-{long}\n+new\n+more\n keep\n```"
        );
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let layout =
                markdown::layout_message(&ctx, None, None, &source, 300.0, &typography, &[]);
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
                let layout = markdown::layout_message(
                    &ctx,
                    None,
                    Some(&forge),
                    source,
                    width,
                    &typography,
                    &[],
                );
                let mut parts = layout.parts;
                let (Some(markdown::Part::Text(part)), true) = (parts.pop(), parts.is_empty())
                else {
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
            output.platform_output.commands.iter().any(|command| {
                matches!(command, OutputCommand::CopyText(text) if text == code)
            })
        );
    }
}
