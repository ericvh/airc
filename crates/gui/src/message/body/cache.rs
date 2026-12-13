//! Bodies parsed before, kept with what they were laid out from.

use std::collections::HashMap;
use std::sync::Arc;

use egui::Id;

use crate::markdown;
use crate::typography::Typography;

/// What the parts of a message body depend on, other than the width.
pub(super) struct Source<'a> {
    pub(super) text: &'a str,
    pub(super) markdown: bool,
    pub(super) event: bool,
    pub(super) addressed: &'a [String],
    pub(super) forge: Option<&'a Arc<crate::forge::Forge>>,
    pub(super) typography: &'a Typography,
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
pub(super) struct Parsed {
    bodies: HashMap<u64, ParsedBody>,
    bytes: usize,
}

impl Parsed {
    /// Bytes of body text kept before the cache starts again.
    const LIMIT: usize = 4 << 20;

    pub(super) fn id() -> Id {
        Id::unique("message-bodies")
    }

    pub(super) fn get(&self, source: &Source<'_>) -> Option<Arc<Vec<markdown::Part>>> {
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

    pub(super) fn insert(&mut self, source: &Source<'_>, parts: Arc<Vec<markdown::Part>>) {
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
