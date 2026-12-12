//! Applied channel cutovers: the certified boundary that closes a source
//! channel, the successor it names, and disputes between certified cutovers.
//!
//! A cutover is journaled first and applied when the record is replayed, as
//! migration locks are. Its evidence is kept as received, so that a replica
//! can pass it on and a restart can apply it again.

use std::collections::BTreeMap;

use airc_crypto::{PublicKey, Registry};
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationHistory, MigrationId, MigrationRoster,
    MigrationStanding, SuccessorActivation,
};
use airc_proto::{ChannelId, IdemKey};
use serde::{Deserialize, Serialize};

use super::authoring::{SUCCESSOR_GRANT_DOMAIN, derived_idem};
use super::{ChannelTerms, MemberAdmission, Node, Stored};
use crate::channel::MigrationStage;

/// The evidence of one certified cutover, each part in its detached format.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CutoverEvidence {
    /// [`MigrationCertificate::to_bytes`].
    pub certificate: Vec<u8>,
    /// [`MigrationHistory::to_bytes`].
    pub history: Vec<u8>,
    /// [`MigrationRoster::to_bytes`].
    pub roster: Vec<u8>,
    /// [`MigrationBootstrap::to_bytes`] of the source's first policy, when
    /// the replica that applied the cutover pinned the policy from it or
    /// was given it. A replica without the pin can then authenticate the
    /// electorate.
    pub bootstrap: Option<Vec<u8>>,
}

impl CutoverEvidence {
    /// Encodes the three parts of a cutover.
    pub fn new(
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
        roster: &MigrationRoster,
        bootstrap: Option<&MigrationBootstrap>,
    ) -> crate::Result<Self> {
        Ok(Self {
            certificate: certificate.to_bytes()?,
            history: history.to_bytes()?,
            roster: roster.to_bytes()?,
            bootstrap: bootstrap.map(MigrationBootstrap::to_bytes).transpose()?,
        })
    }

    /// Decodes the three parts without verifying them against a replica.
    pub fn decode(
        &self,
        registry: &Registry,
    ) -> crate::Result<(MigrationCertificate, MigrationHistory, MigrationRoster)> {
        Ok((
            MigrationCertificate::from_bytes(&self.certificate)?,
            MigrationHistory::from_bytes(&self.history, registry)?,
            MigrationRoster::from_bytes(&self.roster, registry)?,
        ))
    }
}

/// What a replica knows of a source channel's succession.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Succession {
    /// The applied cutover.
    pub migration: MigrationId,
    /// The channel that takes the source's place.
    pub successor: ChannelId,
    /// True when another certified cutover for the same source is known.
    /// The source then stays closed at the applied boundary, and no
    /// successor is activated.
    pub disputed: bool,
}

struct Applied {
    successor: ChannelId,
    parts: CutoverParts,
    evidence: CutoverEvidence,
}

/// What a node needs of an undisputed applied cutover to act on it.
#[derive(Clone)]
pub(super) struct CutoverParts {
    pub(super) id: MigrationId,
    pub(super) roster: MigrationRoster,
    /// The certified ACL frontier of the source.
    pub(super) frontier: Vec<airc_proto::MsgId>,
}

/// The cutovers a node applied, by source channel.
#[derive(Default)]
pub(super) struct Cutovers {
    applied: BTreeMap<ChannelId, Applied>,
    /// Further certified cutovers of a source that already has one.
    disputed: BTreeMap<ChannelId, Vec<(MigrationId, CutoverEvidence)>>,
}

impl Cutovers {
    /// Every evidence held, applied cutovers first, in the order a restore
    /// applies them again.
    pub(super) fn snapshot(&self) -> Vec<&CutoverEvidence> {
        self.applied
            .values()
            .map(|applied| &applied.evidence)
            .chain(
                self.disputed
                    .values()
                    .flatten()
                    .map(|(_, evidence)| evidence),
            )
            .collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.applied.is_empty() && self.disputed.is_empty()
    }

    /// The cutovers held for `source` with their evidence, applied first.
    fn held(&self, source: &ChannelId) -> impl Iterator<Item = (&MigrationId, &CutoverEvidence)> {
        self.applied
            .get(source)
            .map(|applied| (&applied.parts.id, &applied.evidence))
            .into_iter()
            .chain(
                self.disputed
                    .get(source)
                    .into_iter()
                    .flatten()
                    .map(|(id, evidence)| (id, evidence)),
            )
    }

    /// The IDs of the cutovers held for `source`, applied first.
    pub(super) fn ids(&self, source: &ChannelId) -> Vec<MigrationId> {
        self.held(source).map(|(id, _)| id.clone()).collect()
    }

    /// The evidence of one held cutover of `source`.
    pub(super) fn evidence(
        &self,
        source: &ChannelId,
        id: &MigrationId,
    ) -> Option<&CutoverEvidence> {
        self.held(source)
            .find(|(held, _)| *held == id)
            .map(|(_, evidence)| evidence)
    }

    pub(super) fn knows(&self, source: &ChannelId, id: &MigrationId) -> bool {
        self.held(source).any(|(held, _)| held == id)
    }

    pub(super) fn succession(&self, source: &ChannelId) -> Option<Succession> {
        let applied = self.applied.get(source)?;
        Some(Succession {
            migration: applied.parts.id.clone(),
            successor: applied.successor.clone(),
            disputed: self.disputed.contains_key(source),
        })
    }

    pub(super) fn predecessor(&self, successor: &ChannelId) -> Option<&ChannelId> {
        self.applied
            .iter()
            .find(|(source, applied)| {
                applied.successor == *successor && !self.disputed.contains_key(*source)
            })
            .map(|(source, _)| source)
    }

    /// The IDs of every certified cutover of `source` this node holds,
    /// applied or disputed.
    pub(super) fn known(&self, source: &ChannelId) -> impl Iterator<Item = &MigrationId> {
        self.held(source).map(|(id, _)| id)
    }

    /// The parts of an undisputed applied cutover of `source`.
    pub(super) fn undisputed(&self, source: &ChannelId) -> Option<&CutoverParts> {
        self.applied
            .get(source)
            .filter(|_| !self.disputed.contains_key(source))
            .map(|applied| &applied.parts)
    }
}

/// Checks that an activation holds exactly the roster's genesis, signed by
/// its creator seat, and one grant per member seat, with the seat's
/// identity, KEM key, role, and history access, and no delegation chain.
fn check_activation(
    activation: &SuccessorActivation,
    roster: &MigrationRoster,
    registry: &Registry,
) -> crate::Result<()> {
    use airc_proto::{AclOp, Body, Envelope};

    let refused = |reason| crate::Error::from(airc_proto::Error::Invalid(reason));
    let genesis = roster
        .genesis()
        .ok_or_else(|| refused("only a group successor has an activation"))?;
    let mut members: BTreeMap<&PublicKey, &airc_proto::migration::MigrationSeat> = roster
        .seats()
        .iter()
        .filter(|seat| matches!(seat.standing, MigrationStanding::Member { .. }))
        .map(|seat| (&seat.identity, seat))
        .collect();
    let [first, grants @ ..] = activation.envelopes() else {
        return Err(refused("a successor activation holds its genesis"));
    };
    if grants.len() != members.len() {
        return Err(refused(
            "a successor activation holds one grant per member seat",
        ));
    }
    let first = Envelope::open(first, registry)?.envelope;
    match &first.body {
        Body::Acl(AclOp::Create(held, _))
            if *held == genesis && first.author == genesis.creator => {}
        _ => {
            return Err(refused(
                "a successor activation starts with the roster's genesis",
            ));
        }
    }
    for signed in grants {
        let envelope = Envelope::open(signed, registry)?.envelope;
        let Body::Acl(AclOp::Grant(grant)) = &envelope.body else {
            return Err(refused("a successor activation holds only member grants"));
        };
        let seat = members
            .remove(&grant.subject)
            .ok_or_else(|| refused("a successor activation grants a seat the roster lacks"))?;
        let MigrationStanding::Member { role, history } = seat.standing else {
            return Err(refused(
                "a successor activation grants a seat the roster lacks",
            ));
        };
        if envelope.author != genesis.creator
            || grant.kem_key != seat.kem_key
            || grant.role != role
            || grant.history != history
            || !grant.chain.is_empty()
        {
            return Err(refused(
                "a successor activation grant does not match its roster seat",
            ));
        }
    }
    Ok(())
}

impl Node {
    /// Verifies a certified cutover against this replica, as
    /// [`Node::verify_migration`] does without the contract precondition of
    /// voting, and returns the records that apply it: the pin of the
    /// source's first policy from `bootstrap` when the source has none,
    /// then the cutover. Append the records, then replay them in order with
    /// [`Node::restore`]. A cutover already known needs no record. A second
    /// certified cutover of the same source is recorded too: it marks the
    /// succession disputed.
    ///
    /// What changed after the votes does not stop the cutover: keys an
    /// owner rotated from still count for its approvals, voting authority,
    /// and seats, and an author's fork at or below its head is accepted
    /// when the held branch is the certified one. A `bootstrap` must
    /// authenticate the source's pinned policy, if it has one. The cutover
    /// record carries the bootstrap kept with the pin, or else `bootstrap`.
    pub fn apply_migration(
        &mut self,
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
        roster: &MigrationRoster,
        bootstrap: Option<&MigrationBootstrap>,
    ) -> crate::Result<Vec<Stored>> {
        self.require_migration_authority()?;
        let proposal = certificate.proposal();
        if let Err(deleted) = self.require_not_deleted(&proposal.source) {
            if self
                .verify_migration_certificate(certificate)
                .is_ok_and(|id| self.cutovers.knows(&proposal.source, &id))
            {
                return Ok(Vec::new());
            }
            return Err(deleted);
        }
        let pinned = self.migrations.policy(&proposal.source).cloned();
        let mut records = Vec::new();
        if let Some(bootstrap) = bootstrap {
            if bootstrap.policy().source() != &proposal.source
                || pinned
                    .as_ref()
                    .is_ok_and(|policy| policy != bootstrap.policy())
            {
                return Err(airc_proto::Error::Invalid(
                    "migration bootstrap does not authenticate the pinned policy",
                )
                .into());
            }
            records.extend(self.pin_bootstrap(bootstrap, MigrationStage::Applying)?);
        }
        let policy =
            pinned.or_else(|unpinned| bootstrap.map(|b| b.policy().clone()).ok_or(unpinned))?;
        let id = self.verify_certificate_under(certificate, &policy)?;
        self.check_migration_source(proposal, history, MigrationStage::Applying)?;
        self.check_roster(proposal, roster, MigrationStage::Applying)?;
        if !self.cutovers.knows(&proposal.source, &id) {
            let kept = self.migrations.evidence(&proposal.source).or(bootstrap);
            records.push(Stored::MigrationCutover(CutoverEvidence::new(
                certificate,
                history,
                roster,
                kept,
            )?));
        }
        Ok(records)
    }

    /// The evidence of a held cutover as this replica passes it on: with
    /// the bootstrap kept with the source's pin when the evidence holds
    /// none, such as evidence applied before the bootstrap was kept.
    pub(super) fn served_evidence(
        &self,
        source: &ChannelId,
        id: &MigrationId,
    ) -> Option<CutoverEvidence> {
        let mut evidence = self.cutovers.evidence(source, id)?.clone();
        if evidence.bootstrap.is_none() {
            evidence.bootstrap = self
                .migrations
                .evidence(source)
                .and_then(|bootstrap| bootstrap.to_bytes().ok());
        }
        Some(evidence)
    }

    /// Checks what a replica can check of a cutover whose successor suite
    /// it lacks: the certificate under the pinned policy, or under the first
    /// policy that `bootstrap` authenticates, and the history against this
    /// replica. Pins nothing and applies nothing: the roster and the
    /// successor need the missing suite.
    pub(super) fn authenticate_cutover_source(
        &self,
        certificate: &MigrationCertificate,
        history: &MigrationHistory,
        bootstrap: Option<&MigrationBootstrap>,
    ) -> crate::Result<MigrationId> {
        self.require_migration_authority()?;
        let proposal = certificate.proposal();
        self.require_not_deleted(&proposal.source)?;
        let id = match self.migrations.policy(&proposal.source) {
            Ok(policy) => self.verify_certificate_under(certificate, policy)?,
            Err(unpinned) => {
                let bootstrap = bootstrap
                    .filter(|b| b.policy().source() == &proposal.source)
                    .ok_or(unpinned)?;
                self.verify_bootstrap(bootstrap, MigrationStage::Applying)?;
                self.verify_certificate_under(certificate, bootstrap.policy())?
            }
        };
        self.check_migration_source(proposal, history, MigrationStage::Applying)?;
        Ok(id)
    }

    /// Applies a journaled cutover: closes its source at the certified
    /// boundary, or marks the succession disputed when another cutover of
    /// the source is applied.
    pub(super) fn restore_cutover(&mut self, evidence: CutoverEvidence) -> crate::Result<()> {
        let (certificate, history, roster) = evidence.decode(&self.registry)?;
        let proposal = certificate.proposal();
        let id = proposal.id(&self.registry)?;
        let source = proposal.source.clone();
        if self.cutovers.knows(&source, &id) {
            return Ok(());
        }
        if self.cutovers.applied.contains_key(&source) {
            self.cutovers
                .disputed
                .entry(source)
                .or_default()
                .push((id, evidence));
            return Ok(());
        }
        let heads: BTreeMap<PublicKey, u64> = history
            .heads()
            .iter()
            .map(|head| (head.author.clone(), head.seq))
            .collect();
        if let Some(replica) = self.channels.get_mut(&source) {
            replica.close(heads);
            if replica.is_archived() {
                self.invalidate_archive_streams(&source);
            } else {
                self.addressing_pending.insert(source.clone());
            }
        } else if let Some(replica) = self.retired_channels.get_mut(&source) {
            replica.close(heads);
        }
        self.cutovers.applied.insert(
            source,
            Applied {
                successor: proposal.successor.clone(),
                parts: CutoverParts {
                    id,
                    roster,
                    frontier: proposal.acl.clone(),
                },
                evidence,
            },
        );
        Ok(())
    }

    /// Starts the successor of an undisputed applied cutover when `me` holds
    /// its creator seat: writes the genesis the roster determines, then a
    /// grant for each member seat with the seat's keys and role. Retry keys
    /// derived from the cutover make a repeated call write nothing. Returns
    /// the successor when `me` started it, and nothing when the successor
    /// is direct or another identity holds the creator seat.
    pub fn activate_successor(
        &mut self,
        me: &PublicKey,
        source: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<Option<ChannelId>> {
        let Some(CutoverParts {
            id: migration,
            roster,
            ..
        }) = self.cutovers.undisputed(source).cloned()
        else {
            return match self.cutovers.succession(source) {
                Some(_) => Err(crate::Error::SuccessionDisputed),
                None => Ok(None),
            };
        };
        Ok(self
            .start_successor(me, &migration, &roster, now_ms)?
            .map(|(successor, _)| successor))
    }

    /// Writes, as the creator seat `me`, the genesis of the group successor
    /// `roster` determines and a grant for each member seat, with retry
    /// keys derived from `migration`. Returns the successor and the IDs of
    /// those entries, genesis first; nothing when `me` holds no creator
    /// seat of `roster`.
    fn start_successor(
        &mut self,
        me: &PublicKey,
        migration: &MigrationId,
        roster: &MigrationRoster,
        now_ms: u64,
    ) -> crate::Result<Option<(ChannelId, Vec<airc_proto::MsgId>)>> {
        let Some(genesis) = roster.genesis().filter(|genesis| genesis.creator == *me) else {
            return Ok(None);
        };
        let successor = self.create_channel_with(
            me,
            &genesis.name,
            &genesis.observers,
            ChannelTerms {
                max_hops: genesis.max_hops,
                sub_lifetime_ms: genesis.sub_lifetime_ms,
                max_subs: genesis.max_subs,
            },
            IdemKey(genesis.nonce),
            now_ms,
        )?;
        if successor != *roster.successor() {
            return Err(airc_proto::Error::Invalid(
                "this identity's keys or delegation do not sign the successor genesis",
            )
            .into());
        }
        let mut written: Vec<airc_proto::MsgId> = self
            .channels
            .get(&successor)
            .and_then(|replica| replica.by_idem(me, &IdemKey(genesis.nonce)))
            .cloned()
            .into_iter()
            .collect();
        for seat in roster.seats() {
            let MigrationStanding::Member { role, history } = seat.standing else {
                continue;
            };
            let idem = self.successor_grant_key(migration, &seat.identity)?;
            let grant = self.grant(
                me,
                &successor,
                MemberAdmission {
                    subject: &seat.identity,
                    kem_key: &seat.kem_key,
                    chain: &[],
                    role,
                    history,
                },
                idem,
                now_ms,
            )?;
            written.push(grant);
        }
        Ok(Some((successor, written)))
    }

    /// Writes the genesis and first grants of the group successor that the
    /// certified proposal of `certificate` and its `roster` name, as the
    /// creator seat `me`, before the cutover applies, and returns them as an
    /// encoded [`SuccessorActivation`]. The certificate must verify against
    /// the source's pinned policy, so that no uncertified or abandoned
    /// proposal leaves a started successor. The entries are journaled as any local
    /// write; once the cutover applies, [`Node::activate_successor`] finds
    /// them by their retry keys and writes nothing more. Any node that
    /// applied the cutover starts the successor from the activation with
    /// [`Node::import_successor_activation`].
    pub fn prepare_successor_activation(
        &mut self,
        me: &PublicKey,
        certificate: &MigrationCertificate,
        roster: &MigrationRoster,
        now_ms: u64,
    ) -> crate::Result<Vec<u8>> {
        let migration = self.verify_migration_certificate(certificate)?;
        let proposal = certificate.proposal();
        if roster.successor() != &proposal.successor
            || roster.commitment(&self.registry)? != proposal.roster
        {
            return Err(
                airc_proto::Error::Invalid("migration roster does not match the proposal").into(),
            );
        }
        if self
            .cutovers
            .succession(&proposal.source)
            .is_some_and(|succession| succession.disputed || succession.migration != migration)
        {
            return Err(self.closed_channel(&proposal.source));
        }
        if !self.cutovers.knows(&proposal.source, &migration) {
            self.require_not_deleted(&proposal.source)?;
        }
        let (successor, written) = self
            .start_successor(me, &migration, roster, now_ms)?
            .ok_or(airc_proto::Error::Invalid(
                "this identity holds no creator seat of a group successor",
            ))?;
        let envelopes = written
            .iter()
            .filter_map(|id| self.export(&successor, id))
            .collect();
        Ok(
            SuccessorActivation::new(successor, migration, envelopes, &self.registry)?
                .to_bytes()?,
        )
    }

    /// Starts the successor of an undisputed applied cutover from an
    /// activation its creator seat prepared: stores the entries, which the
    /// successor's genesis and grants authenticate, and joins the
    /// successor. Returns it and the number of entries this node did not
    /// hold. Refused unless an undisputed applied cutover names the
    /// activation's successor and migration.
    pub fn import_successor_activation(
        &mut self,
        bytes: &[u8],
    ) -> crate::Result<(ChannelId, usize)> {
        self.require_migration_authority()?;
        let activation = SuccessorActivation::from_bytes(bytes, &self.registry)?;
        let successor = activation.successor().clone();
        let roster = self
            .cutovers
            .applied
            .keys()
            .find_map(|source| {
                self.cutovers.undisputed(source).filter(|parts| {
                    parts.id == *activation.migration() && parts.roster.successor() == &successor
                })
            })
            .map(|parts| parts.roster.clone())
            .ok_or(airc_proto::Error::Invalid(
                "no undisputed applied cutover names this successor",
            ))?;
        self.require_lifecycle_writable(&successor)?;
        check_activation(&activation, &roster, &self.registry)?;
        self.join(&successor);
        let before = self.held(&successor);
        for signed in activation.envelopes() {
            self.on_envelope(signed.clone(), super::ingest::Arrival::Journal(None));
        }
        Ok((
            successor.clone(),
            self.held(&successor).saturating_sub(before),
        ))
    }

    /// The retry key of the grant that seats `identity` in a successor.
    fn successor_grant_key(
        &self,
        migration: &MigrationId,
        identity: &PublicKey,
    ) -> crate::Result<IdemKey> {
        derived_idem(
            &self.registry,
            migration.0.suite,
            &[SUCCESSOR_GRANT_DOMAIN, &migration.0.bytes, &identity.bytes],
        )
    }

    /// Every source channel with an applied cutover, and its succession.
    pub fn successions(&self) -> Vec<(ChannelId, Succession)> {
        self.cutovers
            .applied
            .keys()
            .filter_map(|source| Some((source.clone(), self.cutovers.succession(source)?)))
            .collect()
    }

    /// The identities seated in the successor of an undisputed applied
    /// cutover of `source`.
    pub fn successor_seats(&self, source: &ChannelId) -> Vec<PublicKey> {
        self.cutovers.undisputed(source).map_or_default(|parts| {
            parts
                .roster
                .seats()
                .iter()
                .map(|seat| seat.identity.clone())
                .collect()
        })
    }

    /// The succession of a source channel, once a cutover of it is applied.
    pub fn succession(&self, source: &ChannelId) -> Option<Succession> {
        self.cutovers.succession(source)
    }

    /// The source channel an undisputed applied cutover names this channel
    /// the successor of.
    pub fn predecessor(&self, successor: &ChannelId) -> Option<&ChannelId> {
        self.cutovers.predecessor(successor)
    }

    /// The refusal of a local write to a channel an applied cutover closed.
    pub(super) fn closed_channel(&self, channel: &ChannelId) -> crate::Error {
        match self.cutovers.succession(channel) {
            Some(succession) if !succession.disputed => {
                crate::Error::Succeeded(succession.successor)
            }
            _ => crate::Error::SuccessionDisputed,
        }
    }
}
