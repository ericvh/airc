use super::Channel;
use cucumber::arguments::quoted;
use cucumber::{given, then, when};
use serde_json::Value;

mod admission;
mod compact;
mod ignores;
mod owner_ignore;

#[derive(cucumber::World, Default)]
struct Scenario {
    channel: Option<Channel>,
    watch_result: Option<(String, Value)>,
    enrolled_owner: Option<owner_ignore::Enrollment>,
    compact: compact::Exchange,
    admission: Option<admission::Exchange>,
}

impl std::fmt::Debug for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenario").finish_non_exhaustive()
    }
}

impl Scenario {
    fn channel(&mut self) -> &mut Channel {
        self.channel.as_mut().expect("create a channel first")
    }
}

#[given(regex = r"^(\w+) and (\w+) share a channel$")]
fn share_channel(s: &mut Scenario, owner: String, writer: String) {
    assert!(s.channel.is_none());
    s.channel = Some(Channel::new(&owner, &writer));
}

#[given(regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?$"#)]
#[when(regex = r#"^(\w+) sends "([^"]+)"(?: as a reply to "([^"]+)")?$"#)]
fn send(s: &mut Scenario, sender: String, body: String, parent: String) {
    s.channel().send(
        &sender,
        &body,
        (!parent.is_empty()).then_some(parent.as_str()),
    );
}

#[given(regex = r#"^(\w+) receives "([^"]+)"$"#)]
#[then(regex = r#"^(\w+) receives "([^"]+)"$"#)]
fn receive(s: &mut Scenario, participant: String, body: String) {
    s.channel().receive(&participant, &body);
}

#[then(
    regex = r#"^(\w+)'s message wait returns (no messages|"[^"]+"|"[^"]+"(?:, "[^"]+")+ in order)$"#
)]
fn wait_result(s: &mut Scenario, participant: String, expected: String) {
    let labels = match expected.as_str() {
        "no messages" => Vec::new(),
        list => quoted(list.strip_suffix(" in order").unwrap_or(list)),
    };
    s.channel().check_wait(&participant, &labels);
}

#[given(regex = r#"^(\w+) (watches|does not watch) the thread at "([^"]+)"$"#)]
#[then(regex = r#"^(\w+) (watches|does not watch) the thread at "([^"]+)"$"#)]
fn watched(s: &mut Scenario, participant: String, state: String, root: String) {
    s.channel()
        .check_watched(&participant, &root, state == "watches");
}

#[when(
    regex = r#"^(\w+) (starts watching|stops watching|restores the default watch for) the thread at "([^"]+)"$"#
)]
fn watch(s: &mut Scenario, participant: String, action: String, message: String) {
    let flag = match action.as_str() {
        "starts watching" => None,
        "stops watching" => Some("--off"),
        "restores the default watch for" => Some("--default"),
        _ => unreachable!("action restricted by the step pattern"),
    };
    assert!(
        s.watch_result.is_none(),
        "check the previous watch result first"
    );
    let result = s.channel().watch(&participant, &message, flag);
    s.watch_result = Some((participant, result));
}

#[then(
    regex = r#"^the watch command for (\w+) reports "([^"]+)" as (watched|unwatched) with (an explicit|the default) choice$"#
)]
fn watch_result(
    s: &mut Scenario,
    participant: String,
    root: String,
    state: String,
    choice: String,
) {
    let watched = state == "watched";
    let choice = (choice == "an explicit").then_some(watched);
    let (actor, result) = s
        .watch_result
        .take()
        .expect("change the watch choice first");
    assert_eq!(actor, participant, "watch result for the wrong participant");
    s.channel()
        .check_watch_result(&participant, &result, &root, watched, choice);
}

#[when(regex = r"^(\w+) restarts the daemon$")]
fn restart(s: &mut Scenario, participant: String) {
    let channel = s
        .channel
        .as_mut()
        .and_then(|channel| channel.parties.get_mut(&participant));
    let compact = s.compact.parties.get_mut(&participant);
    let party = match (channel, compact) {
        (Some(party), None) | (None, Some(party)) => party,
        (Some(_), Some(_)) => panic!("more than one daemon for {participant}"),
        (None, None) => panic!("no daemon for {participant}"),
    };
    party.stop();
    party.start();
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_CLI_SCENARIO", FEATURES)
        .after(|world, passed| {
            if passed && let Some(channel) = world.channel.take() {
                channel.stop();
            }
            Box::pin(async {})
        })
        .run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Scenario, FEATURES);
