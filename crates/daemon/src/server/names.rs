//! Advertised names: the primary identity's signed name in contact tokens,
//! invitations, and the name advertisement frame, and the name shown for
//! each peer.

use std::collections::BTreeSet;

use airc_crypto::PublicKey;
use airc_net::PeerId;
use airc_proto::{ChannelId, SignedName};

use super::{Core, Shared, api, now, text};

impl Core {
    /// The primary identity's advertised name: the display name of the
    /// profile card and its revision, when the name passes the check of a
    /// signed name.
    fn profile_name(&self) -> Option<(&str, u64)> {
        let card = self.profile.card.as_ref()?;
        SignedName::check_name(&card.display_name).ok()?;
        Some((card.display_name.as_str(), self.profile.card_revision))
    }

    /// The profile name of `me` signed for a token, or `None` when `me` is
    /// not the primary identity `main` or has no name. The signature is
    /// kept until the profile name changes, so tokens stay the same.
    pub(super) fn token_name(&mut self, me: &PublicKey, main: &PublicKey) -> Option<SignedName> {
        if me != main {
            return None;
        }
        let (name, revision) = self.profile_name()?;
        if let Some(held) = &self.token_name
            && held.identity == *me
            && held.name == name
            && held.revision == revision
        {
            return Some(held.clone());
        }
        let signed = self.node.sign_name(me, name, revision).ok()?;
        self.token_name = Some(signed.clone());
        Some(signed)
    }

    /// Gives the node the name to advertise in the name advertisement
    /// frame: the profile name of `main` when `enabled`, none otherwise.
    pub(super) fn advertise_name(&mut self, main: &PublicKey, enabled: bool) {
        let name = enabled
            .then(|| self.profile_name())
            .flatten()
            .map(|(name, revision)| (name.to_owned(), revision));
        let name = name
            .as_ref()
            .map(|(name, revision)| (main, name.as_str(), *revision));
        if let Err(error) = self.node.set_advertised_name(name) {
            tracing::warn!(%error, "the name to advertise was refused");
        }
    }
}

/// What naming peers needs from the channels the acting identity reads,
/// gathered once per request.
pub(super) struct NameLookup {
    channels: Vec<ChannelId>,
    /// Identities admitted as sub-identities in any of those channels.
    subs: BTreeSet<PublicKey>,
}

impl NameLookup {
    pub(super) fn new(core: &mut Core) -> Self {
        let channels: Vec<ChannelId> = core.node.channels().cloned().collect();
        let mut subs = BTreeSet::new();
        for id in &channels {
            if let Ok(members) = core.node.members(id) {
                subs.extend(
                    members
                        .into_iter()
                        .filter(|(_, member)| member.issuer.is_some())
                        .map(|(identity, _)| identity),
                );
            }
        }
        Self { channels, subs }
    }

    /// The display name of `identity`'s latest card, by its timestamp, in
    /// a channel `me` reads.
    fn card_name(&self, core: &mut Core, me: &PublicKey, identity: &PublicKey) -> Option<String> {
        self.channels
            .iter()
            .filter_map(|id| core.node.latest_card_at(me, id, identity).ok().flatten())
            .max_by_key(|(_, timestamp_ms)| *timestamp_ms)
            .map(|(card, _)| card.display_name)
    }
}

impl Shared {
    /// The name shown for `peer`: a card, in a channel the acting identity
    /// reads, of the identity the endpoint advertised a name for or of an
    /// identity it proved a binding for, before the name the endpoint
    /// advertised. A sub-identity's card never names an endpoint: its
    /// issuer's daemon is the endpoint, and the sub-identity's name stays
    /// in its channel.
    pub(super) fn peer_name(
        &self,
        core: &mut Core,
        lookup: &NameLookup,
        peer: &PeerId,
    ) -> Option<api::PeerName> {
        let advertised = core.node.peer_name(peer).cloned();
        let mut identities: Vec<PublicKey> = advertised
            .iter()
            .map(|name| name.identity.clone())
            .collect();
        identities.extend(core.node.peer_identities(peer, now()).cloned());
        identities.retain(|identity| !lookup.subs.contains(identity));
        for identity in identities {
            if let Some(name) = lookup.card_name(core, &self.me, &identity) {
                return Some(api::PeerName {
                    identity: text::identity(&identity),
                    name,
                    name_source: api::NameSource::Card,
                });
            }
        }
        advertised.map(|name| api::PeerName {
            identity: text::identity(&name.identity),
            name: name.name,
            name_source: api::NameSource::Advertised,
        })
    }
}
