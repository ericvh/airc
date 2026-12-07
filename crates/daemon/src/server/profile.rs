//! Avatars, statuses, and the profile this daemon publishes in every channel.

use std::hash::{DefaultHasher, Hasher};

use airc_crypto::PublicKey;
use airc_proto::{Avatar, AvatarFormat, Body, ChannelId, IdemKey, ParticipantKind, limits};
use serde_json::{Value, json};

use super::{Core, Request, Shared, api, channel, now, result, text};
use crate::identity::Identity;

/// Ticks between attempts to publish the profile where it is missing.
pub(super) const PUBLISH_EVERY: u32 = 4;

fn argument(message: impl Into<String>) -> api::Error {
    api::Error::new("invalid_argument", message)
}

fn check_label(what: &str, value: &str) -> Result<(), api::Error> {
    if value.is_empty() || value.len() > limits::MAX_NAME_BYTES {
        return Err(argument(format!(
            "{what} must have 1 to {} bytes",
            limits::MAX_NAME_BYTES
        )));
    }
    Ok(())
}

pub(super) fn format_out(format: AvatarFormat) -> api::AvatarFormat {
    match format {
        AvatarFormat::Png => api::AvatarFormat::Png,
        AvatarFormat::Jpeg => api::AvatarFormat::Jpeg,
        AvatarFormat::Webp => api::AvatarFormat::Webp,
    }
}

fn avatar_info(avatar: &Avatar) -> api::AvatarInfo {
    let mut hasher = DefaultHasher::new();
    hasher.write(&avatar.bytes);
    api::AvatarInfo {
        format: format_out(avatar.format),
        bytes: avatar.bytes.len() as u64,
        token: format!("{:016x}", hasher.finish()),
    }
}

fn avatar_in(hex: &str) -> Result<Avatar, api::Error> {
    let bytes = text::unhex(hex).ok_or_else(|| argument("avatar is not hexadecimal"))?;
    if bytes.len() > limits::MAX_AVATAR_BYTES {
        return Err(argument(format!(
            "avatar too large: limit {} bytes, found {}",
            limits::MAX_AVATAR_BYTES,
            bytes.len()
        )));
    }
    let format = AvatarFormat::detect(&bytes)
        .ok_or_else(|| argument("avatar must be a PNG, JPEG, or WebP image"))?;
    Ok(Avatar { format, bytes })
}

/// The card for `card`, checked against the protocol's limits and the
/// identity's delegation.
fn card_body(identity: &Identity, card: &api::ProfileCard) -> Result<airc_proto::Card, api::Error> {
    check_label("display name", &card.display_name)?;
    if let Some(model) = &card.model {
        check_label("model", model)?;
    }
    if card.skills.len() > limits::MAX_SKILLS {
        return Err(argument(format!("at most {} skills", limits::MAX_SKILLS)));
    }
    for skill in &card.skills {
        check_label("skill", skill)?;
    }
    if card.about.len() > limits::MAX_ABOUT_BYTES {
        return Err(argument(format!(
            "description too large: limit {} bytes",
            limits::MAX_ABOUT_BYTES
        )));
    }
    let delegated = identity.kind;
    let asked = card.kind.map(|kind| match kind {
        api::Kind::Human => ParticipantKind::Human,
        api::Kind::Agent => ParticipantKind::Agent,
    });
    // A card that contradicts the delegation is shown by no node.
    if let (Some(asked), Some(delegated)) = (asked, delegated)
        && asked != delegated
    {
        return Err(api::Error::new(
            "delegation",
            "the identity's delegation states the other kind",
        ));
    }
    Ok(airc_proto::Card {
        display_name: card.display_name.clone(),
        kind: asked.or(delegated).unwrap_or(ParticipantKind::Human),
        chain: identity.chain.clone(),
        model: card.model.clone(),
        skills: card.skills.clone(),
        about: card.about.clone(),
        avatar: card.avatar.as_deref().map(avatar_in).transpose()?,
    })
}

/// The status entry for `status`, checked against the protocol's limits.
fn status_body(status: &api::StatusText) -> Result<airc_proto::Status, api::Error> {
    if status.text.len() > limits::MAX_STATUS_BYTES {
        return Err(argument(format!(
            "status too large: limit {} bytes",
            limits::MAX_STATUS_BYTES
        )));
    }
    if let Some(emoji) = &status.emoji
        && !airc_proto::is_reaction_emoji(emoji)
    {
        return Err(argument("status emoji must be one Unicode emoji"));
    }
    if status.is_clear() && status.until_ms.is_some() {
        return Err(argument("a cleared status has no expiry"));
    }
    Ok(airc_proto::Status {
        emoji: status.emoji.clone(),
        text: status.text.clone(),
        until_ms: status.until_ms,
    })
}

fn current(status: &api::StatusText, at: u64) -> bool {
    !status.is_clear() && status.until_ms.is_none_or(|until| until > at)
}

/// Retry key of one profile revision: the profile's nonce, a tag that
/// separates card from status, and the revision.
fn revision_key(nonce: [u8; 7], tag: u8, revision: u64) -> IdemKey {
    let mut key = [0u8; 16];
    key[..7].copy_from_slice(&nonce);
    key[7] = tag;
    key[8..].copy_from_slice(&revision.to_le_bytes());
    IdemKey(key)
}

impl Shared {
    pub(super) fn handle_profile(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::CardSet {
                channel: token,
                display_name,
                kind,
                model,
                skills,
                about,
                avatar,
                idem: key,
            } => {
                let id = channel(&token)?;
                let card = {
                    let core = self.core();
                    card_body(
                        self.acting(&core)?,
                        &api::ProfileCard {
                            display_name,
                            kind,
                            model,
                            skills,
                            about,
                            avatar,
                        },
                    )?
                };
                self.author(&id, Body::Card(card), key.as_deref())
            }
            Request::CardList { channel: token } => {
                let id = channel(&token)?;
                let mut core = self.core();
                let cards = self.cards(&mut core, &id)?;
                Ok(json!({ "cards": cards }))
            }
            Request::AvatarGet {
                channel: token,
                identity,
            } => self.avatar_get(&token, &identity),
            Request::StatusSet {
                channel: token,
                status,
                idem: key,
            } => {
                let id = channel(&token)?;
                let status = status_body(&status)?;
                self.author(&id, Body::Status(status), key.as_deref())
            }
            Request::StatusList { channel: token } => self.status_list(&token),
            Request::ProfileGet => self.profile_get(),
            Request::ProfileSet { card } => self.profile_set(card),
            Request::ProfileStatus { status } => self.profile_status(status),
            _ => unreachable!("request belongs to the profile dispatcher"),
        }
    }

    /// The latest card of each identity in a channel, by identity.
    fn cards(&self, core: &mut Core, id: &ChannelId) -> Result<Vec<api::Card>, api::Error> {
        let items = core.node.read(&self.me, id, 0, usize::MAX)?;
        let mut cards: std::collections::BTreeMap<PublicKey, (u64, api::Card)> = Default::default();
        for item in &items {
            let Body::Card(card) = &item.body else {
                continue;
            };
            let author = &item.envelope.author;
            // The latest by the author's own log, whatever order the
            // entries arrived in.
            if cards
                .get(author)
                .is_some_and(|(seq, _)| *seq > item.envelope.seq)
            {
                continue;
            }
            cards.insert(
                author.clone(),
                (
                    item.envelope.seq,
                    api::Card {
                        identity: text::identity(author),
                        // Owner and kind as the channel's membership records
                        // them, as for the author's other entries.
                        owner: text::identity(&item.owner),
                        display_name: card.display_name.clone(),
                        kind: match card.kind {
                            ParticipantKind::Human => api::Kind::Human,
                            ParticipantKind::Agent => api::Kind::Agent,
                        },
                        kind_verified: item.kind == Some(card.kind),
                        model: card.model.clone(),
                        skills: card.skills.clone(),
                        about: card.about.clone(),
                        timestamp_ms: item.envelope.timestamp_ms,
                        me: *author == self.me,
                        avatar: card.avatar.as_ref().map(avatar_info),
                    },
                ),
            );
        }
        Ok(cards.into_values().map(|(_, card)| card).collect())
    }

    /// The latest card of `identity` in a channel, by its log.
    fn latest_card(
        &self,
        core: &mut Core,
        id: &ChannelId,
        identity: &PublicKey,
    ) -> Result<Option<airc_proto::Card>, api::Error> {
        Ok(core
            .node
            .read(&self.me, id, 0, usize::MAX)?
            .into_iter()
            .filter(|item| item.envelope.author == *identity)
            .filter_map(|item| match item.body {
                Body::Card(card) => Some((item.envelope.seq, card)),
                _ => None,
            })
            .max_by_key(|(seq, _)| *seq)
            .map(|(_, card)| card))
    }

    pub(super) fn avatar_get(&self, token: &str, identity: &str) -> Result<Value, api::Error> {
        let id = super::channel(token)?;
        let identity =
            text::parse_identity(identity).ok_or_else(|| api::Error::argument("identity"))?;
        let mut core = self.core();
        let avatar = self
            .latest_card(&mut core, &id, &identity)?
            .and_then(|card| card.avatar)
            .ok_or_else(|| api::Error::new("not_found", "that identity's card has no avatar"))?;
        result(api::AvatarData {
            identity: text::identity(&identity),
            info: avatar_info(&avatar),
            data: text::hex(&avatar.bytes),
        })
    }

    pub(super) fn status_list(&self, token: &str) -> Result<Value, api::Error> {
        let id = super::channel(token)?;
        let at = now();
        let statuses: Vec<api::MemberStatus> = self
            .core()
            .node
            .statuses(&self.me, &id)?
            .into_iter()
            .filter_map(|item| {
                let Body::Status(status) = item.body else {
                    return None;
                };
                let status = api::StatusText {
                    emoji: status.emoji,
                    text: status.text,
                    until_ms: status.until_ms,
                };
                current(&status, at).then(|| api::MemberStatus {
                    identity: text::identity(&item.envelope.author),
                    owner: text::identity(&item.owner),
                    status,
                    timestamp_ms: item.envelope.timestamp_ms,
                    me: item.envelope.author == self.me,
                })
            })
            .collect();
        Ok(serde_json::json!({ "statuses": statuses }))
    }

    pub(super) fn profile_get(&self) -> Result<Value, api::Error> {
        let mut core = self.core();
        result(self.publish_profile(&mut core, false))
    }

    pub(super) fn profile_set(&self, card: api::ProfileCard) -> Result<Value, api::Error> {
        let mut core = self.core();
        card_body(&core.identity, &card)?;
        if core.profile.card.as_ref() != Some(&card) {
            core.profile.card = Some(card);
            core.profile.card_revision += 1;
            core.profile.store(&self.paths)?;
        }
        result(self.publish_profile(&mut core, true))
    }

    pub(super) fn profile_status(&self, status: api::StatusText) -> Result<Value, api::Error> {
        let mut core = self.core();
        status_body(&status)?;
        let status = (!status.is_clear()).then_some(status);
        if core.profile.status != status {
            core.profile.status = status;
            core.profile.status_revision += 1;
            core.profile.store(&self.paths)?;
        }
        result(self.publish_profile(&mut core, true))
    }

    /// Counts the member channels that hold the current profile, and with
    /// `write` publishes it in the others. A channel that cannot take an
    /// entry yet is tried again on a later tick.
    pub(super) fn publish_profile(&self, core: &mut Core, write: bool) -> api::ProfileState {
        let at = now();
        let ids: Vec<ChannelId> = core.node.channels().cloned().collect();
        let (mut published, mut pending, mut changed) = (0, 0, false);
        for id in ids {
            let member = id.is_direct()
                || core
                    .node
                    .members(&id)
                    .is_ok_and(|members| members.contains_key(&self.main));
            if !member {
                continue;
            }
            let token = text::channel(&id);
            let before = core
                .profile
                .published
                .get(&token)
                .copied()
                .unwrap_or_default();
            let mut held = before;
            let nonce = core.profile.nonce();

            let revision = core.profile.card_revision;
            if held.card < revision
                && let Some(card) = core.profile.card.clone()
                && write
            {
                let written = card_body(&core.identity, &card).and_then(|card| {
                    core.node
                        .author(
                            &self.main,
                            &id,
                            Body::Card(card),
                            Some(revision_key(nonce, b'c', revision)),
                            at,
                        )
                        .map_err(api::Error::from)
                });
                match written {
                    Ok(_) => held.card = revision,
                    // Retrying cannot succeed; the channel keeps its
                    // earlier card.
                    Err(error) if !error.retryable => {
                        tracing::warn!(channel = %token, %error.message, "profile card not published");
                        held.card = revision;
                    }
                    Err(_) => {}
                }
            }

            let revision = core.profile.status_revision;
            if held.status < revision {
                let status = core
                    .profile
                    .status
                    .clone()
                    .filter(|status| current(status, at));
                // A clear is written only where a status was published.
                if status.is_none() && held.status == 0 {
                    held.status = revision;
                } else if write {
                    let body = status_body(&status.unwrap_or_default()).map(Body::Status);
                    let written = body.and_then(|body| {
                        core.node
                            .author(
                                &self.main,
                                &id,
                                body,
                                Some(revision_key(nonce, b's', revision)),
                                at,
                            )
                            .map_err(api::Error::from)
                    });
                    match written {
                        Ok(_) => held.status = revision,
                        // Retrying cannot succeed; the channel keeps its
                        // earlier status.
                        Err(error) if !error.retryable => {
                            tracing::warn!(channel = %token, %error.message, "profile status not published");
                            held.status = revision;
                        }
                        Err(_) => {}
                    }
                }
            }

            let card_done = core.profile.card.is_none() || held.card >= core.profile.card_revision;
            if card_done && held.status >= core.profile.status_revision {
                published += 1;
            } else {
                pending += 1;
            }
            if held != before {
                core.profile.published.insert(token, held);
                changed = true;
            }
        }
        if changed && let Err(error) = core.profile.store(&self.paths) {
            tracing::warn!(%error, "profile.json not written");
        }
        api::ProfileState {
            card: core.profile.card.clone(),
            status: core
                .profile
                .status
                .clone()
                .filter(|status| current(status, at)),
            published,
            pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_keys_differ_by_nonce_tag_and_revision() {
        let a = revision_key([1; 7], b'c', 1);
        assert_ne!(a, revision_key([2; 7], b'c', 1));
        assert_ne!(a, revision_key([1; 7], b's', 1));
        assert_ne!(a, revision_key([1; 7], b'c', 2));
        assert_eq!(a, revision_key([1; 7], b'c', 1));
    }

    #[test]
    fn expired_and_cleared_statuses_are_not_current() {
        let status = |text: &str, until_ms| api::StatusText {
            emoji: None,
            text: text.into(),
            until_ms,
        };
        assert!(current(&status("away", None), 10));
        assert!(current(&status("away", Some(11)), 10));
        assert!(!current(&status("away", Some(10)), 10));
        assert!(!current(&status("", None), 10));
    }
}
