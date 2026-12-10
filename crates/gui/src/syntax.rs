//! Bounded, cached highlighting. Grammar work never runs in a frame.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
};
use std::time::{Duration, Instant};

use egui::{Color32, Context};
use hashlink::LinkedHashMap;
use syntect::{
    easy::HighlightLines,
    highlighting::{Color, StyleModifier, Theme, ThemeItem},
    parsing::{ParseState, SyntaxReference, SyntaxSet},
};

use crate::theme;

const MAX_BLOCK: usize = 16 * 1024;
const MAX_LINE: usize = 1024;
const MAX_LINES: usize = 200;
const MAX_SPANS: usize = 2048;
const BUDGET: Duration = Duration::from_millis(20);
// Syntect compiles the bundled grammar's regexes on first use.
const FIRST_USE_BUDGET: Duration = Duration::from_millis(300);
const CACHE_ENTRIES: usize = 128;
const QUEUE: usize = 12;
const WARMUP_IDLE: Duration = Duration::from_millis(25);
// Limit eager rule compilation to keep startup memory bounded.
const STARTUP_RULES: &[&str] = &["Rust", "Python", "JavaScript", "JSON"];
const WARMUP_LINE: &str = "sample = \"text\"; // comment\n";

/// Language token, code text, and the palette generation the colours
/// belong to.
type Key = (String, String, u64);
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

/// Tickets by key, least recently requested first. Past `CACHE_ENTRIES`,
/// the least recently requested finished ticket leaves; pending tickets stay.
type Cache = LinkedHashMap<Arc<Key>, Ticket>;

type Job = (Arc<Key>, Context, Ticket);

struct Worker {
    queue: SyncSender<Job>,
    cache: Arc<Mutex<Cache>>,
}

static WORKER: OnceLock<Option<Worker>> = OnceLock::new();

/// Starts warming bundled grammars without waiting for the worker.
pub(crate) fn prewarm() {
    WORKER.get_or_init(Worker::start);
}

pub(crate) fn request(ctx: &Context, language: &str, text: &str) -> Option<Ticket> {
    WORKER
        .get_or_init(Worker::start)
        .as_ref()?
        .request(ctx, language, text)
}

impl Worker {
    fn request(&self, ctx: &Context, language: &str, text: &str) -> Option<Ticket> {
        if language.is_empty() || language.len() > 32 || !fits(text) {
            return None;
        }
        let key = Arc::new((
            language_token(language),
            text.to_owned(),
            theme::generation(),
        ));
        let mut cache = self.cache.lock().expect("syntax cache");
        if let Some(ticket) = cache.to_back(&key) {
            return Some(ticket.clone());
        }
        let ticket = Ticket(Arc::new(OnceLock::new()));
        self.queue
            .try_send((Arc::clone(&key), ctx.clone(), ticket.clone()))
            .ok()?;
        cache.insert(key, ticket.clone());
        Some(ticket)
    }

    fn start() -> Option<Self> {
        Self::start_with_first_use_budget(FIRST_USE_BUDGET)
    }

    fn start_with_first_use_budget(first_use_budget: Duration) -> Option<Self> {
        let cache = Arc::new(Mutex::new(Cache::default()));
        let shared = Arc::clone(&cache);
        let (queue, jobs) = sync_channel::<Job>(QUEUE);
        std::thread::Builder::new()
            .name("airc-syntax".into())
            .spawn(move || work(jobs, &shared, first_use_budget))
            .ok()?;
        Some(Self { queue, cache })
    }
}

fn work(jobs: Receiver<Job>, cache: &Mutex<Cache>, first_use_budget: Duration) {
    let syntaxes = SyntaxSet::load_defaults_newlines();
    let mut palette = palette();
    let mut generation = theme::generation();
    let common = STARTUP_RULES
        .iter()
        .filter_map(|name| syntaxes.find_syntax_by_name(name))
        .map(|syntax| (syntax, true));
    let remaining = syntaxes
        .syntaxes()
        .iter()
        .filter(|syntax| !syntax.hidden && !STARTUP_RULES.contains(&syntax.name.as_str()))
        .map(|syntax| (syntax, false));
    let mut warmup = common.chain(remaining).peekable();
    let mut requested = HashSet::new();
    loop {
        let (key, ctx, ticket) = if warmup.peek().is_some() {
            match jobs.recv_timeout(WARMUP_IDLE) {
                Ok(job) => job,
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    let (syntax, prime_rules) = warmup.next().expect("remaining grammar");
                    if !requested.contains(syntax.name.as_str()) {
                        // The shared syntax keeps the loaded contexts and rules.
                        let mut parser = ParseState::new(syntax);
                        if prime_rules {
                            let _ = parser.parse_line(WARMUP_LINE, &syntaxes);
                        }
                    }
                    continue;
                }
            }
        } else {
            let Ok(job) = jobs.recv() else {
                return;
            };
            job
        };
        // The accent may have changed since the palette was built.
        if key.2 != generation {
            palette = self::palette();
            generation = key.2;
        }
        let result = syntaxes
            .find_syntax_by_token(&key.0)
            .and_then(|syntax| {
                let budget = if requested.insert(syntax.name.as_str()) {
                    first_use_budget
                } else {
                    BUDGET
                };
                colorize(&syntaxes, &palette, syntax, &key.1, budget)
            })
            .map(Arc::from);
        let _ = ticket.0.set(result);
        evict(&mut cache.lock().expect("syntax cache"));
        ctx.request_repaint();
    }
}

fn evict(cache: &mut Cache) {
    while cache.len() > CACHE_ENTRIES {
        let Some(oldest) = cache
            .iter()
            .find(|(_, ticket)| ticket.result().is_some())
            .map(|(key, _)| Arc::clone(key))
        else {
            return;
        };
        cache.remove(&oldest);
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

fn language_token(language: &str) -> String {
    let token = language.to_ascii_lowercase();
    match token.as_str() {
        "rs" => "rust",
        "py" => "python",
        "sh" | "zsh" | "bash" | "shell" => "bash",
        "ts" => "typescript",
        "js" => "javascript",
        "yml" => "yaml",
        "c++" => "cpp",
        _ => return token,
    }
    .to_owned()
}

/// The name a code block's language is shown by: a known language or alias
/// by its common name, an empty one as `Code`, any other as written.
pub(crate) fn language_name(language: &str) -> &str {
    match language_token(language).as_str() {
        "" => "Code",
        "rust" => "Rust",
        "python" => "Python",
        "javascript" => "JavaScript",
        "typescript" => "TypeScript",
        "bash" => "Shell",
        "html" => "HTML",
        "css" => "CSS",
        "json" => "JSON",
        "yaml" => "YAML",
        "toml" => "TOML",
        "diff" | "patch" => "Diff",
        _ => language,
    }
}

fn colorize(
    syntaxes: &SyntaxSet,
    theme: &Theme,
    syntax: &SyntaxReference,
    text: &str,
    budget: Duration,
) -> Option<Vec<Span>> {
    let mut highlighter = HighlightLines::new(syntax, theme);
    let started = Instant::now();
    let mut offset = 0;
    let mut spans = Vec::new();
    for line in text.split_inclusive('\n') {
        let colors = highlighter.highlight_line(line, syntaxes).ok()?;
        if started.elapsed() >= budget || spans.len() + colors.len() > MAX_SPANS {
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
    palette.scopes = theme::syntax()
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
    fn languages_and_their_aliases_share_a_name() {
        assert_eq!(language_name("rs"), "Rust");
        assert_eq!(language_name("ZSH"), "Shell");
        assert_eq!(language_name("yml"), "YAML");
        assert_eq!(language_name("patch"), "Diff");
        assert_eq!(language_name(""), "Code");
        assert_eq!(language_name("C++"), "C++");
    }

    #[test]
    fn the_worker_colors_first_blocks_and_reuses_results_across_aliases() {
        // Cache behavior is independent of how fast the test host compiles a grammar.
        let worker = Worker::start_with_first_use_budget(Duration::from_secs(4)).unwrap();
        let ctx = Context::default();
        for (language, alias, text) in [
            (
                "rust",
                "RS",
                "fn greet(name: &str) {\n    // Build a greeting.\n    println!(\"Hello, {name}!\");\n}\n",
            ),
            (
                "python",
                "py",
                "def greet(name):\n    print(f\"Hello, {name}!\")\n",
            ),
            (
                "javascript",
                "js",
                "const greet = name => `Hello, ${name}!`;\n",
            ),
        ] {
            let ticket = worker.request(&ctx, language, text).unwrap();
            let repeat = worker.request(&ctx, alias, text).unwrap();
            assert!(Arc::ptr_eq(&ticket.0, &repeat.0), "{language}");
            let started = Instant::now();
            while ticket.result().is_none() {
                assert!(started.elapsed() < Duration::from_secs(5), "{language}");
                std::thread::sleep(Duration::from_millis(5));
            }
            let spans = ticket.result().unwrap().as_ref().expect(language);
            assert_eq!(
                spans
                    .iter()
                    .map(|span| &text[span.bytes.clone()])
                    .collect::<String>(),
                text,
            );
            assert!(
                spans.iter().any(|span| span.color != theme::TEXT),
                "{language}"
            );
            let cached = worker.request(&ctx, language, text).unwrap();
            assert!(Arc::ptr_eq(
                spans,
                cached.result().unwrap().as_ref().unwrap()
            ));
            let different = worker.request(&ctx, language, "new contents\n").unwrap();
            assert!(!Arc::ptr_eq(&ticket.0, &different.0));
        }
    }

    #[test]
    fn the_least_recently_requested_finished_ticket_leaves_first() {
        let ticket = |finished: bool| {
            let ticket = Ticket(Arc::new(OnceLock::new()));
            if finished {
                let _ = ticket.0.set(None);
            }
            ticket
        };
        let key = |index: usize| ("rust".to_owned(), index.to_string(), 0);
        let pending = ("rust".to_owned(), "pending".to_owned(), 0);
        let mut cache = Cache::default();
        cache.insert(Arc::new(pending.clone()), ticket(false));
        for index in 0..CACHE_ENTRIES {
            cache.insert(Arc::new(key(index)), ticket(true));
        }
        cache.to_back(&key(0));
        evict(&mut cache);
        assert_eq!(cache.len(), CACHE_ENTRIES);
        assert!(cache.contains_key(&pending));
        assert!(cache.contains_key(&key(0)));
        assert!(!cache.contains_key(&key(1)));
    }

    #[test]
    fn large_blocks_long_lines_and_unknown_grammars_fall_back() {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        assert!(!fits(&"x".repeat(MAX_LINE + 1)));
        assert!(!fits(&"         \n".repeat(MAX_LINES + 1)));
        assert!(!fits(&format!("{}\n", "x".repeat(MAX_LINE)).repeat(20)));
        assert!(
            syntaxes
                .find_syntax_by_token(&language_token("not-a-language"))
                .is_none()
        );
    }
}
