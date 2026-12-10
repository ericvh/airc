use super::*;
use airc_proto::migration::{MigrationHistory, MigrationStanding};

#[when(regex = r#"^(\w+) certifies and applies a cutover for (\w+) through "([^"]+)"$"#)]
fn apply_cutover(s: &mut Scenario, actor: String, writer: String, boundary: String) {
    let c = s.channel();
    let (peer, creator) = &c.participants[&actor];
    let (_, writer) = &c.participants[&writer];
    let entries = c
        .world
        .node(peer)
        .read(creator, &c.id, 0, usize::MAX)
        .unwrap();
    let grant = entries
        .iter()
        .find_map(|entry| match &entry.body {
            Body::Acl(AclOp::Grant(grant)) if grant.subject == *writer => Some(entry.id.clone()),
            _ => None,
        })
        .expect("writer has no grant");
    let history = MigrationHistory::new(
        c.id.clone(),
        vec![
            migration::held_head(&c.world, peer, &c.id, &grant),
            migration::held_head(&c.world, peer, &c.id, &c.messages[&boundary]),
        ],
        &c.world.registry,
    )
    .unwrap();
    let policy = migration::electorate(&c.world, &c.id, &[creator]);
    migration::pin(&mut c.world, peer, &policy);
    let seats = vec![
        migration::legacy_seat(&c.world, creator, MigrationStanding::Creator),
        migration::legacy_seat(
            &c.world,
            writer,
            MigrationStanding::Member {
                role: Role::Writer,
                history: HistoryAccess::Full,
            },
        ),
    ];
    let (certificate, roster) =
        migration::certify_group(&c.world, &policy, &history, vec![grant], seats, &[&actor]);
    migration::apply(&mut c.world, peer, &certificate, &history, &roster, None);
    assert!(
        s.channels
            .insert("successor".into(), roster.successor().clone())
            .is_none()
    );
}

#[then("the node directs the sender to the successor channel")]
fn source_closed(s: &mut Scenario) {
    assert_eq!(
        s.role_request.take(),
        Some((
            "send request",
            Err(Error::Succeeded(s.channels["successor"].clone()))
        ))
    );
}

#[when(regex = r"^(\w+) starts the successor channel$")]
fn start_successor(s: &mut Scenario, actor: String) {
    let successor = s.channels["successor"].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    assert_eq!(
        c.world
            .node(peer)
            .activate_successor(key, &c.id, NOW)
            .unwrap(),
        Some(successor)
    );
}

#[when(regex = r"^(\w+) follows the successor channel$")]
fn join_successor(s: &mut Scenario, actor: String) {
    let successor = s.channels["successor"].clone();
    let c = s.channel();
    c.world.node(&c.participants[&actor].0).join(&successor);
}

#[then(regex = r#"^(\w+) reads "([^"]+)" in channel "([^"]+)"$"#)]
fn read_other_channel(s: &mut Scenario, actor: String, message: String, channel: String) {
    let id = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    assert_eq!(c.world.chats(peer, key, &id), [message]);
}

#[given("the source channel has a replica without Hybrid support")]
fn older_node(s: &mut Scenario) {
    assert!(
        s.suite_upgrade
            .replace(Box::new(suite_migration::SuiteUpgrade::new()))
            .is_none()
    );
}

#[when("the owners start the Hybrid successor")]
fn hybrid_cutover(s: &mut Scenario) {
    let (successor, _) = s.suite_upgrade.as_mut().unwrap().cutover();
    assert!(s.channels.insert("successor".into(), successor).is_none());
}

#[when("the upgrade replicas synchronize")]
fn sync_upgrade(s: &mut Scenario) {
    s.suite_upgrade.as_mut().unwrap().synchronize();
}

#[then("the older replica reports that the successor requires Hybrid")]
fn requires_hybrid(s: &mut Scenario) {
    let successor = &s.channels["successor"];
    let fixture = s.suite_upgrade.as_mut().unwrap();
    let source = fixture.source().clone();
    let node = fixture.older_node();
    assert!(node.succession(&source).is_none());
    let notices: Vec<_> = node.unsupported_successors().collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (&notices[0].source, &notices[0].successor),
        (&source, successor)
    );
    assert_eq!(notices[0].suite(), Hybrid::ID);
}

#[when(regex = r#"^the creator sends "([^"]+)" in the Hybrid successor$"#)]
fn hybrid_send(s: &mut Scenario, message: String) {
    s.suite_upgrade
        .as_mut()
        .unwrap()
        .write_in_successor(&s.channels["successor"], &message);
}

#[when("the older replica upgrades to support Hybrid")]
fn upgrade_node(s: &mut Scenario) {
    s.suite_upgrade.as_mut().unwrap().upgrade();
}

#[then("the upgraded replica discovers the Hybrid successor")]
fn discovers_hybrid(s: &mut Scenario) {
    let fixture = s.suite_upgrade.as_mut().unwrap();
    let source = fixture.source().clone();
    let node = fixture.older_node();
    let succession = node
        .succession(&source)
        .expect("the replica has not applied the cutover");
    assert_eq!(succession.successor, s.channels["successor"]);
    assert_eq!(node.unsupported_successors().count(), 0);
}

#[when("the upgraded replica follows the Hybrid successor")]
fn follow_hybrid(s: &mut Scenario) {
    s.suite_upgrade
        .as_mut()
        .unwrap()
        .join_successor(&s.channels["successor"]);
}

#[then(regex = r#"^the upgraded replica reads "([^"]+)" in the Hybrid successor$"#)]
fn read_hybrid(s: &mut Scenario, message: String) {
    let fixture = s.suite_upgrade.as_mut().unwrap();
    assert_eq!(fixture.read_successor(&s.channels["successor"]), [message]);
}
