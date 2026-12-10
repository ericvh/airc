use super::*;
use common::direct_recovery::DirectCase;

/// The direct recovery and the message labels a scenario observes.
pub(super) struct DirectRecovery {
    case: DirectCase,
    successor: ChannelId,
    messages: BTreeMap<String, MsgId>,
    refused: Option<Result<MsgId, Error>>,
    now_ms: u64,
}

fn recovery(s: &mut Scenario) -> &mut DirectRecovery {
    s.direct_recovery
        .as_deref_mut()
        .expect("open a direct source first")
}

#[given(regex = r#"^Alice and Ben exchange "([^"]+)" and "([^"]+)" in a direct channel$"#)]
fn open_source(s: &mut Scenario, first: String, reply: String) {
    assert_ne!(first, reply, "use distinct message labels");
    assert!(s.direct_recovery.is_none(), "direct source already open");
    let case = DirectCase::new(&first, &reply);
    let successor = case.successor();
    let [first_id, reply_id] = case.source_ids.clone();
    s.direct_recovery = Some(Box::new(DirectRecovery {
        case,
        successor,
        messages: BTreeMap::from([(first, first_id), (reply, reply_id)]),
        refused: None,
        now_ms: 5,
    }));
}

#[when("Alice recovers to a new owner key")]
fn recover_owner(s: &mut Scenario) {
    recovery(s).case.recover_alice();
}

#[when("Alice and Ben certify and apply the direct channel cutover")]
fn cut_over(s: &mut Scenario) {
    let d = recovery(s);
    let cutover = d.case.certify_cutover();
    for node in [&mut d.case.alice, &mut d.case.ben] {
        common::apply(
            node,
            &cutover.certificate,
            &cutover.history,
            &cutover.roster,
            Some(&cutover.bootstrap),
        );
    }
}

#[when(regex = r#"^Ben tries to send "([^"]+)" in the direct source$"#)]
fn send_in_source(s: &mut Scenario, text: String) {
    let d = recovery(s);
    let case = &mut d.case;
    d.refused = Some(case.ben.send(
        &case.ben_key,
        &case.source,
        Content::text(text),
        None,
        IdemKey([3; 16]),
        d.now_ms,
    ));
}

#[then("the source directs Ben to the direct successor")]
fn source_refuses(s: &mut Scenario) {
    let d = recovery(s);
    assert_eq!(
        d.refused.take().expect("try a message in the source first"),
        Err(Error::Succeeded(d.successor.clone()))
    );
}

#[when(regex = r#"^Alice sends "([^"]+)" with the recovered key$"#)]
fn send_with_recovered_key(s: &mut Scenario, text: String) {
    let d = recovery(s);
    d.now_ms = 6;
    let (channel, id) = d.case.open_successor(&text, d.now_ms);
    assert_eq!(channel, d.successor);
    assert!(d.messages.insert(text, id).is_none(), "duplicate message");
}

#[when(regex = r#"^Ben sends "([^"]+)" in the direct successor$"#)]
fn send_in_successor(s: &mut Scenario, text: String) {
    let d = recovery(s);
    d.now_ms = 7;
    let id = d
        .case
        .ben
        .send(
            &d.case.ben_key,
            &d.successor,
            Content::text(&text),
            None,
            IdemKey([5; 16]),
            d.now_ms,
        )
        .unwrap();
    assert!(d.messages.insert(text, id).is_none(), "duplicate message");
}

#[when("the direct replicas synchronize")]
fn synchronize(s: &mut Scenario) {
    let d = recovery(s);
    d.case.synchronize(d.now_ms);
}

fn read(node: &mut Node, key: &PublicKey, channel: &ChannelId) -> Vec<(MsgId, String)> {
    node.read(key, channel, 0, usize::MAX)
        .unwrap()
        .into_iter()
        .filter_map(|item| match item.body {
            Body::Chat { content, .. } => Some((item.id, content.text)),
            _ => None,
        })
        .collect()
}

fn expected(d: &DirectRecovery, step: &cucumber::gherkin::Step) -> Vec<(MsgId, String)> {
    table_rows(step, ["Message"])
        .map(|[text]| (d.messages[text].clone(), text.clone()))
        .collect()
}

#[then("Alice and Ben read the direct successor messages in this order:")]
fn read_successor(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let d = recovery(s);
    let expected = expected(d, step);
    let case = &mut d.case;
    assert_eq!(
        read(
            &mut case.alice,
            &case.replacement.keys.signing,
            &d.successor
        ),
        expected,
        "Alice reading with the recovered key"
    );
    assert_eq!(
        read(&mut case.ben, &case.ben_key, &d.successor),
        expected,
        "Ben reading the direct successor"
    );
}

#[then("the original key for Alice reads no messages in the direct successor")]
fn no_successor_access(s: &mut Scenario) {
    let d = recovery(s);
    assert!(read(&mut d.case.alice, &d.case.original_alice, &d.successor).is_empty());
}

#[then("the recovered key for Alice reads no messages in the direct source")]
fn no_source_access(s: &mut Scenario) {
    let case = &mut recovery(s).case;
    assert!(
        read(
            &mut case.alice,
            &case.replacement.keys.signing,
            &case.source
        )
        .is_empty()
    );
}

#[when("Ben delivers the source history keys to Alice's recovered key")]
fn deliver_source_keys(s: &mut Scenario) {
    let d = recovery(s);
    d.now_ms = 8;
    assert!(
        !d.case.deliver_history(d.now_ms).is_empty(),
        "Ben did not deliver any history keys"
    );
}

#[then("Alice's recovered key reads the direct source messages in this order:")]
fn read_source(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let d = recovery(s);
    let expected = expected(d, step);
    let case = &mut d.case;
    assert_eq!(
        read(
            &mut case.alice,
            &case.replacement.keys.signing,
            &case.source
        ),
        expected,
        "Alice reading the source with the recovered key"
    );
}
