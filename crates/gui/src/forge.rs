//! Links to GitHub and GitLab references, from the forge settings that
//! channel administrators publish in the channel.

pub(crate) mod preview;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use airc_api::api::{self, ForgeProvider as Provider};
use egui::{Context, Id};
use url::Url;

use crate::icons::{FormatIcon, Icon};

/// What a forge reference names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// An issue: `owner/name#12`.
    Issue,
    /// A pull or merge request: `owner/name!3`.
    ChangeRequest,
    /// A commit: `owner/name@a1b2c3d`, or a bare hash with a default
    /// repository.
    Commit,
    /// A repository file at a line or range of lines: `src/main.rs:12-18`.
    File,
}

impl Kind {
    /// The icon drawn before the reference.
    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::Issue => Icon::Issue,
            Self::ChangeRequest => Icon::ChangeRequest,
            Self::Commit => Icon::Commit,
            Self::File => Icon::Formatting(FormatIcon::Code),
        }
    }
}

/// A reference found in text: where it is, where it leads, and what it is.
pub(crate) struct Reference {
    pub range: Range<usize>,
    pub url: String,
    pub kind: Kind,
    /// Additional comma-separated line ranges, by byte offset in the label.
    pub lines: Vec<(usize, String)>,
}

/// The forge of each conversation this client knows the settings of.
#[derive(Default, PartialEq, Debug)]
pub(crate) struct Links {
    channels: HashMap<String, Arc<Forge>>,
    subchannels: HashMap<(String, String), Arc<Forge>>,
}

#[derive(PartialEq, Debug)]
pub(crate) struct Forge {
    provider: Provider,
    base: Url,
    repository: Option<String>,
}

impl Links {
    /// The rules for every listed channel, and for the sub-channels of the
    /// open group. A sub-channel without a forge of its own takes its
    /// nearest ancestor's. Settings this client cannot use are skipped.
    pub(crate) fn new(
        channels: &[api::Channel],
        group: Option<(&str, &[api::Subchannel])>,
    ) -> Self {
        let mut links = Self::default();
        for channel in channels {
            if let Some(forge) = channel.forge.as_ref().and_then(Forge::new) {
                links
                    .channels
                    .insert(channel.channel.clone(), Arc::new(forge));
            }
        }
        let Some((channel, subs)) = group else {
            return links;
        };
        let by_id: HashMap<&str, &api::Subchannel> =
            subs.iter().map(|sub| (sub.id.as_str(), sub)).collect();
        for sub in subs {
            // Bounded: a cycle in what a peer published ends the walk.
            let mut at = Some(sub);
            for _ in 0..=subs.len() {
                let Some(current) = at else { break };
                if let Some(forge) = current.forge.as_ref().and_then(Forge::new) {
                    links
                        .subchannels
                        .insert((channel.to_owned(), sub.id.clone()), Arc::new(forge));
                    break;
                }
                at = current
                    .parent
                    .as_deref()
                    .and_then(|parent| by_id.get(parent).copied());
            }
        }
        links
    }

    /// Makes these the rules messages are laid out with. Returns whether
    /// they differ from the rules before.
    pub(crate) fn store(self, ctx: &Context) -> bool {
        let current = ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()));
        if current.as_deref().unwrap_or(&Self::default()) == &self {
            return false;
        }
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(self)));
        true
    }

    pub(crate) fn get(ctx: &Context, channel: &str, sub: Option<&str>) -> Option<Arc<Forge>> {
        let links = ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))?;
        sub.and_then(|sub| links.subchannels.get(&(channel.to_owned(), sub.to_owned())))
            .or_else(|| links.channels.get(channel))
            .cloned()
    }

    fn id() -> Id {
        Id::unique("forge-links")
    }
}

impl Forge {
    pub(crate) fn new(setting: &api::Forge) -> Option<Self> {
        if setting
            .repository
            .as_ref()
            .is_some_and(|repo| !valid_repo(repo, setting.provider))
        {
            return None;
        }
        let base = Url::parse(&setting.base_url).ok()?;
        if !matches!(base.scheme(), "https" | "http")
            || !base.username().is_empty()
            || base.password().is_some()
            || base.host().is_none()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return None;
        }
        Some(Self {
            provider: setting.provider,
            base,
            repository: setting.repository.clone(),
        })
    }

    /// The first reference in `text`.
    pub(crate) fn first(&self, text: &str) -> Option<Reference> {
        // Keep possible repository separators and markers in one token.
        // An en dash is punctuation except in a file's line list. Keep the
        // original bytes so each link still points at its displayed range.
        let token = |ch: char, in_lines: bool| {
            ch.is_ascii_alphanumeric()
                || matches!(ch, '/' | '-' | '_' | '.' | '#' | '!' | '@' | ':')
                || (in_lines && ch == '–')
        };
        let mut start = 0;
        let mut in_lines = false;
        for (end, ch) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            if token(ch, in_lines) {
                in_lines |= ch == ':';
                continue;
            }
            in_lines = false;
            let word = text[start..end].trim_end_matches(['.', ':', '!']);
            let separate = text[..start]
                .chars()
                .next_back()
                .is_none_or(|before| !before.is_alphanumeric());
            let whole = !ch.is_alphanumeric();
            if separate
                && whole
                && let Some((url, kind)) = self.destination(word)
            {
                let mut length = word.len();
                let mut lines = Vec::new();
                if kind == Kind::File
                    && let Some((file, _)) = word.split_once(':')
                {
                    while let Some(rest) = text[start + length..].strip_prefix(',') {
                        let end = rest.find(|ch| !token(ch, true)).unwrap_or(rest.len());
                        let range = rest[..end].trim_end_matches(['.', ':', '!']);
                        if rest[end..].starts_with(char::is_alphanumeric)
                            || length + 1 + range.len() > 256
                        {
                            break;
                        }
                        let Some(next) = self.file_url(file, range) else {
                            break;
                        };
                        lines.push((length + 1, next.into()));
                        length += 1 + range.len();
                    }
                }
                return Some(Reference {
                    range: start..start + length,
                    url,
                    kind,
                    lines,
                });
            }
            start = end + ch.len_utf8();
        }
        None
    }

    /// Resolve one complete reference without stripping punctuation.
    fn destination(&self, word: &str) -> Option<(String, Kind)> {
        if !(3..=256).contains(&word.len()) {
            return None;
        }
        if let Some((file, lines)) = word.split_once(':') {
            return Some((self.file_url(file, lines)?.into(), Kind::File));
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
        let (section, kind) = match marker {
            b'#' | b'!'
                if value.len() <= 18
                    && value.bytes().all(|byte| byte.is_ascii_digit())
                    && value.parse::<u64>().is_ok_and(|number| number > 0) =>
            {
                match (self.provider, marker) {
                    (_, b'#') => ("issues", Kind::Issue),
                    (Provider::Github, _) => ("pull", Kind::ChangeRequest),
                    (Provider::Gitlab, _) => ("merge_requests", Kind::ChangeRequest),
                }
            }
            b'@' if (7..=40).contains(&value.len())
                && value.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                ("commit", Kind::Commit)
            }
            _ => return None,
        };
        let mut url = self.repository_url(repo, section)?;
        url.path_segments_mut().ok()?.push(value);
        Some((url.into(), kind))
    }

    fn repository_url(&self, repo: &str, section: &str) -> Option<Url> {
        let mut url = self.base.clone();
        let mut path = url.path_segments_mut().ok()?;
        path.pop_if_empty().extend(repo.split('/'));
        if matches!(self.provider, Provider::Gitlab) {
            path.push("-");
        }
        path.push(section);
        drop(path);
        Some(url)
    }

    fn file_url(&self, file: &str, lines: &str) -> Option<Url> {
        let repo = self.repository.as_deref()?;
        // A directory or file extension distinguishes a location from a time or ID.
        let has_extension = file
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.bytes().any(|ch| ch.is_ascii_alphabetic()));
        if !(file.contains('/') || has_extension) || !file.split('/').all(valid_part) {
            return None;
        }
        let line = |s: &str| {
            s.parse::<u32>()
                .ok()
                .filter(|&n| n > 0 && !s.starts_with('+'))
        };
        let (start, end) = lines.split_once(['-', '–']).unwrap_or((lines, lines));
        let (start, end) = (line(start)?, line(end)?);
        if start > end {
            return None;
        }
        let fragment = match self.provider {
            _ if start == end => format!("L{start}"),
            Provider::Github => format!("L{start}-L{end}"),
            Provider::Gitlab => format!("L{start}-{end}"),
        };
        let mut url = self.repository_url(repo, "blob")?;
        url.path_segments_mut()
            .ok()?
            .push("HEAD")
            .extend(file.split('/'));
        if self.provider == Provider::Github && file.ends_with(".md") {
            url.set_query(Some("plain=1"));
        }
        url.set_fragment(Some(&fragment));
        Some(url)
    }
}

fn valid_part(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
        && part
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.'))
}

fn valid_repo(name: &str, provider: Provider) -> bool {
    let mut count = 0;
    for part in name.split('/') {
        if !valid_part(part) {
            return false;
        }
        count += 1;
    }
    count >= 2 && (matches!(provider, Provider::Gitlab) || count == 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(provider: Provider, base_url: &str, repository: Option<&str>) -> api::Forge {
        api::Forge {
            provider,
            base_url: base_url.to_owned(),
            repository: repository.map(str::to_owned),
        }
    }

    #[test]
    fn forge_links_use_only_configured_origin_and_literal_repository_parts() {
        let gitlab = Forge::new(&setting(
            Provider::Gitlab,
            "https://forge.example/root/",
            Some("team/nested/work"),
        ))
        .unwrap();
        let text = "See (team/nested/work!45), then a12b34c.";
        let reference = gitlab.first(text).unwrap();
        assert_eq!(&text[reference.range], "team/nested/work!45");
        assert_eq!(reference.kind, Kind::ChangeRequest);
        assert_eq!(
            reference.url,
            "https://forge.example/root/team/nested/work/-/merge_requests/45"
        );
        let commit = gitlab.first("a12b34c.").unwrap();
        assert_eq!(commit.kind, Kind::Commit);
        assert_eq!(
            commit.url,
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

    #[test]
    fn file_locations_use_the_configured_repository_and_provider_line_anchors() {
        let gitlab = Forge::new(&setting(
            Provider::Gitlab,
            "https://forge.example/root/",
            Some("team/nested/work"),
        ))
        .unwrap();
        let text = "See (src/my_file.rs:10-24).";
        let reference = gitlab.first(text).unwrap();
        assert_eq!(&text[reference.range], "src/my_file.rs:10-24");
        assert_eq!(reference.kind, Kind::File);
        assert_eq!(
            reference.url,
            "https://forge.example/root/team/nested/work/-/blob/HEAD/src/my_file.rs#L10-24"
        );
        let mixed = gitlab.first("src/my_file.rs:10–24,30-32,37–41.").unwrap();
        assert_eq!(mixed.url, reference.url);
        assert_eq!(mixed.lines.len(), 2);
        assert!(mixed.lines[0].1.ends_with("#L30-32"));
        assert!(mixed.lines[1].1.ends_with("#L37-41"));
        let github = Forge::new(&setting(
            Provider::Github,
            "https://github.com",
            Some("team/work"),
        ))
        .unwrap();
        assert_eq!(
            github.first("README.md:42").unwrap().url,
            "https://github.com/team/work/blob/HEAD/README.md?plain=1#L42"
        );
        let no_repo = Forge::new(&setting(Provider::Github, "https://github.com", None)).unwrap();
        assert!(no_repo.first(text).is_none());
        for invalid in [
            "05:27",
            "msg:123",
            "127.0.0.1:8080",
            "https://elsewhere.example/file.rs:4",
            "/tmp/file.rs:4",
            "../file.rs:4",
            "src/../file.rs:4",
            "src//file.rs:4",
            "src/lib.rs:0",
            "src/lib.rs:6-2",
            "src/lib.rs:7-",
            "src/lib.rs:8-9-10",
            "src/lib.rs:6–2",
            "src/lib.rs:7–",
            "src/lib.rs:8–9-10",
            "src/lib.rs:9:2",
            "src/lib.rs:4294967296",
        ] {
            assert!(github.first(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn github_references_name_issues_pulls_and_commits() {
        let github = Forge::new(&setting(
            Provider::Github,
            "https://github.com",
            Some("hugoferreira/airc"),
        ))
        .unwrap();
        for (text, url, kind) in [
            (
                "hugoferreira/homebrew-tap#2,",
                "https://github.com/hugoferreira/homebrew-tap/issues/2",
                Kind::Issue,
            ),
            (
                "hugoferreira/airc!7",
                "https://github.com/hugoferreira/airc/pull/7",
                Kind::ChangeRequest,
            ),
            (
                "hugoferreira/airc@13f61e9",
                "https://github.com/hugoferreira/airc/commit/13f61e9",
                Kind::Commit,
            ),
        ] {
            let reference = github.first(text).unwrap();
            assert_eq!((reference.url.as_str(), reference.kind), (url, kind));
        }
    }

    #[test]
    fn subchannels_take_their_own_forge_then_their_ancestors_then_the_channels() {
        let channel = |forge| api::Channel {
            channel: "ch:one".to_owned(),
            kind: api::ChannelKind::Group,
            name: Some("one".to_owned()),
            peer: None,
            member: true,
            join_stage: None,
            can_cancel_join: false,
            cursor: 0,
            unread: 0,
            successor: None,
            predecessor: None,
            archive_proof: None,
            succession_disputed: false,
            missing_history: None,
            forge,
        };
        let sub = |id: &str, parent: Option<&str>, forge| api::Subchannel {
            id: id.to_owned(),
            parent: parent.map(str::to_owned),
            name: id.to_owned(),
            path: Some(id.to_owned()),
            description: String::new(),
            archived: false,
            forge,
        };
        let github = setting(Provider::Github, "https://github.com", Some("team/main"));
        let gitlab = setting(Provider::Gitlab, "https://gitlab.com", Some("team/web"));
        let subs = [
            sub("msg:web", None, Some(gitlab)),
            sub("msg:web-ci", Some("msg:web"), None),
            sub("msg:ops", None, None),
            sub(
                "msg:bad",
                None,
                Some(setting(Provider::Github, "ftp://x", None)),
            ),
        ];
        let links = Links::new(&[channel(Some(github.clone()))], Some(("ch:one", &subs)));
        let ctx = Context::default();
        assert!(links.store(&ctx));
        let repository = |sub: Option<&str>| {
            Links::get(&ctx, "ch:one", sub).and_then(|forge| forge.repository.clone())
        };
        assert_eq!(repository(None).as_deref(), Some("team/main"));
        assert_eq!(repository(Some("msg:web")).as_deref(), Some("team/web"));
        assert_eq!(repository(Some("msg:web-ci")).as_deref(), Some("team/web"));
        assert_eq!(repository(Some("msg:ops")).as_deref(), Some("team/main"));
        assert_eq!(repository(Some("msg:bad")).as_deref(), Some("team/main"));
        assert!(Links::get(&ctx, "ch:other", None).is_none());

        let same = Links::new(&[channel(Some(github))], Some(("ch:one", &subs)));
        assert!(!same.store(&ctx));
        assert!(Links::new(&[channel(None)], None).store(&ctx));
        assert!(Links::get(&ctx, "ch:one", None).is_none());
    }
}
