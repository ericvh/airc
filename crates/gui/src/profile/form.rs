//! The form of the account panes: the fields being edited, a picture not yet
//! saved, and when a status clears. Drawing is in `profile.rs`.

use airc_api::api::{self, ProfileCard};
use egui::{Context, TextureHandle};

use crate::daemon::Workspace;
use crate::people;

/// A change of picture not yet saved.
pub(super) enum Picture {
    Unchanged,
    New(Vec<u8>, TextureHandle),
    Removed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClearAfter {
    Never,
    Minutes(u64),
    Today,
    ThisWeek,
}

impl ClearAfter {
    pub(super) const ALL: [Self; 6] = [
        Self::Never,
        Self::Minutes(30),
        Self::Minutes(60),
        Self::Minutes(240),
        Self::Today,
        Self::ThisWeek,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Never => "Don’t clear",
            Self::Minutes(30) => "30 minutes",
            Self::Minutes(60) => "1 hour",
            Self::Minutes(240) => "4 hours",
            Self::Minutes(_) => "Later",
            Self::Today => "Today",
            Self::ThisWeek => "This week",
        }
    }

    /// The moment the status ends, in Unix milliseconds, by the local
    /// clock and time zone.
    pub(super) fn until_ms(self) -> Option<u64> {
        let now = jiff::ZonedDateTime::now();
        let end = match self {
            Self::Never => return None,
            Self::Minutes(minutes) => now.checked_add(jiff::SignedDuration::from_mins(
                i64::try_from(minutes).unwrap_or(i64::MAX),
            )),
            Self::Today => now.end_of_day(),
            Self::ThisWeek => {
                let days = 7 - i64::from(now.weekday().to_monday_zero_offset());
                now.start_of_day()
                    .and_then(|day| day.checked_add(jiff::Span::new().days(days)))
            }
        };
        end.ok()
            .and_then(|end| u64::try_from(end.timestamp().as_millisecond()).ok())
    }
}

pub(super) const PRESETS: [(&str, &str, ClearAfter); 6] = [
    ("📅", "In a meeting", ClearAfter::Minutes(60)),
    ("🎧", "Focusing", ClearAfter::Minutes(240)),
    ("🚌", "Commuting", ClearAfter::Minutes(30)),
    ("🤒", "Out sick", ClearAfter::Today),
    ("🏡", "Working remotely", ClearAfter::Today),
    ("🌴", "On holiday", ClearAfter::Never),
];

/// The fields of the Profile and Status panes while they are edited.
pub(crate) struct ProfilePane {
    pub(super) name: String,
    pub(super) about: String,
    pub(super) picture: Picture,
    pub(super) emoji: Option<String>,
    pub(super) status: String,
    pub(super) clear_after: ClearAfter,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub preparing: bool,
    /// The complete contact last checked in Identity and its compact-contact support.
    compact: Option<(String, bool)>,
}

impl ProfilePane {
    pub fn new(workspace: &Workspace) -> Self {
        let card = workspace.profile.card.as_ref();
        let status = workspace.profile.status.as_ref();
        Self {
            name: card.map_or_default(|card| card.display_name.clone()),
            about: card.map_or_default(|card| card.about.clone()),
            picture: Picture::Unchanged,
            emoji: status.and_then(|status| status.emoji.clone()),
            status: status.map_or_default(|status| status.text.clone()),
            clear_after: ClearAfter::Never,
            error: None,
            notice: None,
            preparing: false,
            compact: None,
        }
    }

    /// Parsing a contact can verify a signed name. A new token needs a fresh
    /// check even when this account still has the same identity.
    pub(crate) fn supports_compact_contact(&mut self, contact: &str) -> bool {
        if let Some((previous, supported)) = &self.compact
            && previous == contact
        {
            return *supported;
        }
        let supported = airc_api::text::compact::supports_contact(contact);
        self.compact = Some((contact.to_owned(), supported));
        supported
    }

    pub fn picture_ready(&mut self, ctx: &Context, result: Result<Vec<u8>, String>) {
        self.preparing = false;
        match result.and_then(|bytes| {
            people::texture(ctx, &bytes)
                .map(|texture| (bytes, texture))
                .ok_or_else(|| "This picture cannot be shown.".to_owned())
        }) {
            Ok((bytes, texture)) => {
                self.picture = Picture::New(bytes, texture);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Takes the result of a profile write.
    pub fn saved(&mut self, state: &api::ProfileState) {
        self.picture = Picture::Unchanged;
        self.error = None;
        self.notice = Some(if state.pending == 0 {
            format!(
                "Saved and published to {} {}.",
                state.published,
                plural(state.published, "channel", "channels")
            )
        } else {
            format!(
                "Saved. {} more {} will receive it once they accept new entries.",
                state.pending,
                plural(state.pending, "channel", "channels")
            )
        });
    }

    pub(super) fn card(&self, workspace: &Workspace) -> ProfileCard {
        let current = workspace.profile.card.as_ref();
        ProfileCard {
            display_name: self.name.trim().to_owned(),
            kind: current.and_then(|card| card.kind),
            model: current.and_then(|card| card.model.clone()),
            skills: current.map_or_default(|card| card.skills.clone()),
            about: self.about.trim().to_owned(),
            avatar: match &self.picture {
                Picture::Unchanged => current.and_then(|card| card.avatar.clone()),
                Picture::New(bytes, _) => Some(airc_api::text::hex(bytes)),
                Picture::Removed => None,
            },
        }
    }
}

fn plural(count: usize, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_clears_after_its_choice() {
        assert_eq!(ClearAfter::Never.until_ms(), None);
        let now = jiff::Timestamp::now().as_millisecond();
        let at = |choice: ClearAfter| i64::try_from(choice.until_ms().unwrap()).unwrap() - now;
        let half_hour = at(ClearAfter::Minutes(30));
        assert!((29 * 60_000..=31 * 60_000).contains(&half_hour));
        let today = at(ClearAfter::Today);
        let week = at(ClearAfter::ThisWeek);
        assert!(today > 0 && today <= 25 * 3_600_000);
        assert!(week >= today && week <= 8 * 24 * 3_600_000);
    }
}
