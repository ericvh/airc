use super::*;
use airc_proto::{Consistency, Electorate, QuorumDeclaration, QuorumKind, Threshold};

#[when(
    regex = r#"^(\w+) opens the vote "([^"]+)" for writers with a two-thirds threshold and a (\d+) millisecond deadline$"#
)]
fn declare(s: &mut Scenario, actor: String, name: String, duration: u64) {
    let c = s.channel();
    let kind = QuorumKind::Vote {
        deadline_ms: c.world.now_ms + duration,
    };
    let vote = open_quorum(c, &actor, &name, kind);
    assert!(s.votes.insert(name, vote).is_none());
}

/// Opens a strict quorum of writers with a two-thirds approval threshold.
pub(super) fn open_quorum(c: &mut Channel, actor: &str, name: &str, kind: QuorumKind) -> MsgId {
    let (peer, key) = &c.participants[actor];
    let declaration = QuorumDeclaration {
        name: name.into(),
        electorate: Electorate::Role(Role::Writer),
        threshold: Threshold::TwoThirds,
        consistency: Consistency::Strict,
        kind,
    };
    let retry = c.world.fresh();
    let now = c.world.now_ms;
    c.world
        .node(peer)
        .declare_quorum(key, &c.id, declaration, retry, now)
        .unwrap()
}

#[when(regex = r#"^(\w+) votes (yes|no) on "([^"]+)"$"#)]
fn ballot(s: &mut Scenario, actor: String, decision: String, name: String) {
    let vote = s.votes[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let retry = c.world.fresh();
    let now = c.world.now_ms;
    c.world
        .node(peer)
        .cast_ballot(
            key,
            &c.id,
            airc_node::Ballot {
                contract: &vote,
                epoch: None,
                approve: decision == "yes",
            },
            retry,
            now,
        )
        .unwrap();
}

#[when(regex = r"^the replicas process quorum decisions at (\d+) milliseconds after setup$")]
fn process_quorum(s: &mut Scenario, elapsed: u64) {
    let c = s.channel();
    let parties: Vec<_> = c.participants.values().cloned().collect();
    let now = NOW + elapsed;
    c.world.advance_to(now);
    super::super::super::quorum::drive_quorum(&mut c.world, &parties, now);
}

#[then(
    regex = r#"^(.+) (?:sees|see) that "([^"]+)" (is open with (\d+) yes votes?|is rejected|is approved)$"#
)]
fn vote_result(s: &mut Scenario, readers: String, vote: String, state: String, yes: String) {
    let id = s.votes[&vote].clone();
    let c = s.channel();
    for reader in names(&readers) {
        let (peer, key) = &c.participants[reader];
        let votes = c.world.node(peer).quorums(key, &c.id).unwrap();
        assert_eq!(votes.len(), 1, "votes for {reader}");
        assert_eq!(votes[0].id, id, "vote for {reader}");
        assert_eq!(
            votes[0].outcome,
            match state.as_str() {
                "is rejected" => Some(false),
                "is approved" => Some(true),
                _ => None,
            },
            "{reader}: {vote}"
        );
        if !yes.is_empty() {
            let actual = votes[0].ballots.values().filter(|&&ballot| ballot).count();
            assert_eq!(
                actual,
                yes.parse::<usize>().unwrap(),
                "{reader}: yes votes on {vote}"
            );
        }
    }
}
