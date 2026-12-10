use super::*;
use common::direct_recovery::DirectCase;

/// The direct recovery and the message labels a scenario observes.
pub(super) struct DirectRecovery {
    case: DirectCase,
    messages: BTreeMap<String, MsgId>,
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
    let [first_id, reply_id] = case.source_ids.clone();
    s.direct_recovery = Some(Box::new(DirectRecovery {
        case,
        messages: BTreeMap::from([(first, first_id), (reply, reply_id)]),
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
    let successor = d.case.successor();
    assert!(s.channels.insert("successor".into(), successor).is_none());
}

#[when(regex = r#"^Ben tries to send "([^"]+)" in the direct source$"#)]
fn send_in_source(s: &mut Scenario, text: String) {
    let d = recovery(s);
    let case = &mut d.case;
    let result = case.ben.send(
        &case.ben_key,
        &case.source,
        Content::text(text),
        None,
        IdemKey([3; 16]),
        d.now_ms,
    );
    s.last_request = Some((Request::Send, result));
}

#[when(regex = r#"^Alice sends "([^"]+)" with the recovered key$"#)]
fn send_with_recovered_key(s: &mut Scenario, text: String) {
    let successor = s.channels["successor"].clone();
    let d = recovery(s);
    d.now_ms = 6;
    let (channel, id) = d.case.open_successor(&text, d.now_ms);
    assert_eq!(channel, successor);
    assert!(d.messages.insert(text, id).is_none(), "duplicate message");
}

#[when(regex = r#"^Ben sends "([^"]+)" in the direct successor$"#)]
fn send_in_successor(s: &mut Scenario, text: String) {
    let successor = s.channels["successor"].clone();
    let d = recovery(s);
    d.now_ms = 7;
    let id = d
        .case
        .ben
        .send(
            &d.case.ben_key,
            &successor,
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

#[then(
    regex = r"^(Alice and Ben|Alice|Ben) reads? (no messages|these messages in order) in the direct (source|successor)(?: with her (original|recovered) key)?:?$"
)]
fn read_history(
    s: &mut Scenario,
    readers: String,
    messages: String,
    stream: String,
    key_kind: String,
    #[step] step: &cucumber::gherkin::Step,
) {
    let successor = s.channels["successor"].clone();
    let d = recovery(s);
    let expected = if messages == "no messages" {
        assert!(step.table.is_none(), "leave the expected history empty");
        Vec::new()
    } else {
        table_rows(step, ["Message"])
            .map(|[text]| (d.messages[text].clone(), text.clone()))
            .collect()
    };
    let case = &mut d.case;
    let channel = if stream == "source" {
        &case.source
    } else {
        &successor
    };
    for reader in names(&readers) {
        let (node, key) = match (reader, key_kind.as_str()) {
            ("Alice", "original") => (&mut case.alice, &case.original_alice),
            ("Alice", "recovered" | "") => (&mut case.alice, &case.replacement.keys.signing),
            ("Ben", "") => (&mut case.ben, &case.ben_key),
            _ => panic!("{reader} cannot read with the {key_kind} key"),
        };
        assert_eq!(
            super::recovery::chat_entries(node, key, channel),
            expected,
            "{reader} reading the direct {stream}"
        );
    }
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
