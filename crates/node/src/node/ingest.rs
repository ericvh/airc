//! Envelope ingest from the network and journal replay.

use airc_net::PeerId;
use airc_proto::{AclOp, Body, ChannelId, Envelope, MsgId, Peeked, Signed};

use super::Node;
use super::quota::QuotaAction;
use crate::channel::{Channel, EntrySource, Incoming, Outcome, Reject};

/// What became of one envelope offered to the node, reported in the
/// diagnostics of each received batch.
pub(super) enum Arrived {
    /// Passed over before the replica judged it, and why.
    Skipped(&'static str),
    /// Judged by the replica, with the entries it stored, including held
    /// back ones it released.
    Judged(&'static str, usize),
}

pub(super) enum Arrival<'a> {
    Network {
        from: &'a PeerId,
        now_ms: u64,
    },
    /// From a journal the node did not write itself, verified as from
    /// the network.
    Journal(Option<u64>),
    /// Restored from this node's own journal, which it wrote only after
    /// verifying the entry: not verified again (ADR 0089).
    /// As `Written`, of an entry restored from its row, whose ID the row
    /// is stored under: not hashed again (ADR 0089).
    Saved(Option<u64>, &'a MsgId),
    Written(Option<u64>),
    HistoryImport,
}

impl Node {
    pub(super) fn on_envelope(
        &mut self,
        signed: Signed<Envelope>,
        arrival: Arrival<'_>,
    ) -> Arrived {
        let history_import = matches!(arrival, Arrival::HistoryImport);
        let written = matches!(arrival, Arrival::Written(_) | Arrival::Saved(..));
        let known = match arrival {
            Arrival::Saved(_, id) => Some(id.0.clone()),
            _ => None,
        };
        let (source, network) = match arrival {
            Arrival::Network { from, now_ms } => (EntrySource::Peer(now_ms), Some((from, now_ms))),
            Arrival::Journal(arrived_ms)
            | Arrival::Written(arrived_ms)
            | Arrival::Saved(arrived_ms, _) => (EntrySource::Journal(arrived_ms), None),
            Arrival::HistoryImport => (EntrySource::Journal(None), None),
        };
        // Every check up to the signature reads the unverified header. A
        // drop changes no state, and a copy whose fields differ is another
        // entry, so the costly signature check runs only for an entry that
        // would be stored (ADR 0089). A copy of an entry held with its
        // signature is recognised by its ID.
        let peeked = match known {
            Some(id) => signed.peek_known(id),
            None => signed.peek(&self.registry),
        };
        let Ok(peeked) = peeked else {
            return Arrived::Skipped("malformed");
        };
        let header = peeked.value();
        let channel = header.channel.clone();
        let peeked_id = MsgId(peeked.id().clone());
        if self.require_not_deleted(&channel).is_err() {
            return Arrived::Skipped("channel deleted");
        }
        if (network.is_some() || history_import) && self.holds_signed(&peeked) {
            return Arrived::Skipped("already held");
        }
        if history_import
            && self
                .channels
                .get(&channel)
                .is_some_and(|replica| !replica.expects_archive_entry(&peeked_id, header))
        {
            return Arrived::Skipped("not in the archive");
        }
        if network.is_some() {
            if !self.mailbox_tracks(&channel) {
                return Arrived::Skipped("channel not tracked");
            }
            if self.mailbox {
                let Some(replica) = self.channels.get_mut(&channel) else {
                    return Arrived::Skipped("channel not tracked");
                };
                if !matches!(header.body, Body::Acl(_))
                    && !replica.allows_authenticated_mailbox(
                        self.transport,
                        &self.peer.0,
                        self.mailbox_key.as_ref(),
                    )
                {
                    return Arrived::Skipped("mailbox not authorized");
                }
            } else if let Some(sub) = &header.sub
                && !self.interested_in(&channel, sub)
            {
                return Arrived::Skipped("sub-channel not requested");
            }
            if let Some(reject) = self
                .channels
                .get(&channel)
                .and_then(|replica| replica.refuses_from_peer(&peeked_id, header))
            {
                return Arrived::Skipped(match reject {
                    Reject::OutsideRetention => "outside retention",
                    Reject::OutsideArchive => "outside the archive",
                    _ => "author forked",
                });
            }
        }
        // The owner whose allowance the envelope counts against, asked
        // before verification and charged only once the entry is stored.
        // An entry of a non-member is not metered: it is refused or held
        // back, and the number held back is bounded.
        let mut charge = None;
        if let (Some((_, now_ms)), Some(replica)) = (network, self.channels.get_mut(&channel))
            && replica.entry(&peeked_id).is_none()
            && let Some(member) = replica.member(&header.author)
        {
            let owner = member.owner;
            let bytes = signed.payload().len() as u64;
            if !self.admit(&channel, &owner, bytes, now_ms, QuotaAction::Check) {
                return Arrived::Skipped("over quota");
            }
            charge = Some((owner, bytes, now_ms));
        }
        let opened = if written {
            Envelope::reopen_peeked(peeked, &self.registry)
        } else {
            Envelope::open_peeked(peeked, &self.registry)
        };
        let Ok(mut verified) = opened else {
            return Arrived::Skipped("signature invalid");
        };
        // A member's entries share its key's bytes instead of each holding
        // a decoded copy: 2 KB per hybrid entry (ADR 0089).
        if let Some(key) = self
            .channels
            .get_mut(&channel)
            .and_then(|replica| replica.member_key(&verified.envelope.author))
        {
            verified.envelope.author = key;
        }
        let incoming = Incoming::opened(signed, verified, source);
        if matches!(source, EntrySource::Journal(_)) {
            self.prepare_replay(incoming.envelope());
        }
        let id = incoming.id().clone();
        if !self.channels.contains_key(&channel) {
            // A direct channel opens on first contact if it is ours, or with
            // its first key operation if it was joined.
            let author = &incoming.envelope().author;
            let mine = self.locals.keys().find(|local| {
                ChannelId::direct(local, author, &self.registry).is_ok_and(|id| id == channel)
            });
            let parties = match mine {
                Some(mine) => (mine.clone(), author.clone()),
                None if self.awaited_direct.contains(&channel) => {
                    let Some(parties) = direct_parties(incoming.envelope(), &self.registry) else {
                        return Arrived::Skipped("direct channel unknown");
                    };
                    parties
                }
                None => return Arrived::Skipped("direct channel unknown"),
            };
            self.awaited_direct.remove(&channel);
            self.channels.insert(
                channel.clone(),
                Channel::direct(channel.clone(), parties.0, parties.1),
            );
        }
        let replica = self.channels.get_mut(&channel).expect("replica exists");
        let no_keys = std::collections::BTreeMap::new();
        let keys = if self.replay_deletions.contains(&channel) {
            &no_keys
        } else {
            &self.kem_secrets
        };
        let ingested = replica.ingest(incoming, &self.registry, keys);
        if self.mailbox
            && let Some((_, now_ms)) = network
        {
            replica.note_mailbox_transfer(ingested.accepted.len() as u64, 0, now_ms);
        }
        let archived_fork = replica.is_archived() && !ingested.forked.is_empty();
        // Only a stored entry uses up allowance: one that is refused or
        // held back can be sent again by anyone, at no cost to its author.
        if let Some((owner, bytes, now_ms)) = charge
            && ingested.accepted.contains(&id)
        {
            self.admit(&channel, &owner, bytes, now_ms, QuotaAction::Charge);
        }
        if network.is_some() {
            if archived_fork {
                self.invalidate_archive_streams(&channel);
            } else {
                self.record_readable_streams(&channel, ingested.readable);
            }
        }
        let replay_peer;
        let from = match network {
            Some((from, _)) => from,
            None => {
                replay_peer = self.peer.clone();
                &replay_peer
            }
        };
        self.push(
            &channel,
            &ingested.accepted,
            Some(from),
            network.map(|(_, now_ms)| now_ms),
        );
        for author in &ingested.forked {
            self.announce_fork(&channel, author, Some(from));
        }
        if network.is_some() && !ingested.accepted.is_empty() {
            self.absorb_history_around(&channel);
        }
        let judged = match ingested.outcome {
            Outcome::Accepted => "stored",
            Outcome::Duplicate => "duplicate",
            Outcome::Pending => "held back",
            Outcome::Rejected(reject) => {
                tracing::trace!(?reject, "envelope refused");
                "refused"
            }
            Outcome::Fork => "fork",
        };
        Arrived::Judged(judged, ingested.accepted.len())
    }

    /// Whether a replica holds the entry `peeked` names, with a signature,
    /// and with its body unless `peeked` carries none either. The ID
    /// covers the domain and the whole signed header, so an equal ID is
    /// the same entry, which was verified when it was stored.
    fn holds_signed(&self, peeked: &Peeked<'_, Envelope>) -> bool {
        self.channels
            .get(&peeked.value().channel)
            .and_then(|replica| replica.entry(&MsgId(peeked.id().clone())))
            .is_some_and(|entry| {
                entry.is_signed() && (entry.envelope.has_body() || !peeked.value().has_body())
            })
    }

    fn prepare_replay(&mut self, envelope: &Envelope) {
        if envelope.channel.is_direct() {
            // A held direct channel starts with a key operation, which names
            // both parties. The other party may have written it, and this
            // node may be a party or only have joined the channel.
            if !self.channels.contains_key(&envelope.channel)
                && let Some((a, b)) = direct_parties(envelope, &self.registry)
            {
                self.awaited_direct.remove(&envelope.channel);
                self.channels.insert(
                    envelope.channel.clone(),
                    Channel::direct(envelope.channel.clone(), a, b),
                );
            }
            return;
        }
        self.join(&envelope.channel);
    }
}

/// The two parties of a direct channel that `envelope`, a key operation in
/// it, names: its author and the other recipient, when their keys derive
/// the channel.
fn direct_parties(
    envelope: &Envelope,
    registry: &airc_crypto::Registry,
) -> Option<(airc_crypto::PublicKey, airc_crypto::PublicKey)> {
    let Body::Acl(AclOp::Rekey(keys)) = &envelope.body else {
        return None;
    };
    let other = keys
        .recipients()
        .filter_map(airc_proto::Recipient::key)
        .find(|r| **r != envelope.author)?;
    ChannelId::direct(&envelope.author, other, registry)
        .is_ok_and(|id| id == envelope.channel)
        .then(|| (envelope.author.clone(), other.clone()))
}
