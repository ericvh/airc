//! Local, opt-in hyperlink rules for GitHub and GitLab conversations.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use egui::{Context, Id};
use serde::Deserialize;
use url::Url;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Provider {
    Github,
    Gitlab,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    streams: Vec<StreamRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamRule {
    channel: String,
    sub: Option<String>,
    provider: Provider,
    base_url: String,
    repository: Option<String>,
}

#[derive(Default)]
pub(crate) struct Links {
    channels: HashMap<String, Arc<Forge>>,
    subchannels: HashMap<(String, String), Arc<Forge>>,
}

pub(crate) struct Forge {
    provider: Provider,
    base: Url,
    repository: Option<String>,
}

impl Links {
    const NAME: &'static str = "forge-links.json";

    pub(crate) fn install(ctx: &Context, dir: &Path) -> Result<(), String> {
        Self::clear(ctx);
        let path = dir.join(Self::NAME);
        let file = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("Could not read {}: {error}", Self::NAME)),
        };
        let rules = Self::parse(&file).map_err(|error| format!("{}: {error}", Self::NAME))?;
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(rules)));
        Ok(())
    }

    pub(crate) fn get(ctx: &Context, channel: &str, sub: Option<&str>) -> Option<Arc<Forge>> {
        let links = ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))?;
        sub.and_then(|sub| links.subchannels.get(&(channel.to_owned(), sub.to_owned())))
            .or_else(|| links.channels.get(channel))
            .cloned()
    }

    pub(crate) fn clear(ctx: &Context) {
        ctx.data_mut(|data| data.remove::<Arc<Self>>(Self::id()));
    }

    fn id() -> Id {
        Id::unique(Self::NAME)
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let file: File = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if file.version != 1 {
            return Err(format!("Unsupported forge links version {}", file.version));
        }
        let mut links = Self::default();
        for rule in file.streams {
            use airc_daemon::text;
            let channel = text::parse_channel(&rule.channel).ok_or("Invalid channel token")?;
            let sub = match rule.sub {
                Some(token) => {
                    let sub = text::parse_message(&token).ok_or("Invalid sub-channel token")?;
                    if sub.0.suite != channel.suite() {
                        return Err("The channel and sub-channel suites must match".into());
                    }
                    Some(text::message(&sub))
                }
                None => None,
            };
            let channel = text::channel(&channel);
            if rule
                .repository
                .as_ref()
                .is_some_and(|repo| !valid_repo(repo, rule.provider))
            {
                return Err("Invalid repository".into());
            }
            let base = Url::parse(&rule.base_url).map_err(|_| "Invalid forge URL")?;
            if !matches!(base.scheme(), "https" | "http")
                || !base.username().is_empty()
                || base.password().is_some()
                || base.host().is_none()
                || base.query().is_some()
                || base.fragment().is_some()
            {
                return Err("A forge URL must be an HTTP or HTTPS base address".into());
            }
            let forge = Arc::new(Forge {
                provider: rule.provider,
                base,
                repository: rule.repository,
            });
            let replaced = if let Some(sub) = sub {
                links.subchannels.insert((channel, sub), forge)
            } else {
                links.channels.insert(channel, forge)
            };
            if replaced.is_some() {
                return Err("A conversation has more than one forge rule".into());
            }
        }
        Ok(links)
    }
}

impl Forge {
    pub(crate) fn first(&self, text: &str) -> Option<(Range<usize>, String)> {
        // Keep possible repository separators and markers in one token.
        // Other punctuation, Unicode whitespace, and direction controls break it.
        let token = |ch: char| {
            ch.is_ascii_alphanumeric()
                || matches!(ch, '/' | '-' | '_' | '.' | '#' | '!' | '@' | ':')
        };
        let mut start = 0;
        for (end, ch) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            if token(ch) {
                continue;
            }
            let word = text[start..end].trim_end_matches(['.', ':', '!']);
            let separate = text[..start]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_alphanumeric());
            let whole = !ch.is_alphanumeric();
            if separate
                && whole
                && let Some(url) = self.destination(word)
            {
                return Some((start..start + word.len(), url));
            }
            start = end + ch.len_utf8();
        }
        None
    }

    fn destination(&self, word: &str) -> Option<String> {
        if word.len() < 3 || word.len() > 256 || word.contains(':') {
            return None;
        }
        let (repo, value, marker) = match word.split_once(['#', '!', '@']) {
            Some((repo, value)) => (repo, value, word.as_bytes()[repo.len()]),
            None => {
                if word.len() < 40 && !word.bytes().any(|byte| byte.is_ascii_alphabetic()) {
                    return None;
                }
                (self.repository.as_deref()?, word, b'@')
            }
        };
        if !valid_repo(repo, self.provider) {
            return None;
        }
        let section = match marker {
            b'#' | b'!'
                if value.len() <= 18
                    && value.bytes().all(|byte| byte.is_ascii_digit())
                    && value.parse::<u64>().is_ok_and(|number| number > 0) =>
            {
                match (self.provider, marker) {
                    (_, b'#') => "issues",
                    (Provider::Github, _) => "pull",
                    (Provider::Gitlab, _) => "merge_requests",
                }
            }
            b'@' if (7..=40).contains(&value.len())
                && value.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                "commit"
            }
            _ => return None,
        };
        let mut url = self.base.clone();
        let mut path = url.path_segments_mut().ok()?;
        path.pop_if_empty().extend(repo.split('/'));
        if matches!(self.provider, Provider::Gitlab) {
            path.push("-");
        }
        path.push(section).push(value);
        drop(path);
        Some(url.into())
    }
}

fn valid_repo(name: &str, provider: Provider) -> bool {
    let mut count = 0;
    for part in name.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || !part
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.'))
        {
            return false;
        }
        count += 1;
    }
    count >= 2 && (matches!(provider, Provider::Gitlab) || count == 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forge_links_use_only_configured_origin_and_literal_repository_parts() {
        let gitlab = Forge {
            provider: Provider::Gitlab,
            base: Url::parse("https://forge.example/root/").unwrap(),
            repository: Some("team/nested/work".into()),
        };
        let text = "See (team/nested/work!45), then a12b34c.";
        let (range, url) = gitlab.first(text).unwrap();
        assert_eq!(&text[range], "team/nested/work!45");
        assert_eq!(
            url,
            "https://forge.example/root/team/nested/work/-/merge_requests/45"
        );
        assert_eq!(
            gitlab.first("a12b34c.").unwrap().1,
            "https://forge.example/root/team/nested/work/-/commit/a12b34c"
        );
        assert!(
            gitlab
                .first("https://elsewhere.example/team/work#9")
                .is_none()
        );
        assert!(gitlab.first("../team/work#9").is_none());
        assert!(gitlab.first("team/work#7ab").is_none());
        assert!(
            gitlab
                .first("GitHub team/work · workflow 123456789")
                .is_none()
        );
    }
}
