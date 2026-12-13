//! Preview of a replica's archive boundary and verification of exact heads.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::lifecycle::{ArchiveBoundary, ArchiveStructuralRange, LifecycleStatement};
use airc_proto::migration::{MigrationHead, MigrationHistory};
use airc_proto::{AclOp, Body, Envelope, Error as ProtocolError, MsgId, Signed};

use super::migration::{HistoryCut, HistoryError, MigrationStage};
use super::{Channel, outside, valid_envelope};
use crate::acl::Resolution;
use crate::{Error, Result};

pub(super) struct AppliedArchive {
    boundary: Arc<ArchiveBoundary>,
    voids: BTreeSet<MsgId>,
    revision: u64,
    pub(super) access: Arc<Resolution>,
}

fn position_in(history: &MigrationHistory, author: &PublicKey, seq: u64) -> bool {
    let heads = history.heads();
    heads
        .binary_search_by(|head| head.author.cmp(author))
        .is_ok_and(|index| seq <= heads[index].seq)
}

/// An inclusive range in one author's group log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchiveRange {
    /// Author of the log.
    pub author: PublicKey,
    /// First position in the range.
    pub first: u64,
    /// Last position in the range.
    pub last: u64,
}

/// The exact archive boundary prepared from one replica's held history.
#[derive(Clone, Debug)]
pub struct ArchivePreview {
    boundary: ArchiveBoundary,
    statement: LifecycleStatement,
    gaps: Vec<ArchiveRange>,
    missing_dependencies: Vec<MsgId>,
    excluded: Vec<ArchiveRange>,
    excluded_entries: usize,
}

impl ArchivePreview {
    /// Exact heads and signed structural positions inside this boundary.
    pub fn boundary(&self) -> &ArchiveBoundary {
        &self.boundary
    }

    /// Known missing log positions, ordered by author and position.
    pub fn gaps(&self) -> &[ArchiveRange] {
        &self.gaps
    }

    /// Absent dependencies of held, valid entries outside the boundary,
    /// ordered by ID.
    pub fn missing_dependencies(&self) -> &[MsgId] {
        &self.missing_dependencies
    }

    /// Held, currently valid positions outside the boundary, ordered by
    /// author and position.
    pub fn excluded(&self) -> &[ArchiveRange] {
        &self.excluded
    }

    /// Number of held, currently valid entries outside the boundary.
    pub fn excluded_entries(&self) -> usize {
        self.excluded_entries
    }

    /// Whether signing this preview requires accepting a partial cut.
    pub fn is_partial(&self) -> bool {
        !self.gaps.is_empty() || self.excluded_entries != 0
    }

    /// The statement committing to this preview. A preview with gaps or
    /// excluded entries requires explicit acceptance.
    pub fn statement(&self, accept_partial: bool) -> Result<&LifecycleStatement> {
        if !accept_partial && self.is_partial() {
            return Err(ProtocolError::Invalid(
                "partial archive boundary requires explicit acceptance",
            )
            .into());
        }
        Ok(&self.statement)
    }
}

impl Channel {
    /// Applies the already verified boundary without rewriting the ACL
    /// used to validate signed history and later cutovers.
    pub(crate) fn apply_archive(&mut self, boundary: Arc<ArchiveBoundary>) -> bool {
        if self
            .archive
            .as_ref()
            .is_some_and(|held| held.boundary == boundary)
        {
            return false;
        }
        let (access, voids) = self.archive_restrictions(&boundary);
        let revision = self.archive_revision().unwrap_or_default() + 1;
        self.archive = Some(AppliedArchive {
            boundary,
            voids,
            revision,
            access,
        });
        self.summary_changed();
        self.subchannel_cache.clear();
        for view in self.views.values_mut() {
            view.social.clear();
            view.feed = None;
        }
        self.invalidate_addressing();
        self.dirty.extend(self.views.keys().cloned());
        true
    }

    fn known_archive_voids(&mut self, history: &MigrationHistory) -> BTreeSet<MsgId> {
        let mut before_cutover = self.boundary.as_ref().map(|_| {
            self.acl.before_cutover(|author, seq| {
                self.forks.get(author).is_some_and(|fork| seq >= fork.seq)
            })
        });
        let slots = super::Slots {
            index: &self.slot_index,
            order: &self.order,
        };
        slots
            .iter()
            .filter(|((author, seq), _)| position_in(history, author, *seq))
            .filter_map(|((author, seq), id)| {
                let envelope = &self.entries[id].envelope;
                let invalid_before_cutover = before_cutover.as_mut().is_some_and(|acl| {
                    !valid_envelope(acl, &self.forks, &None, &self.direct, id, envelope)
                });
                let invalid_in_scope = !outside(&self.boundary, author, *seq)
                    && !valid_envelope(
                        &mut self.acl,
                        &self.forks,
                        &self.boundary,
                        &self.direct,
                        id,
                        envelope,
                    );
                (invalid_before_cutover || invalid_in_scope).then(|| id.clone())
            })
            .collect()
    }

    fn archive_restrictions(
        &mut self,
        archive: &ArchiveBoundary,
    ) -> (Arc<Resolution>, BTreeSet<MsgId>) {
        let history = archive.history();
        let mut voids = self.known_archive_voids(history);
        if archive
            .structural()
            .is_some_and(|ranges| !ranges.is_empty())
        {
            let mut acl = self.acl.before_cutover(|author, seq| {
                !position_in(history, author, seq)
                    || archive.is_structural(author, seq)
                    || outside(&self.boundary, author, seq)
                    || self.forks.get(author).is_some_and(|fork| seq >= fork.seq)
            });
            voids.extend(self.slots().iter().filter_map(|((author, seq), id)| {
                if !position_in(history, author, *seq) {
                    return None;
                }
                let envelope = &self.entries[id].envelope;
                (archive.is_structural(author, *seq)
                    || !valid_envelope(
                        &mut acl,
                        &self.forks,
                        &self.boundary,
                        &self.direct,
                        id,
                        envelope,
                    ))
                .then(|| id.clone())
            }));
            return (acl.current(), voids);
        }
        let frontier = self
            .acl
            .frontier_where(|_, op| position_in(history, &op.author, op.seq));
        (self.acl.state_at(&frontier), voids)
    }

    pub(super) fn refresh_archive_access(&mut self) {
        if let Some(boundary) = self
            .archive
            .as_ref()
            .map(|archive| archive.boundary.clone())
        {
            let (access, voids) = self.archive_restrictions(&boundary);
            let archive = self.archive.as_mut().expect("archive exists");
            archive.access = access;
            archive.voids = voids;
            archive.revision += 1;
        }
    }

    /// The intersection keeps current removals effective and refuses
    /// membership or promotions that the archive did not include.
    pub(crate) fn archive_member(&self, identity: &PublicKey) -> Option<&crate::acl::Member> {
        self.archive.as_ref()?.access.members.get(identity)
    }

    pub(crate) fn permits_archive_member(&self, identity: &PublicKey) -> bool {
        !self.is_archived() || self.archive_member(identity).is_some()
    }

    pub(crate) fn archive_revision(&self) -> Option<u64> {
        Some(self.archive.as_ref()?.revision)
    }

    fn excluded_from_archive(&self, author: &PublicKey, seq: u64) -> bool {
        self.is_archived()
            && (!self.archived_position(author, seq) || self.outside_boundary(author, seq))
    }

    pub(crate) fn archive_exclusions(&self, author: &PublicKey) -> Vec<MsgId> {
        if self.archive.is_none() {
            return Vec::new();
        }
        self.slots()
            .range((author.clone(), 0)..=(author.clone(), u64::MAX))
            .filter(|((_, seq), _)| self.excluded_from_archive(author, *seq))
            .map(|(_, id)| id.clone())
            .collect()
    }

    pub(crate) fn own_excluded_body(
        &mut self,
        author: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<(Arc<Envelope>, Body)> {
        let envelope = self.entries.get(id)?.envelope.clone();
        if &envelope.author != author || !self.excluded_from_archive(author, envelope.seq) {
            return None;
        }
        Some((envelope, self.held_body(author, id, registry)?))
    }

    pub(crate) fn is_archived(&self) -> bool {
        self.archive.is_some()
    }

    pub(crate) fn set_pending_archive(&mut self, boundary: Option<Arc<ArchiveBoundary>>) {
        self.pending_archive = boundary;
    }

    /// Permits incomplete candidate evidence to be held without making it
    /// readable. The signed heads bound both the log ranges and the final
    /// IDs. Selection still requires verifying the intervening ancestry.
    pub(crate) fn expects_archive_entry(&self, id: &MsgId, envelope: &Envelope) -> bool {
        if self.in_archive(id, envelope) {
            return true;
        }
        if self.archived_position(&envelope.author, envelope.seq) {
            // Only a known position can supply competing fork evidence.
            return self
                .slots()
                .contains_key(&(envelope.author.clone(), envelope.seq));
        }
        let Some(pending) = &self.pending_archive else {
            return false;
        };
        let heads = pending.history().heads();
        heads
            .binary_search_by(|head| head.author.cmp(&envelope.author))
            .is_ok_and(|index| {
                let head = &heads[index];
                envelope.seq < head.seq || (envelope.seq == head.seq && id == &head.id)
            })
    }

    pub(crate) fn archived_position(&self, author: &PublicKey, seq: u64) -> bool {
        self.archive
            .as_ref()
            .is_none_or(|archive| position_in(archive.boundary.history(), author, seq))
    }

    /// Slots of the checked prefixes never replace their original IDs.
    /// Restrict an incoming or fetched envelope to the same held branch.
    pub(crate) fn in_archive(&self, id: &MsgId, envelope: &Envelope) -> bool {
        self.archive.is_none()
            || (self.archived_position(&envelope.author, envelope.seq)
                && self.slots().get(&(envelope.author.clone(), envelope.seq)) == Some(id))
    }

    pub(crate) fn archive_allows(&self, id: &MsgId) -> bool {
        self.archive.is_none()
            || self.entries.get(id).is_some_and(|entry| {
                self.in_archive(id, &entry.envelope)
                    && !self.outside_boundary(&entry.envelope.author, entry.envelope.seq)
                    && !self.archive_voids(id)
            })
    }

    pub(super) fn archive_voids(&self, id: &MsgId) -> bool {
        self.archive.as_ref().is_some_and(|archive| {
            archive.voids.contains(id)
                || self.entries.get(id).is_some_and(|entry| {
                    self.forks
                        .get(&entry.envelope.author)
                        .is_some_and(|fork| entry.envelope.seq >= fork.seq)
                        || entry
                            .envelope
                            .body
                            .sealed()
                            .is_some_and(|sealed| archive.voids.contains(&sealed.epoch))
                })
        })
    }

    /// A structural anchor can travel without its body when its signature
    /// authenticates a detachable header. Keep older voided bodies local.
    pub(crate) fn archive_transfer(&self, id: &MsgId) -> Option<Signed<Envelope>> {
        let entry = self.entries.get(id)?;
        if !entry.is_signed() {
            return None;
        }
        if !self.in_archive(id, &entry.envelope)
            || (self.is_archived()
                && self.outside_boundary(&entry.envelope.author, entry.envelope.seq))
        {
            return None;
        }
        let signed = self.signed(id)?;
        if self.archive_voids(id) {
            return matches!(entry.envelope.body, Body::Detachable(_))
                .then(|| Envelope::detach(&signed).ok())
                .flatten();
        }
        Some(signed)
    }

    /// An epoch can travel through history delivery once its own record is
    /// in the selected archive as well as the applied cutover, if any.
    pub(crate) fn shares_archived_key(&self, epoch: &MsgId) -> bool {
        !self.is_archived()
            || self.entries.get(epoch).is_some_and(|entry| {
                self.archive_allows(epoch)
                    && !self.outside_boundary(&entry.envelope.author, entry.envelope.seq)
            })
    }

    pub(crate) fn preview_archive(&mut self, registry: &Registry) -> Result<ArchivePreview> {
        let genesis = self.lifecycle_genesis().ok_or(Error::NotSynced)?;
        let genesis_author = genesis.author.clone();
        let genesis_position = genesis.seq;
        let upper = self.current_history_heads(HistoryCut::Archive);
        let upper: BTreeMap<_, _> = upper.iter().map(|head| (&head.author, head.seq)).collect();

        let mut required = BTreeMap::new();
        let mut gaps = Vec::new();
        let mut excluded: Vec<ArchiveRange> = Vec::new();
        let mut excluded_entries = 0;
        let mut previous: Option<(&PublicKey, u64)> = None;
        let mut missing_dependencies = BTreeSet::new();
        let slots = super::Slots {
            index: &self.slot_index,
            order: &self.order,
        };
        for ((author, seq), id) in slots.iter() {
            if outside(&self.boundary, author, *seq) {
                continue;
            }
            let first = match previous {
                Some((prior, last)) if prior == author => last + 1,
                _ => 0,
            };
            previous = Some((author, *seq));
            if first < *seq {
                gaps.push(ArchiveRange {
                    author: author.clone(),
                    first,
                    last: *seq - 1,
                });
            }
            let envelope = &self.entries[id].envelope;
            if !valid_envelope(
                &mut self.acl,
                &self.forks,
                &self.boundary,
                &self.direct,
                id,
                envelope,
            ) {
                continue;
            }
            if upper.get(author).is_some_and(|head| seq <= head) {
                required.insert(author, *seq);
                continue;
            }
            missing_dependencies.extend(
                HistoryCut::Archive
                    .references(envelope)
                    .filter(|reference| !self.entries.contains_key(reference)),
            );
            excluded_entries += 1;
            match excluded.last_mut() {
                Some(range)
                    if range.author == *author && range.last.checked_add(1) == Some(*seq) =>
                {
                    range.last = *seq;
                }
                _ => excluded.push(ArchiveRange {
                    author: author.clone(),
                    first: *seq,
                    last: *seq,
                }),
            }
        }
        let heads = self.archive_history_heads(required);
        if !heads
            .iter()
            .any(|head| head.author == genesis_author && head.seq >= genesis_position)
        {
            return Err(ProtocolError::Invalid("archive boundary requires the genesis").into());
        }

        let missing_dependencies = missing_dependencies.into_iter().cloned().collect();
        let history = MigrationHistory::new(self.id.clone(), heads, registry)?;
        self.verify_archive_history(&history, MigrationStage::Voting)?;
        let structural = self.archive_structural_ranges(&history);
        let boundary = ArchiveBoundary::new(history, structural)?;
        let statement = LifecycleStatement::archive_boundary(&boundary, registry)?;
        Ok(ArchivePreview {
            boundary,
            statement,
            gaps,
            missing_dependencies,
            excluded,
            excluded_entries,
        })
    }

    fn archive_structural_ranges(
        &mut self,
        history: &MigrationHistory,
    ) -> Vec<ArchiveStructuralRange> {
        let voids = self.known_archive_voids(history);
        if voids.is_empty() {
            return Vec::new();
        }
        let mut ranges: Vec<ArchiveStructuralRange> = Vec::new();
        for (index, head) in history.heads().iter().enumerate() {
            let ordinal = u16::try_from(index).expect("history head count is bounded");
            for ((_, seq), id) in self
                .slots()
                .range((head.author.clone(), 0)..=(head.author.clone(), head.seq))
            {
                if !voids.contains(id) {
                    continue;
                }
                if let Some(last) = ranges.last_mut()
                    && last.head == ordinal
                    && last.last + 1 == *seq
                {
                    last.last = *seq;
                } else {
                    ranges.push(ArchiveStructuralRange {
                        head: ordinal,
                        first: *seq,
                        last: *seq,
                    });
                }
            }
        }
        ranges
    }

    /// Keeps voided entries only where a valid entry's prefix or
    /// dependencies still need them. Every seed is inside the maximal
    /// closed cut, so widening to a dependency always finds a held prefix.
    fn archive_history_heads<'a>(
        &'a self,
        required: BTreeMap<&'a PublicKey, u64>,
    ) -> Vec<MigrationHead> {
        let mut heads: BTreeMap<&PublicKey, u64> = BTreeMap::new();
        let mut pending = required;
        while let Some((author, seq)) = pending.pop_last() {
            let start = match heads.get(author) {
                Some(last) if *last >= seq => continue,
                Some(last) => last + 1,
                None => 0,
            };
            heads.insert(author, seq);
            for (_, id) in self
                .slots()
                .range((author.clone(), start)..=(author.clone(), seq))
            {
                for reference in HistoryCut::Archive.references(&self.entries[id].envelope) {
                    let dependency = &self.entries[reference].envelope;
                    if heads
                        .get(&dependency.author)
                        .is_none_or(|head| *head < dependency.seq)
                    {
                        let needed = pending.entry(&dependency.author).or_insert(dependency.seq);
                        *needed = (*needed).max(dependency.seq);
                    }
                }
            }
        }
        heads
            .into_iter()
            .map(|(author, seq)| MigrationHead {
                id: self.slots()[&(author.clone(), seq)].clone(),
                author: author.clone(),
                seq,
            })
            .collect()
    }

    pub(crate) fn verify_archive_history(
        &self,
        history: &MigrationHistory,
        stage: MigrationStage,
    ) -> Result<()> {
        let mut has_genesis = false;
        self.verify_history_cut(HistoryCut::Archive, history, stage, |_, envelope| {
            has_genesis |= matches!(envelope.body, Body::Acl(AclOp::Create(..)));
        })
        .map_err(|failure| match failure {
            HistoryError::Missing(_) => Error::NotSynced,
            HistoryError::Invalid(_) => {
                ProtocolError::Invalid("archive boundary does not match the held history").into()
            }
        })?;
        if !has_genesis {
            return Err(ProtocolError::Invalid("archive boundary requires the genesis").into());
        }
        Ok(())
    }
}
