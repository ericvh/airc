//! The sidebar's model: the conversations of a scope, filtered and sorted,
//! with the sub-channel tree of the selected channel, and moving to the
//! conversation before or after another. Drawing is in `panels.rs`.

use std::collections::HashMap;

use airc_api::api::{self, Subchannel};

use crate::daemon::{Group, Stream};
use crate::theme::{literal, short};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    #[default]
    Home,
    Direct,
    Unread,
}

impl Scope {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Home => "Workspace",
            Self::Direct => "Direct messages",
            Self::Unread => "Unread",
        }
    }

    fn includes(self, channel: &api::Channel) -> bool {
        match self {
            Self::Home => true,
            Self::Direct => channel.kind == api::ChannelKind::Direct,
            Self::Unread => channel.unread > 0,
        }
    }
}

#[derive(Default)]
pub(crate) struct Sidebar {
    pub(super) rows: Vec<NavRow>,
    channels_end: usize,
    direct_end: usize,
    pub(super) channels_collapsed: bool,
    pub(super) direct_collapsed: bool,
    pub(super) filtering: bool,
    unread: usize,
}

pub(super) enum NavRow {
    Channels,
    Direct,
    Label(&'static str),
    Stream {
        target: Stream,
        title: String,
        unread: usize,
        depth: usize,
        direct: bool,
        /// The other participant of a direct channel.
        direct_peer: Option<String>,
        archived: bool,
        /// Raises no notification, itself or through its channel.
        muted: bool,
        /// Muted itself, not only through its channel.
        listed: bool,
    },
}

pub(crate) fn title(channel: &api::Channel) -> String {
    channel.name.as_ref().map_or_else(
        || {
            if let Some(peer) = &channel.peer {
                literal(short(peer), false)
            } else if channel.kind == api::ChannelKind::Direct {
                format!("DM {}", short(&channel.channel).trim_start_matches("ch:"))
            } else {
                format!(
                    "Channel {}",
                    short(&channel.channel).trim_start_matches("ch:")
                )
            }
        },
        |name| literal(name, false),
    )
}

impl Sidebar {
    pub fn rebuild(
        &mut self,
        channels: &[api::Channel],
        selected: Option<&Stream>,
        group: Option<&Group>,
        filter: &str,
        dm_labels: &HashMap<String, String>,
        scope: Scope,
    ) {
        self.rows.clear();
        self.unread = channels.iter().filter(|channel| channel.unread > 0).count();
        let query = filter.trim().to_lowercase();
        self.filtering = !query.is_empty();
        let mut channels: Vec<_> = channels
            .iter()
            .map(|channel| {
                let name = dm_labels
                    .get(&channel.channel)
                    .cloned()
                    .unwrap_or_else(|| title(channel));
                (channel, name)
            })
            .collect();
        channels.sort_unstable_by(|(a, at), (b, bt)| at.cmp(bt).then(a.channel.cmp(&b.channel)));
        for (direct, archived, heading) in [
            (false, false, NavRow::Channels),
            (true, false, NavRow::Direct),
            (false, true, NavRow::Label("Archives")),
        ] {
            let start = self.rows.len();
            self.rows.push(heading);
            for (channel, name) in &channels {
                if !scope.includes(channel) {
                    continue;
                }
                if channel.archive_proof.is_some() != archived
                    || (channel.kind == api::ChannelKind::Direct) != direct
                {
                    continue;
                }
                let subs = selected
                    .filter(|s| s.channel == channel.channel)
                    .and(group)
                    .map_or(&[][..], |group| group.subchannels.as_slice());
                if !name.to_lowercase().contains(&query)
                    && !subs
                        .iter()
                        .any(|sub| sub_title(sub).to_lowercase().contains(&query))
                {
                    continue;
                }
                self.rows.push(NavRow::Stream {
                    target: Stream::main(channel.channel.clone()),
                    title: name.clone(),
                    unread: channel.unread,
                    depth: 0,
                    direct,
                    direct_peer: channel.peer.clone().filter(|_| direct),
                    archived,
                    muted: false,
                    listed: false,
                });
                let mut children: HashMap<Option<&str>, Vec<&Subchannel>> = HashMap::new();
                for sub in subs {
                    children.entry(sub.parent.as_deref()).or_default().push(sub);
                }
                for children in children.values_mut() {
                    children.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
                }
                self.add_children(&channel.channel, &children, None, 1, &query);
            }
            if self.rows.len() == start + 1 && (direct || archived || scope != Scope::Home) {
                self.rows.pop();
            }
            if direct {
                self.direct_end = self.rows.len();
            } else if !archived {
                self.channels_end = self.rows.len();
            }
        }
        if matches!(self.rows.as_slice(), [] | [NavRow::Channels]) {
            let hint = if self.filtering {
                "No matching conversations"
            } else {
                match scope {
                    Scope::Home => "No conversations yet",
                    Scope::Direct => "No direct messages yet",
                    Scope::Unread => "You're all caught up",
                }
            };
            self.rows.push(NavRow::Label(hint));
        }
    }

    /// Marks the rows of muted conversations.
    pub fn mark_muted(&mut self, muted: &crate::settings::Muted) {
        for row in &mut self.rows {
            if let NavRow::Stream {
                target,
                muted: mutes,
                listed,
                ..
            } = row
            {
                *mutes = muted.mutes(target);
                *listed = muted.lists(target);
            }
        }
    }

    pub fn unread(&self) -> usize {
        self.unread
    }

    /// Both scrolling and keyboard navigation use the same visible rows.
    /// A collapsed section keeps its heading. An empty list keeps its hint.
    pub(super) fn visible_indices(&self) -> impl ExactSizeIterator<Item = usize> + use<> {
        let visible = |len: usize, collapsed: bool| {
            if collapsed && !self.filtering {
                len.min(1)
            } else {
                len
            }
        };
        let channels = visible(self.channels_end, self.channels_collapsed);
        let direct_rows = self.direct_end - self.channels_end;
        let direct = visible(direct_rows, self.direct_collapsed);
        let archives = self.rows.len() - self.direct_end;
        let hidden_channels = self.channels_end - channels;
        let hidden_direct = direct_rows - direct;
        (0..channels + direct + archives).map(move |index| {
            if index < channels {
                index
            } else if index < channels + direct {
                index + hidden_channels
            } else {
                index + hidden_channels + hidden_direct
            }
        })
    }

    pub(crate) fn nearby(
        &self,
        current: Option<&Stream>,
        earlier: bool,
        unread: bool,
    ) -> Option<Stream> {
        let entries: Vec<_> = self
            .visible_indices()
            .filter_map(|index| match &self.rows[index] {
                NavRow::Stream { target, unread, .. } => Some((target, *unread)),
                _ => None,
            })
            .collect();
        if entries.is_empty() {
            return None;
        }
        let current_index = entries
            .iter()
            .position(|(target, _)| Some(*target) == current);
        (0..entries.len()).find_map(|offset| {
            let index = match (current_index, earlier) {
                (Some(index), true) => (index + entries.len() - 1 - offset) % entries.len(),
                (Some(index), false) => (index + 1 + offset) % entries.len(),
                (None, true) => entries.len() - 1 - offset,
                (None, false) => offset,
            };
            let (target, count) = entries[index];
            (Some(target) != current && (!unread || count != 0)).then(|| target.clone())
        })
    }

    fn add_children(
        &mut self,
        channel: &str,
        children: &HashMap<Option<&str>, Vec<&Subchannel>>,
        parent: Option<&str>,
        depth: usize,
        query: &str,
    ) {
        if depth > 8 {
            return;
        }
        for sub in children.get(&parent).into_iter().flatten() {
            if query.is_empty() || sub_title(sub).to_lowercase().contains(query) {
                self.rows.push(NavRow::Stream {
                    target: Stream {
                        channel: channel.to_owned(),
                        sub: Some(sub.id.clone()),
                    },
                    title: if query.is_empty() {
                        literal(&sub.name, false)
                    } else {
                        sub_title(sub)
                    },
                    unread: 0,
                    depth: if query.is_empty() { depth } else { 1 },
                    direct: false,
                    direct_peer: None,
                    archived: sub.archived,
                    muted: false,
                    listed: false,
                });
            }
            self.add_children(channel, children, Some(&sub.id), depth + 1, query);
        }
    }
}

pub(crate) fn sub_title(sub: &Subchannel) -> String {
    sub.path.as_deref().map_or_else(
        || format!("{} · {}", literal(&sub.name, false), short(&sub.id)),
        |path| literal(path, false),
    )
}
