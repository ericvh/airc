use super::*;
use airc_proto::{Consistency, Electorate, QuorumDeclaration, QuorumKind, Threshold};

#[when(
    regex = r#"^(\w+) opens the vote "([^"]+)" for writers with a two-thirds threshold and a (\d+) millisecond deadline$"#
)]
fn declare(s: &mut Scenario, actor: String, name: String, duration: u64) {
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let declaration = QuorumDeclaration {
        name: name.clone(),
        electorate: Electorate::Role(Role::Writer),
        threshold: Threshold::TwoThirds,
        consistency: Consistency::Strict,
        kind: QuorumKind::Vote {
            deadline_ms: NOW + duration,
        },
    };
    let retry = c.world.fresh();
    let vote = c
        .world
        .node(peer)
        .declare_quorum(key, &c.id, declaration, retry, NOW)
        .unwrap();
    assert!(s.votes.insert(name, vote).is_none());
}

#[when(regex = r#"^(\w+) votes (yes|no) on "([^"]+)"$"#)]
fn ballot(s: &mut Scenario, actor: String, decision: String, name: String) {
    let vote = s.votes[&name].clone();
    let c = s.channel();
    let (peer, key) = &c.participants[&actor];
    let retry = c.world.fresh();
    c.world
        .node(peer)
        .cast_ballot(key, &c.id, &vote, decision == "yes", retry, NOW)
        .unwrap();
}

#[when(regex = r"^the replicas process the vote deadline at (\d+) milliseconds$")]
fn deadline(s: &mut Scenario, elapsed: u64) {
    let c = s.channel();
    let parties: Vec<_> = c.participants.values().cloned().collect();
    super::super::super::quorum::drive_quorum(&mut c.world, &parties, NOW + elapsed);
}

#[then(regex = r#"^(.+) (?:sees|see) that "([^"]+)" (is open|is rejected)$"#)]
fn vote_result(s: &mut Scenario, readers: String, vote: String, state: String) {
    let id = s.votes[&vote].clone();
    let c = s.channel();
    for reader in names(&readers) {
        let (peer, key) = &c.participants[reader];
        let votes = c.world.node(peer).quorums(key, &c.id).unwrap();
        assert_eq!(votes.len(), 1, "votes for {reader}");
        assert_eq!(votes[0].id, id, "vote for {reader}");
        assert_eq!(
            votes[0].outcome,
            (state == "is rejected").then_some(false),
            "{reader}: {vote}"
        );
    }
}
