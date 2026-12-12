//! Links to GitHub and GitLab references, from the forge settings that
//! channel administrators publish in the channel.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use airc_api::api::{self, ForgeProvider as Provider};
use egui::{Context, Id};
use url::Url;

use crate::icons::Icon;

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
}

impl Kind {
    /// The icon drawn before the reference.
    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::Issue => Icon::Issue,
            Self::ChangeRequest => Icon::ChangeRequest,
            Self::Commit => Icon::Commit,
        }
    }
}

/// A reference found in text: where it is, where it leads, and what it is.
pub(crate) struct Reference {
    pub range: Range<usize>,
    pub url: String,
    pub kind: Kind,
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
                && let Some((url, kind)) = self.destination(word)
            {
                return Some(Reference {
                    range: start..start + word.len(),
                    url,
                    kind,
                });
            }
            start = end + ch.len_utf8();
        }
        None
    }

    fn destination(&self, word: &str) -> Option<(String, Kind)> {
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
        let mut url = self.base.clone();
        let mut path = url.path_segments_mut().ok()?;
        path.pop_if_empty().extend(repo.split('/'));
        if matches!(self.provider, Provider::Gitlab) {
            path.push("-");
        }
        path.push(section).push(value);
        drop(path);
        Some((url.into(), kind))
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
