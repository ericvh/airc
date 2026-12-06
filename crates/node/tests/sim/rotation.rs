use super::*;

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
            &former,
            &former_kem,
            &chain,
            Role::Writer,
            HistoryAccess::FromGrant,
            idem(2),
            NOW,
        )
        .unwrap();
    world.node(&b).join(&channel);
    world.node(&c).join(&channel);
    world.settle();

    let unapproved = world
        .node(&c)
        .rotation_proof(&successor, &channel, &former)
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
        .rotation_proof(&successor, &channel, &former)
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
    assert_eq!(world.chats(&a, &owner, &channel), ["successor message"]);
}
