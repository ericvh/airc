//! Conversations across a certified migration: a source channel and its
//! successor are shown as one conversation, with the boundary between them.
//!
//! The daemon reports `successor`, `succession_disputed`, `predecessor`, and
//! `missing_history` on each channel. This module derives from them what the
//! window lists, what the boundary bar of the open channel says, and where a
//! message written in a source channel goes. See
//! [succession.md](../../../docs/succession.md).

use std::collections::HashSet;

use airc_api::api;

/// The boundary bar of an open channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    /// A signed archive keeps the history read-only at its boundary.
    Archived {
        /// The certified continuation, if this daemon has it.
        successor: Option<String>,
    },
    /// The channel is a source whose undisputed successor this daemon
    /// tracks: it takes no new messages, and sends go to the successor.
    Continued {
        /// The successor's channel token.
        successor: String,
    },
    /// The channel is a source with an undisputed successor this daemon does
    /// not track yet: it takes no new messages.
    Moving {
        /// The successor's channel token.
        successor: String,
    },
    /// Two certified migrations of the channel disagree: it takes no new
    /// messages and no successor is used.
    Disputed,
    /// The channel succeeds a source. Its earlier history is in the source.
    Continues {
        /// The source's channel token.
        predecessor: String,
        /// Source epochs whose keys this identity is entitled to and does
        /// not hold.
        missing: usize,
    },
}

impl Boundary {
    /// The boundary bar of `channel`, if it has one.
    pub fn of(channel: &api::Channel, channels: &[api::Channel]) -> Option<Self> {
        if channel.archive_proof.is_some() {
            let successor = channel
                .successor
                .as_ref()
                .filter(|_| !channel.succession_disputed)
                .filter(|id| channels.iter().any(|held| &held.channel == *id))
                .cloned();
            return Some(Self::Archived { successor });
        }
        if channel.succession_disputed {
            return Some(Self::Disputed);
        }
        if let Some(successor) = &channel.successor {
            let tracked = channels.iter().any(|held| &held.channel == successor);
            return Some(if tracked {
                Self::Continued {
                    successor: successor.clone(),
                }
            } else {
                Self::Moving {
                    successor: successor.clone(),
                }
            });
        }
        channel
            .predecessor
            .as_ref()
            .map(|predecessor| Self::Continues {
                predecessor: predecessor.clone(),
                missing: channel.missing_history.unwrap_or(0),
            })
    }

    /// Whether the open channel accepts a message from the composer: a
    /// source accepts one only when it can pass it to a tracked successor.
    pub fn accepts_messages(&self) -> bool {
        matches!(self, Self::Continued { .. } | Self::Continues { .. })
    }

    /// Where a message written in `channel`, the channel of this bar, goes:
    /// the tracked successor of a source, else `channel`. `None` when it
    /// does not [accept messages](Self::accepts_messages).
    pub fn destination(&self, channel: &str) -> Option<String> {
        self.accepts_messages().then(|| match self {
            Self::Continued { successor } => successor.clone(),
            _ => channel.to_owned(),
        })
    }

    /// The text of the bar.
    pub fn text(&self) -> String {
        match self {
            Self::Archived { .. } => {
                "This channel is archived. Its history is read-only.".to_owned()
            }
            Self::Continued { .. } => "This conversation continues after a certified boundary. \
                                       Messages you send here go to the continuation."
                .to_owned(),
            Self::Moving { .. } => "This channel moved to a successor after a certified \
                                    boundary. The successor is not synchronized yet."
                .to_owned(),
            Self::Disputed => "Two certified migrations of this channel disagree. It takes \
                               no new messages, and no successor is used."
                .to_owned(),
            Self::Continues { missing: 0, .. } => {
                "History before the certified boundary is in the earlier channel.".to_owned()
            }
            Self::Continues { missing, .. } => format!(
                "History before the certified boundary is in the earlier channel. Keys of \
                 {missing} earlier {} have not arrived yet.",
                if *missing == 1 { "epoch" } else { "epochs" }
            ),
        }
    }

    /// The label of the bar's link and the channel it opens.
    pub fn link(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Archived {
                successor: Some(successor),
            }
            | Self::Continued { successor } => Some(("Open the continuation", successor)),
            Self::Continues { predecessor, .. } => Some(("Show earlier history", predecessor)),
            Self::Archived { successor: None } | Self::Moving { .. } | Self::Disputed => None,
        }
    }
}

/// The source channels the conversation list leaves out: those whose
/// undisputed successor this daemon tracks. Their conversation is listed
/// under the successor.
pub(crate) fn listed_under_successor(channels: &[api::Channel]) -> HashSet<String> {
    let tracked: HashSet<&str> = channels.iter().map(|c| c.channel.as_str()).collect();
    channels
        .iter()
        .filter(|c| !c.succession_disputed && c.archive_proof.is_none())
        .filter(|c| c.successor.as_deref().is_some_and(|s| tracked.contains(s)))
        .map(|c| c.channel.clone())
        .collect()
}

/// The listed channel that stands for `channel`'s conversation: `channel`
/// itself, or the last tracked successor reached through undisputed
/// cutovers.
pub(crate) fn conversation(channels: &[api::Channel], channel: &str) -> String {
    let mut current = channel.to_owned();
    let mut seen = HashSet::new();
    while seen.insert(current.clone()) {
        let next = channels
            .iter()
            .find(|c| c.channel == current)
            .filter(|c| !c.succession_disputed && c.archive_proof.is_none())
            .and_then(|c| c.successor.as_ref())
            .filter(|s| channels.iter().any(|held| &&held.channel == s));
        match next {
            Some(next) => current.clone_from(next),
            None => break,
        }
    }
    current
}

/// Where a message written in `channel` goes: the channel itself, or the
/// tracked successor of a source. `None` when it can go nowhere.
pub(crate) fn destination(channels: &[api::Channel], channel: &str) -> Option<String> {
    let Some(held) = channels.iter().find(|c| c.channel == channel) else {
        return Some(channel.to_owned());
    };
    let destination = Boundary::of(held, channels).map_or_else(
        || Some(channel.to_owned()),
        |boundary| boundary.destination(channel),
    )?;
    if channels
        .iter()
        .any(|held| held.channel == destination && held.archive_proof.is_some())
    {
        return None;
    }
    Some(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(token: &str) -> api::Channel {
        api::Channel {
            channel: token.to_owned(),
            kind: api::ChannelKind::Group,
            name: Some("work".to_owned()),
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
            forge: None,
        }
    }

    fn moved(source: &str, successor: &str) -> api::Channel {
        api::Channel {
            successor: Some(successor.to_owned()),
            ..channel(source)
        }
    }

    fn succeeding(successor: &str, source: &str, missing: usize) -> api::Channel {
        api::Channel {
            predecessor: Some(source.to_owned()),
            missing_history: Some(missing),
            ..channel(successor)
        }
    }

    #[test]
    fn a_source_with_a_tracked_successor_is_listed_under_it() {
        let channels = [moved("ch:a", "ch:b"), succeeding("ch:b", "ch:a", 0)];
        assert_eq!(
            listed_under_successor(&channels),
            HashSet::from(["ch:a".to_owned()])
        );
        assert_eq!(conversation(&channels, "ch:a"), "ch:b");
        assert_eq!(destination(&channels, "ch:a").as_deref(), Some("ch:b"));
        assert_eq!(
            Boundary::of(&channels[0], &channels),
            Some(Boundary::Continued {
                successor: "ch:b".to_owned()
            })
        );
        assert_eq!(
            Boundary::of(&channels[1], &channels).and_then(|b| b.link().map(|(_, c)| c.to_owned())),
            Some("ch:a".to_owned())
        );
    }

    #[test]
    fn a_source_whose_successor_is_not_tracked_stays_listed_and_takes_no_message() {
        let channels = [moved("ch:a", "ch:b")];
        assert!(listed_under_successor(&channels).is_empty());
        assert_eq!(conversation(&channels, "ch:a"), "ch:a");
        assert_eq!(destination(&channels, "ch:a"), None);
        let boundary = Boundary::of(&channels[0], &channels).unwrap();
        assert!(!boundary.accepts_messages());
        assert_eq!(boundary.link(), None);
    }

    #[test]
    fn a_disputed_source_stays_listed_takes_no_message_and_names_no_successor() {
        let channels = [
            api::Channel {
                succession_disputed: true,
                ..channel("ch:a")
            },
            channel("ch:b"),
        ];
        assert!(listed_under_successor(&channels).is_empty());
        assert_eq!(destination(&channels, "ch:a"), None);
        assert_eq!(
            Boundary::of(&channels[0], &channels),
            Some(Boundary::Disputed)
        );
    }

    #[test]
    fn a_chain_of_successors_is_one_conversation() {
        let channels = [
            moved("ch:a", "ch:b"),
            api::Channel {
                successor: Some("ch:c".to_owned()),
                ..succeeding("ch:b", "ch:a", 0)
            },
            succeeding("ch:c", "ch:b", 2),
        ];
        assert_eq!(conversation(&channels, "ch:a"), "ch:c");
        assert_eq!(
            listed_under_successor(&channels),
            HashSet::from(["ch:a".to_owned(), "ch:b".to_owned()])
        );
        assert!(
            Boundary::of(&channels[2], &channels)
                .unwrap()
                .text()
                .contains("Keys of 2 earlier epochs")
        );
    }

    #[test]
    fn a_channel_without_succession_has_no_bar() {
        let channels = [channel("ch:a")];
        assert_eq!(Boundary::of(&channels[0], &channels), None);
        assert_eq!(destination(&channels, "ch:a").as_deref(), Some("ch:a"));
    }
}
