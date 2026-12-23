//! Migration policies, proposals, votes, certificates and bootstrap
//! evidence.
//!
//! A voter is a name. Dana votes with a post-quantum key and every other
//! voter with a classic key. Every voter is a legacy owner, whose original
//! key also is its bootstrap anchor.
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use airc_crypto::suites::{Classic, PostQuantum};
use airc_crypto::{Digest, PublicKey, Registry, SecretKey, SeededEntropy, Signature, SuiteId};
use airc_proto::migration::{
    MigrationApproval, MigrationBootstrap, MigrationCertificate, MigrationId, MigrationOwner,
    MigrationPolicy, MigrationPolicyId, MigrationProposal, MigrationVote, MigrationVoter,
};
use airc_proto::{ChannelId, Error, MAX_ENVELOPE_VERSION, MsgId, decode_strict, encode, limits};
use cucumber::{arguments::names, given, then, when};

use super::Protocol;

pub(super) struct Case {
    pub(super) registry: Registry,
    /// The voters in the order in which the policy step names them.
    voters: Vec<(String, SecretKey, MigrationVoter)>,
    pub(super) policy: MigrationPolicy,
    pub(super) proposal: MigrationProposal,
    /// Every certificate that the owners assembled.
    certificates: Vec<MigrationCertificate>,
    /// A proposal that takes the place of the one the voters signed.
    changed: Option<MigrationProposal>,
    approvals: Vec<MigrationApproval>,
    /// What the last verification returned.
    verified: Option<MigrationId>,
    pinned: Option<MigrationPolicyId>,
}

/// Leaves out the secret keys.
impl fmt::Debug for Case {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("Migration")
            .field("policy", &self.policy)
            .field("proposal", &self.proposal)
            .finish_non_exhaustive()
    }
}

pub(super) fn digest(suite: SuiteId, value: &str) -> Digest {
    Registry::default()
        .get(suite)
        .unwrap()
        .hash(&[value.as_bytes()])
}

pub(super) fn group(suite: SuiteId, name: &str) -> ChannelId {
    ChannelId::Group(digest(suite, name))
}

fn voter(name: &str) -> (SecretKey, MigrationVoter) {
    let registry = Registry::default();
    let id = if name == "Dana" {
        PostQuantum::ID
    } else {
        Classic::ID
    };
    let suite = registry.get(id).unwrap();
    let mut entropy = SeededEntropy::new(format!("migration voter {name}").as_bytes());
    let (secret, authority) = suite.sig_keygen(&mut entropy).unwrap();
    let (_, legacy) = suite.sig_keygen(&mut entropy).unwrap();
    let owner = MigrationOwner::Legacy(legacy);
    (secret, MigrationVoter { owner, authority })
}

fn legacy_key(voter: &MigrationVoter) -> &PublicKey {
    let MigrationOwner::Legacy(key) = &voter.owner else {
        unreachable!("every voter is a legacy owner")
    };
    key
}

impl Case {
    pub(super) fn new(direct: bool, threshold: u16, electorate: &[&str]) -> Self {
        let registry = Registry::default();
        let voters: Vec<_> = electorate
            .iter()
            .map(|name| {
                let (secret, voter) = voter(name);
                ((*name).to_owned(), secret, voter)
            })
            .collect();
        let (source, successor) = if direct {
            let [(_, _, a), (_, _, b)] = voters.as_slice() else {
                panic!("name the two contacts of the direct channel");
            };
            (
                ChannelId::direct(legacy_key(a), legacy_key(b), &registry).unwrap(),
                ChannelId::direct(&a.authority, &b.authority, &registry).unwrap(),
            )
        } else {
            (
                group(Classic::ID, "predecessor"),
                group(PostQuantum::ID, "successor"),
            )
        };
        let electorate = voters.iter().map(|(_, _, voter)| voter.clone()).collect();
        let policy =
            MigrationPolicy::new(source.clone(), threshold, 1, electorate, &registry).unwrap();
        let acl = if direct {
            Vec::new()
        } else {
            vec![MsgId(digest(Classic::ID, "source ACL"))]
        };
        let proposal = MigrationProposal {
            policy: policy.id(&registry).unwrap(),
            previous: None,
            acl,
            history: digest(Classic::ID, "accepted history"),
            roster: digest(successor.suite(), "successor roster"),
            source,
            successor,
            successor_version: MAX_ENVELOPE_VERSION,
        };
        Self {
            registry,
            voters,
            policy,
            proposal,
            certificates: Vec::new(),
            changed: None,
            approvals: Vec::new(),
            verified: None,
            pinned: None,
        }
    }

    /// The ID the replica pinned: the one of the policy that the voters use.
    fn pin(&self) -> MigrationPolicyId {
        self.policy.id(&self.registry).unwrap()
    }

    fn secret(&self, name: &str) -> &SecretKey {
        let (_, secret, _) = self.voters.iter().find(|(n, ..)| n == name).unwrap();
        secret
    }

    fn electorate(&self) -> Vec<MigrationVoter> {
        self.voters
            .iter()
            .map(|(_, _, voter)| voter.clone())
            .collect()
    }

    pub(super) fn votes(&self, proposal: &MigrationProposal, list: &str) -> Vec<MigrationVote> {
        names(list)
            .into_iter()
            .map(|name| {
                proposal
                    .endorse(&self.pin(), &self.policy, self.secret(name), &self.registry)
                    .unwrap()
            })
            .collect()
    }

    fn verify(
        &mut self,
        certificate: &MigrationCertificate,
        pin: &MigrationPolicyId,
        policy: &MigrationPolicy,
        registry: &Registry,
    ) -> Result<(), Error> {
        self.verified = None;
        self.verified = Some(certificate.verify(pin, policy, registry)?);
        Ok(())
    }

    fn certify(&mut self, proposal: MigrationProposal, voters: &str) -> Result<(), Error> {
        let certificate =
            MigrationCertificate::new(proposal.clone(), self.votes(&proposal, voters))?;
        self.certificates.push(certificate.clone());
        let (pin, policy) = (self.pin(), self.policy.clone());
        self.verify(&certificate, &pin, &policy, &Registry::default())
    }

    /// The same electorate and source with a threshold of all voters.
    fn stricter_policy(&self, source: ChannelId) -> MigrationPolicy {
        let all = self.voters.len().try_into().unwrap();
        MigrationPolicy::new(source, all, 1, self.electorate(), &self.registry).unwrap()
    }

    pub(super) fn bootstrap(&self) -> MigrationBootstrap {
        MigrationBootstrap::new(self.policy.clone(), self.approvals.clone()).unwrap()
    }

    /// Verifies `evidence` against the anchors, each with the voting key at
    /// its place in `signers`.
    fn verify_bootstrap(
        &self,
        evidence: &MigrationBootstrap,
        signers: &[MigrationVoter],
    ) -> Result<MigrationPolicyId, Error> {
        let approvers: BTreeMap<_, _> = self
            .voters
            .iter()
            .zip(signers)
            .map(|((_, _, voter), signer)| (legacy_key(voter), &signer.authority))
            .collect();
        evidence.verify(&approvers, &self.registry)
    }

    fn approve(&mut self) {
        let pin = self.pin();
        self.approvals = self
            .voters
            .iter()
            .map(|(_, secret, voter)| {
                MigrationApproval::endorse(
                    self.policy.source(),
                    &pin,
                    legacy_key(voter),
                    secret,
                    &self.registry,
                )
                .unwrap()
            })
            .collect();
        // The evidence orders the approvals itself: give them in the
        // opposite of its order.
        self.approvals
            .sort_unstable_by(|a, b| b.anchor().cmp(a.anchor()));
    }
}

fn case(world: &mut Protocol) -> &mut Case {
    world.migration.as_mut().expect("name the policy first")
}

fn classic_only() -> Registry {
    let mut registry = Registry::empty();
    registry.register(Arc::new(Classic)).unwrap();
    registry
}

#[given(
    regex = r"^a pinned (group|direct) policy needs (\d+) votes from ([A-Z][a-z]+(?:(?:, | and )[A-Z][a-z]+)*)$"
)]
fn pinned_policy(world: &mut Protocol, kind: String, threshold: u16, voters: String) {
    world.migration = Some(Box::new(Case::new(
        kind == "direct",
        threshold,
        &names(&voters),
    )));
}

#[given("the proposal names a previous cutover with a post-quantum ID")]
fn previous(world: &mut Protocol) {
    case(world).proposal.previous = Some(MigrationId(digest(PostQuantum::ID, "previous")));
}

#[given(
    regex = r"^([A-Z][a-z]+(?:(?:, | and )[A-Z][a-z]+)*) (?:certify|certifies) (the proposal|a proposal for a different history)$"
)]
#[when(
    regex = r"^([A-Z][a-z]+(?:(?:, | and )[A-Z][a-z]+)*) (?:certify|certifies) (the proposal|a proposal for a different history)$"
)]
fn certify(world: &mut Protocol, voters: String, which: String) {
    let case = case(world);
    let mut proposal = case.proposal.clone();
    if which == "a proposal for a different history" {
        proposal.history = digest(Classic::ID, "partitioned history");
    }
    world.outcome = Some(case.certify(proposal, &voters));
}

#[when(
    regex = r"^a replica verifies votes of ([A-Z][a-z]+(?:(?:, | and )[A-Z][a-z]+)*) for a proposal with a different (ACL frontier|history|successor|roster)$"
)]
fn moved_votes(world: &mut Protocol, voters: String, part: String) {
    let case = case(world);
    let votes = case.votes(&case.proposal, &voters);
    let mut changed = case.proposal.clone();
    match part.as_str() {
        "ACL frontier" => changed.acl = vec![MsgId(digest(Classic::ID, "different ACL"))],
        "history" => changed.history = digest(Classic::ID, "different history"),
        "successor" => changed.successor = group(PostQuantum::ID, "different successor"),
        "roster" => changed.roster = digest(PostQuantum::ID, "different roster"),
        _ => unreachable!("known proposal part"),
    }
    let certificate = MigrationCertificate::new(changed.clone(), votes).unwrap();
    case.changed = Some(changed);
    let (pin, policy) = (case.pin(), case.policy.clone());
    world.outcome = Some(case.verify(&certificate, &pin, &policy, &Registry::default()));
}

#[when(
    regex = r"^a replica verifies the certificate with (a different pinned policy ID|a policy that has a different ID)$"
)]
fn verify_with(world: &mut Protocol, evidence: String) {
    let case = case(world);
    let certificate = case.certificates.last().unwrap().clone();
    let other = case.stricter_policy(case.proposal.source.clone());
    let (pin, policy) = if evidence == "a different pinned policy ID" {
        (other.id(&case.registry).unwrap(), case.policy.clone())
    } else {
        (case.pin(), other)
    };
    world.outcome = Some(case.verify(&certificate, &pin, &policy, &Registry::default()));
}

#[when("a replica with only the classic suite verifies the certificate")]
fn verify_classic(world: &mut Protocol) {
    let case = case(world);
    let certificate = case.certificates.last().unwrap().clone();
    let (pin, policy) = (case.pin(), case.policy.clone());
    world.outcome = Some(case.verify(&certificate, &pin, &policy, &classic_only()));
}

#[when("Alice votes for a proposal under a policy that is not pinned")]
fn unpinned_vote(world: &mut Protocol) {
    let case = case(world);
    let other = case.stricter_policy(case.proposal.source.clone());
    let proposal = MigrationProposal {
        policy: other.id(&case.registry).unwrap(),
        ..case.proposal.clone()
    };
    let vote = proposal.endorse(&case.pin(), &other, case.secret("Alice"), &case.registry);
    world.outcome = Some(vote.map(drop));
}

#[when("Alice votes with only the classic suite")]
fn classic_vote(world: &mut Protocol) {
    let case = case(world);
    let vote = case.proposal.endorse(
        &case.pin(),
        &case.policy,
        case.secret("Alice"),
        &classic_only(),
    );
    world.outcome = Some(vote.map(drop));
}

#[when(regex = r"^a replica tries to (assemble|read|verify) a certificate above the size limit$")]
fn oversized(world: &mut Protocol, operation: String) {
    let case = case(world);
    let signature = Signature::new(
        Classic::ID,
        vec![0; limits::MAX_MIGRATION_CERTIFICATE_BYTES],
    );
    let fields = encode(&(&case.proposal, vec![(0_u16, &signature)])).unwrap();
    let result = match operation.as_str() {
        "assemble" => {
            let vote: MigrationVote =
                decode_strict(&encode(&(0_u16, &signature)).unwrap()).unwrap();
            MigrationCertificate::new(case.proposal.clone(), vec![vote]).map(drop)
        }
        "read" => {
            let version = 1;
            MigrationCertificate::from_bytes(&[&[version], fields.as_slice()].concat()).map(drop)
        }
        // The generic decoder does not apply the bounds of the file format.
        "verify" => {
            let certificate: MigrationCertificate = decode_strict(&fields).unwrap();
            let (pin, policy) = (case.pin(), case.policy.clone());
            case.verify(&certificate, &pin, &policy, &Registry::default())
        }
        _ => unreachable!("known certificate operation"),
    };
    world.outcome = Some(result);
}

#[when("a replica tries to encode a certificate that repeats a vote")]
fn repeated_vote(world: &mut Protocol) {
    let case = case(world);
    let mut votes = case.votes(&case.proposal, "Alice, Bob and Charlie");
    votes.push(votes[0].clone());
    // The generic decoder does not check the order of the votes.
    let fields = encode(&(&case.proposal, &votes)).unwrap();
    let certificate: MigrationCertificate = decode_strict(&fields).unwrap();
    world.outcome = Some(certificate.to_bytes().map(drop));
}

#[then("the replica accepts the certificate with the ID of the proposal")]
fn certified(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
    let case = case(world);
    let expected = case.proposal.id(&Registry::default()).unwrap();
    assert_eq!(case.verified.as_ref(), Some(&expected));
}

#[then("the two certificates are different")]
fn different_certificates(world: &mut Protocol) {
    let [first, second] = case(world).certificates.as_slice() else {
        panic!("certify the proposal two times");
    };
    assert_ne!(first, second);
}

#[then("the changed proposal has a different ID")]
fn different_proposal(world: &mut Protocol) {
    let case = case(world);
    let changed = case.changed.as_ref().unwrap().id(&case.registry).unwrap();
    assert_ne!(changed, case.proposal.id(&case.registry).unwrap());
}

#[when(
    regex = r"^(\d+) owners propose a (group|direct) policy with threshold (\d+) and fault bound (\d+)$"
)]
fn propose(world: &mut Protocol, owners: usize, kind: String, threshold: u16, faults: u16) {
    let voters: Vec<_> = (0..owners)
        .map(|index| voter(&format!("owner {index}")).1)
        .collect();
    let registry = Registry::default();
    let source = if kind == "direct" {
        ChannelId::direct(legacy_key(&voters[0]), legacy_key(&voters[1]), &registry).unwrap()
    } else {
        group(Classic::ID, "predecessor")
    };
    world.outcome =
        Some(MigrationPolicy::new(source, threshold, faults, voters, &registry).map(drop));
}

#[when(regex = r"^4 owners propose a group policy that repeats (an owner|a voting key)$")]
fn propose_repeated(world: &mut Protocol, item: String) {
    let mut voters = ["Alice", "Bob", "Charlie", "Dana"].map(|name| voter(name).1);
    if item == "an owner" {
        voters[0].owner = voters[1].owner.clone();
    } else {
        voters[0].authority = voters[1].authority.clone();
    }
    let source = group(Classic::ID, "predecessor");
    let policy = MigrationPolicy::new(source, 3, 1, voters.into(), &Registry::default());
    world.outcome = Some(policy.map(drop));
}

#[given(regex = r"^(.+) are the original anchors of a group$")]
fn original_anchors(world: &mut Protocol, anchors: String) {
    world.migration = Some(Box::new(Case::new(false, 3, &names(&anchors))));
}

#[given("each anchor approves the first migration policy")]
fn approve(world: &mut Protocol) {
    case(world).approve();
}

/// A complete case with every voter's approval, for the file formats.
pub(super) fn approved() -> Case {
    let mut case = Case::new(false, 3, &["Alice", "Bob", "Charlie", "Dana"]);
    // An approval needs an anchor of the source suite.
    case.voters.pop();
    case.policy = {
        let source = case.proposal.source.clone();
        MigrationPolicy::new(source, 3, 1, case.electorate(), &case.registry).unwrap()
    };
    case.proposal.policy = case.pin();
    case.approve();
    case
}

#[when(regex = r"^a replica verifies the bootstrap evidence( without the approval of Alice)?$")]
fn verify_bootstrap(world: &mut Protocol, without: String) {
    let case = case(world);
    let mut approvals = case.approvals.clone();
    if !without.is_empty() {
        let (_, _, alice) = &case.voters[0];
        approvals.retain(|approval| approval.anchor() != legacy_key(alice));
        assert_eq!(approvals.len(), case.voters.len() - 1);
    }
    let evidence = MigrationBootstrap::new(case.policy.clone(), approvals).unwrap();
    let result = case.verify_bootstrap(&evidence, &case.electorate());
    case.pinned = result.as_ref().ok().cloned();
    world.outcome = Some(result.map(drop));
}

#[then("the replica gets the ID of the approved policy")]
fn bootstrapped(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
    let case = case(world);
    assert_eq!(case.pinned.as_ref(), Some(&case.pin()));
}

#[when("the owners assemble the bootstrap evidence with two approvals of Alice")]
fn repeated_approval(world: &mut Protocol) {
    let case = case(world);
    let (_, _, alice) = &case.voters[0];
    let mut approvals = case.approvals.clone();
    let repeated = approvals
        .iter()
        .find(|approval| approval.anchor() == legacy_key(alice))
        .unwrap()
        .clone();
    approvals.push(repeated);
    world.outcome = Some(MigrationBootstrap::new(case.policy.clone(), approvals).map(drop));
}

#[when(
    regex = r"^a replica verifies the approvals for (a policy of another source|a policy with another threshold|anchors with the signing keys exchanged)$"
)]
fn substituted_bootstrap(world: &mut Protocol, change: String) {
    let case = case(world);
    let source = case.policy.source().clone();
    let mut signers = case.electorate();
    let policy = match change.as_str() {
        "a policy of another source" => {
            let other = group(Classic::ID, "other source");
            let threshold = case.policy.threshold();
            MigrationPolicy::new(other, threshold, 1, signers.clone(), &case.registry).unwrap()
        }
        "a policy with another threshold" => case.stricter_policy(source),
        "anchors with the signing keys exchanged" => {
            signers.reverse();
            case.policy.clone()
        }
        _ => unreachable!("known bootstrap change"),
    };
    let evidence = MigrationBootstrap::new(policy, case.approvals.clone()).unwrap();
    world.outcome = Some(case.verify_bootstrap(&evidence, &signers).map(drop));
}

#[when(
    regex = r"^a replica reads bootstrap evidence that claims 1 more than the most (owners|approvals)$"
)]
fn bootstrap_counts(world: &mut Protocol, items: String) {
    let case = case(world);
    // The creator and every observer are the original anchors of a group.
    let excessive = limits::MAX_OBSERVERS + 2;
    let bytes = if items == "owners" {
        encode(&(1_u8, case.policy.source(), 1_u16, 0_u16, excessive))
    } else {
        encode(&(1_u8, &case.policy, excessive))
    }
    .unwrap();
    world.outcome = Some(MigrationBootstrap::from_bytes(&bytes).map(drop));
}

#[when(
    regex = r"^a replica reads bootstrap evidence with (its voters in reverse order|a repeated owner|a repeated voting key)$"
)]
fn noncanonical_bootstrap(world: &mut Protocol, change: String) {
    let case = case(world);
    let mut voters = case.policy.voters().to_vec();
    match change.as_str() {
        "its voters in reverse order" => voters.reverse(),
        "a repeated owner" => voters[1].owner = voters[0].owner.clone(),
        "a repeated voting key" => voters[1].authority = voters[0].authority.clone(),
        _ => unreachable!("known electorate change"),
    }
    let mut approvals = case.approvals.clone();
    approvals.sort_unstable_by(|a, b| a.anchor().cmp(b.anchor()));
    // Write the fields without the order and the checks of the constructors.
    let policy = (
        case.policy.source(),
        case.policy.threshold(),
        case.policy.max_faults(),
        voters,
    );
    let bytes = encode(&(1_u8, policy, approvals)).unwrap();
    world.outcome = Some(MigrationBootstrap::from_bytes(&bytes).map(drop));
}

#[then("the migration check succeeds")]
fn succeeds(world: &mut Protocol) {
    assert_eq!(world.outcome(), &Ok(()));
}

#[then(regex = r#"^the migration check refuses: "([^"]+)"$"#)]
fn refuses(world: &mut Protocol, reason: String) {
    let found = match world.outcome() {
        Err(Error::Invalid(found)) => (*found).to_owned(),
        Err(error @ (Error::Crypto(_) | Error::NonCanonical | Error::SignerMismatch)) => {
            error.to_string()
        }
        other => panic!("expected the refusal {reason:?}, got {other:?}"),
    };
    assert_eq!(found, reason);
}

#[then(regex = r"^the migration check refuses: the (.+) (?:is|are) too large$")]
fn too_large(world: &mut Protocol, what: String) {
    match world.outcome() {
        Err(Error::TooLarge { what: found, .. }) => assert_eq!(*found, what),
        other => panic!("expected {what:?} to be too large, got {other:?}"),
    }
}
