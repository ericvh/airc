//! Avatars, statuses, and the profile this daemon publishes in every channel.

use airc_crypto::PublicKey;
use airc_proto::{Avatar, AvatarFormat, Body, ChannelId, IdemKey, ParticipantKind};
use serde_json::{Value, json};

use super::{Core, Shared, api, channel, identity_arg, now, result, text};
use crate::identity::Identity;

/// Ticks between attempts to publish the profile where it is missing.
pub(super) const PUBLISH_EVERY: u32 = 4;

/// The API error for a card or status that fails the protocol's checks.
fn refused(error: airc_proto::Error) -> api::Error {
    match error {
        airc_proto::Error::Invalid(message) => api::Error::invalid(message),
        other => api::Error::invalid(other.to_string()),
    }
}

pub(super) fn avatar_info(avatar: &Avatar) -> api::AvatarInfo {
    // A cache key for clients: the same bytes give the same token across
    // builds and toolchains.
    let digest = airc_crypto::Suite::hash(
        &airc_crypto::suites::Classic,
        &[b"airc/avatar-token/v1".as_slice(), &avatar.bytes],
    );
    api::AvatarInfo {
        format: avatar.format.into(),
        bytes: avatar.bytes.len() as u64,
        token: text::hex(&digest.bytes[..8]),
    }
}

fn avatar_in(hex: &str) -> Result<Avatar, api::Error> {
    let bytes = text::unhex(hex).ok_or_else(|| api::Error::invalid("avatar is not hexadecimal"))?;
    let format = AvatarFormat::detect(&bytes)
        .ok_or_else(|| api::Error::invalid("avatar must be a PNG, JPEG, or WebP image"))?;
    Ok(Avatar { format, bytes })
}

/// The card for `card`, checked against the protocol's limits and the
/// identity's delegation.
fn card_body(identity: &Identity, card: &api::ProfileCard) -> Result<airc_proto::Card, api::Error> {
    let delegated = identity.kind;
    let asked = card.kind.map(ParticipantKind::from);
    // A card that contradicts the delegation is shown by no node.
    if let (Some(asked), Some(delegated)) = (asked, delegated)
        && asked != delegated
    {
        return Err(api::Error::new(
            "delegation",
            "the identity's delegation states the other kind",
        ));
    }
    let body = airc_proto::Card {
        display_name: card.display_name.clone(),
        kind: asked.or(delegated).unwrap_or(ParticipantKind::Human),
        chain: identity.chain.clone(),
        model: card.model.clone(),
        skills: card.skills.clone(),
        about: card.about.clone(),
        avatar: card.avatar.as_deref().map(avatar_in).transpose()?,
    };
    body.check().map_err(refused)?;
    Ok(body)
}

/// The status entry for `status`, checked against the protocol's limits.
fn status_body(status: &api::StatusText) -> Result<airc_proto::Status, api::Error> {
    let body = airc_proto::Status {
        emoji: status.emoji.clone(),
        text: status.text.clone(),
        until_ms: status.until_ms,
    };
    body.check().map_err(refused)?;
    Ok(body)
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
    pub(super) fn handle_card_set(
        &self,
        api::op::CardSet {
            channel: token,
            display_name,
            kind,
            model,
            skills,
            about,
            avatar,
            idem: key,
        }: api::op::CardSet,
    ) -> Result<Value, api::Error> {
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

    pub(super) fn handle_card_list(
        &self,
        api::op::CardList { channel: token }: api::op::CardList,
    ) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        let mut core = self.core();
        let cards = self.cards(&mut core, &id)?;
        Ok(json!({ "cards": cards }))
    }

    pub(super) fn handle_card_get(
        &self,
        api::op::CardGet {
            channel: token,
            identity,
        }: api::op::CardGet,
    ) -> Result<Value, api::Error> {
        self.card_get(&token, &identity)
    }

    pub(super) fn handle_avatar_get(
        &self,
        api::op::AvatarGet {
            channel: token,
            identity,
        }: api::op::AvatarGet,
    ) -> Result<Value, api::Error> {
        self.avatar_get(&token, &identity)
    }

    pub(super) fn handle_participant_get(
        &self,
        api::op::ParticipantGet { identity }: api::op::ParticipantGet,
    ) -> Result<Value, api::Error> {
        self.participant_get(&identity)
    }

    pub(super) fn handle_status_set(
        &self,
        api::op::StatusSet {
            channel: token,
            status,
            idem: key,
        }: api::op::StatusSet,
    ) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        let status = status_body(&status)?;
        self.author(&id, Body::Status(status), key.as_deref())
    }

    pub(super) fn handle_status_list(
        &self,
        api::op::StatusList { channel: token }: api::op::StatusList,
    ) -> Result<Value, api::Error> {
        self.status_list(&token)
    }

    pub(super) fn handle_profile_get(&self) -> Result<Value, api::Error> {
        self.profile_get()
    }

    pub(super) fn handle_profile_set(
        &self,
        api::op::ProfileSet { card }: api::op::ProfileSet,
    ) -> Result<Value, api::Error> {
        self.profile_set(card)
    }

    pub(super) fn handle_profile_status(
        &self,
        api::op::ProfileStatus { status }: api::op::ProfileStatus,
    ) -> Result<Value, api::Error> {
        self.profile_status(status)
    }

    /// The latest card of `identity` in the channel `token`.
    fn card_get(&self, token: &str, identity: &str) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let identity = text::identity(&identity_arg(identity, "identity")?);
        let mut core = self.core();
        let card = self
            .cards(&mut core, &id)?
            .into_iter()
            .find(|card| card.identity == identity)
            .ok_or_else(|| {
                api::Error::new(
                    api::code::NOT_FOUND,
                    "that identity has no card in the channel",
                )
            })?;
        result(card)
    }

    /// What the group channels the acting identity is a member of hold
    /// about `identity`, assembled as a client of a daemon without
    /// `participant_get` assembles it.
    fn participant_get(&self, identity: &str) -> Result<Value, api::Error> {
        use airc_api::{lists::Roster, participant};
        let identity = text::identity(&identity_arg(identity, "identity")?);
        let mut core = self.core();
        let ids = self.scoped_channels(&core)?;
        let mut channels = Vec::with_capacity(ids.len());
        let mut snapshots = Vec::new();
        for id in &ids {
            let channel = self.channel_info(&mut core, id);
            if participant::shared(&channel) {
                let roster = Roster {
                    members: self.members(&mut core, id)?,
                    cards: self.cards(&mut core, id)?,
                    statuses: self.statuses(&mut core, id)?,
                };
                snapshots.push(participant::Snapshot {
                    channel: channel.clone(),
                    roster,
                });
            }
            channels.push(channel);
        }
        let me = text::identity(&self.me);
        result(participant::assemble(&identity, &me, &channels, &snapshots))
    }

    fn cards(&self, core: &mut Core, id: &ChannelId) -> Result<Vec<api::Card>, api::Error> {
        let items = core
            .node
            .read(&self.me, id, 0, usize::MAX)
            .map_err(super::node_error)?;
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
                        kind: card.kind.into(),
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

    pub(super) fn avatar_get(&self, token: &str, identity: &str) -> Result<Value, api::Error> {
        let id = super::channel(token)?;
        let identity = super::identity_arg(identity, "identity")?;
        let mut core = self.core();
        let avatar = core
            .node
            .latest_card(&self.me, &id, &identity)
            .map_err(super::node_error)?
            .and_then(|card| card.avatar)
            .ok_or_else(|| {
                api::Error::new(api::code::NOT_FOUND, "that identity's card has no avatar")
            })?;
        result(api::AvatarData {
            identity: text::identity(&identity),
            info: avatar_info(&avatar),
            data: text::hex(&avatar.bytes),
        })
    }

    pub(super) fn status_list(&self, token: &str) -> Result<Value, api::Error> {
        let id = super::channel(token)?;
        let statuses = self.statuses(&mut self.core(), &id)?;
        Ok(serde_json::json!({ "statuses": statuses }))
    }

    /// The current status of each identity in the channel `id`.
    fn statuses(
        &self,
        core: &mut Core,
        id: &ChannelId,
    ) -> Result<Vec<api::MemberStatus>, api::Error> {
        let at = now();
        Ok(core
            .node
            .statuses(&self.me, id)
            .map_err(super::node_error)?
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
            .collect())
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
            core.advertise_name(&self.main, self.advertise_name);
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

    /// Writes one revision of the profile's card or status, `what`, in
    /// `id`. True once the channel holds it, or when retrying cannot
    /// succeed and the channel keeps its earlier revision; false when a
    /// later tick can retry.
    fn publish_revision(
        &self,
        core: &mut Core,
        id: &ChannelId,
        body: Result<Body, api::Error>,
        key: IdemKey,
        at: u64,
        what: &str,
    ) -> bool {
        let written = body.and_then(|body| {
            core.node
                .author(&self.main, id, body, Some(key), at)
                .map_err(super::node_error)
        });
        match written {
            Ok(_) => true,
            Err(error) if !error.retryable => {
                let channel = text::channel(id);
                tracing::warn!(%channel, %error.message, "profile {what} not published");
                true
            }
            Err(_) => false,
        }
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
                let body = card_body(&core.identity, &card).map(Body::Card);
                let key = revision_key(nonce, b'c', revision);
                if self.publish_revision(core, &id, body, key, at, "card") {
                    held.card = revision;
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
                    let key = revision_key(nonce, b's', revision);
                    if self.publish_revision(core, &id, body, key, at, "status") {
                        held.status = revision;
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
}

#[cfg(test)]
mod behaviour;
