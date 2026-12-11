use super::*;

#[given(regex = r"^(\w+) admits (\w+) as (?:an? )?(reader|writer|operator|admin)$")]
fn admit_known(s: &mut Scenario, issuer: String, participant: String, role: String) {
    let c = s.channel();
    let (peer, admin) = &c.participants[&issuer];
    let subject = &c.participants[&participant].1;
    c.world.grant(
        peer,
        admin,
        &c.id,
        subject,
        member_role(&role),
        HistoryAccess::Full,
    );
}

#[when(regex = r"^(\w+) gives (\w+) (the writer role with )?access to the full history$")]
fn full_history(s: &mut Scenario, admin: String, reader: String, writer_role: String) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&admin];
    let (_, recipient) = &c.participants[&reader];
    let role = if writer_role.is_empty() {
        c.world.node(peer).members(&c.id).unwrap()[recipient].role
    } else {
        Role::Writer
    };
    c.world
        .grant(peer, issuer, &c.id, recipient, role, HistoryAccess::Full);
}

#[given(regex = r"^(\w+) adds (\w+) as a helper$")]
fn add_helper(s: &mut Scenario, issuer: String, helper: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&issuer];
    let admitted_at = c.world.now_ms;
    let identity = subs::admit(&mut c.world, peer, key, &c.id, &helper, admitted_at);
    c.helper_admissions.insert(helper.clone(), admitted_at);
    assert!(
        c.participants
            .insert(helper, (peer.clone(), identity))
            .is_none()
    );
}

#[then(regex = r"^the replicas for (.+) show (\w+) as a helper of (\w+)$")]
fn helper_record(s: &mut Scenario, replicas: String, helper: String, issuer: String) {
    let c = s.channel();
    let admitted_at = c.helper_admissions[&helper];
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
            Some(admitted_at + airc_proto::limits::DEFAULT_SUB_LIFETIME_MS),
            "{replica}"
        );
        assert_eq!(&member.owner, issuer, "{replica}");
        assert_eq!(member.kind, Some(ParticipantKind::Agent), "{replica}");
    }
}

#[when(regex = r"^(\w+) requests these grants for helper (\w+) with these results:$")]
fn helper_grants(
    s: &mut Scenario,
    operator: String,
    helper: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&operator];
    let (_, subject) = &c.participants[&helper];
    let chain = subs::sub_chain(
        &operator,
        subject,
        &c.id,
        c.helper_admissions[&helper],
        airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
    );
    let kem = c.world.kems[subject].clone();
    let now = c.world.now_ms;
    for [grant, expected, journal] in rows(step, ["Grant", "Result", "Stored entry"]) {
        let (role, history) = match grant.as_str() {
            "Operator role" => (Role::Operator, HistoryAccess::FromGrant),
            "Full history" => (Role::Writer, HistoryAccess::Full),
            _ => panic!("unknown grant {grant:?}"),
        };
        assert_eq!(expected, "Rejected because of the role");
        assert_eq!(journal, "None");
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
            now,
        );
        assert_eq!(
            result,
            Err(Error::Rejected(Reject::Role)),
            "{operator}: {grant} for {helper}"
        );
        assert!(
            node.take_stored().is_empty(),
            "{operator}: refused {grant} for {helper} stored an entry"
        );
    }
}

#[given(
    regex = r"^(\w+) creates a channel with (\w+ as a permanent observer|\w+(?:, \w+)* and \w+ as permanent observers)$"
)]
fn with_observer(s: &mut Scenario, creator: String, clause: String) {
    assert!(s.channel.is_none(), "channel already created");
    let mut world = World::new(11);
    let admin = world.add(&creator);
    let (readers, _) = clause.split_once(" as ").unwrap();
    let mut participants = Vec::new();
    let mut observers = Vec::new();
    for name in names(readers) {
        let (peer, identity) = world.add(name);
        observers.push(Observer {
            identity: identity.clone(),
            kem_key: world.kems[&identity].clone(),
        });
        participants.push((name.to_owned(), (peer, identity)));
    }
    let id = world
        .node(&admin.0)
        .create_channel(&admin.1, "ops", &observers, idem(1), NOW)
        .unwrap();
    for (_, (peer, _)) in &participants {
        world.node(peer).join(&id);
    }
    let mut channel = Channel::from_created(world, id, &creator, admin);
    channel.participants.extend(participants);
    s.channel = Some(channel);
}

#[when(regex = r"^(\w+) (revokes|asks the node to revoke|tries to revoke) the access of (\w+)$")]
fn revoke(s: &mut Scenario, admin: String, action: String, member: String) {
    let c = s.channel();
    let (peer, issuer) = &c.participants[&admin];
    let (_, subject) = &c.participants[&member];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let result = c
        .world
        .node(peer)
        .revoke(issuer, &c.id, subject, retry, now);
    if action != "tries to revoke" {
        result.unwrap();
    } else {
        s.last_request = Some((Request::Revoke, result));
    }
}

#[when(regex = r"^(\w+) leaves the channel$")]
fn leave(s: &mut Scenario, member: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&member];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .leave(identity, &c.id, retry, now)
        .unwrap();
}

#[then(
    regex = r"^the (?:replica for (\w+) shows|replicas for (\w+(?:, \w+)* and \w+) show) (\w+(?:(?:, | and )\w+)*) as (a member|members|removed|a permanent reader)$"
)]
fn membership(
    s: &mut Scenario,
    reader: String,
    readers: String,
    participants: String,
    status: String,
) {
    let readers = if reader.is_empty() { &readers } else { &reader };
    let c = s.channel();
    let participants = names(&participants);
    for reader in names(readers) {
        let (peer, _) = &c.participants[reader];
        let members = c.world.node(peer).members(&c.id).unwrap();
        for participant in &participants {
            let member = members.get(&c.participants[*participant].1);
            match status.as_str() {
                "a member" | "members" => {
                    assert!(member.is_some(), "{reader}: {participant} is absent")
                }
                "removed" => assert!(
                    member.is_none(),
                    "{reader}: {participant} is still a member"
                ),
                "a permanent reader" => {
                    let member =
                        member.unwrap_or_else(|| panic!("{reader}: {participant} is absent"));
                    assert!(member.permanent, "{reader}: {participant} is not permanent");
                    assert_eq!(member.role, Role::Reader, "{reader}: role of {participant}");
                }
                _ => unreachable!("the status matches the step"),
            }
        }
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

#[then("the node rejects the send request because there is no usable key")]
fn send_without_key(s: &mut Scenario) {
    assert_eq!(
        s.last_request.take(),
        Some((Request::Send, Err(Error::NoKey)))
    );
}

#[when(
    regex = r"^(\w+) checks for expiry of (\w+) (?:(\d+) minutes after admission|(\d+) seconds? after the default lifetime)$"
)]
fn expire(s: &mut Scenario, actor: String, helper: String, minutes: String, grace_seconds: String) {
    let elapsed = if minutes.is_empty() {
        airc_proto::limits::DEFAULT_SUB_LIFETIME_MS + grace_seconds.parse::<u64>().unwrap() * 1_000
    } else {
        minutes.parse::<u64>().unwrap() * 60_000
    };
    let c = s.channel();
    let now_ms = c.helper_admissions[&helper] + elapsed;
    c.world.advance_to(now_ms);
    c.world.node(&c.participants[&actor].0).tick(now_ms);
}

#[when(regex = r"^(\w+) renews (\w+) (\d+) minutes after admission$")]
fn renew(s: &mut Scenario, actor: String, helper: String, minutes: u64) {
    let c = s.channel();
    let now_ms = c.helper_admissions[&helper] + minutes * 60_000;
    c.world.advance_to(now_ms);
    let (peer, key) = &c.participants[&actor];
    let (_, subject) = &c.participants[&helper];
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .renew_sub(
            key,
            &c.id,
            subject,
            airc_proto::limits::DEFAULT_SUB_LIFETIME_MS,
            retry,
            now_ms,
        )
        .unwrap();
}

#[given(regex = r"^(\w+)'s agent (\w+) creates a channel$")]
fn agent_creates_channel(s: &mut Scenario, owner: String, agent: String) {
    assert!(s.channel.is_none(), "channel already created");
    let mut world = World::new(40);
    let (peer, identity, _) = add_owned_agent(&mut world, &owner, &agent, true);
    let id = world
        .node(&peer)
        .create_channel(&identity, "ops", &[], idem(1), NOW)
        .unwrap();
    s.channel = Some(Channel::from_created(world, id, &agent, (peer, identity)));
}

#[then(regex = r"^the replica for (\w+) shows (\w+) as an agent of (\w+)$")]
fn agent_owner(s: &mut Scenario, reader: String, agent: String, owner: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&reader];
    let (_, agent) = &c.participants[&agent];
    let members = c.world.node(peer).members(&c.id).unwrap();
    let member = &members[agent];
    assert_eq!(member.kind, Some(ParticipantKind::Agent));
    assert_eq!(member.owner, key(&owner).1);
}

#[when(regex = r"^(\w+) follows the channel without a grant$")]
fn follow_without_grant(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, _) = c.add(&actor);
    c.world.node(&peer).join(&c.id);
}

#[then(regex = r"^the replica for (\w+) holds no channel entries$")]
fn no_channel_entries(s: &mut Scenario, actor: String) {
    let c = s.channel();
    assert_eq!(c.world.node(&c.participants[&actor].0).held(&c.id), 0);
}

#[when(regex = r"^(\w+) demotes (\w+) to a reader$")]
fn demote(s: &mut Scenario, actor: String, subject: String) {
    let c = s.channel();
    let (peer, admin) = &c.participants[&actor];
    let (_, subject) = &c.participants[&subject];
    let now = c.world.now_ms;
    let retry = c.world.fresh();
    let node = c.world.node(peer);
    let previous = node.members(&c.id).unwrap()[subject].role;
    node.change_member_role(
        admin,
        &c.id,
        airc_node::MemberRoleUpdate {
            subject,
            role: Role::Reader,
            change: airc_node::MemberRoleChange::Demote { previous },
        },
        retry,
        now,
    )
    .unwrap();
}

#[given(regex = r"^(\w+) is the backup admin for (\w+)$")]
fn backup_admin(s: &mut Scenario, backup: String, primary: String) {
    let c = s.channel();
    let (peer, backup_key) = &c.participants[&backup];
    let (_, primary_key) = &c.participants[&primary];
    let members = c.world.node(peer).members(&c.id).unwrap();
    assert_eq!(members[backup_key].role, Role::Admin);
    assert_eq!(members[primary_key].role, Role::Admin);
    assert!(primary_key < backup_key, "{primary} must act first");
}

#[when(regex = r"^(\w+) processes the key change at (\d+) milliseconds after setup$")]
fn process_keys(s: &mut Scenario, actor: String, elapsed: u64) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let now = NOW + elapsed;
    c.world.advance_to(now);
    c.world.node(peer).tick(now);
}
