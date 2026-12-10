use super::*;
use cucumber::{StatsWriter as _, World as _, given, then, when};
use std::fmt;

mod activity;
mod cutover;
mod delivery;
mod direct_recovery;
mod leases;
mod membership;
mod notices;
mod quorum;
mod recovery;
mod resend;
mod retention;
mod signing_hold;
mod subchannels;
mod threads;

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Send,
    Revoke,
    ForgeLink,
    Policy,
    SeatTransfer,
    Reply,
    RetiredDelegation,
}

#[derive(cucumber::World, Default)]
struct Scenario {
    channel: Option<Channel>,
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
    edit: Option<Result<MsgId, Error>>,
    unread: BTreeMap<String, usize>,
    grant: Option<(Result<MsgId, Error>, bool)>,
    last_request: Option<(Request, Result<MsgId, Error>)>,
    mark_unread: Option<Option<(Option<MsgId>, u64)>>,
    votes: BTreeMap<String, MsgId>,
    contracts: BTreeMap<String, MsgId>,
    quorum_deadline: Option<u64>,
    subchannels: BTreeMap<String, MsgId>,
    thread_roots: BTreeMap<u64, String>,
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
}

fn names(list: &str) -> Vec<&str> {
    list.split(", ")
        .flat_map(|part| part.split(" and "))
        .collect()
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
    for [name, role] in table_rows(step, ["Participant", "Role"]) {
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
    s.channel().rotate(&former, &successor).unwrap();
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

#[when(regex = r"^(\w+) (enables|disables) operator retraction$")]
fn policy(s: &mut Scenario, actor: String, action: String) {
    s.channel().operator_retraction(&actor, action == "enables");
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
        table_rows(step, ["Participant", "Message", "Request", "Result"])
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
    regex = r#"^the (?:mailbox|replica for (\w+)) holds (the header and body|only the header) of "([^"]+)"$"#
)]
fn entry_parts(s: &mut Scenario, replica: String, parts: String, message: String) {
    let (peer, replica) = if replica.is_empty() {
        (
            s.mailbox.clone().expect("authorize a mailbox first"),
            "mailbox".to_owned(),
        )
    } else {
        (s.channel().participants[&replica].0.clone(), replica)
    };
    s.channel()
        .check_entry_parts(&peer, &replica, &message, parts == "the header and body");
}

#[then("the replicas hold these parts of the messages:")]
fn replica_entry_parts(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [replica, message, parts] in table_rows(step, ["Replica", "Message", "Parts"]) {
        let body = match parts.as_str() {
            "Header and body" => true,
            "Header only" => false,
            _ => panic!("unknown message parts {parts:?}"),
        };
        let peer = channel.participants[replica].0.clone();
        channel.check_entry_parts(&peer, replica, message, body);
    }
}

#[given(regex = r"^the replicas synchronize(?: at (\d+) seconds? after setup)?$")]
#[when(regex = r"^the replicas synchronize(?: at (\d+) seconds? after setup)?$")]
fn sync(s: &mut Scenario, seconds: String) {
    let world = &mut s.channel().world;
    if !seconds.is_empty() {
        world.advance_to(NOW + seconds.parse::<u64>().unwrap() * 1_000);
    }
    world.settle();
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
    s.edit = Some(s.channel().edit_message(&author, &message, &text));
}

#[then(regex = r#"^(\w+) reads "([^"]*)" in "([^"]+)"$"#)]
fn reads(s: &mut Scenario, reader: String, text: String, message: String) {
    s.channel().check_text(&reader, &message, &text);
}

#[then("the node accepts the edit")]
fn edit_accepted(s: &mut Scenario) {
    s.edit.take().expect("edit a message first").unwrap();
}

#[then(
    regex = r"^the node rejects the edit because (of the retraction|only the author can edit|the channel policy disables edits)$"
)]
fn edit_refused(s: &mut Scenario, cause: String) {
    let reason = match cause.as_str() {
        "of the retraction" => "the message was retracted",
        "only the author can edit" => "only the author can edit a message",
        "the channel policy disables edits" => "the channel policy does not allow edits",
        _ => unreachable!("cause restricted by the step pattern"),
    };
    assert_eq!(
        s.edit.take().expect("edit a message first"),
        Err(Error::NotEditable(reason))
    );
}

#[when(regex = r"^(\w+) (disables|tries to disable) edits$")]
fn disable_edits(s: &mut Scenario, actor: String, action: String) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let mut policy = c
        .world
        .node(peer)
        .channel_policy(&c.id)
        .unwrap()
        .unwrap_or_default();
    policy.edits = false;
    let result = set_policy(&mut c.world, peer, key, &c.id, policy);
    if action == "disables" {
        result.unwrap();
    } else {
        s.last_request = Some((Request::Policy, result));
    }
}

#[tokio::test]
async fn scenarios() {
    let selected = match std::env::var("AIRC_NODE_SCENARIO") {
        Ok(tag) => Some(tag),
        Err(std::env::VarError::NotPresent) => None,
        Err(err) => panic!("AIRC_NODE_SCENARIO: {err}"),
    };
    let result = Scenario::cucumber()
        .with_default_cli()
        .max_concurrent_scenarios(1)
        .fail_on_skipped()
        .filter_run(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/sim"),
            move |feature, rule, scenario| {
                selected.as_ref().is_none_or(|tag| {
                    feature
                        .tags
                        .iter()
                        .chain(rule.into_iter().flat_map(|rule| &rule.tags))
                        .chain(&scenario.tags)
                        .any(|candidate| candidate == tag)
                })
            },
        )
        .await;
    assert!(
        !result.execution_has_failed() && result.passed_steps() > 0,
        "no matching scenario or failed node steps"
    );
}

#[given(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"| to thread (\d+))?(?: with a mention of (\w+)| without a mention)?(?: (\d+) minutes after admission)?$"#
)]
#[when(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)"| to thread (\d+))?(?: with a mention of (\w+)| without a mention)?(?: (\d+) minutes after admission)?$"#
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

#[given("these participants send messages:")]
fn send_from_roster(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [sender, text] in table_rows(step, ["Participant", "Message"]) {
        channel.send(sender, text, None, None).unwrap();
    }
}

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
    for [text, mention] in table_rows(step, ["Message", "Mention"]) {
        let mention = (mention != "No mention").then_some(mention.as_str());
        channel.send(&sender, text, mention, reply_to).unwrap();
    }
}

#[then(
    regex = r"^the node rejects the (send request|revocation|link change|policy change) because of the role$"
)]
fn rejected_role(s: &mut Scenario, expected: String) {
    let (operation, result) = s.last_request.take().expect("make the request first");
    let expected = match expected.as_str() {
        "send request" => Request::Send,
        "revocation" => Request::Revoke,
        "link change" => Request::ForgeLink,
        "policy change" => Request::Policy,
        _ => unreachable!("operation restricted by the step pattern"),
    };
    assert_eq!(operation, expected);
    assert_eq!(result, Err(Error::Rejected(Reject::Role)), "{operation:?}");
}

fn table_rows<'a, const N: usize>(
    step: &'a cucumber::gherkin::Step,
    columns: [&str; N],
) -> impl Iterator<Item = &'a [String; N]> {
    let table = step.table.as_ref().expect("include a data table");
    let (header, rows) = table.rows.split_first().expect("include a table header");
    assert_eq!(header.as_slice(), columns);
    assert!(!rows.is_empty(), "include at least one table row");
    rows.iter().map(move |row| {
        row.as_slice()
            .try_into()
            .unwrap_or_else(|_| panic!("expected columns {columns:?}, got {row:?}"))
    })
}

fn expected_messages<'a>(step: &'a cucumber::gherkin::Step, inline: &'a str) -> Vec<&'a str> {
    if step.table.is_none() {
        assert!(!inline.is_empty(), "give the expected messages");
        return quoted_messages(inline);
    }
    assert!(inline.is_empty(), "give the expected messages in one form");
    table_rows(step, ["Message"])
        .map(|[text]| text.as_str())
        .collect()
}

fn quoted_messages(list: &str) -> Vec<&str> {
    if list.is_empty() {
        return Vec::new();
    }
    let inner = list
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .expect("quote each message");
    inner
        .split("\", \"")
        .inspect(|text| {
            assert!(
                !text.contains('"'),
                "separate each quoted message with a comma and space"
            );
        })
        .collect()
}

#[when(regex = r#"^(\w+) tries to send "([^"]+)" as a reply to "([^"]+)"$"#)]
fn try_reply(s: &mut Scenario, actor: String, message: String, parent: String) {
    let result = s.channel().send(&actor, &message, None, Some(&parent));
    s.last_request = Some((Request::Reply, result));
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
