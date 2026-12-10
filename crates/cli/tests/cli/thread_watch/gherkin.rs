use super::Channel;
use cucumber::{StatsWriter as _, World as _, given, then, when};
use serde_json::Value;

#[derive(cucumber::World, Default)]
struct Scenario {
    channel: Option<Channel>,
    watch_result: Option<(String, Value)>,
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
        quoted => {
            let list = quoted.strip_suffix(" in order").unwrap_or(quoted);
            list[1..list.len() - 1].split("\", \"").collect()
        }
    };
    s.channel().check_wait(&participant, &labels);
}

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
    s.channel().restart(&participant);
}

#[test]
fn scenarios() {
    let selected = match std::env::var("AIRC_CLI_SCENARIO") {
        Ok(tag) => Some(tag),
        Err(std::env::VarError::NotPresent) => None,
        Err(err) => panic!("AIRC_CLI_SCENARIO: {err}"),
    };
    let result = futures_lite::future::block_on(
        Scenario::cucumber()
            .with_default_cli()
            .max_concurrent_scenarios(1)
            .fail_on_skipped()
            .after(|_, _, _, outcome, world| {
                Box::pin(async move {
                    if matches!(outcome, cucumber::event::ScenarioFinished::StepPassed)
                        && let Some(channel) = world.and_then(|s| s.channel.take())
                    {
                        channel.stop();
                    }
                })
            })
            .filter_run(
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features"),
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
            ),
    );
    assert!(
        !result.execution_has_failed() && result.passed_steps() > 0,
        "no matching scenario or failed CLI steps"
    );
}
