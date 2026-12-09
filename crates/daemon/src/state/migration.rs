//! Exclusive offline access to the channel migration electorate and vote log.

use std::fs::File;

use airc_crypto::{Registry, SecretKey};
use airc_node::{Node, Stored};
use airc_proto::migration::{
    MigrationHistory, MigrationPolicy, MigrationPolicyId, MigrationProposal, MigrationRoster,
    MigrationVote,
};

use super::{Journal, Keys, Paths, io_at};
use crate::Error;
use crate::owner_contacts::offline_authority;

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
    /// durable pins, votes and owner retirement before any vote can be signed.
    pub fn open(paths: &Paths, registry: Registry) -> Result<Self, Error> {
        Keys::public(paths)?;
        let lock = crate::local::claim_stopped_daemon(paths)
            .map_err(io_at(&paths.dir.join("daemon.lock")))?;
        let (mut journal, contents) = Journal::open(paths)?;
        let mut node = offline_authority(paths, registry, |node| {
            if let Some(checkpoint) = contents.checkpoint {
                node.restore_migration_checkpoint(&checkpoint.state)?;
            }
            for record in contents.records {
                if matches!(
                    record,
                    Stored::OwnerHistory { .. }
                        | Stored::MigrationPolicy { .. }
                        | Stored::MigrationBootstrapPin { .. }
                        | Stored::MigrationVoteLock { .. }
                        | Stored::MigrationBootstrapLock { .. }
                ) {
                    node.restore(record)?;
                }
            }
            Ok::<_, Error>(())
        })?;
        journal.append(&node.take_stored())?;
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
