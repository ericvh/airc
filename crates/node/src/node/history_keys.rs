//! Keys of a predecessor's epochs, delivered to the seats of its successor.
//!
//! A seat is entitled to an epoch's keys when, at the certified ACL
//! frontier, a member of the source belonging to the seat's owner could
//! read the epoch. Every such member holds the control keys; content keys
//! follow the member's history access, earlier keys of a rotated seat
//! included. Admission to the successor alone entitles to nothing.
//!
//! A holder writes the keys as [`Body::HistoryKeys`] in the successor: a
//! control entry with a wrap to the seat's KEM key. The recipient installs a
//! key only once it opens a held source envelope of that epoch, so that a
//! wrong key cannot take the place of the right one.

use std::collections::BTreeSet;

use airc_crypto::PublicKey;
use airc_proto::migration::{MigrationId, MigrationOwner};
use airc_proto::{Body, Chain, ChannelId, EpochKeys, IdemKey, KeyBundle, MsgId, Slot, Wrap};

use super::Node;
use super::authoring::DraftKind;

/// Most epochs one delivery carries.
const MAX_EPOCHS_PER_DELIVERY: usize = 64;

/// What one owner may hold of a source's epochs.
struct Entitlement {
    /// Whether the owner had a member at the cut, which holds every
    /// epoch's control key.
    control: bool,
    /// Epochs whose content a member of the owner could read.
    content: BTreeSet<MsgId>,
}

impl Entitlement {
    fn keys(&self, epoch: &MsgId, held: &EpochKeys) -> Option<EpochKeys> {
        if !self.control {
            return None;
        }
        Some(if self.content.contains(epoch) {
            held.clone()
        } else {
            held.control_only()
        })
    }
}

impl Node {
    /// Delivers to the successor seat whose identity is `recipient` the keys
    /// of `source` epochs that local identity `me` holds and the seat's owner
    /// is entitled to, in entries of at most 64 epochs. Retry keys derived
    /// from the cutover, the seat, and the epochs make a repeat write
    /// nothing. Returns the entries written.
    pub fn deliver_history(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        recipient: &PublicKey,
        now_ms: u64,
    ) -> crate::Result<Vec<MsgId>> {
        let (migration, roster, frontier) = self
            .cutovers
            .parts(source)
            .ok_or_else(|| self.closed_channel(source))?;
        let (migration, successor) = (migration.clone(), roster.successor().clone());
        let seat = roster
            .seats()
            .iter()
            .find(|seat| seat.identity == *recipient)
            .cloned()
            .ok_or(airc_proto::Error::Invalid(
                "the recipient holds no seat of the successor",
            ))?;
        let frontier = frontier.to_vec();
        let entitlement = self.entitlement(source, &frontier, &seat.owner)?;
        let held = self
            .channels
            .get(source)
            .ok_or(crate::Error::UnknownChannel)?
            .held_keys(me);
        let deliverable: Vec<(MsgId, EpochKeys)> = held
            .iter()
            .filter_map(|(epoch, keys)| Some((epoch.clone(), entitlement.keys(epoch, keys)?)))
            .collect();
        let mut written = Vec::new();
        for chunk in deliverable.chunks(MAX_EPOCHS_PER_DELIVERY) {
            let idem = self.delivery_key(&migration, recipient, chunk)?;
            if let Some(existing) = self.existing(me, &successor, Some(idem))? {
                written.push(existing);
                continue;
            }
            let draft = self.draft(me, &successor, DraftKind::Next)?;
            let slot = draft.slot(me, &successor);
            let bundle = KeyBundle {
                fresh: None,
                earlier: chunk.to_vec(),
            };
            let wrap = Wrap::seal(
                slot,
                recipient,
                &seat.kem_key,
                &bundle,
                &self.registry,
                &mut *self.entropy,
            )?;
            let body = Body::HistoryKeys {
                source: source.clone(),
                cutover: migration.clone(),
                wrap,
            };
            written.push(self.commit_sealed(me, &successor, draft, body, idem, now_ms)?);
        }
        self.absorb_history(&successor);
        Ok(written)
    }

    /// The `source` epochs local identity `me`, a seat of its successor, is
    /// entitled to and does not hold in full.
    pub fn missing_history(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
    ) -> crate::Result<Vec<MsgId>> {
        let (_, roster, frontier) = self
            .cutovers
            .parts(source)
            .ok_or_else(|| self.closed_channel(source))?;
        let Some(owner) = roster
            .seats()
            .iter()
            .find(|seat| seat.identity == *me)
            .map(|seat| seat.owner.clone())
        else {
            return Ok(Vec::new());
        };
        let frontier = frontier.to_vec();
        let entitlement = self.entitlement(source, &frontier, &owner)?;
        let replica = self
            .channels
            .get(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let held: std::collections::BTreeMap<MsgId, EpochKeys> =
            replica.held_keys(me).into_iter().collect();
        Ok(replica
            .epoch_recipients()
            .keys()
            .filter(|epoch| {
                entitlement.control
                    && match held.get(*epoch) {
                        None => true,
                        Some(keys) => {
                            entitlement.content.contains(*epoch) && keys.content.is_none()
                        }
                    }
            })
            .cloned()
            .collect())
    }

    /// Installs history keys after entries arrive in a successor, whose
    /// deliveries they may be, or in its source, whose envelopes can
    /// check keys delivered before.
    pub(super) fn absorb_history_around(&mut self, channel: &ChannelId) {
        let successor = match self.cutovers.parts(channel) {
            Some((_, roster, _)) => roster.successor().clone(),
            None => channel.clone(),
        };
        self.absorb_history(&successor);
    }

    /// Installs the history keys delivered in `successor` to local
    /// identities, once each key opens a held source envelope. Deliveries
    /// with keys that cannot be checked yet are tried again later.
    pub(super) fn absorb_history(&mut self, successor: &ChannelId) {
        let Some(source) = self.cutovers.predecessor(successor).cloned() else {
            return;
        };
        let Some((migration, roster, frontier)) = self.cutovers.parts(&source) else {
            return;
        };
        let (migration, roster, frontier) = (migration.clone(), roster.clone(), frontier.to_vec());
        let locals: Vec<PublicKey> = self.locals.keys().cloned().collect();
        let registry = self.registry.clone();
        let Some(replica) = self.channels.get_mut(successor) else {
            return;
        };
        let ids: Vec<MsgId> = replica
            .valid_ids()
            .into_iter()
            .filter(|id| !self.history_absorbed.contains(id))
            .collect();
        let mut deliveries = Vec::new();
        for id in ids {
            for local in &locals {
                let Some(Body::HistoryKeys {
                    source: delivered,
                    cutover,
                    wrap,
                }) = replica.body_for(local, &id, &registry)
                else {
                    continue;
                };
                let Some(entry) = replica.entry(&id) else {
                    continue;
                };
                if delivered == source && cutover == migration && wrap.recipient == *local {
                    deliveries.push((id.clone(), local.clone(), entry.envelope.clone(), wrap));
                }
            }
        }
        for (id, local, envelope, wrap) in deliveries {
            let Some(secret) = self.kem_secrets.get(&local) else {
                continue;
            };
            let slot = Slot {
                channel: successor,
                author: &envelope.author,
                seq: envelope.seq,
            };
            let Ok(bundle) = wrap.open(slot, secret, &self.registry) else {
                self.history_absorbed.insert(id);
                continue;
            };
            let Some(owner) = roster
                .seats()
                .iter()
                .find(|seat| seat.identity == local)
                .map(|seat| seat.owner.clone())
            else {
                self.history_absorbed.insert(id);
                continue;
            };
            let Ok(entitlement) = self.entitlement(&source, &frontier, &owner) else {
                continue;
            };
            let Some(replica) = self.channels.get_mut(&source) else {
                continue;
            };
            let mut unchecked = false;
            let mut installed = false;
            for (epoch, delivered) in bundle.earlier {
                let Some(allowed) = entitlement.keys(&epoch, &delivered) else {
                    continue;
                };
                let (install, wait) = checked(replica, &epoch, &allowed, &registry);
                if let Some(keys) = install {
                    installed |= replica.install_keys(&local, &epoch, keys);
                }
                unchecked |= wait;
            }
            if installed {
                let readable = replica.refresh_dirty(&self.kem_secrets, &registry);
                self.record_readable_streams(&source, readable);
            }
            if !unchecked {
                self.history_absorbed.insert(id);
            }
        }
    }

    fn entitlement(
        &mut self,
        source: &ChannelId,
        frontier: &[MsgId],
        owner: &MigrationOwner,
    ) -> crate::Result<Entitlement> {
        let replica = self
            .channels
            .get_mut(source)
            .ok_or(crate::Error::UnknownChannel)?;
        let epochs = replica.epoch_recipients().clone();
        let seats = replica.migration_seats(frontier);
        let members = replica.members_at(frontier);
        let belongs = |key: &PublicKey| {
            self.contacts
                .migration_owner(key)
                .is_ok_and(|(held, _)| held == *owner)
        };
        let mine: Vec<&PublicKey> = seats
            .iter()
            .filter(|seat| belongs(&seat.owner))
            .map(|seat| &seat.identity)
            .collect();
        let content = epochs
            .iter()
            .filter(|(_, recipients)| {
                mine.iter().any(|identity| match members.get(*identity) {
                    Some(member) => member.reads_epoch(identity, recipients),
                    // A direct party reads every epoch.
                    None => source.is_direct(),
                })
            })
            .map(|(epoch, _)| epoch.clone())
            .collect();
        Ok(Entitlement {
            control: !mine.is_empty(),
            content,
        })
    }

    /// The retry key of the delivery of `chunk` to `recipient`.
    fn delivery_key(
        &self,
        migration: &MigrationId,
        recipient: &PublicKey,
        chunk: &[(MsgId, EpochKeys)],
    ) -> crate::Result<IdemKey> {
        let suite = self.registry.get(migration.0.suite)?;
        let mut parts: Vec<&[u8]> = vec![
            b"airc/history-delivery/v1",
            &migration.0.bytes,
            &recipient.bytes,
        ];
        for (epoch, keys) in chunk {
            parts.push(&epoch.0.bytes);
            parts.push(if keys.content.is_some() { b"c" } else { b"-" });
        }
        let digest = suite.hash(&parts);
        let mut key = [0u8; 16];
        key.copy_from_slice(&digest.bytes[..16]);
        Ok(IdemKey(key))
    }
}

/// What a replica can tell of delivered keys from the source envelopes it
/// holds: the part to install, and whether any part could not be checked.
///
/// A control key is checked against a held control entry of its epoch. An
/// epoch with no control entry held keeps its control key unchecked unless
/// the content key opens a held content entry: the sender then shows it
/// held the epoch's keys, and both are installed.
fn checked(
    replica: &crate::channel::Channel,
    epoch: &MsgId,
    keys: &EpochKeys,
    registry: &airc_crypto::Registry,
) -> (Option<EpochKeys>, bool) {
    let content = keys
        .content
        .as_ref()
        .and_then(|_| replica.opens(epoch, Chain::Content, keys, registry));
    match (
        replica.opens(epoch, Chain::Control, keys, registry),
        content,
    ) {
        (Some(false), _) => (None, false),
        (Some(true), None) if keys.content.is_some() => (Some(keys.control_only()), true),
        (Some(true), Some(true) | None) => (Some(keys.clone()), false),
        (Some(true), Some(false)) => (Some(keys.control_only()), false),
        (None, Some(true)) => (Some(keys.clone()), false),
        (None, Some(false)) => (None, false),
        (None, None) => (None, true),
    }
}
