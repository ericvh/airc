//! Detached migration certificates, pinned policies, and quorum boundaries.

use airc_crypto::suites::{Classic, PostQuantum};
use airc_crypto::{Digest, PublicKey, Registry, SecretKey, SeededEntropy, SuiteId};
use airc_proto::migration::{
    MigrationCertificate, MigrationHead, MigrationHistory, MigrationId, MigrationOwner,
    MigrationPolicy, MigrationProposal, MigrationRoster, MigrationSeat, MigrationStanding,
    MigrationVote, MigrationVoter, SuccessorTerms,
};
use airc_proto::{ChannelId, HistoryAccess, MAX_ENVELOPE_VERSION, MsgId, Role};

struct Cutover {
    registry: Registry,
    secrets: Vec<SecretKey>,
    voters: Vec<MigrationVoter>,
    policy: MigrationPolicy,
    proposal: MigrationProposal,
}

impl Cutover {
    fn group() -> Self {
        Self::with_voter_suites([Classic::ID, Classic::ID, Classic::ID, PostQuantum::ID])
    }

    fn with_voter_suites(suites: [SuiteId; 4]) -> Self {
        let registry = Registry::default();
        let mut entropy = SeededEntropy::new(b"migration electorate");
        let (secrets, voters) = suites
            .into_iter()
            .map(|id| {
                let suite = registry.get(id).unwrap();
                let (secret, authority) = suite.sig_keygen(&mut entropy).unwrap();
                let (_, legacy) = suite.sig_keygen(&mut entropy).unwrap();
                let voter = MigrationVoter {
                    owner: MigrationOwner::Legacy(legacy),
                    authority,
                };
                (secret, voter)
            })
            .unzip::<_, _, Vec<_>, Vec<_>>();
        let source = ChannelId::Group(digest(&registry, Classic::ID, b"predecessor"));
        let successor = ChannelId::Group(digest(&registry, PostQuantum::ID, b"successor"));
        let policy = MigrationPolicy::new(source.clone(), 3, 1, voters.clone(), &registry).unwrap();
        let proposal = MigrationProposal {
            policy: policy.id(&registry).unwrap(),
            previous: None,
            acl: vec![MsgId(digest(&registry, Classic::ID, b"source ACL"))],
            history: digest(&registry, Classic::ID, b"accepted history"),
            roster: digest(&registry, PostQuantum::ID, b"successor roster"),
            source,
            successor,
            successor_version: MAX_ENVELOPE_VERSION,
        };
        Self {
            registry,
            secrets,
            voters,
            policy,
            proposal,
        }
    }

    fn votes(&self, proposal: &MigrationProposal, indices: &[usize]) -> Vec<MigrationVote> {
        indices
            .iter()
            .map(|&index| {
                proposal
                    .endorse(
                        &self.proposal.policy,
                        &self.policy,
                        &self.secrets[index],
                        &self.registry,
                    )
                    .unwrap()
            })
            .collect()
    }

    fn certify(&self, proposal: MigrationProposal, indices: &[usize]) -> MigrationCertificate {
        let votes = self.votes(&proposal, indices);
        MigrationCertificate::new(proposal, votes).unwrap()
    }
}

fn digest(registry: &Registry, id: SuiteId, value: &[u8]) -> Digest {
    registry.get(id).unwrap().hash(&[value])
}

fn legacy_key(voter: &MigrationVoter) -> &PublicKey {
    let MigrationOwner::Legacy(key) = &voter.owner else {
        unreachable!("fixture uses legacy owners")
    };
    key
}

#[test]
fn mixed_suite_certificate_round_trips_with_subset_independent_id() {
    let f = Cutover::group();
    let registry = &f.registry;
    let a = f.certify(f.proposal.clone(), &[3, 2, 1]);
    let b = f.certify(f.proposal.clone(), &[0, 1, 3]);
    assert_ne!(a, b);
    let bytes = a.to_bytes().unwrap();
    assert_eq!(MigrationCertificate::from_bytes(&bytes).unwrap(), a);

    let expected_id = f.proposal.id(registry).unwrap();
    for certificate in [a, b] {
        assert_eq!(
            certificate
                .verify(&f.proposal.policy, &f.policy, registry)
                .unwrap(),
            expected_id
        );
    }

    let mut unsupported = bytes;
    unsupported[0] += 1;
    assert!(MigrationCertificate::from_bytes(&unsupported).is_err());
}

#[test]
fn a_partition_cannot_certify_competing_cutoffs_with_one_double_voter() {
    let f = Cutover::group();
    let mut alternative = f.proposal.clone();
    alternative.history = digest(&f.registry, Classic::ID, b"partitioned history");
    let a = f.certify(f.proposal.clone(), &[0, 1, 2]);
    let b = f.certify(alternative, &[0, 3]);

    assert!(a.verify(&f.proposal.policy, &f.policy, &f.registry).is_ok());
    assert!(
        b.verify(&f.proposal.policy, &f.policy, &f.registry)
            .is_err()
    );
    assert!(
        MigrationCertificate::new(f.proposal.clone(), f.votes(&f.proposal, &[0, 0, 3])).is_err()
    );
}

#[test]
fn signatures_cannot_be_moved_to_a_different_history_or_successor() {
    let f = Cutover::group();
    let votes = f.votes(&f.proposal, &[0, 1, 3]);

    let mut alternatives = vec![f.proposal.clone(); 4];
    alternatives[0].acl[0] = MsgId(digest(&f.registry, Classic::ID, b"different ACL"));
    alternatives[1].history = digest(&f.registry, Classic::ID, b"different history");
    alternatives[2].successor = ChannelId::Group(digest(&f.registry, PostQuantum::ID, b"other"));
    alternatives[3].roster = digest(&f.registry, PostQuantum::ID, b"different roster");

    for proposal in alternatives {
        assert_ne!(
            f.proposal.id(&f.registry).unwrap(),
            proposal.id(&f.registry).unwrap()
        );
        let modified = MigrationCertificate::new(proposal, votes.clone()).unwrap();
        assert!(
            modified
                .verify(&f.proposal.policy, &f.policy, &f.registry)
                .is_err()
        );
    }
}

#[test]
fn policy_cannot_reduce_the_quorum_duplicate_owners_or_replace_the_pin() {
    let f = Cutover::group();
    let source = f.proposal.source.clone();
    assert!(MigrationPolicy::new(source.clone(), 2, 1, f.voters.clone(), &f.registry).is_err());
    assert!(MigrationPolicy::new(source.clone(), 3, 2, f.voters.clone(), &f.registry).is_err());

    let mut duplicate = f.voters.clone();
    duplicate[0].owner = duplicate[1].owner.clone();
    assert!(MigrationPolicy::new(source.clone(), 3, 1, duplicate, &f.registry).is_err());

    let mut reused = f.voters.clone();
    reused[0].authority = reused[1].authority.clone();
    assert!(MigrationPolicy::new(source.clone(), 3, 1, reused, &f.registry).is_err());

    let alternative = MigrationPolicy::new(source, 4, 1, f.voters.clone(), &f.registry).unwrap();
    let unpinned = MigrationProposal {
        policy: alternative.id(&f.registry).unwrap(),
        ..f.proposal.clone()
    };
    assert!(
        unpinned
            .endorse(&f.proposal.policy, &alternative, &f.secrets[0], &f.registry)
            .is_err()
    );
    let certificate = f.certify(f.proposal.clone(), &[0, 1, 2, 3]);
    assert!(
        certificate
            .verify(
                &alternative.id(&f.registry).unwrap(),
                &f.policy,
                &f.registry
            )
            .is_err()
    );
    assert!(
        certificate
            .verify(&f.proposal.policy, &alternative, &f.registry)
            .is_err()
    );
}

#[test]
fn a_direct_cutover_requires_both_contacts() {
    let f = Cutover::group();
    let registry = &f.registry;
    let voters = f.voters[..2].to_vec();
    let source =
        ChannelId::direct(legacy_key(&voters[0]), legacy_key(&voters[1]), registry).unwrap();
    let successor =
        ChannelId::direct(&voters[0].authority, &voters[1].authority, registry).unwrap();
    assert!(MigrationPolicy::new(source.clone(), 1, 0, voters.clone(), registry).is_err());
    let policy = MigrationPolicy::new(source.clone(), 2, 1, voters, registry).unwrap();
    let proposal = MigrationProposal {
        source,
        successor,
        policy: policy.id(registry).unwrap(),
        roster: digest(registry, Classic::ID, b"direct roster"),
        acl: Vec::new(),
        ..f.proposal
    };
    let first = proposal
        .endorse(&proposal.policy, &policy, &f.secrets[0], registry)
        .unwrap();
    let second = proposal
        .endorse(&proposal.policy, &policy, &f.secrets[1], registry)
        .unwrap();
    let one = MigrationCertificate::new(proposal.clone(), vec![first.clone()]).unwrap();
    assert!(one.verify(&proposal.policy, &policy, registry).is_err());
    let both = MigrationCertificate::new(proposal.clone(), vec![first, second]).unwrap();
    assert!(both.verify(&proposal.policy, &policy, registry).is_ok());
}

#[test]
fn a_peer_without_the_successor_suite_can_authenticate_the_cutover() {
    let f = Cutover::with_voter_suites([Classic::ID; 4]);
    let mut proposal = f.proposal.clone();
    proposal.previous = Some(MigrationId(digest(
        &f.registry,
        PostQuantum::ID,
        b"previous",
    )));
    let certificate = f.certify(proposal.clone(), &[0, 1, 2]);
    let mut legacy_registry = Registry::empty();
    legacy_registry
        .register(std::sync::Arc::new(Classic))
        .unwrap();

    assert!(
        certificate
            .verify(&f.proposal.policy, &f.policy, &legacy_registry)
            .is_ok()
    );
    assert!(
        proposal
            .endorse(
                &f.proposal.policy,
                &f.policy,
                &f.secrets[0],
                &legacy_registry
            )
            .is_err()
    );
}

#[test]
fn an_oversized_certificate_cannot_be_constructed_or_decoded() {
    use airc_crypto::Signature;
    use airc_proto::{decode_strict, encode, limits::MAX_MIGRATION_CERTIFICATE_BYTES};

    let f = Cutover::group();
    let signature = Signature::new(Classic::ID, vec![0; MAX_MIGRATION_CERTIFICATE_BYTES]);
    let encoded_vote = encode(&(0_u16, &signature)).unwrap();
    let vote: MigrationVote = decode_strict(&encoded_vote).unwrap();
    assert!(MigrationCertificate::new(f.proposal.clone(), vec![vote]).is_err());

    let encoded_certificate = encode(&(1_u8, (&f.proposal, vec![(0_u16, signature)]))).unwrap();
    assert!(MigrationCertificate::from_bytes(&encoded_certificate).is_err());

    let certificate: MigrationCertificate = decode_strict(&encoded_certificate[1..]).unwrap();
    assert!(
        certificate
            .verify(&f.proposal.policy, &f.policy, &f.registry)
            .is_err()
    );
}

#[test]
fn decoding_internal_fields_does_not_bypass_portable_vote_order() {
    use airc_proto::{decode_strict, encode};

    let f = Cutover::group();
    let mut votes = f.votes(&f.proposal, &[0, 1, 2]);
    votes.push(votes[0].clone());
    let fields = encode(&(&f.proposal, &votes)).unwrap();
    let certificate: MigrationCertificate = decode_strict(&fields).unwrap();
    assert!(certificate.to_bytes().is_err());
}

#[test]
fn migration_history_commits_to_a_canonical_source_and_exact_heads() {
    let f = Cutover::group();
    let source = f.proposal.source.clone();
    let a = MigrationHead {
        author: legacy_key(&f.voters[0]).clone(),
        seq: 1,
        id: MsgId(digest(&f.registry, Classic::ID, b"first head")),
    };
    let b = MigrationHead {
        author: legacy_key(&f.voters[1]).clone(),
        seq: 0,
        id: MsgId(digest(&f.registry, Classic::ID, b"second head")),
    };
    let mut heads = vec![a.clone(), b];
    heads.sort_unstable_by(|a, b| a.author.cmp(&b.author));
    let history = MigrationHistory::new(source.clone(), heads.clone(), &f.registry).unwrap();
    let canonical = history.to_bytes().unwrap();
    let suite = f.registry.get(source.suite()).unwrap();
    let framed = airc_proto::signing_input("airc/channel-migration-history/v1", &canonical);
    assert_eq!(
        history.commitment(&f.registry).unwrap(),
        suite.hash(&[&framed])
    );
    assert_eq!(
        canonical,
        airc_proto::encode(&(1u8, &source, &heads)).unwrap()
    );
    assert_eq!(
        MigrationHistory::from_bytes(&canonical, &f.registry).unwrap(),
        history
    );
    heads.reverse();
    assert_eq!(
        MigrationHistory::new(source.clone(), heads.clone(), &f.registry).unwrap(),
        history,
    );
    let unsorted = airc_proto::encode(&(1u8, &source, &heads)).unwrap();
    assert!(MigrationHistory::from_bytes(&unsorted, &f.registry).is_err());
    assert!(MigrationHistory::new(source.clone(), vec![a.clone(), a], &f.registry).is_err());

    let mut moved = history.heads().to_vec();
    moved[0].seq += 1;
    let different_head = MigrationHistory::new(source.clone(), moved, &f.registry).unwrap();
    let other_source = ChannelId::Group(digest(&f.registry, Classic::ID, b"other source"));
    let different_source = MigrationHistory::new(other_source, heads, &f.registry).unwrap();
    assert_ne!(
        history.commitment(&f.registry).unwrap(),
        different_head.commitment(&f.registry).unwrap()
    );
    assert_ne!(
        history.commitment(&f.registry).unwrap(),
        different_source.commitment(&f.registry).unwrap()
    );

    let oversized_header = airc_proto::encode(&(
        1u8,
        source,
        airc_proto::limits::MAX_MIGRATION_HISTORY_HEADS + 1,
    ))
    .unwrap();
    assert!(matches!(
        MigrationHistory::from_bytes(&oversized_header, &f.registry),
        Err(airc_proto::Error::TooLarge { .. })
    ));
    let header = airc_proto::encode(&(1u8, history.source())).unwrap();
    assert_eq!(canonical[header.len()], 2);
    let mut overlong_count = canonical.clone();
    overlong_count.splice(header.len()..=header.len(), [0x82, 0]);
    assert!(MigrationHistory::from_bytes(&overlong_count, &f.registry).is_err());

    let mut unsupported = canonical.clone();
    unsupported[0] += 1;
    assert!(MigrationHistory::from_bytes(&unsupported, &f.registry).is_err());
    let mut trailing = canonical;
    trailing.push(0);
    assert!(MigrationHistory::from_bytes(&trailing, &f.registry).is_err());
}

#[test]
fn migration_history_v1_matches_an_independently_encoded_fixture() {
    // Group under suite 1, one Ed25519 author, and final sequence 130.
    const WIRE: [u8; 107] = [
        0x01, 0x00, 0x01, 0x20, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
        0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11,
        0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x01, 0x01, 0x20, 0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1,
        0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda,
        0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07, 0x51, 0x1a, 0x82, 0x01, 0x01, 0x20,
        0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22,
        0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22, 0x22,
        0x22, 0x22,
    ];
    const COMMITMENT: [u8; 32] = [
        0xcd, 0xdf, 0x65, 0xa8, 0xa1, 0x10, 0xe1, 0xd9, 0x97, 0x8a, 0xc7, 0x18, 0xbb, 0x5d, 0x48,
        0x80, 0x2a, 0x26, 0x0d, 0x6c, 0x1d, 0x7b, 0x51, 0xff, 0x66, 0xed, 0x52, 0xd3, 0x88, 0x49,
        0x72, 0xc7,
    ];
    let registry = Registry::default();
    let history = MigrationHistory::from_bytes(&WIRE, &registry).unwrap();
    assert_eq!(
        history.source(),
        &ChannelId::Group(Digest::new(Classic::ID, vec![0x11; 32]))
    );
    assert_eq!(history.heads().len(), 1);
    assert_eq!(history.heads()[0].seq, 130);
    assert_eq!(
        history.heads()[0].id,
        MsgId(Digest::new(Classic::ID, vec![0x22; 32]))
    );
    assert_eq!(history.to_bytes().unwrap(), WIRE);
    assert_eq!(
        history.commitment(&registry).unwrap(),
        Digest::new(Classic::ID, COMMITMENT.to_vec()),
    );
}

#[test]
fn direct_migration_history_allows_an_empty_cut_and_limits_the_author_count() {
    let fixture = Cutover::group();
    let registry = &fixture.registry;
    let a = legacy_key(&fixture.voters[0]);
    let b = legacy_key(&fixture.voters[1]);
    let direct = ChannelId::direct(a, b, registry).unwrap();

    let empty = MigrationHistory::new(direct.clone(), vec![], registry).unwrap();
    assert_eq!(
        MigrationHistory::from_bytes(&empty.to_bytes().unwrap(), registry).unwrap(),
        empty
    );
    assert!(MigrationHistory::new(fixture.proposal.source, vec![], registry).is_err());

    let third_head = airc_proto::encode(&(1u8, &direct, 3usize)).unwrap();
    assert!(matches!(
        MigrationHistory::from_bytes(&third_head, registry),
        Err(airc_proto::Error::TooLarge { .. })
    ));
}

#[test]
fn bootstrap_approvals_bind_the_source_policy_and_each_original_anchor() {
    use airc_proto::migration::{MigrationApproval, MigrationBootstrap};
    use std::collections::BTreeMap;

    let fixture = Cutover::with_voter_suites([Classic::ID; 4]);
    let registry = &fixture.registry;
    let policy = &fixture.policy;
    let source = policy.source();
    let pin = policy.id(registry).unwrap();
    let expected: BTreeMap<_, _> = fixture
        .voters
        .iter()
        .map(|voter| (legacy_key(voter), &voter.authority))
        .collect();
    let approvals: Vec<_> = fixture
        .voters
        .iter()
        .zip(&fixture.secrets)
        .rev()
        .map(|(voter, secret)| {
            MigrationApproval::endorse(source, &pin, legacy_key(voter), secret, registry).unwrap()
        })
        .collect();
    let full = MigrationBootstrap::new(policy.clone(), approvals.clone()).unwrap();
    let bytes = full.to_bytes().unwrap();
    let decoded = MigrationBootstrap::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, full);
    assert_eq!(decoded.verify(&expected, registry).unwrap(), pin);

    let subset = MigrationBootstrap::new(policy.clone(), approvals[..3].to_vec()).unwrap();
    assert!(subset.verify(&expected, registry).is_err());
    assert!(MigrationBootstrap::new(policy.clone(), vec![approvals[0].clone(); 2]).is_err());

    let other_source = ChannelId::Group(digest(registry, Classic::ID, b"other source"));
    for replacement in [
        MigrationPolicy::new(other_source, 3, 1, fixture.voters.clone(), registry).unwrap(),
        MigrationPolicy::new(source.clone(), 4, 1, fixture.voters.clone(), registry).unwrap(),
    ] {
        let substituted = MigrationBootstrap::new(replacement, approvals.clone()).unwrap();
        assert!(substituted.verify(&expected, registry).is_err());
    }
    let exchanged: BTreeMap<_, _> = fixture
        .voters
        .iter()
        .zip(fixture.voters.iter().rev())
        .map(|(voter, other)| (legacy_key(voter), &other.authority))
        .collect();
    assert!(full.verify(&exchanged, registry).is_err());
}

#[test]
fn bootstrap_rejects_unbounded_counts_before_reading_entries() {
    use airc_proto::migration::MigrationBootstrap;

    let fixture = Cutover::group();
    let excessive = airc_proto::limits::MAX_OBSERVERS + 2;
    let voters =
        airc_proto::encode(&(1u8, &fixture.proposal.source, 1u16, 0u16, excessive)).unwrap();
    assert!(matches!(
        MigrationBootstrap::from_bytes(&voters),
        Err(airc_proto::Error::TooLarge {
            what: "migration bootstrap owners",
            ..
        })
    ));
    let approvals = airc_proto::encode(&(1u8, &fixture.policy, excessive)).unwrap();
    assert!(matches!(
        MigrationBootstrap::from_bytes(&approvals),
        Err(airc_proto::Error::TooLarge {
            what: "migration bootstrap approvals",
            ..
        })
    ));
}

#[test]
fn bootstrap_decode_rejects_noncanonical_electorates() {
    use airc_proto::migration::{MigrationApproval, MigrationBootstrap};

    let fixture = Cutover::group();
    let source = fixture.policy.source();
    let approvals: [MigrationApproval; 0] = [];
    let mut voters = fixture.policy.voters().to_vec();
    voters.reverse();
    let wire = |voters: &[MigrationVoter]| {
        airc_proto::encode(&(1u8, (source, 3u16, 1u16, voters), approvals.as_slice())).unwrap()
    };
    assert!(MigrationBootstrap::from_bytes(&wire(&voters)).is_err());
    voters.reverse();
    voters[1].owner = voters[0].owner.clone();
    assert!(MigrationBootstrap::from_bytes(&wire(&voters)).is_err());
    voters[1].owner = fixture.policy.voters()[1].owner.clone();
    voters[1].authority = voters[0].authority.clone();
    assert!(MigrationBootstrap::from_bytes(&wire(&voters)).is_err());
}

fn seat(
    registry: &Registry,
    entropy: &mut SeededEntropy,
    suite: SuiteId,
    standing: MigrationStanding,
) -> MigrationSeat {
    let suite = registry.get(suite).unwrap();
    let (_, identity) = suite.sig_keygen(entropy).unwrap();
    let (_, kem_key) = suite.kem_keygen(entropy).unwrap();
    MigrationSeat {
        owner: MigrationOwner::Legacy(identity.clone()),
        identity,
        kem_key,
        standing,
    }
}

fn terms(name: &str) -> SuccessorTerms {
    SuccessorTerms {
        name: name.into(),
        nonce: [7; 16],
        max_hops: airc_proto::limits::DEFAULT_MAX_HOPS,
        sub_lifetime_ms: airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        max_subs: 0,
    }
}

#[test]
fn migration_roster_commits_to_a_canonical_successor_and_seats() {
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"migration roster");
    let member = MigrationStanding::Member {
        role: Role::Writer,
        history: HistoryAccess::FromGrant,
    };
    let mut seats = vec![
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Creator,
        ),
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Observer,
        ),
        seat(&registry, &mut entropy, PostQuantum::ID, member),
    ];
    let roster = MigrationRoster::group(terms("Successor"), seats.clone(), &registry).unwrap();
    let successor = roster.successor().clone();
    // The successor is the group whose genesis the roster determines: the
    // creator seat signs it as its own owner, and the observer is permanent.
    let genesis = roster.genesis().unwrap();
    assert_eq!(genesis.channel_id(&registry).unwrap(), successor);
    assert_eq!(genesis.creator, seats[0].identity);
    assert!(genesis.creator_chain.is_empty());
    assert_eq!(genesis.observers.len(), 1);
    assert_eq!(genesis.observers[0].identity, seats[1].identity);
    assert!(roster.seats().is_sorted_by(|a, b| a.owner < b.owner));
    assert_eq!(roster.seat(&seats[2].owner), Some(&seats[2]));
    let canonical = roster.to_bytes().unwrap();
    assert_eq!(canonical[0], 1);
    assert_eq!(
        MigrationRoster::from_bytes(&canonical, &registry).unwrap(),
        roster
    );
    let suite = registry.get(PostQuantum::ID).unwrap();
    let framed = airc_proto::signing_input("airc/channel-migration-roster/v1", &canonical);
    assert_eq!(
        roster.commitment(&registry).unwrap(),
        suite.hash(&[&framed])
    );
    seats.reverse();
    assert_eq!(
        MigrationRoster::group(terms("Successor"), seats.clone(), &registry).unwrap(),
        roster
    );
    let mut descending = roster.seats().to_vec();
    descending.reverse();
    let unsorted =
        airc_proto::encode(&(1u8, (&successor, Some(terms("Successor")), &descending))).unwrap();
    assert!(MigrationRoster::from_bytes(&unsorted, &registry).is_err());
    let mut newer = canonical;
    newer[0] = 2;
    assert!(MigrationRoster::from_bytes(&newer, &registry).is_err());
    // A successor ID that does not follow from the roster is refused.
    let named = ChannelId::Group(digest(&registry, PostQuantum::ID, b"elsewhere"));
    let elsewhere =
        airc_proto::encode(&(1u8, (&named, Some(terms("Successor")), roster.seats()))).unwrap();
    assert!(MigrationRoster::from_bytes(&elsewhere, &registry).is_err());
    // Other terms name another successor.
    let renamed = MigrationRoster::group(terms("Other"), seats.clone(), &registry).unwrap();
    assert_ne!(renamed.successor(), &successor);

    // A change of role is a different commitment.
    let mut promoted = roster.seats().to_vec();
    for seat in &mut promoted {
        if let MigrationStanding::Member { role, .. } = &mut seat.standing {
            *role = Role::Admin;
        }
    }
    let promoted = MigrationRoster::group(terms("Successor"), promoted, &registry).unwrap();
    assert_ne!(
        roster.commitment(&registry).unwrap(),
        promoted.commitment(&registry).unwrap()
    );

    // A group needs one creator; seats use one suite and distinct owners
    // and identities; a genesis the protocol refuses names no successor.
    let two_creators = vec![
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Creator,
        ),
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Creator,
        ),
    ];
    assert!(MigrationRoster::group(terms("Successor"), two_creators, &registry).is_err());
    assert!(MigrationRoster::group(terms("Successor"), Vec::new(), &registry).is_err());
    let mixed = vec![
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Creator,
        ),
        seat(&registry, &mut entropy, Classic::ID, member),
    ];
    assert!(MigrationRoster::group(terms("Successor"), mixed, &registry).is_err());
    let mut repeated = roster.seats()[0].clone();
    repeated.owner = MigrationOwner::Legacy(roster.seats()[1].identity.clone());
    let repeated = vec![roster.seats()[0].clone(), repeated];
    assert!(MigrationRoster::group(terms("Successor"), repeated, &registry).is_err());
    let party = vec![
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Creator,
        ),
        seat(
            &registry,
            &mut entropy,
            PostQuantum::ID,
            MigrationStanding::Party,
        ),
    ];
    assert!(MigrationRoster::group(terms("Successor"), party, &registry).is_err());
    let unbounded = SuccessorTerms {
        sub_lifetime_ms: 0,
        ..terms("Successor")
    };
    assert!(MigrationRoster::group(unbounded, seats, &registry).is_err());
}

#[test]
fn a_direct_successor_roster_seats_the_two_parties_its_id_names() {
    let registry = Registry::default();
    let mut entropy = SeededEntropy::new(b"direct roster");
    let a = seat(
        &registry,
        &mut entropy,
        Classic::ID,
        MigrationStanding::Party,
    );
    let b = seat(
        &registry,
        &mut entropy,
        Classic::ID,
        MigrationStanding::Party,
    );
    let roster = MigrationRoster::direct(vec![a.clone(), b.clone()], &registry).unwrap();
    assert_eq!(
        roster.successor(),
        &ChannelId::direct(&a.identity, &b.identity, &registry).unwrap()
    );
    assert!(roster.genesis().is_none());
    assert!(MigrationRoster::direct(vec![a.clone()], &registry).is_err());
    let member = MigrationSeat {
        standing: MigrationStanding::Creator,
        ..b
    };
    assert!(MigrationRoster::direct(vec![a, member], &registry).is_err());
}

/// A sealed chat entry at position `seq` of `author` in `channel`, under
/// `keys` of the epoch `epoch`.
fn sealed_entry(
    registry: &Registry,
    channel: &ChannelId,
    secret: &SecretKey,
    author: &PublicKey,
    seq: u64,
    epoch: &MsgId,
    keys: &airc_proto::EpochKeys,
) -> airc_proto::Signed<airc_proto::Envelope> {
    use airc_proto::{Body, Chain, Content, Envelope, Sealed, Slot};
    let body = Body::Chat {
        content: Content::text("kept"),
        reply_to: None,
    };
    let slot = Slot {
        channel,
        author,
        seq,
    };
    let sealed = Sealed::seal(slot, Chain::Content, epoch, keys, &body, registry).unwrap();
    let mut envelope = Envelope::new(
        channel.clone(),
        author.clone(),
        seq,
        None,
        Body::Sealed(sealed),
    );
    envelope.auth = vec![epoch.clone()];
    envelope.seal(secret, registry).unwrap()
}

#[test]
fn a_history_archive_seals_its_keys_to_one_kem_key_and_checks_its_envelopes() {
    use airc_proto::EpochKeys;
    use airc_proto::migration::HistoryArchive;

    let registry = Registry::default();
    let classic = registry.get(Classic::ID).unwrap();
    let mut entropy = SeededEntropy::new(b"history archive");
    let (secret, author) = classic.sig_keygen(&mut entropy).unwrap();
    let source = ChannelId::Group(digest(&registry, Classic::ID, b"archived source"));
    let other = ChannelId::Group(digest(&registry, Classic::ID, b"other source"));
    let epoch = MsgId(digest(&registry, Classic::ID, b"first epoch"));
    let keys = EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap();
    let envelope = sealed_entry(&registry, &source, &secret, &author, 0, &epoch, &keys);
    // The recipient's KEM key may belong to another suite.
    let post_quantum = registry.get(PostQuantum::ID).unwrap();
    let (kem_secret, kem_public) = post_quantum.kem_keygen(&mut entropy).unwrap();
    let (other_secret, _) = post_quantum.kem_keygen(&mut entropy).unwrap();
    let held = vec![(epoch.clone(), keys.clone())];

    let archive = HistoryArchive::seal(
        source.clone(),
        &kem_public,
        &held,
        vec![envelope.clone()],
        &registry,
        &mut entropy,
    )
    .unwrap();
    let bytes = archive.to_bytes().unwrap();
    assert_eq!(bytes[0], 1, "format version");
    let decoded = HistoryArchive::from_bytes(&bytes, &registry).unwrap();
    assert_eq!(decoded, archive);
    assert_eq!(decoded.source(), &source);
    assert_eq!(decoded.recipient(), &kem_public);
    assert_eq!(decoded.envelopes(), std::slice::from_ref(&envelope));
    assert_eq!(decoded.open_keys(&kem_secret, &registry).unwrap(), held);
    assert!(decoded.open_keys(&other_secret, &registry).is_err());
    // The keys appear nowhere in plaintext.
    assert!(!bytes.windows(keys.control.len()).any(|w| w == keys.control));

    // Another version, trailing bytes, and an oversized input are refused.
    let mut newer = bytes.clone();
    newer[0] = 2;
    assert!(HistoryArchive::from_bytes(&newer, &registry).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(HistoryArchive::from_bytes(&trailing, &registry).is_err());
    let oversized = vec![1u8; airc_proto::limits::MAX_HISTORY_ARCHIVE_BYTES + 1];
    assert!(matches!(
        HistoryArchive::from_bytes(&oversized, &registry),
        Err(airc_proto::Error::TooLarge { .. })
    ));

    // An envelope of another channel, or with a broken signature, is refused.
    let stranger = sealed_entry(&registry, &other, &secret, &author, 0, &epoch, &keys);
    assert!(
        HistoryArchive::seal(
            source.clone(),
            &kem_public,
            &held,
            vec![stranger],
            &registry,
            &mut entropy,
        )
        .is_err()
    );
    // The last bytes are the last envelope's signature.
    let mut tampered = bytes;
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(HistoryArchive::from_bytes(&tampered, &registry).is_err());

    // Keys must fit the source suite and be strictly ascending by epoch.
    let unsorted = vec![held[0].clone(), held[0].clone()];
    assert!(
        HistoryArchive::seal(
            source.clone(),
            &kem_public,
            &unsorted,
            vec![],
            &registry,
            &mut entropy
        )
        .is_err()
    );
    let short = vec![(
        epoch,
        EpochKeys {
            control: vec![0; 3],
            content: None,
        },
    )];
    assert!(
        HistoryArchive::seal(source, &kem_public, &short, vec![], &registry, &mut entropy).is_err()
    );
}

#[test]
fn policy_proposal_and_vote_files_round_trip_and_refuse_other_versions() {
    let cutover = Cutover::group();
    let registry = &cutover.registry;
    let policy = cutover.policy.to_bytes().unwrap();
    assert_eq!(policy[0], 1);
    assert_eq!(
        MigrationPolicy::from_bytes(&policy, registry).unwrap(),
        cutover.policy
    );
    let proposal = cutover.proposal.to_bytes(registry).unwrap();
    assert_eq!(
        MigrationProposal::from_bytes(&proposal, registry).unwrap(),
        cutover.proposal
    );
    let vote = cutover
        .proposal
        .endorse(
            &cutover.proposal.policy,
            &cutover.policy,
            &cutover.secrets[0],
            registry,
        )
        .unwrap();
    let bytes = vote.to_bytes().unwrap();
    assert_eq!(MigrationVote::from_bytes(&bytes).unwrap(), vote);
    for file in [&policy, &proposal, &bytes] {
        let mut newer = file.clone();
        newer[0] = 2;
        assert!(MigrationPolicy::from_bytes(&newer, registry).is_err());
        assert!(MigrationProposal::from_bytes(&newer, registry).is_err());
        assert!(MigrationVote::from_bytes(&newer).is_err());
    }
    let mut longer = bytes;
    longer.push(0);
    assert!(MigrationVote::from_bytes(&longer).is_err());
    let mut longer = policy;
    longer.push(0);
    assert!(MigrationPolicy::from_bytes(&longer, registry).is_err());
    assert!(MigrationPolicy::from_bytes(&[], registry).is_err());
}

#[test]
fn an_owner_statement_file_carries_its_path_and_asks_only_its_signers() {
    use airc_proto::owner::{OwnerEndorsement, OwnerKeys, OwnerStatement, RecoveryPolicy};

    let registry = Registry::default();
    let suite = registry.get(Classic::ID).unwrap();
    let mut entropy = SeededEntropy::new(b"owner statement file");
    let mut keys = || {
        let (secret, signing) = suite.sig_keygen(&mut entropy).unwrap();
        let (_, encapsulation) = suite.kem_keygen(&mut entropy).unwrap();
        (
            secret,
            OwnerKeys {
                signing,
                encapsulation,
            },
        )
    };
    let (owner_secret, owner_keys) = keys();
    let (recovery_secret, recovery_keys) = keys();
    let (next_secret, next_keys) = keys();
    let (outsider, _) = keys();
    let policy = RecoveryPolicy::new(1, vec![recovery_keys.signing], &registry).unwrap();
    let enrollment = OwnerStatement::enroll(owner_keys, policy, &registry).unwrap();
    let bytes = enrollment.to_bytes().unwrap();
    let decoded = OwnerStatement::from_bytes(&bytes, &registry).unwrap();
    assert_eq!(decoded, enrollment);
    assert!(enrollment.endorse(&outsider, &registry).is_err());
    let endorsements: Vec<OwnerEndorsement> = [&owner_secret, &recovery_secret]
        .into_iter()
        .map(|secret| {
            let endorsement = enrollment.endorse(secret, &registry).unwrap();
            let file = endorsement.to_bytes().unwrap();
            OwnerEndorsement::from_bytes(&file).unwrap()
        })
        .collect();
    assert!(
        enrollment
            .assemble(endorsements[..1].to_vec(), &registry)
            .is_err()
    );
    let (owner, records, history) = enrollment.assemble(endorsements, &registry).unwrap();
    assert_eq!(history.owner(), &owner);
    assert_eq!(enrollment.owner(&registry).unwrap(), owner);

    // A recovery carries the path it extends, so a state directory without
    // the history can endorse and submit it.
    let recovery = OwnerStatement::recover(records.clone(), next_keys.clone(), &registry).unwrap();
    let recovery = OwnerStatement::from_bytes(&recovery.to_bytes().unwrap(), &registry).unwrap();
    assert_eq!(recovery.owner(&registry).unwrap(), owner);
    assert!(recovery.endorse(&owner_secret, &registry).is_err());
    let endorsements = [&recovery_secret, &next_secret]
        .map(|secret| recovery.endorse(secret, &registry).unwrap())
        .to_vec();
    let (_, path, history) = recovery.assemble(endorsements, &registry).unwrap();
    assert_eq!(path.len(), 2);
    assert_eq!(history.keys(), &next_keys);
    // A file of another version is refused.
    let rotation = OwnerStatement::rotate(records, next_keys, &registry).unwrap();
    let mut newer = rotation.to_bytes().unwrap();
    newer[0] = 2;
    assert!(OwnerStatement::from_bytes(&newer, &registry).is_err());
}

/// Release benchmark of the largest migration evidence: a history of
/// `MAX_MIGRATION_HISTORY_HEADS` heads and a roster of
/// `MAX_MIGRATION_ROSTER_SEATS` seats, built, encoded, decoded, and
/// committed to, with the classic and the hybrid suite. A hybrid seat is
/// about 5.3 KB, so a hybrid roster of 2,048 seats stays under
/// `MAX_MIGRATION_ROSTER_BYTES`.
#[test]
#[ignore = "release benchmark"]
fn benchmark_largest_migration_evidence() {
    use airc_crypto::suites::Hybrid;
    use airc_proto::limits::{MAX_MIGRATION_HISTORY_HEADS, MAX_MIGRATION_ROSTER_SEATS};
    use std::time::{Duration, Instant};

    /// The result of `f` and the time it took.
    fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
        let start = Instant::now();
        (f(), start.elapsed())
    }

    let registry = Registry::default();
    for (name, id) in [("classic", Classic::ID), ("hybrid", Hybrid::ID)] {
        let suite = registry.get(id).unwrap();
        let mut entropy = SeededEntropy::new(name.as_bytes());
        let count = MAX_MIGRATION_HISTORY_HEADS.max(MAX_MIGRATION_ROSTER_SEATS);
        let keys: Vec<_> = (0..count)
            .map(|_| {
                let (_, signing) = suite.sig_keygen(&mut entropy).unwrap();
                let (_, kem) = suite.kem_keygen(&mut entropy).unwrap();
                (signing, kem)
            })
            .collect();
        let source = ChannelId::Group(digest(&registry, id, b"source"));
        let heads: Vec<MigrationHead> = keys[..MAX_MIGRATION_HISTORY_HEADS]
            .iter()
            .enumerate()
            .map(|(index, (author, _))| MigrationHead {
                author: author.clone(),
                seq: index as u64,
                id: MsgId(digest(&registry, id, &index.to_le_bytes())),
            })
            .collect();
        let (history, history_new) =
            timed(|| MigrationHistory::new(source, heads, &registry).unwrap());
        let bytes = history.to_bytes().unwrap();
        let (decoded, history_decode) =
            timed(|| MigrationHistory::from_bytes(&bytes, &registry).unwrap());
        let (_, history_commit) = timed(|| decoded.commitment(&registry).unwrap());

        let seat_count = if id == Hybrid::ID {
            2048
        } else {
            MAX_MIGRATION_ROSTER_SEATS
        };
        let seats: Vec<MigrationSeat> = keys[..seat_count]
            .iter()
            .enumerate()
            .map(|(index, (identity, kem_key))| MigrationSeat {
                owner: MigrationOwner::Legacy(identity.clone()),
                identity: identity.clone(),
                kem_key: kem_key.clone(),
                standing: if index == 0 {
                    MigrationStanding::Creator
                } else {
                    MigrationStanding::Member {
                        role: Role::Writer,
                        history: HistoryAccess::Full,
                    }
                },
            })
            .collect();
        let terms = SuccessorTerms {
            name: "successor".into(),
            nonce: [1; 16],
            max_hops: 4,
            sub_lifetime_ms: 60_000,
            max_subs: 0,
        };
        let (roster, roster_new) =
            timed(|| MigrationRoster::group(terms, seats, &registry).unwrap());
        let roster_bytes = roster.to_bytes().unwrap();
        let (decoded, roster_decode) =
            timed(|| MigrationRoster::from_bytes(&roster_bytes, &registry).unwrap());
        let (_, roster_commit) = timed(|| decoded.commitment(&registry).unwrap());
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        println!(
            "suite={name} heads={MAX_MIGRATION_HISTORY_HEADS} history_bytes={} \
             history_new_ms={:.1} history_decode_ms={:.1} history_commit_ms={:.2} \
             seats={seat_count} roster_bytes={} roster_new_ms={:.1} \
             roster_decode_ms={:.1} roster_commit_ms={:.2}",
            bytes.len(),
            ms(history_new),
            ms(history_decode),
            ms(history_commit),
            roster_bytes.len(),
            ms(roster_new),
            ms(roster_decode),
            ms(roster_commit),
        );
    }
}

#[test]
fn a_history_manifest_binds_its_parts_and_refuses_other_versions() {
    use airc_proto::EpochKeys;
    use airc_proto::migration::{
        HistoryArchive, HistoryArchivePart, HistoryManifest, history_archive_version,
    };

    let registry = Registry::default();
    let classic = registry.get(Classic::ID).unwrap();
    let mut entropy = SeededEntropy::new(b"history manifest");
    let source = ChannelId::Group(digest(&registry, Classic::ID, b"manifest source"));
    let epoch = MsgId(digest(&registry, Classic::ID, b"manifest epoch"));
    let keys = EpochKeys::generate(Classic::ID, &registry, &mut entropy).unwrap();
    let envelopes: Vec<_> = (0..6)
        .map(|_| {
            let (secret, author) = classic.sig_keygen(&mut entropy).unwrap();
            sealed_entry(&registry, &source, &secret, &author, 0, &epoch, &keys)
        })
        .collect();
    let (kem_secret, kem_public) = classic.kem_keygen(&mut entropy).unwrap();
    let held = vec![(epoch, keys)];
    let boundary = MigrationId(digest(&registry, Classic::ID, b"cutover"));

    let parts: Vec<Vec<u8>> =
        HistoryArchivePart::split(&source, envelopes.clone(), 1024, &registry)
            .unwrap()
            .iter()
            .map(|part| part.to_bytes().unwrap())
            .collect();
    assert!(parts.len() > 1);
    let manifest = HistoryManifest::seal(
        source.clone(),
        Some(boundary.clone()),
        &kem_public,
        &held,
        &parts,
        &registry,
        &mut entropy,
    )
    .unwrap();
    let bytes = manifest.to_bytes().unwrap();
    assert_eq!(history_archive_version(&bytes), Some(2));
    let decoded = HistoryManifest::from_bytes(&bytes, &registry).unwrap();
    assert_eq!(decoded, manifest);
    assert_eq!(decoded.boundary(), Some(&boundary));
    assert_eq!(
        decoded.total(),
        parts.iter().map(|part| part.len() as u64).sum::<u64>()
    );
    assert_eq!(decoded.open_keys(&kem_secret, &registry).unwrap(), held);
    // The parts carry every envelope, in order, each checked on its own.
    let mut carried = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let checked = decoded.check_part(part, &registry).unwrap();
        assert_eq!(checked.index(), index);
        carried.extend(checked.envelopes().iter().cloned());
    }
    assert_eq!(carried, envelopes);
    // Neither format reads the other: a manifest is no single file, and a
    // single file no manifest.
    assert!(HistoryArchive::from_bytes(&bytes, &registry).is_err());
    let single = HistoryArchive::seal(
        source.clone(),
        &kem_public,
        &held,
        envelopes,
        &registry,
        &mut entropy,
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    assert!(HistoryManifest::from_bytes(&single, &registry).is_err());
    // Another version and trailing bytes are refused.
    let mut newer = bytes.clone();
    newer[0] = 3;
    assert!(HistoryManifest::from_bytes(&newer, &registry).is_err());
    let mut trailing = bytes;
    trailing.push(0);
    assert!(HistoryManifest::from_bytes(&trailing, &registry).is_err());
    // A part of another manifest does not match.
    let other = HistoryManifest::seal(
        source,
        None,
        &kem_public,
        &held,
        &parts[..1],
        &registry,
        &mut entropy,
    )
    .unwrap();
    assert!(other.check_part(&parts[1], &registry).is_err());
    assert!(other.check_part(&parts[0], &registry).is_ok());
    // No part at all is no manifest.
    assert!(
        HistoryManifest::seal(
            other.source().clone(),
            None,
            &kem_public,
            &held,
            &[],
            &registry,
            &mut entropy,
        )
        .is_err()
    );
}
