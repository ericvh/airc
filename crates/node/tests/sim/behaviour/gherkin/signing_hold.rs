use super::*;
use crate::signing_hold::restored;
use airc_node::HoldReason;

#[given(regex = r"^(\w+) saves a copy of the journal$")]
fn copy_journal(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    let records = c.world.node(peer).take_stored();
    assert!(!records.is_empty(), "no journal records for {actor}");
    assert!(
        s.signing_backups.insert(actor.clone(), records).is_none(),
        "the journal for {actor} already has a copy"
    );
}

#[when(regex = r"^(\w+) restarts from the older journal$")]
fn restore_older_journal(s: &mut Scenario, actor: String) {
    let backup = s
        .signing_backups
        .remove(&actor)
        .expect("copy the journal before restoring it");
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    let heads = c.world.node(peer).own_heads();
    let mut node = restored(&c.world, peer, &actor, &backup);
    let floor = |heads: &[(PublicKey, ChannelId, u64)]| {
        heads
            .iter()
            .find(|(signer, channel, _)| signer == identity && channel == &c.id)
            .expect("the signer has no channel history")
            .2
    };
    assert!(
        floor(&node.own_heads()) < floor(&heads),
        "journal copy for {actor} is current"
    );
    node.hold_signing(HoldReason::OlderJournal, heads, c.world.now_ms);
    c.world.nodes.insert(peer.clone(), node);
}

#[then("the node rejects the send request because signing is on hold")]
fn send_while_held(s: &mut Scenario) {
    assert_eq!(
        s.last_request.take(),
        Some((Request::Send, Err(Error::SigningHeld)))
    );
}

#[when(regex = r"^(\w+) releases the signing hold$")]
fn release(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let (peer, identity) = &c.participants[&actor];
    assert_eq!(
        c.world.node(peer).release_signing(Some(&c.id)),
        [(identity.clone(), c.id.clone())]
    );
}
