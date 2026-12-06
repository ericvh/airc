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

/// What the desktop client shows and how it takes input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Preferences {
    /// How times of day are shown.
    pub clock: Clock,
    /// Which key sends a message.
    pub send: SendKey,
    /// Whether pictures that other participants publish are fetched and
    /// shown. Without them, initials are shown.
    pub pictures: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            clock: Clock::default(),
            send: SendKey::default(),
            pictures: true,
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
    pub(crate) fn get(ctx: &Context) -> Self {
        ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))
            .map_or_else(Self::default, |preferences| *preferences)
    }

    /// The strftime format of a time of day.
    pub(crate) fn time_format(&self) -> &'static str {
        match self.clock {
            Clock::TwentyFour => "%H:%M",
            Clock::Twelve => "%-I:%M %p",
        }
    }
}
