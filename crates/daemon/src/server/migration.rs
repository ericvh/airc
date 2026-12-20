//! Migration requests: drafting and approving a first policy, pinning it,
//! proposing and checking a successor, and certifying votes. One function
//! per operation.

use std::collections::BTreeMap;

use airc_crypto::Registry;
use airc_proto::ChannelId;
use airc_proto::migration::{
    MigrationAbandonment, MigrationApproval, MigrationBootstrap, MigrationCertificate,
    MigrationHistory, MigrationId, MigrationPolicy, MigrationProposal, MigrationRoster,
    MigrationStanding, MigrationUnlock, MigrationVote,
};
use serde_json::Value;

use super::{Core, Shared, api, channel, result, text};

fn file<T>(
    what: &str,
    hex: &str,
    decode: impl FnOnce(&[u8]) -> airc_proto::Result<T>,
) -> Result<T, api::Error> {
    let bytes = text::unhex(hex).ok_or_else(|| api::Error::argument(what))?;
    decode(&bytes).map_err(|error| api::Error::new("invalid_argument", format!("{what}: {error}")))
}

fn digest(digest: &airc_crypto::Digest) -> String {
    text::hex(&digest.bytes)
}

/// The contract rule of a proposal or check: contracts may stay in the
/// source when the caller leaves them.
fn contract_rule(leave_contracts: bool) -> airc_node::ContractPrecondition {
    if leave_contracts {
        airc_node::ContractPrecondition::LeftInSource
    } else {
        airc_node::ContractPrecondition::Settled
    }
}

/// A migration ID of `source` given in hexadecimal.
fn parse_migration(hex: &str, source: &ChannelId) -> Result<MigrationId, api::Error> {
    let bytes = text::unhex(hex)
        .and_then(|bytes| airc_crypto::DigestBytes::new(&bytes))
        .ok_or_else(|| api::Error::argument("migration"))?;
    Ok(MigrationId(airc_crypto::Digest {
        suite: source.suite(),
        bytes,
    }))
}

fn encoded(bytes: airc_proto::Result<Vec<u8>>) -> Result<String, api::Error> {
    bytes
        .map(|bytes| text::hex(&bytes))
        .map_err(api::Error::internal)
}

fn policy_out(
    policy: &MigrationPolicy,
    registry: &Registry,
) -> Result<api::MigrationPolicy, api::Error> {
    Ok(api::MigrationPolicy {
        channel: text::channel(policy.source()),
        id: digest(&policy.id(registry).map_err(api::Error::internal)?.0),
        threshold: policy.threshold(),
        max_faults: policy.max_faults(),
        voters: policy
            .voters()
            .iter()
            .map(|voter| api::MigrationVoter {
                owner: text::migration_owner(&voter.owner),
                authority: text::identity(&voter.authority),
            })
            .collect(),
        policy: encoded(policy.to_bytes())?,
    })
}

fn proposal_out(
    proposal: &MigrationProposal,
    history: &MigrationHistory,
    roster: &MigrationRoster,
    files: bool,
    registry: &Registry,
) -> Result<api::MigrationProposal, api::Error> {
    let seats = roster
        .seats()
        .iter()
        .map(|seat| {
            let (standing, role, history) = match seat.standing {
                MigrationStanding::Creator => (api::MigrationStanding::Creator, None, None),
                MigrationStanding::Observer => (api::MigrationStanding::Observer, None, None),
                MigrationStanding::Party => (api::MigrationStanding::Party, None, None),
                MigrationStanding::Member { role, history } => (
                    api::MigrationStanding::Member,
                    Some(role.into()),
                    Some(history.into()),
                ),
            };
            api::MigrationSeat {
                owner: text::migration_owner(&seat.owner),
                identity: text::identity(&seat.identity),
                standing,
                role,
                history,
            }
        })
        .collect();
    let file = |bytes| encoded(bytes).map(Some);
    Ok(api::MigrationProposal {
        channel: text::channel(&proposal.source),
        successor: text::channel(&proposal.successor),
        migration: digest(&proposal.id(registry).map_err(api::Error::internal)?.0),
        authors: history.heads().len(),
        seats,
        proposal: if files {
            file(proposal.to_bytes(registry))?
        } else {
            None
        },
        history: if files {
            file(history.to_bytes())?
        } else {
            None
        },
        roster: if files {
            file(roster.to_bytes())?
        } else {
            None
        },
    })
}

impl Shared {
    pub(super) fn handle_migration_policy(
        &self,
        api::op::MigrationPolicy {
            channel: token,
            voters,
            threshold,
            max_faults,
        }: api::op::MigrationPolicy,
    ) -> Result<Value, api::Error> {
        result(self.migration_policy(&channel(&token)?, &voters, threshold, max_faults)?)
    }

    pub(super) fn handle_migration_approve(
        &self,
        api::op::MigrationApprove { policy }: api::op::MigrationApprove,
    ) -> Result<Value, api::Error> {
        result(self.migration_approve(&policy)?)
    }

    pub(super) fn handle_migration_pin(
        &self,
        api::op::MigrationPin {
            bootstrap,
            policy,
            id,
        }: api::op::MigrationPin,
    ) -> Result<Value, api::Error> {
        result(self.migration_pin(bootstrap.as_deref(), policy.as_deref(), id.as_deref())?)
    }

    pub(super) fn handle_migration_propose(
        &self,
        request: api::op::MigrationPropose,
    ) -> Result<Value, api::Error> {
        result(self.migration_propose(request)?)
    }

    pub(super) fn handle_migration_check(
        &self,
        api::op::MigrationCheck {
            proposal,
            history,
            roster,
            leave_contracts,
        }: api::op::MigrationCheck,
    ) -> Result<Value, api::Error> {
        result(self.migration_check(
            &proposal,
            &history,
            &roster,
            contract_rule(leave_contracts),
        )?)
    }

    pub(super) fn handle_migration_certify(
        &self,
        api::op::MigrationCertify { proposal, votes }: api::op::MigrationCertify,
    ) -> Result<Value, api::Error> {
        result(self.migration_certify(&proposal, &votes)?)
    }

    pub(super) fn handle_migration_unlock(
        &self,
        api::op::MigrationUnlock {
            channel: token,
            migrations,
            signatures,
        }: api::op::MigrationUnlock,
    ) -> Result<Value, api::Error> {
        result(self.migration_unlock(&channel(&token)?, &migrations, &signatures)?)
    }

    pub(super) fn handle_migration_activation(
        &self,
        api::op::MigrationActivation {
            certificate,
            roster,
        }: api::op::MigrationActivation,
    ) -> Result<Value, api::Error> {
        result(self.migration_activation(&certificate, &roster)?)
    }

    pub(super) fn handle_migration_activate(
        &self,
        api::op::MigrationActivate { activation }: api::op::MigrationActivate,
    ) -> Result<Value, api::Error> {
        result(self.migration_activate(&activation)?)
    }

    pub(super) fn handle_migration_status(
        &self,
        api::op::MigrationStatus { channel: token }: api::op::MigrationStatus,
    ) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        result(self.migration_status(&mut self.core(), &id)?)
    }

    fn migration_policy(
        &self,
        id: &ChannelId,
        voters: &[api::MigrationVoter],
        threshold: Option<u16>,
        max_faults: u16,
    ) -> Result<api::MigrationPolicy, api::Error> {
        let authorities = voters
            .iter()
            .map(|voter| {
                let owner = text::parse_migration_owner(&voter.owner)
                    .ok_or_else(|| api::Error::argument("voter owner"))?;
                let authority = text::parse_identity(&voter.authority)
                    .ok_or_else(|| api::Error::argument("voter identity"))?;
                Ok((owner, authority))
            })
            .collect::<Result<BTreeMap<_, _>, api::Error>>()?;
        let core = self.core();
        let policy = core
            .node
            .draft_migration_policy(id, &authorities, threshold, max_faults)
            .map_err(super::node_error)?;
        policy_out(&policy, core.node.registry())
    }

    /// Commits the bootstrap lock to the journal before signing.
    fn migration_approve(&self, policy: &str) -> Result<api::MigrationApprovals, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let policy = file("policy", policy, |bytes| {
            MigrationPolicy::from_bytes(bytes, &registry)
        })?;
        let record = core
            .node
            .prepare_local_migration_approval(&self.me, &policy)
            .map_err(super::node_error)?;
        if let Some(record) = record {
            core.journal.append(std::slice::from_ref(&record))?;
            core.node.restore(record).map_err(super::node_error)?;
        }
        let approvals = core
            .node
            .endorse_local_migration_bootstrap(&self.me, &policy)
            .map_err(super::node_error)?;
        Ok(api::MigrationApprovals {
            channel: text::channel(policy.source()),
            id: digest(&policy.id(&registry).map_err(api::Error::internal)?.0),
            anchors: approvals
                .iter()
                .map(|approval| text::identity(approval.anchor()))
                .collect(),
            approvals: encoded(MigrationApproval::list_to_bytes(&approvals))?,
        })
    }

    /// Pins a policy from bootstrap evidence, verified against the
    /// original anchors, or from a policy whose ID the caller trusts. The
    /// pin is journaled before it takes effect.
    fn migration_pin(
        &self,
        bootstrap: Option<&str>,
        policy: Option<&str>,
        id: Option<&str>,
    ) -> Result<api::MigrationStatus, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let (source, record) = match (bootstrap, policy, id) {
            (Some(bootstrap), None, None) => {
                let bootstrap = file("bootstrap", bootstrap, MigrationBootstrap::from_bytes)?;
                let record = core
                    .node
                    .prepare_migration_bootstrap(&bootstrap)
                    .map_err(super::node_error)?;
                (bootstrap.policy().source().clone(), record)
            }
            (None, Some(policy), Some(expected)) => {
                let policy = file("policy", policy, |bytes| {
                    MigrationPolicy::from_bytes(bytes, &registry)
                })?;
                let id = policy.id(&registry).map_err(api::Error::internal)?;
                if digest(&id.0) != expected.to_ascii_lowercase() {
                    return Err(api::Error::new(
                        "invalid_argument",
                        "the policy file does not have the given policy ID",
                    ));
                }
                let record = core
                    .node
                    .prepare_migration_policy(&id, &policy)
                    .map_err(super::node_error)?;
                (policy.source().clone(), record)
            }
            _ => {
                return Err(api::Error::invalid(
                    "give the bootstrap evidence, or a policy and its ID",
                ));
            }
        };
        if let Some(record) = record {
            core.journal.append(std::slice::from_ref(&record))?;
            core.node.restore(record).map_err(super::node_error)?;
        }
        self.migration_status(&mut core, &source)
    }

    fn migration_propose(
        &self,
        api::op::MigrationPropose {
            channel: token,
            suite,
            name,
            max_hops,
            sub_ttl_ms,
            max_subs,
            leave_contracts,
        }: api::op::MigrationPropose,
    ) -> Result<api::MigrationProposal, api::Error> {
        let id = channel(&token)?;
        let suite = match suite.as_deref() {
            None => id.suite(),
            Some("classic") => airc_crypto::suites::Classic::ID,
            Some("post-quantum") => airc_crypto::suites::PostQuantum::ID,
            Some("hybrid") => airc_crypto::suites::Hybrid::ID,
            Some(_) => return Err(api::Error::argument("suite")),
        };
        let mut core = self.core();
        let name = match name {
            Some(name) => name,
            None => self
                .channel_name(&mut core, &id)
                .unwrap_or_else(|| "successor".to_owned()),
        };
        let defaults = airc_node::ChannelTerms::default();
        let draft = airc_node::SuccessorDraft {
            suite,
            name,
            terms: airc_node::ChannelTerms {
                max_hops: max_hops.unwrap_or(defaults.max_hops),
                sub_lifetime_ms: sub_ttl_ms.unwrap_or(defaults.sub_lifetime_ms),
                max_subs: max_subs.unwrap_or(defaults.max_subs),
            },
        };
        let drafted = core
            .node
            .propose_migration_under(&self.me, &id, &draft, contract_rule(leave_contracts))
            .map_err(super::node_error)?;
        proposal_out(
            &drafted.proposal,
            &drafted.history,
            &drafted.roster,
            true,
            core.node.registry(),
        )
    }

    /// The checks a voter's replica applies before its authority votes.
    fn migration_check(
        &self,
        proposal: &str,
        history: &str,
        roster: &str,
        contracts: airc_node::ContractPrecondition,
    ) -> Result<api::MigrationProposal, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let proposal = file("proposal", proposal, |bytes| {
            MigrationProposal::from_bytes(bytes, &registry)
        })?;
        let history = file("history", history, |bytes| {
            MigrationHistory::from_bytes(bytes, &registry)
        })?;
        let roster = file("roster", roster, |bytes| {
            MigrationRoster::from_bytes(bytes, &registry)
        })?;
        let pinned = core
            .node
            .migration_policy(&proposal.source)
            .map(|policy| policy.id(&registry))
            .transpose()
            .map_err(api::Error::internal)?;
        if pinned.as_ref() != Some(&proposal.policy) {
            return Err(api::Error::new(
                "invalid_argument",
                "the proposal does not name the channel's pinned migration policy",
            ));
        }
        core.node
            .validate_migration_source(&proposal, &history)
            .map_err(super::node_error)?;
        core.node
            .validate_migration_roster_under(&self.me, &proposal, &roster, contracts)
            .map_err(super::node_error)?;
        proposal_out(&proposal, &history, &roster, false, &registry)
    }

    fn migration_certify(
        &self,
        proposal: &str,
        votes: &[String],
    ) -> Result<api::MigrationCertificate, api::Error> {
        let core = self.core();
        let registry = core.node.registry().clone();
        let proposal = file("proposal", proposal, |bytes| {
            MigrationProposal::from_bytes(bytes, &registry)
        })?;
        let votes = votes
            .iter()
            .map(|vote| file("vote", vote, MigrationVote::from_bytes))
            .collect::<Result<Vec<_>, _>>()?;
        let count = votes.len();
        let certificate = MigrationCertificate::new(proposal, votes)
            .map_err(|error| api::Error::new("invalid_argument", error.to_string()))?;
        let id = core
            .node
            .verify_migration_certificate(&certificate)
            .map_err(super::node_error)?;
        Ok(api::MigrationCertificate {
            channel: text::channel(&certificate.proposal().source),
            successor: text::channel(&certificate.proposal().successor),
            migration: digest(&id.0),
            votes: count,
            certificate: encoded(certificate.to_bytes())?,
        })
    }

    /// Writes the successor's first entries as its creator seat and returns
    /// them as an activation file.
    fn migration_activation(
        &self,
        certificate: &str,
        roster: &str,
    ) -> Result<api::MigrationActivation, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let certificate = file("certificate", certificate, MigrationCertificate::from_bytes)?;
        let proposal = certificate.proposal().clone();
        let roster = file("roster", roster, |bytes| {
            MigrationRoster::from_bytes(bytes, &registry)
        })?;
        let activation = core
            .node
            .prepare_successor_activation(&self.me, &certificate, &roster, super::now())
            .map_err(super::node_error)?;
        let entries =
            airc_proto::migration::SuccessorActivation::from_bytes(&activation, &registry)
                .map_err(api::Error::internal)?
                .envelopes()
                .len();
        Ok(api::MigrationActivation {
            channel: text::channel(&proposal.source),
            successor: text::channel(&proposal.successor),
            migration: digest(&proposal.id(&registry).map_err(api::Error::internal)?.0),
            entries,
            activation: text::hex(&activation),
        })
    }

    /// Starts a successor from its activation file and tracks it.
    fn migration_activate(&self, activation: &str) -> Result<api::Channel, api::Error> {
        let bytes = text::unhex(activation).ok_or_else(|| api::Error::argument("activation"))?;
        let mut core = self.core();
        let (successor, _) = core
            .node
            .import_successor_activation(&bytes)
            .map_err(super::node_error)?;
        self.tend_successions(&mut core);
        Ok(self.channel_info(&mut core, &successor))
    }

    /// Assembles and verifies an unlock against the pinned policy, and
    /// journals it before it takes effect.
    fn migration_unlock(
        &self,
        source: &ChannelId,
        migrations: &[String],
        signatures: &[String],
    ) -> Result<api::MigrationStatus, api::Error> {
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let abandoned = migrations
            .iter()
            .map(|hex| parse_migration(hex, source))
            .collect::<Result<Vec<_>, _>>()?;
        let votes = signatures
            .iter()
            .map(|vote| {
                file(
                    "signature",
                    vote,
                    airc_proto::migration::AbandonmentSignature::from_bytes,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let pin = core
            .node
            .migration_policy(source)
            .ok_or_else(|| api::Error::invalid("the channel has no pinned migration policy"))?
            .id(&registry)
            .map_err(api::Error::internal)?;
        let invalid =
            |error: airc_proto::Error| api::Error::new("invalid_argument", error.to_string());
        let abandonment = MigrationAbandonment::new(source.clone(), pin, abandoned, &registry)
            .map_err(invalid)?;
        let unlock = MigrationUnlock::new(abandonment, votes).map_err(invalid)?;
        let record = core
            .node
            .prepare_migration_unlock(&unlock)
            .map_err(super::node_error)?;
        if let Some(record) = record {
            core.journal.append(std::slice::from_ref(&record))?;
            core.node.restore(record).map_err(super::node_error)?;
        }
        self.migration_status(&mut core, source)
    }

    pub(super) fn migration_status(
        &self,
        core: &mut Core,
        id: &ChannelId,
    ) -> Result<api::MigrationStatus, api::Error> {
        let registry = core.node.registry().clone();
        let policy = core
            .node
            .migration_policy(id)
            .map(|policy| policy_out(policy, &registry))
            .transpose()?;
        let info = self.channel_info(core, id);
        let succession = core.node.succession(id);
        Ok(api::MigrationStatus {
            channel: info.channel,
            policy,
            migration: succession
                .as_ref()
                .map(|succession| digest(&succession.migration.0)),
            successor: info.successor,
            succession_disputed: info.succession_disputed,
            predecessor: info.predecessor,
            missing_history: info.missing_history,
            pending_resends: core
                .node
                .pending_resends(&self.me, id)
                .ok()
                .map(|pending| pending.len())
                .filter(|count| *count > 0),
            abandoned: core
                .node
                .abandoned_migrations(id)
                .iter()
                .map(|id| digest(&id.0))
                .collect(),
        })
    }
}
