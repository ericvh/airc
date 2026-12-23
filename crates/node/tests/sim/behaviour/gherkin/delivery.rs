use super::*;

#[when(regex = r"^(\w+) tries to open a direct channel with (\w+)$")]
fn open_direct(s: &mut Scenario, actor: String, recipient: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (_, recipient) = &c.participants[&recipient];
    s.direct_open = Some(c.world.node(peer).direct(key, recipient));
}

#[then("the node cannot confirm the recipient's key")]
fn unconfirmed(s: &mut Scenario) {
    assert_eq!(s.direct_open.take(), Some(Err(Error::UnconfirmedKey)));
}

#[then("the node opens the direct channel")]
fn direct_opened(s: &mut Scenario) {
    assert!(s.direct.is_none());
    s.direct = Some(s.direct_open.take().unwrap().unwrap());
}

#[when(regex = r#"^(\w+) sends "(.*?)" directly to (\w+)(?: with a reference to (\w+))?$"#)]
fn send_direct(
    s: &mut Scenario,
    author: String,
    text: String,
    recipient: String,
    reference: String,
) {
    let c = s.channel();
    let (peer, key) = &c.participants[&author];
    let (_, recipient) = &c.participants[&recipient];
    let kem = c.world.kems[recipient].clone();
    let now = c.world.now_ms;
    let idem = c.world.fresh();
    let mut content = Content::text(&text);
    if !reference.is_empty() {
        content.mentions.push(Mention {
            target: MentionTarget::Identity(c.participants[&reference].1.clone()),
            span: None,
        });
    }
    let (channel, id) = c
        .world
        .node(peer)
        .dm(key, recipient, Some(&kem), content, idem, now)
        .unwrap();
    assert!(c.messages.insert(text, id).is_none());
    if let Some(opened) = &s.direct {
        assert_eq!(&channel, opened, "direct channel changed");
    }
    s.direct = Some(channel);
}

#[when(
    regex = r"^Ben requests sync from Alice at (\d+) seconds after setup and the response is (lost|delivered)$"
)]
fn restore_sync(s: &mut Scenario, seconds: u64, response: String) {
    let direct = s.direct.clone().unwrap();
    let c = s.channel();
    let alice = &c.participants["Alice"].0;
    let ben = &c.participants["Ben"].0;
    let now = NOW + seconds * 1_000;
    c.world.advance_to(now);
    c.world.node(ben).sync(alice, now).unwrap();
    let mut requested_group = false;
    for request in c.world.node(ben).take_outbox() {
        assert_eq!(&request.to, alice);
        if let Ok(wire) = Wire::from_bytes(&request.bytes)
            && let Some(sync) = wire.sync_parts()
        {
            assert!(sync.channels.iter().all(|channel| **channel == c.id));
            requested_group |= !sync.reply && !sync.channels.is_empty();
        }
        c.world.node(alice).handle(&request, now);
    }
    assert!(requested_group, "expected a group-only sync request");
    if response == "lost" {
        let dropped = c.world.node(alice).take_outbox();
        let registry = Registry::default();
        let offered = dropped.iter().any(|packet| {
            assert_eq!(&packet.to, ben);
            let Ok(Wire::Envelopes(entries)) = Wire::from_bytes(&packet.bytes) else {
                return false;
            };
            entries.iter().any(|entry| {
                let verified = Envelope::open(entry, &registry).unwrap();
                verified.envelope.channel == direct
            })
        });
        assert!(offered, "expected a direct channel offer before loss");
    } else {
        c.world.run();
    }
}

#[then(regex = r"^the replica for (\w+) has no copy of the direct channel$")]
fn no_direct_copy(s: &mut Scenario, actor: String) {
    let channel = s.direct.clone().unwrap();
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    assert!(!c.world.node(peer).channels().any(|id| *id == channel));
}

#[when(regex = r"^(\w+) goes offline$")]
fn offline(s: &mut Scenario, actor: String) {
    let c = s.channel();
    let node = c
        .world
        .nodes
        .remove(&c.participants[&actor].0)
        .expect("actor already offline");
    assert!(s.offline.insert(actor, node).is_none());
}

#[when(regex = r"^(\w+) comes online$")]
fn online(s: &mut Scenario, actor: String) {
    let node = s.offline.remove(&actor).expect("actor already online");
    let c = s.channel();
    assert!(
        c.world
            .nodes
            .insert(c.participants[&actor].0.clone(), node)
            .is_none()
    );
}

#[when(regex = r"^(\w+) comes online at a new endpoint from the checkpoint$")]
fn online_at_new_endpoint(s: &mut Scenario, actor: String) {
    let previous = s.offline.remove(&actor).expect("actor already online");
    let checkpoint = previous.checkpoint().unwrap();
    let c = s.channel();
    let (old, identity) = &c.participants[&actor];
    let (peer, key) = c.world.add_device(&format!("{actor} replacement"), &actor);
    assert_ne!(&peer, old);
    assert_eq!(&key, identity);
    let node = c.world.node(&peer);
    node.restore_checkpoint(&checkpoint).unwrap();
    node.restored();
    if old == &c.admin.0 {
        c.admin.0 = peer.clone();
    }
    c.participants.insert(actor, (peer, key));
}

#[when("the mailbox restarts from the checkpoint")]
fn restart_mailbox(s: &mut Scenario) {
    let peer = s.mailbox.as_ref().unwrap();
    let world = &mut s.channel.as_mut().unwrap().world;
    let checkpoint = world.node(peer).checkpoint().unwrap();
    let (id, mut node) = mailbox::mailbox_with_registry("mailbox", world.registry.clone());
    assert_eq!(&id, peer);
    node.restore_checkpoint(&checkpoint).unwrap();
    node.restored();
    world.nodes.insert(id, node);
}

#[when(regex = r"^(\w+) restarts from the (journal|checkpoint)$")]
fn restart(s: &mut Scenario, actor: String, source: String) {
    let c = s.channel();
    let peer = &c.participants[&actor].0;
    let previous = c.world.node(peer);
    let checkpoint = (source == "checkpoint").then(|| previous.checkpoint().unwrap());
    let journal = previous.take_stored();
    let mut node = restarted_node(c, &actor);
    if let Some(checkpoint) = checkpoint {
        node.restore_checkpoint(&checkpoint).unwrap();
    } else {
        for entry in journal {
            node.restore(entry).unwrap();
        }
    }
    node.restored();
    c.world.nodes.insert(peer.clone(), node);
}

/// A new node for `actor`'s device holding only its identity, as after a
/// restart before replay.
pub(super) fn restarted_node(c: &Channel, actor: &str) -> Node {
    let (peer, identity) = &c.participants[actor];
    let keys = Identity::named(&c.world.registry, c.world.suite, actor);
    let mut node = common::node(c.world.registry.clone(), &peer.0, actor.as_bytes());
    assert_eq!(
        node.add_identity(keys.secret, keys.kem, &[], c.world.now_ms)
            .unwrap(),
        *identity
    );
    node
}

#[given(regex = r#"^(\w+) creates a private channel "([^"]+)"$"#)]
#[when(regex = r#"^(\w+) creates a private channel "([^"]+)"$"#)]
fn private_channel(s: &mut Scenario, actor: String, name: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (node, retry, now) = c.world.fresh_request(peer);
    let id = node.create_channel(key, &name, &[], retry, now).unwrap();
    assert!(s.channels.insert(name, id).is_none());
}

#[when(
    regex = r#"^(\w+) forwards "([^"]+)"(?: from channel "([^"]+)")? with the comment "([^"]+)"$"#
)]
fn forward(s: &mut Scenario, actor: String, text: String, source: String, comment: String) {
    let source = (!source.is_empty()).then(|| s.channels[&source].clone());
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let (node, retry, now) = c.world.fresh_request(peer);
    let id = node
        .forward(
            key,
            &c.id,
            None,
            ForwardMessage {
                source: source.as_ref().unwrap_or(&c.id),
                message: c.messages[&text].clone(),
                comment: Content::text(&comment),
            },
            retry,
            now,
        )
        .unwrap();
    assert!(c.messages.insert(comment, id).is_none());
}

#[then(regex = r#"^(\w+) reads the forward "([^"]+)" for "([^"]+)" from channel "([^"]+)"$"#)]
fn read_forward(
    s: &mut Scenario,
    reader: String,
    comment: String,
    original: String,
    channel: String,
) {
    let source = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    let entry =
        item(&mut c.world, peer, key, &c.id, &c.messages[&comment]).expect("missing forward");
    assert_eq!(
        entry.body,
        Body::Forward {
            channel: source,
            message: c.messages[&original].clone(),
            content: Content::text(comment),
        }
    );
}

#[then(regex = r#"^(\w+) cannot open "([^"]+)" in channel "([^"]+)"$"#)]
fn cannot_open_original(s: &mut Scenario, reader: String, text: String, channel: String) {
    let channel = s.channels[&channel].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&reader];
    assert!(
        c.world
            .node(peer)
            .message_position(key, &channel, &c.messages[&text])
            .is_err()
    );
}

#[when(regex = r"^(\w+) sends more messages than one sync response carries$")]
fn send_backlog(s: &mut Scenario, author: String) {
    let c = s.channel();
    for index in 0..airc_node::MAX_SYNC_RESPONSE + 8 {
        c.send(&author, &format!("Backlog {index}"), None, None)
            .unwrap();
    }
}

#[when(regex = r"^(\w+) receives one sync response from (\w+)$")]
fn one_response(s: &mut Scenario, receiver: String, sender: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let (to, from) = (
        c.participants[&receiver].0.clone(),
        c.participants[&sender].0.clone(),
    );
    // Only the exchange itself is delivered, not entries queued before it.
    c.world.node(&to).take_outbox();
    c.world.node(&from).take_outbox();
    c.world.node(&to).sync(&from, now).unwrap();
    for datagram in c.world.node(&to).take_outbox() {
        if datagram.to == from {
            c.world.node(&from).handle(&datagram, now);
        }
    }
    let mut envelopes = 0;
    for datagram in c.world.node(&from).take_outbox() {
        if datagram.to == to {
            if let Ok(Wire::Envelopes(batch)) = Wire::from_bytes(&datagram.bytes) {
                envelopes += batch.len();
            }
            c.world.node(&to).handle(&datagram, now);
        }
    }
    assert_eq!(envelopes, airc_node::MAX_SYNC_RESPONSE, "one full response");
    // The receiver's own answer to the response is not delivered.
    c.world.node(&to).take_outbox();
}

#[then(regex = r"^the history (\w+) reads includes these messages:$")]
fn history_includes(s: &mut Scenario, actor: String, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel();
    let (peer, key) = c.participants[&actor].clone();
    let chats = c.world.chats(&peer, &key, &c.id);
    for [text] in rows(step, ["Message"]) {
        assert!(chats.contains(text), "{actor} cannot read {text:?}");
    }
}

#[when(regex = r"^(?:(\w+)|the mailbox) sends a summary to (\w+)( and the answer is lost)?$")]
fn summary_exchange(s: &mut Scenario, asker: String, answerer: String, lost: String) {
    let (a, b) = (
        s.replica_peer(&asker).clone(),
        s.replica_peer(&answerer).clone(),
    );
    let c = s.channel();
    let now = c.world.now_ms;
    // Only this exchange is delivered, not frames queued before it.
    c.world.node(&a).take_outbox();
    c.world.node(&b).take_outbox();
    c.world.node(&a).sync(&b, now).unwrap();
    let mut summary = Vec::new();
    for datagram in c.world.node(&a).take_outbox() {
        if datagram.to == b {
            summary.extend(Wire::from_bytes(&datagram.bytes).ok());
            c.world.node(&b).handle(&datagram, now);
        }
    }
    let answer: Vec<_> = c
        .world
        .node(&b)
        .take_outbox()
        .into_iter()
        .filter(|datagram| datagram.to == a)
        .collect();
    let frames = answer
        .iter()
        .filter_map(|datagram| Wire::from_bytes(&datagram.bytes).ok())
        .collect();
    if lost.is_empty() {
        let mut pending = answer;
        for _ in 0..8 {
            let mut next = Vec::new();
            for datagram in pending {
                let to = datagram.to.clone();
                let other = if to == a { b.clone() } else { a.clone() };
                c.world.node(&to).handle(&datagram, now);
                next.extend(
                    c.world
                        .node(&to)
                        .take_outbox()
                        .into_iter()
                        .filter(|datagram| datagram.to == other),
                );
            }
            pending = next;
        }
    }
    s.last_answer = frames;
    s.last_summary = summary;
}

#[when(regex = r"^(\w+)'s queued frames reach (\w+) alone$")]
fn queued_frames_reach(s: &mut Scenario, sender: String, receiver: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let from = c.participants[&sender].0.clone();
    let to = c.participants[&receiver].0.clone();
    let frames: Vec<_> = c
        .world
        .node(&from)
        .take_outbox()
        .into_iter()
        .filter(|datagram| datagram.to == to)
        .collect();
    for datagram in &frames {
        c.world.node(&to).handle(datagram, now);
    }
    s.last_answer = frames
        .iter()
        .filter_map(|datagram| Wire::from_bytes(&datagram.bytes).ok())
        .collect();
}

#[then(regex = r"^the answer carries (\d+) envelopes? in (\d+) frames?$")]
fn answer_frames(s: &mut Scenario, envelopes: usize, frames: usize) {
    let batches: Vec<usize> = s
        .last_answer
        .iter()
        .filter_map(|wire| match wire {
            Wire::Envelopes(batch) => Some(batch.len()),
            _ => None,
        })
        .collect();
    assert_eq!(
        (batches.iter().sum::<usize>(), batches.len()),
        (envelopes, frames),
        "envelopes and frames"
    );
}

#[then(regex = r"^(\w+) has queued (no envelopes|envelopes) for (\w+)$")]
fn queued_envelopes(s: &mut Scenario, sender: String, state: String, receiver: String) {
    let c = s.channel();
    let to = c.participants[&receiver].0.clone();
    let queued = c
        .world
        .node(&c.participants[&sender].0.clone())
        .take_outbox()
        .iter()
        .filter(|datagram| datagram.to == to)
        .any(|datagram| {
            matches!(Wire::from_bytes(&datagram.bytes), Ok(Wire::Envelopes(batch)) if !batch.is_empty())
        });
    assert_eq!(
        queued,
        state == "envelopes",
        "{sender} queued envelopes for {receiver}"
    );
}

#[then(regex = r"^the summary carries (no transport bindings|transport bindings)$")]
fn summary_bindings(s: &mut Scenario, content: String) {
    let bound = s.last_summary.iter().any(|wire| {
        wire.sync_parts()
            .is_some_and(|sync| !sync.bindings.is_empty())
    });
    assert_eq!(bound, content == "transport bindings");
}

#[then(
    regex = r"^the answer carries (no envelopes|envelopes|no summary of its own|a summary of its own)$"
)]
fn answer_carries(s: &mut Scenario, content: String) {
    let envelopes = s
        .last_answer
        .iter()
        .any(|wire| matches!(wire, Wire::Envelopes(batch) if !batch.is_empty()));
    let summary = s.last_answer.iter().any(|wire| {
        wire.sync_parts()
            .is_some_and(|sync| !sync.channels.is_empty())
    });
    match content.as_str() {
        "no envelopes" => assert!(!envelopes, "the answer carries envelopes"),
        "envelopes" => assert!(envelopes, "the answer carries no envelopes"),
        "a summary of its own" => assert!(summary, "the answer carries no summary of its own"),
        _ => assert!(!summary, "the answer carries a summary of its own"),
    }
}

#[when(regex = r"^the relay window passes$")]
fn relay_window_passes(s: &mut Scenario) {
    let world = &mut s.channel().world;
    let now = world.now_ms + airc_node::RELAY_WINDOW_MS + 1;
    world.advance_to(now);
}

#[when(regex = r"^(\d+) minutes pass$")]
fn minutes_pass(s: &mut Scenario, minutes: u64) {
    let world = &mut s.channel().world;
    let now = world.now_ms + minutes * 60_000;
    world.advance_to(now);
}

#[when(regex = r"^(\w+)'s earlier responses to (\w+) (are still waiting|have been sent)$")]
fn responses_waiting(s: &mut Scenario, sender: String, receiver: String, state: String) {
    let c = s.channel();
    let peer = c.participants[&receiver].0.clone();
    let node = c.world.node(&c.participants[&sender].0.clone());
    node.set_bulk_waiting(&peer, state == "are still waiting");
}

#[when(regex = r#"^(\w+) receives "([^"]+)" from (\w+) with a damaged signature$"#)]
fn damaged_copy(s: &mut Scenario, recipient: String, message: String, sender: String) {
    let c = s.channel();
    let now = c.world.now_ms;
    let from = c.participants[&sender].0.clone();
    let to = c.participants[&recipient].0.clone();
    let entry = c
        .world
        .node(&from)
        .export(&c.id, &c.messages[&message])
        .unwrap();
    // The signature's bytes end the encoding, so the last byte is one of them.
    let mut bytes = Wire::Envelopes(vec![entry]).to_bytes().unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    c.world.node(&to).handle(
        &airc_net::Datagram {
            from,
            to: to.clone(),
            bytes: bytes.into(),
        },
        now,
    );
}

#[then(regex = r"^(\w+) has refused (\d+) entr(?:y|ies) over its quota$")]
fn refused_over_quota(s: &mut Scenario, actor: String, count: u64) {
    let c = s.channel();
    let peer = c.participants[&actor].0.clone();
    assert_eq!(c.world.node(&peer).throttled(), count);
}
