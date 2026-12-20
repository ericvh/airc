//! Layout and interaction for prose, code panels and tables in a message.

mod cache;
mod code;
mod geometry;
mod progress;
mod table;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use airc_api::api::Message;
use egui::{Galley, Id, Label, Pos2, Rect, Ui, pos2, vec2};

use crate::icons::{Icon, checklist};
use crate::theme::{self, MUTED, TEXT};
use crate::typography::Typography;
use crate::{identifiers, markdown, syntax};

use super::RowLayout;
use super::kind::{Kind, RowStyle};
use cache::{Parsed, Source};
use code::CodePanel;
use geometry::{gap_rect, label_rects, link_rects, link_response};
use progress::Progress;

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
