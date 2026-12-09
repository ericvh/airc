//! Migration requests: drafting and approving a first policy, pinning it,
//! proposing and checking a successor, and certifying votes. One function
//! per operation.

use std::collections::BTreeMap;

use airc_crypto::Registry;
use airc_proto::ChannelId;
use airc_proto::migration::{
    MigrationApproval, MigrationBootstrap, MigrationCertificate, MigrationHistory, MigrationPolicy,
    MigrationProposal, MigrationRoster, MigrationStanding, MigrationVote,
};
use serde_json::Value;

use super::{Core, Request, Shared, api, channel, result, text};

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
    pub(super) fn handle_migration(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::MigrationPolicy {
                channel: token,
                voters,
                threshold,
                max_faults,
            } => {
                result(self.migration_policy(&channel(&token)?, &voters, threshold, max_faults)?)
            }
            Request::MigrationApprove { policy } => result(self.migration_approve(&policy)?),
            Request::MigrationPin {
                bootstrap,
                policy,
                id,
            } => result(self.migration_pin(
                bootstrap.as_deref(),
                policy.as_deref(),
                id.as_deref(),
            )?),
            request @ Request::MigrationPropose { .. } => result(self.migration_propose(request)?),
            Request::MigrationCheck {
                proposal,
                history,
                roster,
            } => result(self.migration_check(&proposal, &history, &roster)?),
            Request::MigrationCertify { proposal, votes } => {
                result(self.migration_certify(&proposal, &votes)?)
            }
            Request::MigrationStatus { channel: token } => {
                let id = channel(&token)?;
                result(self.migration_status(&mut self.core(), &id)?)
            }
            _ => unreachable!("request belongs to the migration dispatcher"),
        }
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

    fn migration_propose(&self, request: Request) -> Result<api::MigrationProposal, api::Error> {
        let Request::MigrationPropose {
            channel: token,
            suite,
            name,
            max_hops,
            sub_ttl_ms,
            max_subs,
        } = request
        else {
            unreachable!("a proposal request");
        };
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
            .propose_migration(&self.me, &id, &draft)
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
            .validate_migration_roster(&self.me, &proposal, &roster)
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
        })
    }
}
