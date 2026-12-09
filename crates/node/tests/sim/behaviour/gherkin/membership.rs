use super::*;

#[when(regex = r"^(\w+) gives (\w+) the writer role with access to the full history$")]
fn full_history(s: &mut Scenario, admin: String, reader: String) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&admin];
    let (_, recipient) = &c.participants[&reader];
    c.world.grant(
        peer,
        issuer,
        &c.id,
        recipient,
        Role::Writer,
        HistoryAccess::Full,
    );
}

#[given(regex = r"^(\w+) adds (\w+) as a helper$")]
fn add_helper(s: &mut Scenario, issuer: String, helper: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&issuer];
    let identity = subs::admit(&mut c.world, peer, key, &c.id, &helper, NOW);
    assert!(
        c.participants
            .insert(helper, (peer.clone(), identity))
            .is_none()
    );
}

#[then(regex = r"^the replicas for (.+) show (\w+) as a helper of (\w+)$")]
fn helper_record(s: &mut Scenario, replicas: String, helper: String, issuer: String) {
    let c = s.channel();
    let (_, helper) = &c.participants[&helper];
    let (_, issuer) = &c.participants[&issuer];
    for replica in names(&replicas) {
        let (peer, _) = &c.participants[replica];
        let members = c.world.node(peer).members(&c.id).unwrap();
        let member = &members[helper];
        assert_eq!(member.role, Role::Writer, "{replica}");
        assert_eq!(member.history, HistoryAccess::FromGrant, "{replica}");
        assert_eq!(member.issuer.as_ref(), Some(issuer), "{replica}");
        assert_eq!(
            member.expires_ms,
            Some(NOW + airc_proto::limits::DEFAULT_SUB_LIFETIME_MS),
            "{replica}"
        );
        assert_eq!(&member.owner, issuer, "{replica}");
        assert_eq!(member.kind, Some(ParticipantKind::Agent), "{replica}");
    }
}

#[then(regex = r"^(\w+) reads (no messages|these messages(?: in order)?)(?::(?: (.+))?)?$")]
fn chat_history(
    s: &mut Scenario,
    reader: String,
    mode: String,
    inline: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let mut expected = if mode == "no messages" {
        assert!(
            step.table.is_none() && inline.is_empty(),
            "leave the expected history empty"
        );
        Vec::new()
    } else {
        expected_messages(step, &inline)
    };
    let c = s.channel();
    let (peer, identity) = &c.participants[&reader];
    let mut actual = c.world.chats(peer, identity, &c.id);
    if mode != "these messages in order" {
        actual.sort();
        expected.sort_unstable();
    }
    assert_eq!(actual, expected, "history for {reader}");
}

#[then(regex = r"^the replica for (\w+) has (\d+) fewer entries than the replica for (\w+)$")]
fn held_count(s: &mut Scenario, reader: String, difference: usize, other: String) {
    let c = s.channel();
    let count = c.world.node(&c.participants[&reader].0).held(&c.id);
    assert_eq!(
        count + difference,
        c.world.node(&c.participants[&other].0).held(&c.id)
    );
}

#[then(regex = r"^the replicas for (\w+) and (\w+) have the same members$")]
fn same_members(s: &mut Scenario, reader: String, other: String) {
    let c = s.channel();
    let first = c
        .world
        .node(&c.participants[&reader].0)
        .members(&c.id)
        .unwrap();
    assert_eq!(
        first,
        c.world
            .node(&c.participants[&other].0)
            .members(&c.id)
            .unwrap()
    );
}

#[when(regex = r"^(\w+) tries to give helper (\w+) (the operator role|full history)$")]
fn helper_grant(s: &mut Scenario, operator: String, helper: String, change: String) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&operator];
    let (_, subject) = &c.participants[&helper];
    let (role, history) = if change == "the operator role" {
        (Role::Operator, HistoryAccess::FromGrant)
    } else {
        (Role::Writer, HistoryAccess::Full)
    };
    let chain = subs::sub_chain(
        &operator,
        subject,
        &c.id,
        airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
    );
    let kem = c.world.kems[subject].clone();
    let retry = c.world.fresh();
    let node = c.world.node(peer);
    node.take_stored();
    let result = node.grant(
        issuer,
        &c.id,
        MemberAdmission {
            subject,
            kem_key: &kem,
            chain: &chain,
            role,
            history,
        },
        retry,
        NOW,
    );
    s.grant = Some((result, node.take_stored().is_empty()));
}

#[then("the node rejects the grant because of the role and stores no entry")]
fn rejected_grant(s: &mut Scenario) {
    let (result, no_entry) = s.grant.take().expect("try a grant first");
    assert_eq!(result, Err(Error::Rejected(Reject::Role)));
    assert!(no_entry, "the refused grant changed stored entries");
}

#[given(regex = r"^(\w+) creates a channel with (\w+) as a permanent observer$")]
fn with_observer(s: &mut Scenario, creator: String, observer: String) {
    assert!(s.channel.is_none(), "channel already created");
    let mut world = World::new(11);
    let admin = world.add(&creator);
    let (peer, identity) = world.add(&observer);
    let observers = [Observer {
        identity: identity.clone(),
        kem_key: world.kems[&identity].clone(),
    }];
    let node = world.node(&admin.0);
    let id = node
        .create_channel(&admin.1, "ops", &observers, idem(1), NOW)
        .unwrap();
    let retried = node
        .create_channel(&admin.1, "ops", &observers, idem(1), NOW)
        .unwrap();
    let other = node
        .create_channel(&admin.1, "ops", &observers, idem(2), NOW)
        .unwrap();
    assert_eq!(id, retried);
    assert_ne!(id, other);
    world.node(&peer).join(&id);
    let mut channel = Channel::from_created(world, id, &creator, admin);
    channel.participants.insert(observer, (peer, identity));
    s.channel = Some(channel);
}

#[when(regex = r"^(\w+) (revokes|asks the node to revoke|tries to revoke) the access of (\w+)$")]
fn revoke(s: &mut Scenario, admin: String, action: String, member: String) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&admin];
    let (_, subject) = &c.participants[&member];
    let retry = c.world.fresh();
    let result = c
        .world
        .node(peer)
        .revoke(issuer, &c.id, subject, retry, NOW);
    if action != "tries to revoke" {
        result.unwrap();
    } else {
        s.role_request = Some(("revocation", result));
    }
}

#[when(regex = r"^(\w+) leaves the channel$")]
fn leave(s: &mut Scenario, member: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&member];
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .leave(identity, &c.id, retry, NOW)
        .unwrap();
}

#[then(regex = r"^the replica for (\w+) shows (.+) as (a member|members|removed)$")]
fn membership(s: &mut Scenario, reader: String, participants: String, status: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&reader];
    let members = c.world.node(peer).members(&c.id).unwrap();
    for participant in names(&participants) {
        assert_eq!(
            members.contains_key(&c.participants[participant].1),
            status != "removed",
            "{reader}: membership for {participant}"
        );
    }
}

#[then(regex = r"^the replicas for (\w+) and (\w+) have the same valid entries$")]
fn same_entries(s: &mut Scenario, first: String, second: String) {
    let c = s.channel();
    assert_eq!(
        c.world.valid(&c.participants[&first].0, &c.id),
        c.world.valid(&c.participants[&second].0, &c.id)
    );
}

#[then(regex = r"^the replicas for (\w+) and (\w+) show (\w+) as a permanent reader$")]
fn permanent_reader(s: &mut Scenario, first: String, second: String, observer: String) {
    let c = s.channel();
    let (_, observer) = &c.participants[&observer];
    for replica in [first, second] {
        let (peer, _) = &c.participants[&replica];
        let members = c.world.node(peer).members(&c.id).unwrap();
        let member = &members[observer];
        assert!(member.permanent, "{replica}");
        assert_eq!(member.role, Role::Reader, "{replica}");
    }
}

#[when(regex = r#"^(\w+) tries to send "([^"]+)"$"#)]
fn try_send(s: &mut Scenario, sender: String, message: String) {
    let result = s.channel().send(&sender, &message, None, None);
    s.role_request = Some(("send request", result));
}

#[when(regex = r"^(\w+) checks for expiry at (\d+) milliseconds after admission$")]
fn expire(s: &mut Scenario, actor: String, elapsed: u64) {
    let c = s.channel();
    c.world.node(&c.participants[&actor].0).tick(NOW + elapsed);
}

#[when(regex = r"^(\w+) renews (\w+) at (\d+) milliseconds after admission$")]
fn renew(s: &mut Scenario, actor: String, helper: String, elapsed: u64) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (_, subject) = &c.participants[&helper];
    let retry = c.world.fresh();
    let lifetime = airc_proto::limits::DEFAULT_SUB_LIFETIME_MS;
    let node = c.world.node(peer);
    let grant = node
        .renew_sub(key, &c.id, subject, lifetime, retry, NOW + elapsed)
        .unwrap();
    assert_eq!(grant.expires_ms, NOW + elapsed + lifetime);
    assert_eq!(
        node.renew_sub(key, &c.id, subject, lifetime, retry, NOW + elapsed + 5),
        Ok(grant)
    );
}

#[when(regex = r"^(\w+) tries to renew (\w+) at (\d+) milliseconds after admission$")]
fn unrelated_renewal(s: &mut Scenario, actor: String, helper: String, elapsed: u64) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (_, subject) = &c.participants[&helper];
    let retry = c.world.fresh();
    let result = c.world.node(peer).renew_sub(
        key,
        &c.id,
        subject,
        airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
        retry,
        NOW + elapsed,
    );
    s.renewal = Some(result);
}

#[then("the node rejects the renewal because the member did not issue the helper")]
fn renewal_rejected(s: &mut Scenario) {
    assert!(matches!(s.renewal.take(), Some(Err(Error::SubLimit(_)))));
}

#[then(
    regex = r"^the replicas for (.+) show that (\w+) expires at (\d+) milliseconds after admission$"
)]
fn expiry(s: &mut Scenario, replicas: String, helper: String, elapsed: u64) {
    let c = s.channel();
    let (_, identity) = &c.participants[&helper];
    for replica in names(&replicas) {
        let (peer, _) = &c.participants[replica];
        let members = c.world.node(peer).members(&c.id).unwrap();
        assert_eq!(
            members[identity].expires_ms,
            Some(NOW + elapsed),
            "{replica}: {helper}"
        );
    }
}
