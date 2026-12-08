//! Exclusive offline access to the channel migration electorate and vote log.

use std::fs::File;

use airc_crypto::{OsEntropy, Registry, SecretKey};
use airc_net::PeerId;
use airc_node::{Node, Stored};
use airc_proto::TransportKind;
use airc_proto::migration::{MigrationPolicy, MigrationPolicyId, MigrationProposal, MigrationVote};

use super::{Journal, Keys, Paths, io_at};
use crate::Error;
use crate::server::owner_contacts::Pairings;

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
        let mut node = Node::new(
            registry,
            PeerId(Vec::new()),
            TransportKind::InMemory,
            Box::new(OsEntropy),
        );
        if let Some(checkpoint) = contents.checkpoint {
            node.restore_migration_checkpoint(&checkpoint.state)?;
        }
        for record in contents.records {
            if matches!(
                record,
                Stored::OwnerHistory { .. }
                    | Stored::MigrationPolicy { .. }
                    | Stored::MigrationVoteLock { .. }
                    | Stored::MigrationBootstrapLock { .. }
            ) {
                node.restore(record)?;
            }
        }
        Pairings::load(paths)?.restore_pins(&mut node)?;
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
