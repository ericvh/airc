use super::*;
use cucumber::{StatsWriter as _, World as _, given, then, when};
use std::fmt;

mod activity;
mod membership;
mod quorum;
mod subchannels;
mod threads;

#[derive(cucumber::World, Default)]
struct Scenario {
    channel: Option<Channel>,
    retraction: Option<(String, Result<RetractionKind, Error>)>,
    edit: Option<Result<MsgId, Error>>,
    unread: BTreeMap<String, usize>,
    grant: Option<(Result<MsgId, Error>, bool)>,
    role_request: Option<(&'static str, Result<MsgId, Error>)>,
    mark_unread: Option<Option<(Option<MsgId>, u64)>>,
    renewal: Option<Result<airc_node::SubGrant, Error>>,
    votes: BTreeMap<String, MsgId>,
    subchannels: BTreeMap<String, MsgId>,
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
}

fn names(list: &str) -> Vec<&str> {
    list.split(", ")
        .flat_map(|part| part.split(" and "))
        .collect()
}

#[given(regex = r"^(\w+) creates a channel$")]
fn create(s: &mut Scenario, admin: String) {
    assert!(s.channel.is_none(), "channel already created");
    s.channel = Some(Channel::new(&admin));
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
fn rotate(s: &mut Scenario, former: String, successor: String) {
    s.channel().rotate(&former, &successor);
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
    regex = r"^the node (rejects the retraction request|reports moderation|reports a self retraction)$"
)]
fn retraction_result(s: &mut Scenario, outcome: String) {
    let expected = match outcome.as_str() {
        "rejects the retraction request" => "Rejected",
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
        "Moderation" => Ok(RetractionKind::Moderation),
        "Self retraction" => Ok(RetractionKind::SelfRetraction),
        _ => panic!("unknown retraction result {outcome:?}"),
    }
}

#[then("the node gives these results for retraction requests:")]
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

#[then("the message bodies have these states:")]
fn body_states(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [replica, message, state] in table_rows(step, ["Replica", "Message", "Body"]) {
        let present = match state.as_str() {
            "Present" => true,
            "Absent" => false,
            _ => panic!("unknown body state {state:?}"),
        };
        channel.check_bodies(&[replica.as_str()], &[message.as_str()], present);
    }
}

#[given("the replicas synchronize")]
#[when("the replicas synchronize")]
fn sync(s: &mut Scenario) {
    s.channel().world.settle();
}

#[then(
    regex = r"^the replicas? for (.+) (?:has|have) (no|the) message (?:body|bodies) for (?:these messages:|(.+))$"
)]
fn bodies(
    s: &mut Scenario,
    readers: String,
    state: String,
    messages: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    s.channel().check_bodies(
        &names(&readers),
        &expected_messages(step, &messages),
        state == "the",
    );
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

#[then("the node rejects the edit because of the retraction")]
fn edit_refused(s: &mut Scenario) {
    assert_eq!(
        s.edit.take().expect("edit a message first"),
        Err(Error::NotEditable("the message was retracted"))
    );
}

#[tokio::test]
async fn scenarios() {
    let selected = std::env::var("AIRC_NODE_SCENARIO").ok();
    let result = Scenario::cucumber()
        .with_default_cli()
        .max_concurrent_scenarios(1)
        .fail_on_skipped()
        .filter_run("tests/features", move |_, _, scenario| {
            selected
                .as_ref()
                .is_none_or(|tag| scenario.tags.contains(tag))
        })
        .await;
    assert!(
        !result.execution_has_failed() && result.passed_steps() > 0,
        "no matching scenario or failed node steps"
    );
}

#[given(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+)| without a mention)?$"#
)]
#[when(
    regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?(?: with a mention of (\w+)| without a mention)?$"#
)]
fn send(s: &mut Scenario, sender: String, text: String, parent: String, target: String) {
    s.channel()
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

#[when(regex = r"^(\w+) sends these messages:$")]
fn send_messages(s: &mut Scenario, sender: String, #[step] step: &cucumber::gherkin::Step) {
    let channel = s.channel();
    for [text, mention] in table_rows(step, ["Message", "Mention"]) {
        let mention = (mention != "No mention").then_some(mention.as_str());
        channel.send(&sender, text, mention, None).unwrap();
    }
}

#[then(regex = r"^the node rejects the (send request|revocation|link change) because of the role$")]
fn rejected_role(s: &mut Scenario, expected: String) {
    let (operation, result) = s.role_request.take().expect("make the request first");
    assert_eq!(operation, expected);
    assert_eq!(result, Err(Error::Rejected(Reject::Role)), "{operation}");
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
