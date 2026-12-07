//! Bounded, cached highlighting. Grammar work never runs in a frame.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{SyncSender, sync_channel},
};
use std::time::{Duration, Instant};

use egui::{Color32, Context};
use syntect::{
    easy::HighlightLines,
    highlighting::{Color, StyleModifier, Theme, ThemeItem},
    parsing::SyntaxSet,
};

use crate::theme;

const MAX_BLOCK: usize = 16 * 1024;
const MAX_LINE: usize = 1024;
const MAX_LINES: usize = 200;
const MAX_SPANS: usize = 2048;
const BUDGET: Duration = Duration::from_millis(20);
const CACHE_ENTRIES: usize = 128;
const QUEUE: usize = 12;

type Key = (String, String);
type Cached = Option<Arc<[Span]>>;

pub(crate) struct Span {
    pub bytes: Range<usize>,
    pub color: Color32,
}

#[derive(Clone)]
pub(crate) struct Ticket(Arc<OnceLock<Cached>>);

impl Ticket {
    pub(crate) fn result(&self) -> Option<&Cached> {
        self.0.get()
    }
}

#[derive(Default)]
pub(crate) struct Plan {
    pub(crate) tickets: Vec<Option<Ticket>>,
    pub(crate) pending: Vec<Ticket>,
}

impl Plan {
    pub(crate) fn changed(&self) -> bool {
        self.pending.iter().any(|ticket| ticket.result().is_some())
    }
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Arc<Key>, Ticket>,
    order: VecDeque<Arc<Key>>,
}

type Job = (Arc<Key>, Context, Ticket);

struct Worker {
    queue: SyncSender<Job>,
    cache: Arc<Mutex<Cache>>,
}

static WORKER: OnceLock<Option<Worker>> = OnceLock::new();

pub(crate) fn request(ctx: &Context, language: &str, text: &str) -> Option<Ticket> {
    if language.is_empty() || language.len() > 32 || !fits(text) {
        return None;
    }
    let worker = WORKER.get_or_init(Worker::start).as_ref()?;
    let key = Arc::new((language.to_ascii_lowercase(), text.to_owned()));
    let mut cache = worker.cache.lock().expect("syntax cache");
    if let Some(ticket) = cache.entries.get(&key) {
        return Some(ticket.clone());
    }
    let ticket = Ticket(Arc::new(OnceLock::new()));
    worker
        .queue
        .try_send((Arc::clone(&key), ctx.clone(), ticket.clone()))
        .ok()?;
    cache.entries.insert(key, ticket.clone());
    Some(ticket)
}

impl Worker {
    fn start() -> Option<Self> {
        let cache = Arc::new(Mutex::new(Cache::default()));
        let shared = Arc::clone(&cache);
        let (queue, jobs) = sync_channel::<Job>(QUEUE);
        std::thread::Builder::new()
            .name("airc-syntax".into())
            .spawn(move || {
                let syntaxes = SyntaxSet::load_defaults_newlines();
                let palette = palette();
                for (key, ctx, ticket) in jobs {
                    let result = colorize(&syntaxes, &palette, &key.0, &key.1).map(Arc::from);
                    let mut cache = shared.lock().expect("syntax cache");
                    if cache.order.len() == CACHE_ENTRIES
                        && let Some(old) = cache.order.pop_front()
                    {
                        cache.entries.remove(&old);
                    }
                    cache.order.push_back(key);
                    drop(cache);
                    let _ = ticket.0.set(result);
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { queue, cache })
    }
}

fn fits(text: &str) -> bool {
    if text.is_empty() || text.len() > MAX_BLOCK {
        return false;
    }
    text.lines()
        .enumerate()
        .all(|(index, line)| index < MAX_LINES && line.len() <= MAX_LINE)
}

fn colorize(syntaxes: &SyntaxSet, theme: &Theme, language: &str, text: &str) -> Option<Vec<Span>> {
    let token = match language {
        "sh" | "zsh" | "bash" | "shell" => "bash",
        "ts" | "typescript" => "TypeScript",
        "js" | "javascript" => "JavaScript",
        "yml" => "yaml",
        "c++" => "cpp",
        other => other,
    };
    let syntax = syntaxes.find_syntax_by_token(token)?;
    let mut highlighter = HighlightLines::new(syntax, theme);
    let started = Instant::now();
    let mut offset = 0;
    let mut spans = Vec::new();
    for line in text.split_inclusive('\n') {
        let colors = highlighter.highlight_line(line, syntaxes).ok()?;
        if started.elapsed() >= BUDGET || spans.len() + colors.len() > MAX_SPANS {
            return None;
        }
        for (style, piece) in colors {
            let end = offset + piece.len();
            let color = style.foreground;
            let color = Color32::from_rgb(color.r, color.g, color.b);
            if let Some(previous) = spans
                .last_mut()
                .filter(|span: &&mut Span| span.color == color)
            {
                previous.bytes.end = end;
            } else {
                spans.push(Span {
                    bytes: offset..end,
                    color,
                });
            }
            offset = end;
        }
    }
    (offset == text.len()).then_some(spans)
}

fn palette() -> Theme {
    fn rgb(color: Color32) -> Color {
        Color {
            r: color.r(),
            g: color.g(),
            b: color.b(),
            a: 255,
        }
    }
    let mut palette = Theme::default();
    palette.settings.foreground = Some(rgb(theme::TEXT));
    palette.scopes = theme::SYNTAX
        .iter()
        .map(|(scope, color)| ThemeItem {
            scope: scope.parse().expect("static syntax scope"),
            style: StyleModifier {
                foreground: Some(rgb(*color)),
                ..StyleModifier::default()
            },
        })
        .collect();
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_colors_safe_text_and_has_bounded_fallbacks() {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let palette = palette();
        let text = "let count = 42; // note\n";
        // Warm the bundled Rust grammar before asserting on its steady path.
        let _ = colorize(&syntaxes, &palette, "rs", text);
        let spans = colorize(&syntaxes, &palette, "rs", text).unwrap();
        assert_eq!(
            spans
                .iter()
                .map(|span| &text[span.bytes.clone()])
                .collect::<String>(),
            text,
        );
        assert!(spans.iter().any(|span| span.color != theme::TEXT));
        assert!(!fits(&"x".repeat(MAX_LINE + 1)));
        assert!(colorize(&syntaxes, &palette, "not-a-language", text).is_none());
    }
}
