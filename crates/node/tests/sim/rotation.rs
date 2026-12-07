use super::*;
use airc_node::{MemberRoleChange, MemberRoleUpdate};

#[test]
fn a_delegated_member_can_rotate_only_to_a_key_authorized_by_its_owner() {
    let mut world = World::new(901);
    let (a, owner) = world.add("owner");
    let (b, former) = world.add("former");
    let (c, successor) = world.add("successor");
    let channel = world
        .node(&a)
        .create_channel(&owner, "work", &[], idem(1), NOW)
        .unwrap();
    world.say(&a, &owner, &channel, "before admission");
    let delegate = |subject: &PublicKey| {
        Signed::seal(
            &Delegation {
                issuer: owner.clone(),
                subject: subject.clone(),
                kind: ParticipantKind::Agent,
                may_delegate: false,
                channels: ChannelScope::Only(vec![channel.clone()]),
                not_before_ms: NOW,
                not_after_ms: None,
                sub: false,
            },
            &key("owner").0,
            &Registry::default(),
        )
        .unwrap()
    };
    let chain = [delegate(&former)];
    let former_kem = world.kems[&former].clone();
    world
        .node(&a)
        .grant(
            &owner,
            &channel,
            MemberAdmission {
                subject: &former,
                kem_key: &former_kem,
                chain: &chain,
                role: Role::Writer,
                history: HistoryAccess::FromGrant,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world.node(&b).join(&channel);
    world.node(&c).join(&channel);
    world.settle();
    world.say(&a, &owner, &channel, "former history");
    world.settle();

    let unapproved = world
        .node(&c)
        .rotation_proof(&successor, &channel, &former, NOW)
        .unwrap();
    assert_eq!(
        world
            .node(&b)
            .rotate_identity(&former, &channel, unapproved, idem(3), NOW),
        Err(Error::Rejected(Reject::Chain))
    );
    world
        .node(&c)
        .set_delegation(&successor, &[delegate(&successor)], NOW)
        .unwrap();
    let proof = world
        .node(&c)
        .rotation_proof(&successor, &channel, &former, NOW)
        .unwrap();
    world
        .node(&b)
        .rotate_identity(&former, &channel, proof, idem(3), NOW)
        .unwrap();
    world.settle();
    let members = world.node(&a).members(&channel).unwrap();
    assert!(!members.contains_key(&former));
    assert_eq!(members[&successor].owner, owner);
    assert_eq!(members[&successor].kind, Some(ParticipantKind::Agent));
    assert_eq!(members[&successor].history, HistoryAccess::FromGrant);
    world.say(&c, &successor, &channel, "successor message");
    world.settle();
    assert_eq!(
        world.chats(&c, &successor, &channel),
        ["former history", "successor message"]
    );

    let update = |role, change| MemberRoleUpdate {
        subject: &successor,
        role,
        change,
    };
    let node = world.node(&a);
    node.change_member_role(
        &owner,
        &channel,
        update(Role::Operator, MemberRoleChange::Promote),
        idem(5),
        NOW,
    )
    .unwrap();
    assert_eq!(
        node.change_member_role(
            &owner,
            &channel,
            update(
                Role::Reader,
                MemberRoleChange::Demote {
                    previous: Role::Writer
                }
            ),
            idem(6),
            NOW,
        ),
        Err(Error::MemberRoleChanged),
    );
    let demotion = node
        .change_member_role(
            &owner,
            &channel,
            update(
                Role::Reader,
                MemberRoleChange::Demote {
                    previous: Role::Operator,
                },
            ),
            idem(6),
            NOW,
        )
        .unwrap();
    let member = node.members(&channel).unwrap().remove(&successor).unwrap();
    assert_eq!(member.role, Role::Reader);
    assert_eq!(member.owner, owner);
    assert_eq!(member.kind, Some(ParticipantKind::Agent));
    assert_eq!(
        node.change_member_role(
            &owner,
            &channel,
            update(
                Role::Reader,
                MemberRoleChange::Demote {
                    previous: Role::Operator
                }
            ),
            idem(6),
            NOW,
        ),
        Ok(demotion)
    );
    assert_eq!(
        world.chats(&a, &owner, &channel),
        ["before admission", "former history", "successor message"]
    );
}

#[test]
fn a_rotation_keeps_the_owner_id_and_waits_for_an_active_vote() {
    use airc_proto::{Consistency, Electorate, QuorumDeclaration, QuorumKind, Threshold};

    let mut world = World::new(903);
    let (channel, parties) = shared_channel(&mut world, &["owner"]);
    let [(a, owner)] = parties.as_slice() else {
        unreachable!()
    };
    let (b, successor) = world.add("successor");
    world.node(&b).join(&channel);
    let vote = world
        .node(a)
        .declare_quorum(
            owner,
            &channel,
            QuorumDeclaration {
                name: "Approve?".into(),
                electorate: Electorate::Owners(vec![owner.clone()]),
                threshold: Threshold::Unanimous,
                consistency: Consistency::Strict,
                kind: QuorumKind::Vote {
                    deadline_ms: NOW + 1_000,
                },
            },
            idem(2),
            NOW,
        )
        .unwrap();
    let proof = world
        .node(&b)
        .rotation_proof(&successor, &channel, owner, NOW)
        .unwrap();
    assert!(
        world
            .node(a)
            .rotate_identity(owner, &channel, proof.clone(), idem(3), NOW)
            .is_err()
    );
    world
        .node(a)
        .cast_ballot(owner, &channel, &vote, true, idem(4), NOW)
        .unwrap();
    for _ in 0..3 {
        world.node(a).tick(NOW);
    }
    assert_eq!(
        world.node(a).quorums(owner, &channel).unwrap()[0].outcome,
        Some(true)
    );
    world
        .node(a)
        .rotate_identity(owner, &channel, proof, idem(3), NOW)
        .unwrap();
    world.settle();
    let members = world.node(&b).members(&channel).unwrap();
    assert_eq!(members[&successor].owner, *owner);
    assert_eq!(members[&successor].role, Role::Admin);
    assert_eq!(
        world.node(&b).quorums(&successor, &channel).unwrap()[0].outcome,
        Some(true)
    );
}

#[test]
fn a_named_arbiter_keeps_its_seat_for_the_contract() {
    let mut world = World::new(904);
    let (channel, parties) = shared_channel(&mut world, &["owner"]);
    let [(a, owner)] = parties.as_slice() else {
        unreachable!()
    };
    let (b, successor) = world.add("successor");
    world
        .node(a)
        .declare(
            owner,
            &channel,
            Declaration {
                name: "work".into(),
                arbiter: owner.clone(),
                slots: 1,
                lease_ms: 5_000,
                margin_ms: 50,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    let proof = world
        .node(&b)
        .rotation_proof(&successor, &channel, owner, NOW)
        .unwrap();
    assert!(
        world
            .node(a)
            .rotate_identity(owner, &channel, proof, idem(3), NOW)
            .is_err()
    );
    assert!(world.node(a).members(&channel).unwrap().contains_key(owner));
}

#[test]
fn another_members_declarations_alone_do_not_pin_a_signing_identity() {
    use airc_proto::{Consistency, Electorate, QuorumDeclaration, QuorumKind, Threshold};

    let mut world = World::new(905);
    let (channel, parties) = shared_channel(&mut world, &["owner", "writer"]);
    let [(a, owner), (b, writer)] = parties.as_slice() else {
        unreachable!()
    };
    let (c, successor) = world.add("successor");
    world.node(&c).join(&channel);
    world
        .node(b)
        .declare(
            writer,
            &channel,
            Declaration {
                name: "work".into(),
                arbiter: owner.clone(),
                slots: 1,
                lease_ms: 5_000,
                margin_ms: 50,
            },
            idem(2),
            NOW,
        )
        .unwrap();
    world
        .node(b)
        .declare_quorum(
            writer,
            &channel,
            QuorumDeclaration {
                name: "Approve?".into(),
                electorate: Electorate::Owners(vec![owner.clone()]),
                threshold: Threshold::Unanimous,
                consistency: Consistency::Strict,
                kind: QuorumKind::Vote {
                    deadline_ms: NOW + 1_000,
                },
            },
            idem(3),
            NOW,
        )
        .unwrap();
    world.settle();
    assert_eq!(world.node(a).contracts(owner, &channel).unwrap().len(), 1);
    assert_eq!(world.node(a).quorums(owner, &channel).unwrap().len(), 1);
    let proof = world
        .node(&c)
        .rotation_proof(&successor, &channel, owner, NOW)
        .unwrap();
    world
        .node(a)
        .rotate_identity(owner, &channel, proof, idem(4), NOW)
        .unwrap();
    assert!(
        world
            .node(a)
            .members(&channel)
            .unwrap()
            .contains_key(&successor)
    );
}
