//! CommonMark presentation. HTML is inert, a link opens only when the reader
//! clicks it, and images are handled only as signed attachments.

use egui::{Align, text::LayoutJob};
use pulldown_cmark::Options;

use crate::syntax;
use crate::typography::Typography;

mod checklist;
mod plain;
mod render;
#[cfg(test)]
mod tests;

pub(crate) use checklist::CheckState;
use checklist::active_mark;
pub(crate) use plain::plain_text;
use render::render;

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
