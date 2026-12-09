//! Preferences of this desktop client. They are kept in `gui.yaml` and
//! are not published.

use std::sync::Arc;

use egui::{Context, Id};
use serde::{Deserialize, Serialize};

/// How times of day are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clock {
    /// 14:05.
    #[default]
    #[serde(rename = "24-hour")]
    TwentyFour,
    /// 2:05 PM.
    #[serde(rename = "12-hour")]
    Twelve,
}

/// Which key sends a message from the composer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SendKey {
    /// Enter sends; Shift+Enter starts a new line.
    #[default]
    Enter,
    /// Command/Ctrl+Enter sends; Enter starts a new line.
    CommandEnter,
}

/// What a desktop notification shows of the item it announces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationContent {
    /// The author, the conversation, and the start of the text.
    #[default]
    Full,
    /// "New message", with no author, conversation, or text.
    Generic,
}

/// The emoji the toolbar of a message adds as a reaction in one click, in
/// the order shown: at most [`QuickReactions::MAX`], each one emoji that a
/// reaction takes, none twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct QuickReactions(Vec<String>);

impl QuickReactions {
    /// Most emoji the toolbar offers.
    pub const MAX: usize = 3;

    /// The emoji, if they are at most [`QuickReactions::MAX`], each a
    /// reaction emoji, and distinct.
    pub fn new(emoji: Vec<String>) -> Result<Self, String> {
        if emoji.len() > Self::MAX {
            return Err(format!("at most {} quick reactions", Self::MAX));
        }
        for (index, value) in emoji.iter().enumerate() {
            if !airc_proto::is_reaction_emoji(value) {
                return Err(format!("{value:?} is not one emoji"));
            }
            if emoji[..index].contains(value) {
                return Err(format!("{value} is listed twice"));
            }
        }
        Ok(Self(emoji))
    }

    /// The emoji in the order shown.
    pub fn emoji(&self) -> &[String] {
        &self.0
    }

    /// These with `emoji` added at the end, if there is room and it is not
    /// listed yet.
    pub(crate) fn with(&self, emoji: String) -> Self {
        let mut next = self.0.clone();
        if next.len() < Self::MAX && !next.contains(&emoji) {
            next.push(emoji);
        }
        Self(next)
    }

    /// These without the emoji at `index`.
    pub(crate) fn without(&self, index: usize) -> Self {
        let mut next = self.0.clone();
        if index < next.len() {
            next.remove(index);
        }
        Self(next)
    }
}

impl Default for QuickReactions {
    /// 👀 says that the reader is taking a look, 👍 that it agrees.
    fn default() -> Self {
        Self(vec!["👀".to_owned(), "👍".to_owned()])
    }
}

impl<'de> Deserialize<'de> for QuickReactions {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Vec::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// What the desktop client shows and how it takes input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Preferences {
    /// How times of day are shown.
    pub clock: Clock,
    /// Which key sends a message.
    pub send: SendKey,
    /// Whether pictures that other participants publish are fetched and
    /// shown. Without them, initials are shown.
    pub pictures: bool,
    /// The reactions the toolbar of a message offers in one click.
    pub quick_reactions: QuickReactions,
    /// Whether desktop notifications are held back. Unread counts and
    /// Activity are unchanged.
    pub do_not_disturb: bool,
    /// What a desktop notification passes to the system: everything, or
    /// only that something arrived.
    pub notification_content: NotificationContent,
    /// Whether the client runs the update check once a day. Absent until
    /// the user answers the question; off until then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_check: Option<bool>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            clock: Clock::default(),
            send: SendKey::default(),
            pictures: true,
            quick_reactions: QuickReactions::default(),
            do_not_disturb: false,
            notification_content: NotificationContent::default(),
            update_check: None,
        }
    }
}

impl Preferences {
    fn id() -> Id {
        Id::unique("preferences")
    }

    /// Makes these the preferences that later frames follow.
    pub(crate) fn store(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(self)));
    }

    /// The preferences frames follow.
    pub(crate) fn get(ctx: &Context) -> Arc<Self> {
        ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))
            .unwrap_or_default()
    }

    /// The strftime format of a time of day.
    pub(crate) fn time_format(&self) -> &'static str {
        match self.clock {
            Clock::TwentyFour => "%H:%M",
            Clock::Twelve => "%-I:%M %p",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::QuickReactions;

    #[test]
    fn quick_reactions_are_few_distinct_emoji() {
        let list = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect();
        assert!(QuickReactions::new(list(&[])).is_ok());
        assert!(QuickReactions::new(list(&["👀", "👍", "✅"])).is_ok());
        assert!(QuickReactions::new(list(&["👀", "👍", "✅", "🎉"])).is_err());
        assert!(QuickReactions::new(list(&["👀", "👀"])).is_err());
        assert!(QuickReactions::new(list(&["ok"])).is_err());

        let two = QuickReactions::default();
        let three = two.with("✅".to_owned());
        assert_eq!(three.emoji(), ["👀", "👍", "✅"]);
        // Full, or already listed: unchanged.
        assert_eq!(three.with("🎉".to_owned()), three);
        assert_eq!(two.with("👀".to_owned()), two);
        assert_eq!(three.without(0).emoji(), ["👍", "✅"]);
        assert_eq!(three.without(7), three);
    }
}
