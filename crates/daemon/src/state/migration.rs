//! Exclusive offline access to the channel migration electorate and vote log.

use std::fs::File;

use airc_crypto::{Registry, SecretKey};
use airc_node::{Node, Stored};
use airc_proto::migration::{
    MigrationAbandonment, MigrationHistory, MigrationId, MigrationPolicy, MigrationPolicyId,
    MigrationProposal, MigrationRoster, MigrationVote,
};

use super::{Journal, Keys, Paths};
use crate::Error;
use crate::owner_contacts::{Checkpoint, offline_writer};

/// An offline writer for one channel migration authority.
///
/// The state directory's daemon lock covers replay, policy pinning, and
/// signing. Use one current state directory for each voting authority.
pub struct MigrationAuthority {
    node: Node,
    journal: Journal,
    _lock: File,
}

impl MigrationAuthority {
    /// Opens this authority's journal while its daemon is stopped. Restores
    /// durable pins, votes, owner retirement, lifecycle receipts, and the signing hold before
    /// any vote can be signed, and places the hold when the journal is
    /// another file than the one the state directory last ran with
    /// (ADR 0037).
    pub fn open(paths: &Paths, registry: Registry) -> Result<Self, Error> {
        Keys::public(paths)?;
        let (mut node, mut journal, lock) = offline_writer(
            paths,
            registry,
            Checkpoint::Migration,
            |record| {
                matches!(
                    record,
                    Stored::OwnerHistory { .. }
                        | Stored::MigrationPolicy { .. }
                        | Stored::MigrationBootstrapPin { .. }
                        | Stored::MigrationVoteLock { .. }
                        | Stored::MigrationBootstrapLock { .. }
                        | Stored::MigrationAbandonment { .. }
                        | Stored::MigrationUnlock { .. }
                        | Stored::LifecycleReceipt { .. }
                        | Stored::SigningHold(_)
                )
            },
            Error::Node,
        )?;
        let marker = super::signing::check(
            paths,
            &mut node,
            super::signing::Scope::Location,
            airc_runtime::driver::now_ms(),
        )?;
        journal.append(&node.take_stored())?;
        marker.write(paths)?;
        Ok(Self {
            node,
            journal,
            _lock: lock,
        })
    }

    /// Pins a policy whose expected digest the caller authenticated
    /// independently. An identical pin can be applied again.
    pub fn pin_policy(
        &mut self,
        expected: &MigrationPolicyId,
        policy: &MigrationPolicy,
    ) -> Result<(), Error> {
        let record = self.node.prepare_migration_policy(expected, policy)?;
        self.persist(record)
    }

    /// Commits the one-vote lock before returning a signature. The caller
    /// authenticates the history ancestry and successor roster commitments.
    pub fn endorse(
        &mut self,
        proposal: &MigrationProposal,
        secret: &SecretKey,
    ) -> Result<MigrationVote, Error> {
        let record = self.node.prepare_migration_vote(proposal, secret)?;
        self.persist(record)?;
        Ok(self.node.endorse_migration(proposal, secret)?)
    }

    /// Votes for `proposal` once `history` and `roster` hash to its
    /// commitments. The caller checks both against a replica first, as
    /// `migration_check` does while the daemon runs.
    pub fn vote(
        &mut self,
        proposal: &MigrationProposal,
        history: &MigrationHistory,
        roster: &MigrationRoster,
        secret: &SecretKey,
    ) -> Result<MigrationVote, Error> {
        let registry = self.node.registry().clone();
        let invalid = |error: airc_proto::Error| Error::Node(error.into());
        if history.source() != &proposal.source
            || history.commitment(&registry).map_err(invalid)? != proposal.history
        {
            return Err(invalid(airc_proto::Error::Invalid(
                "the history evidence does not match the proposal",
            )));
        }
        if roster.successor() != &proposal.successor
            || roster.commitment(&registry).map_err(invalid)? != proposal.roster
        {
            return Err(invalid(airc_proto::Error::Invalid(
                "the roster does not match the proposal",
            )));
        }
        self.endorse(proposal, secret)
    }

    /// Abandons `abandoned` proposals of `source` under its pinned policy:
    /// commits the abandonment, so that this store votes for none of them
    /// again, and then signs it with the voting key `secret`.
    pub fn abandon(
        &mut self,
        source: &airc_proto::ChannelId,
        abandoned: Vec<MigrationId>,
        secret: &SecretKey,
    ) -> Result<
        (
            MigrationAbandonment,
            airc_proto::migration::AbandonmentSignature,
        ),
        Error,
    > {
        let registry = self.node.registry().clone();
        let invalid = |error: airc_proto::Error| Error::Node(error.into());
        let policy = self.node.migration_policy(source).ok_or_else(|| {
            invalid(airc_proto::Error::Invalid(
                "channel migration policy is not durably pinned",
            ))
        })?;
        let pin = policy.id(&registry).map_err(invalid)?;
        let abandonment = MigrationAbandonment::new(source.clone(), pin, abandoned, &registry)
            .map_err(invalid)?;
        let record = self
            .node
            .prepare_migration_abandonment(&abandonment, secret)?;
        self.persist(record)?;
        let vote = self
            .node
            .endorse_migration_abandonment(&abandonment, secret)?;
        Ok((abandonment, vote))
    }

    /// The source's durably pinned policy.
    pub fn policy(&self, source: &airc_proto::ChannelId) -> Option<&MigrationPolicy> {
        self.node.migration_policy(source)
    }

    fn persist(&mut self, record: Option<Stored>) -> Result<(), Error> {
        if let Some(record) = record {
            self.journal.append(std::slice::from_ref(&record))?;
            self.node.restore(record)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
