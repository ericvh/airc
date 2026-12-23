use super::*;
use cucumber::arguments::{names, quoted, rows};
use cucumber::{given, then, when};
use std::fmt;

mod activity;
mod archive;
mod cutover;
mod delivery;
mod direct_recovery;
mod guides;
mod introductions;
mod leases;
mod lifecycle;
mod membership;
mod notices;
mod pacing;
mod quorum;
mod recovery;
mod references;
mod resend;
mod retention;
mod signing_hold;
mod subchannels;
mod threads;

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Send,
    Revoke,
    Policy,
    SeatTransfer,
    Reply,
    RetiredDelegation,
}

#[derive(cucumber::World, Default)]
struct Scenario {
    channel: Option<Channel>,
    archive: archive::Example,
    lifecycle: lifecycle::Example,
    seat_rotations: BTreeMap<String, MsgId>,
    mailbox: Option<PeerId>,
    direct: Option<ChannelId>,
    direct_open: Option<Result<ChannelId, Error>>,
    channels: BTreeMap<String, ChannelId>,
    offline: BTreeMap<String, Node>,
    signing_backups: BTreeMap<String, Vec<Stored>>,
    draft: Option<(String, migration::DraftedCutover)>,
    resent: BTreeMap<String, MsgId>,
    revision_cursor: Option<u64>,
    recovery: Option<Box<recovery::HistoryExample>>,
    direct_recovery: Option<Box<direct_recovery::DirectRecovery>>,
    suite_upgrade: Option<Box<suite_migration::SuiteUpgrade>>,
    delegation: Option<Box<recovery::DelegationExample>>,
    retraction: Option<(String, Result<RetractionKind, Error>)>,
    edit: Option<(String, Result<MsgId, Error>)>,
    unread: BTreeMap<String, usize>,
    last_request: Option<(Request, Result<MsgId, Error>)>,
    mark_unread: Option<Option<(Option<MsgId>, u64)>>,
    votes: BTreeMap<String, MsgId>,
    contracts: BTreeMap<String, MsgId>,
    subchannels: BTreeMap<String, MsgId>,
    guides: BTreeMap<String, (MsgId, String)>,
    thread_roots: BTreeMap<u64, String>,
    /// Frames of the last answer to a summary, as `<peer> sends a summary
    /// to <peer>` captured them.
    last_answer: Vec<Wire>,
    /// Frames of the last summary that step sent.
    last_summary: Vec<Wire>,
    /// The identity and route-hint flag of each capability the last
    /// advertisement delivered, in order.
    advertisements: Vec<(PublicKey, bool)>,
    /// What crossed the scenario's connections.
    traffic: pacing::Traffic,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Scenario")
            .field(&self.channel.as_ref().map(|c| &c.id))
            .finish()
    }
}

impl Scenario {
    fn channel(&mut self) -> &mut Channel {
        self.channel.as_mut().expect("create a channel first")
    }

    fn replica_peer(&self, actor: &str) -> &PeerId {
        if actor.is_empty() {
            self.mailbox.as_ref().expect("authorize a mailbox first")
        } else {
            &self.channel.as_ref().unwrap().participants[actor].0
        }
    }

    fn thread_root_label(&self, message: String, thread: &str) -> String {
        if thread.is_empty() {
            return message;
        }
        let number = thread
            .parse::<u64>()
            .expect("thread number is out of range");
        self.thread_roots
            .get(&number)
            .unwrap_or_else(|| panic!("define the root of thread {number} first"))
            .clone()
    }

    fn stream(&self, scope: &str, name: &str) -> (Option<ChannelId>, Option<MsgId>) {
        match scope {
            "" => (None, None),
            "channel" => (Some(self.channels[name].clone()), None),
            "sub-channel" => (None, Some(self.subchannels[name].clone())),
            _ => unreachable!("scope restricted by the step pattern"),
        }
    }
}

#[given(regex = r"^(\w+) creates a channel(?: with a reply limit of (\d+))?$")]
fn create(s: &mut Scenario, admin: String, hops: String) {
    assert!(s.channel.is_none(), "channel already created");
    let mut terms = airc_node::ChannelTerms::default();
    if !hops.is_empty() {
        terms.max_hops = hops.parse().unwrap();
    }
    s.channel = Some(Channel::new(&admin, terms));
}

#[given(regex = r"^(\w+) creates a hybrid channel$")]
fn create_hybrid(s: &mut Scenario, admin: String) {
    assert!(s.channel.is_none(), "channel already created");
    s.channel = Some(Channel::new_in(
        World::hybrid(3507),
        &admin,
        airc_node::ChannelTerms::default(),
    ));
}

fn member_role(role: &str) -> Role {
    match role {
        "reader" => Role::Reader,
        "writer" => Role::Writer,
        "operator" => Role::Operator,
        "admin" => Role::Admin,
        _ => panic!("unknown member role {role:?}"),
    }
}

#[given("these participants join the channel:")]
fn roster(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [name, role] in rows(step, ["Participant", "Role"]) {
        assert!(!name.is_empty(), "give the participant a name");
        channel.admit(name, member_role(role), HistoryAccess::Full);
    }
}

#[given(
    regex = r"^(.+) joins? as (?:an? )?(reader|writer|operator|admin)s?( with access to new messages)?$"
)]
#[when(
    regex = r"^(.+) joins? as (?:an? )?(reader|writer|operator|admin)s?( with access to new messages)?$"
)]
fn members(s: &mut Scenario, participants: String, role: String, limited: String) {
    let role = member_role(&role);
    let history = if limited.is_empty() {
        HistoryAccess::Full
    } else {
        HistoryAccess::FromGrant
    };
    for name in names(&participants) {
        s.channel().admit(name, role, history);
    }
}

#[given(regex = r"^(\w+) gives (\w+) authority to act as an agent$")]
fn delegate(s: &mut Scenario, issuer: String, agent: String) {
    s.channel().delegate(&issuer, &agent);
}

#[given(regex = r"^(\w+) transfers the seat to (\w+)$")]
#[when(regex = r"^(\w+) transfers the seat to (\w+)$")]
fn rotate(s: &mut Scenario, former: String, successor: String) {
    let rotation = s.channel().rotate(&former, &successor).unwrap();
    s.seat_rotations.insert(former, rotation);
}

#[when(regex = r"^(\w+) tries to transfer the seat to (\w+)$")]
fn try_rotate(s: &mut Scenario, former: String, successor: String) {
    let result = s.channel().rotate(&former, &successor);
    s.last_request = Some((Request::SeatTransfer, result));
}

#[then(
    regex = r"^the node refuses the transfer because (the arbiter has a live contract|the active vote needs its signer)$"
)]
fn refused_transfer(s: &mut Scenario, reason: String) {
    let error = match reason.as_str() {
        "the arbiter has a live contract" => "the member is a named arbiter for a live contract",
        _ => "the current electorate needs this signer to certify its replacement",
    };
    assert_eq!(
        s.last_request.take(),
        Some((
            Request::SeatTransfer,
            Err(airc_proto::Error::Invalid(error).into())
        ))
    );
}

#[when(regex = r#"^(\w+) asks the node to (retract|hide) "([^"]+)"$"#)]
fn request(s: &mut Scenario, actor: String, action: String, message: String) {
    let result = retract_message(s.channel(), &actor, &action, &message);
    s.retraction = Some((format!("{actor} requests to {action} {message}"), result));
}

#[then(
    regex = r"^the node (rejects the retraction request(?: because there is no usable key)?|reports moderation|reports a self retraction)$"
)]
fn retraction_result(s: &mut Scenario, outcome: String) {
    let expected = match outcome.as_str() {
        "rejects the retraction request" => "Rejected",
        "rejects the retraction request because there is no usable key" => "No usable key",
        "reports moderation" => "Moderation",
        "reports a self retraction" => "Self retraction",
        _ => unreachable!("outcome restricted by the step pattern"),
    };
    let (request, actual) = s.retraction.take().expect("request a retraction first");
    assert_eq!(actual, expected_retraction(expected), "{request}");
}

fn retract_message(
    channel: &mut Channel,
    actor: &str,
    action: &str,
    message: &str,
) -> Result<RetractionKind, Error> {
    let visibility = match action {
        "retract" => Visibility::Shown,
        "hide" => Visibility::Hidden,
        _ => panic!("unknown retraction request {action:?}"),
    };
    let target = channel.messages[message].clone();
    channel.request_retraction(actor, &target, visibility)
}

fn expected_retraction(outcome: &str) -> Result<RetractionKind, Error> {
    match outcome {
        "Rejected" => denied(),
        "No usable key" => Err(Error::NoKey),
        "Moderation" => Ok(RetractionKind::Moderation),
        "Self retraction" => Ok(RetractionKind::SelfRetraction),
        _ => panic!("unknown retraction result {outcome:?}"),
    }
}

#[when("these participants make retraction requests and get these results:")]
fn retraction_requests(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [actor, message, action, outcome] in
        rows(step, ["Participant", "Message", "Request", "Result"])
    {
        let expected = expected_retraction(outcome);
        let actual = retract_message(channel, actor, action, message);
        assert_eq!(actual, expected, "{actor} requests to {action} {message:?}");
    }
}

#[given(regex = r"^(\w+) authorizes the mailbox$")]
fn authorize_mailbox(s: &mut Scenario, actor: String) {
    assert!(s.mailbox.is_none(), "the mailbox is already authorized");
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    s.mailbox = Some(revisions::add_mailbox(&mut c.world, peer, key, &c.id));
}

#[then(
    regex = r#"^the (?:mailbox|replica for (\w+)) (?:holds (the header and body|only the header) of|does not hold|cannot export) "([^"]+)"$"#
)]
fn entry_parts(s: &mut Scenario, replica: String, parts: String, message: String) {
    let peer = s.replica_peer(&replica).clone();
    let replica = if replica.is_empty() {
        "mailbox"
    } else {
        &replica
    };
    let expected = match parts.as_str() {
        "" => EntryParts::Absent,
        "only the header" => EntryParts::HeaderOnly,
        "the header and body" => EntryParts::HeaderAndBody,
        _ => unreachable!("parts restricted by the step pattern"),
    };
    s.channel()
        .check_entry_parts(&peer, replica, &message, expected);
}

#[then("the replicas hold these parts of the messages:")]
fn replica_entry_parts(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [replica, message, parts] in rows(step, ["Replica", "Message", "Parts"]) {
        let expected = match parts.as_str() {
            "Header and body" => EntryParts::HeaderAndBody,
            "Header only" => EntryParts::HeaderOnly,
            _ => panic!("unknown message parts {parts:?}"),
        };
        let peer = channel.participants[replica].0.clone();
        channel.check_entry_parts(&peer, replica, message, expected);
    }
}

#[given(regex = r"^the replicas synchronize(?: at (\d+) seconds? after setup)?$")]
#[when(regex = r"^the replicas synchronize(?: at (\d+) seconds? after setup)?$")]
fn sync(s: &mut Scenario, seconds: String) {
    let world = &mut s.channel().world;
    if !seconds.is_empty() {
        world.advance_to(NOW + seconds.parse::<u64>().unwrap() * 1_000);
    }
    world.sent.clear();
    world.settle();
}

#[then("the replicas exchange summaries without sending envelopes")]
fn summaries_only(s: &mut Scenario) {
    let mut requested = false;
    let mut answered = false;
    for bytes in &s.channel().world.sent {
        let wire = Wire::from_bytes(bytes);
        match (&wire, wire.as_ref().ok().and_then(Wire::sync_parts)) {
            (_, Some(sync)) if !sync.channels.is_empty() => {
                requested |= !sync.reply;
                answered |= sync.reply;
            }
            (Ok(Wire::Envelopes(entries)), _) => panic!("resent {} envelopes", entries.len()),
            _ => {}
        }
    }
    assert!(requested && answered, "expected a sync exchange");
}

#[when(regex = r"^(.+) loses? contact with the other replicas$")]
fn partition(s: &mut Scenario, actors: String) {
    let c = s.channel();
    let separated: BTreeSet<_> = names(&actors)
        .into_iter()
        .map(|actor| c.participants[actor].0.clone())
        .collect();
    let remaining: Vec<_> = c
        .world
        .nodes
        .keys()
        .filter(|other| !separated.contains(*other))
        .cloned()
        .collect();
    assert!(!remaining.is_empty(), "there are no other replicas");
    c.world
        .net
        .partition(&separated.into_iter().collect::<Vec<_>>(), &remaining);
}

#[when("the network reconnects")]
fn reconnect(s: &mut Scenario) {
    s.channel().world.net.heal();
}

#[when(regex = r#"^(\w+) changes the text of "([^"]+)" to "([^"]*)"$"#)]
fn edit_message(s: &mut Scenario, author: String, message: String, text: String) {
    let result = s.channel().edit_message(&author, &message, &text);
    s.edit = Some((format!("{author} edits {message:?} to {text:?}"), result));
}

#[then(regex = r#"^(\w+) reads "([^"]*)" in "([^"]+)"$"#)]
fn reads(s: &mut Scenario, reader: String, text: String, message: String) {
    s.channel().check_text(&reader, &message, &text);
}

#[then(
    regex = r"^the node (?:accepts the edit|rejects the edit because (of the retraction|only the author can edit|the channel policy disables edits))$"
)]
fn edit_result(s: &mut Scenario, cause: String) {
    let expected = match cause.as_str() {
        "" => Ok(()),
        "of the retraction" => Err(Error::NotEditable("the message was retracted")),
        "only the author can edit" => Err(Error::NotEditable("only the author can edit a message")),
        "the channel policy disables edits" => Err(Error::NotEditable(
            "the channel policy does not allow edits",
        )),
        _ => unreachable!("cause restricted by the step pattern"),
    };
    let (request, result) = s.edit.take().expect("edit a message first");
    assert_eq!(result.map(|_| ()), expected, "{request}");
}

#[when(regex = r"^(\w+) (enables|disables|tries to disable) (edits|operator retraction)$")]
fn change_policy(s: &mut Scenario, actor: String, action: String, setting: String) {
    let enabled = action == "enables";
    let result = s
        .channel()
        .change_policy(&actor, |policy| match setting.as_str() {
            "edits" => policy.edits = enabled,
            "operator retraction" => policy.operator_retraction = enabled,
            _ => unreachable!("setting restricted by the step pattern"),
        });
    if action == "tries to disable" {
        s.last_request = Some((Request::Policy, result));
    } else {
        result.unwrap();
    }
}

#[tokio::test]
async fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_NODE_SCENARIO", FEATURES)
        .run()
        .await;
}

#[given(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"| to thread (\d+))?(?: with a mention of (\w+))?(?: (\d+) minutes after admission)?$"#
)]
#[when(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"| to thread (\d+))?(?: with a mention of (\w+))?(?: (\d+) minutes after admission)?$"#
)]
fn send(
    s: &mut Scenario,
    sender: String,
    text: String,
    parent: String,
    thread: String,
    target: String,
    minutes: String,
) {
    let parent = s.thread_root_label(parent, &thread);
    let channel = s.channel();
    if !minutes.is_empty() {
        channel.world.advance_to(
            channel.helper_admissions[&sender] + minutes.parse::<u64>().unwrap() * 60_000,
        );
    }
    channel
        .send(
            &sender,
            &text,
            (!target.is_empty()).then_some(target.as_str()),
            (!parent.is_empty()).then_some(parent.as_str()),
        )
        .unwrap();
}

#[given(
    regex = r#"^(\w+) sends "([^"]+)" in (channel|sub-channel) "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+))?$"#
)]
#[when(
    regex = r#"^(\w+) sends "([^"]+)" in (channel|sub-channel) "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+))?$"#
)]
fn send_in_stream(
    s: &mut Scenario,
    sender: String,
    text: String,
    scope: String,
    stream: String,
    parent: String,
    target: String,
) {
    let (channel, sub) = s.stream(&scope, &stream);
    s.channel()
        .send_in(
            &sender,
            &text,
            (!target.is_empty()).then_some(target.as_str()),
            (!parent.is_empty()).then_some(parent.as_str()),
            channel.as_ref(),
            sub.as_ref(),
        )
        .unwrap();
}

#[given("these participants send messages:")]
fn send_from_roster(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [sender, text] in rows(step, ["Participant", "Message"]) {
        channel.send(sender, text, None, None).unwrap();
    }
}

#[given(regex = r"^(\w+) sends these messages(?: to thread (\d+))?:$")]
#[when(regex = r"^(\w+) sends these messages(?: to thread (\d+))?:$")]
fn send_messages(
    s: &mut Scenario,
    sender: String,
    thread: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let parent = s.thread_root_label(String::new(), &thread);
    let reply_to = (!parent.is_empty()).then_some(parent.as_str());
    let channel = s.channel();
    let table = step.table.as_ref().expect("include a message table");
    if table
        .rows
        .first()
        .is_some_and(|columns| columns.as_slice() == ["Message"])
    {
        for [text] in rows(step, ["Message"]) {
            channel.send(&sender, text, None, reply_to).unwrap();
        }
    } else {
        for [text, mention] in rows(step, ["Message", "Mention"]) {
            let mention = (mention != "No mention").then_some(mention.as_str());
            channel.send(&sender, text, mention, reply_to).unwrap();
        }
    }
}

#[given(regex = r"^(\w+) sends these messages as one batch:$")]
#[when(regex = r"^(\w+) sends these messages as one batch:$")]
fn send_batch(s: &mut Scenario, sender: String, #[step] step: &cucumber::gherkin::Step) {
    let texts: Vec<String> = rows(step, ["Message"]).map(|[text]| text.clone()).collect();
    s.channel().send_batch(&sender, &texts).unwrap();
}

/// Each message's signature is a run proof, all of one run of them.
#[then(regex = r"^the messages of (\w+)'s batch share one run signature:$")]
fn one_run(s: &mut Scenario, author: String, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel();
    let peer = c.participants[&author].0.clone();
    let texts: Vec<String> = rows(step, ["Message"]).map(|[text]| text.clone()).collect();
    let proofs: Vec<airc_proto::RunProof> = texts
        .iter()
        .map(|text| {
            let signed = c
                .world
                .node(&peer)
                .export(&c.id, &c.messages[text])
                .unwrap();
            airc_proto::RunProof::decode(signed.signature()).unwrap()
        })
        .collect();
    assert!(proofs.iter().all(|proof| {
        proof.signature == proofs[0].signature
            && proof.first == proofs[0].first
            && proof.count as usize == texts.len()
    }));
}

/// Each message is of an envelope version signed alone.
#[then(regex = r"^the messages of (\w+)'s batch are each signed alone:$")]
fn signed_alone(s: &mut Scenario, author: String, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel();
    let peer = c.participants[&author].0.clone();
    for [text] in rows(step, ["Message"]) {
        let signed = c
            .world
            .node(&peer)
            .export(&c.id, &c.messages[text])
            .unwrap();
        let verified = Envelope::open(&signed, &c.world.registry).unwrap();
        assert_ne!(verified.envelope.version, airc_proto::RUN_ENVELOPE_VERSION);
    }
}

#[then(
    regex = r#"^(.+) reads? (no messages|these messages(?: in order)?)(?: in ((?:sub-)?channel|the direct channel)(?: "([^"]+)")?)?(?::(?: (.+))?)?$"#
)]
fn chat_history(
    s: &mut Scenario,
    readers: String,
    mode: String,
    scope: String,
    stream: String,
    inline: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let labels = if mode == "no messages" {
        assert!(
            step.table.is_none() && inline.is_empty(),
            "leave the expected history empty"
        );
        Vec::new()
    } else {
        expected_messages(step, &inline)
    };
    let (channel, sub) = if scope == "the direct channel" {
        assert!(stream.is_empty(), "the direct channel has no name");
        (
            Some(s.direct.clone().expect("open the direct channel first")),
            None,
        )
    } else {
        assert_eq!(scope.is_empty(), stream.is_empty(), "name the channel");
        s.stream(&scope, &stream)
    };
    for reader in names(&readers) {
        s.channel().check_history(
            reader,
            channel.as_ref(),
            sub.as_ref(),
            0,
            &labels,
            mode == "these messages in order",
        );
    }
}

#[then(
    regex = r"^the node rejects the (send request|revocation|policy change) because of the role$"
)]
fn rejected_role(s: &mut Scenario, expected: String) {
    let (operation, result) = s.last_request.take().expect("make the request first");
    let expected = match expected.as_str() {
        "send request" => Request::Send,
        "revocation" => Request::Revoke,
        "policy change" => Request::Policy,
        _ => unreachable!("operation restricted by the step pattern"),
    };
    assert_eq!(operation, expected);
    assert_eq!(result, Err(Error::Rejected(Reject::Role)), "{operation:?}");
}

fn expected_messages<'a>(step: &'a cucumber::gherkin::Step, inline: &'a str) -> Vec<&'a str> {
    if step.table.is_none() {
        assert!(!inline.is_empty(), "give the expected messages");
        return quoted(inline);
    }
    assert!(inline.is_empty(), "give the expected messages in one form");
    rows(step, ["Message"])
        .map(|[text]| text.as_str())
        .collect()
}

#[when(regex = r#"^(\w+) tries to send "([^"]+)"(?: as a reply to "([^"]+)")?$"#)]
fn try_send(s: &mut Scenario, actor: String, message: String, parent: String) {
    let reply = (!parent.is_empty()).then_some(parent.as_str());
    let result = s.channel().send(&actor, &message, None, reply);
    let request = if reply.is_some() {
        Request::Reply
    } else {
        Request::Send
    };
    s.last_request = Some((request, result));
}

#[then(
    regex = r"^the node rejects the send request because (there is no usable key|signing is on hold)$"
)]
fn send_rejected(s: &mut Scenario, reason: String) {
    let error = match reason.as_str() {
        "there is no usable key" => Error::NoKey,
        _ => Error::SigningHeld,
    };
    assert_eq!(s.last_request.take(), Some((Request::Send, Err(error))));
}

#[then("the node rejects the reply because the chain reached its limit")]
fn rejected_hops(s: &mut Scenario) {
    assert_eq!(
        s.last_request.take(),
        Some((Request::Reply, Err(Error::HopLimit)))
    );
}

#[given(regex = r"^(\w+) accepts (\d+) messages immediately and (\d+) per second from each owner$")]
fn set_message_quota(s: &mut Scenario, actor: String, burst: u64, rate: u64) {
    let c = s.channel();
    let (peer, _) = &c.participants[&actor];
    c.world.node(peer).set_quota(Some(Quota {
        burst_entries: burst,
        entries_per_second: rate,
        burst_bytes: 1 << 20,
        bytes_per_second: 1 << 20,
    }));
}

#[then(regex = r"^(\w+) reads (\d+) messages$")]
fn chat_count(s: &mut Scenario, actor: String, count: usize) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    assert_eq!(c.world.chats(peer, key, &c.id).len(), count);
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/sim");
cucumber::step_usage_test!(Scenario, FEATURES);
