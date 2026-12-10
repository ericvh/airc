//! The forms of the invitation, subscription, and forward dialogs, and the
//! body of a generated invitation.

use airc_api::api::{ChannelKind, History, Invite, Request, Role};
use egui::{RichText, ScrollArea, Ui};

use crate::icons::Icon;
use crate::theme::{self, caption, time};
use crate::widgets;

use super::{multiline, titled};

/// Where to forward a message, and the comment that goes with it.
pub(crate) struct ForwardForm {
    /// Channel of the message forwarded.
    from: String,
    /// The message forwarded.
    message: String,
    /// The conversations it can go to: channel token, title and kind.
    choices: Vec<(String, String, ChannelKind)>,
    /// The index of the chosen conversation in `choices`.
    to: Option<usize>,
    text: String,
}

impl ForwardForm {
    pub fn new(from: String, message: String, choices: Vec<(String, String, ChannelKind)>) -> Self {
        Self {
            from,
            message,
            choices,
            to: None,
            text: String::new(),
        }
    }

    fn request(&self) -> Option<Request> {
        let (channel, _, _) = self.choices.get(self.to?)?;
        Some(Request::MessageForward {
            channel: channel.clone(),
            sub: None,
            from: self.from.clone(),
            message: self.message.clone(),
            text: self.text.trim().to_owned(),
            mentions: Vec::new(),
            idem: None,
        })
    }

    /// Shows the form: the label of its action and the request it sends,
    /// once a conversation is chosen.
    pub fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        ui.label("To");
        let chosen = self
            .to
            .and_then(|index| self.choices.get(index))
            .map_or("Choose a conversation", |(_, title, _)| title.as_str());
        egui::ComboBox::from_id_salt("forward-to")
            .width(ui.available_width())
            .selected_text(chosen)
            .show_ui(ui, |ui| {
                let mixed = self
                    .choices
                    .iter()
                    .any(|(_, _, kind)| *kind == ChannelKind::Direct)
                    && self
                        .choices
                        .iter()
                        .any(|(_, _, kind)| *kind == ChannelKind::Group);
                for (index, (_, title, kind)) in self.choices.iter().enumerate() {
                    if mixed {
                        let icon = if *kind == ChannelKind::Direct {
                            Icon::Direct
                        } else {
                            Icon::Channel
                        };
                        ui.selectable_value(&mut self.to, Some(index), (icon.menu_glyph(), title));
                    } else {
                        ui.selectable_value(&mut self.to, Some(index), title);
                    }
                }
            });
        ui.label("Comment (optional)");
        multiline(ui, &mut self.text, "Add a message");
        ui.label(caption(
            "The forward names the original and does not copy it. Members who cannot \
             read its conversation see only that a message was forwarded.",
        ));
        ("Forward", self.request())
    }
}

/// Which sub-channels of one channel this identity follows: the
/// sub-channels chosen from the list, every one, and patterns.
pub(crate) struct SubscriptionForm {
    channel: String,
    /// The channel's title.
    name: String,
    /// Whether the pattern `*` is set.
    all: bool,
    /// Each sub-channel: its announcement token, its title, and whether it
    /// is followed by its token or by its exact path.
    subs: Vec<(String, String, bool)>,
    /// The other patterns, one per line.
    patterns: String,
}

impl SubscriptionForm {
    /// The form for the patterns `set` of a channel with `subs`, each given
    /// by its announcement token, its path if it has one, and its title.
    pub fn new(
        channel: String,
        name: String,
        set: &std::collections::BTreeSet<String>,
        subs: impl IntoIterator<Item = (String, Option<String>, String)>,
    ) -> Self {
        let mut rest = set.clone();
        let all = rest.remove("*");
        let subs = subs
            .into_iter()
            .map(|(id, path, title)| {
                let by_id = rest.remove(&id);
                let by_path = path.is_some_and(|path| rest.remove(&path));
                (id, title, by_id || by_path)
            })
            .collect();
        Self {
            channel,
            name,
            all,
            subs,
            patterns: rest.into_iter().collect::<Vec<_>>().join("\n"),
        }
    }

    /// The request that sets what the form shows. A sub-channel chosen from
    /// the list is followed by its announcement token, which a rename does
    /// not change.
    fn request(&self) -> Request {
        let chosen = self
            .subs
            .iter()
            .filter(|(_, _, followed)| *followed)
            .map(|(id, _, _)| id.clone());
        Request::SubchannelSubscribe {
            channel: self.channel.clone(),
            patterns: self
                .all
                .then(|| "*".to_owned())
                .into_iter()
                .chain(chosen)
                .chain(self.patterns.split_whitespace().map(str::to_owned))
                .collect(),
            idem: None,
        }
    }

    /// Shows the form: the label of its action and the request it sends.
    /// An edit of the patterns clears `error`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        error: &mut Option<String>,
    ) -> (&'static str, Option<Request>) {
        ui.label(format!(
            "You receive the messages of a sub-channel of {} only if you follow \
             it.",
            self.name
        ));
        ui.label(caption(
            "Messages of the channel itself always arrive, and so does a notice \
             when someone mentions you in a sub-channel you do not follow. This \
             is your setting for this channel; other members choose their own.",
        ));
        ui.add_space(6.0);
        widgets::toggle(
            ui,
            &mut self.all,
            "Follow every sub-channel, including those created later",
        );
        ui.add_space(4.0);
        if self.subs.is_empty() {
            ui.label(caption("This channel has no sub-channels yet."));
        } else {
            ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                ui.add_enabled_ui(!self.all, |ui| {
                    for (_, title, followed) in &mut self.subs {
                        let mut shown = self.all || *followed;
                        if ui.checkbox(&mut shown, title.as_str()).changed() {
                            *followed = shown;
                        }
                    }
                });
            });
        }
        ui.add_space(6.0);
        ui.label("Also follow by pattern").on_hover_text(
            "A path follows the sub-channel of that name, also one created or \
             renamed to it later. A path ending in .* follows everything under it.",
        );
        ui.label(caption(
            "One per line, for example project.build or project.*",
        ));
        if multiline(ui, &mut self.patterns, "project.*").changed() {
            *error = None;
        }
        ("Save", Some(self.request()))
    }
}

pub(crate) struct InviteForm {
    pub channel: String,
    role: Role,
    history: History,
    full_history_allowed: bool,
    minutes: u64,
    uses: u32,
    compact: bool,
}

impl InviteForm {
    pub fn new(channel: String, full_history_allowed: bool) -> Self {
        let compact = airc_api::text::compact::supports_invitation(&channel);
        Self {
            channel,
            role: Role::Writer,
            history: History::New,
            full_history_allowed,
            // The default of `airc channel invite`.
            minutes: 1440,
            uses: 1,
            compact,
        }
    }

    /// Shows the form: the label of its action and the request it sends.
    pub fn show(&mut self, ui: &mut Ui) -> (&'static str, Option<Request>) {
        if airc_api::text::compact::supports_invitation(&self.channel) {
            ui.checkbox(&mut self.compact, "Compact invitation")
                .on_hover_text(
                    "The recipient needs a version of AiRC that supports compact invitations.",
                );
            if self.compact {
                self.uses = self.uses.min(25);
            }
            ui.add_space(6.0);
        }
        ui.label(RichText::new("Role").strong()).on_hover_text(
            "What those who join with the invitation may do in the channel. Both roles read it; \
             only \u{201c}Can read and post\u{201d} writes messages.",
        );
        crate::widgets::segments(
            ui,
            &mut self.role,
            &[
                (Role::Writer, "Can read and post", ""),
                (Role::Reader, "Read only", ""),
            ],
        );
        ui.add_space(8.0);
        if self.full_history_allowed {
            ui.label(RichText::new("History access").strong())
                .on_hover_text(
                    "How far back they read. \u{201c}From admission\u{201d} \
                     starts when each joins; \u{201c}Full history\u{201d} includes \
                     everything written before.",
                );
            crate::widgets::segments(
                ui,
                &mut self.history,
                &[
                    (History::New, "From admission", ""),
                    (History::Full, "Full history", ""),
                ],
            );
        }
        ui.label(caption(match self.history {
            History::New => "Reads what is written after joining.",
            _ => "Also reads everything written before joining.",
        }));
        ui.add_space(8.0);
        titled(
            ui,
            "After this time the invitation admits nobody. Until then it is a \
             secret: whoever holds it can join.",
            |ui, hover| {
                logicraft_ui::Property::settings("Expires after")
                    .hover(hover)
                    .choice(
                        ui,
                        &mut self.minutes,
                        [
                            (15, "15 minutes"),
                            (60, "1 hour"),
                            (1440, "1 day"),
                            (10080, "7 days"),
                        ],
                    );
            },
        );
        titled(
            ui,
            "How many participants this one invitation admits. Each one who \
             joins with it uses it once; after the last use it admits nobody.",
            |ui, hover| {
                logicraft_ui::Property::settings("Can be used")
                    .hover(hover)
                    .choice(
                        ui,
                        &mut self.uses,
                        [
                            (1, "Once"),
                            (5, "5 times"),
                            (25, "25 times"),
                            (100, "100 times"),
                        ]
                        .into_iter()
                        .filter(|&(uses, _)| !self.compact || uses <= 25),
                    );
            },
        );
        ui.add_space(4.0);
        (
            "Generate invitation",
            Some(if self.compact {
                Request::ChannelInviteCompact {
                    channel: self.channel.clone(),
                    role: self.role,
                    history: self.history,
                    ttl_ms: self.minutes * 60_000,
                    uses: self.uses,
                }
            } else {
                Request::ChannelInvite {
                    channel: self.channel.clone(),
                    role: self.role,
                    history: self.history,
                    ttl_ms: self.minutes * 60_000,
                    uses: self.uses,
                    name: true,
                }
            }),
        )
    }
}

/// The body of a generated invitation: the token, what it admits, and
/// when it expires.
pub(super) fn invitation(ui: &mut Ui, invite: &Invite) {
    ui.label(
        "Send this invitation to the people you are inviting. Whoever holds it \
         can join, so send it privately.",
    );
    ui.add_space(8.0);
    // The token on one line, cut with an ellipsis, in a box of its own.
    let margin = egui::Margin::symmetric(12, 10);
    widgets::key_box(ui, theme::BACKGROUND, margin, |ui| {
        let token = theme::single_line(
            ui,
            &invite.invite,
            egui::FontId::monospace(crate::typography::monospaced(14.0)),
            theme::TEXT,
            ui.available_width(),
        );
        ui.label(token);
    });
    ui.add_space(6.0);
    ui.label(caption(format!(
        "Admits {} · expires {}",
        if invite.uses == 1 {
            "one participant".to_owned()
        } else {
            format!("{} participants", invite.uses)
        },
        time(invite.expires_ms, "%d %b %H:%M UTC")
    )));
    ui.add_space(8.0);
}

#[cfg(test)]
mod subscription_tests {
    use super::*;

    #[test]
    fn the_follow_form_reads_patterns_into_choices_and_writes_them_back() {
        let set = ["*", "msg:b", "docs", "proj.*", "gone.path"]
            .map(str::to_owned)
            .into();
        let subs = [
            ("msg:a", Some("proj.build"), "proj.build"),
            ("msg:b", Some("ops"), "ops"),
            ("msg:c", Some("docs"), "docs"),
            ("msg:d", None, "unnamed"),
        ]
        .map(|(id, path, title)| (id.to_owned(), path.map(str::to_owned), title.to_owned()));
        let mut form = SubscriptionForm::new("ch:1".into(), "Team".into(), &set, subs);
        assert!(form.all);
        let followed: Vec<_> = form
            .subs
            .iter()
            .map(|(id, _, on)| (id.as_str(), *on))
            .collect();
        assert_eq!(
            followed,
            [
                ("msg:a", false),
                ("msg:b", true),
                ("msg:c", true),
                ("msg:d", false)
            ]
        );
        // Patterns that name no listed sub-channel stay as written.
        assert_eq!(form.patterns, "gone.path\nproj.*");

        form.all = false;
        form.subs[0].2 = true;
        form.subs[1].2 = false;
        let Request::SubchannelSubscribe {
            channel, patterns, ..
        } = form.request()
        else {
            panic!("the form sets subscriptions");
        };
        assert_eq!(channel, "ch:1");
        // A path chosen from the list is written as the token.
        assert_eq!(patterns, ["msg:a", "msg:c", "gone.path", "proj.*"]);
    }
}
