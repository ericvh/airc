//! Preview of a replica's archive boundary and verification of exact heads.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{PublicKey, Registry};
use airc_proto::lifecycle::LifecycleStatement;
use airc_proto::migration::{MigrationHead, MigrationHistory};
use airc_proto::{AclOp, Body, Error as ProtocolError, MsgId};

use super::migration::{HistoryCut, HistoryError, MigrationStage};
use super::{Channel, outside, valid_envelope};
use crate::{Error, Result};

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
    boundary: MigrationHistory,
    statement: LifecycleStatement,
    gaps: Vec<ArchiveRange>,
    missing_dependencies: Vec<MsgId>,
    excluded: Vec<ArchiveRange>,
    excluded_entries: usize,
}

impl ArchivePreview {
    /// Canonical author-log heads and head IDs inside this boundary.
    pub fn boundary(&self) -> &MigrationHistory {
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

    /// The statement committing to this preview. A preview with gaps or
    /// excluded entries requires explicit acceptance.
    pub fn statement(&self, accept_partial: bool) -> Result<&LifecycleStatement> {
        if !accept_partial && (!self.gaps.is_empty() || self.excluded_entries != 0) {
            return Err(ProtocolError::Invalid(
                "partial archive boundary requires explicit acceptance",
            )
            .into());
        }
        Ok(&self.statement)
    }
}

impl Channel {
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
        for ((author, seq), id) in &self.slots {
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

        let boundary = MigrationHistory::new(self.id.clone(), heads, registry)?;
        self.verify_archive_history(&boundary, MigrationStage::Voting)?;
        let statement = LifecycleStatement::archive(&boundary, registry)?;
        Ok(ArchivePreview {
            boundary,
            statement,
            gaps,
            missing_dependencies: missing_dependencies.into_iter().cloned().collect(),
            excluded,
            excluded_entries,
        })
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
                .slots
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
                id: self.slots[&(author.clone(), seq)].clone(),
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
