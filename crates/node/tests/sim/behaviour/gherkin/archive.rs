use airc_node::{ArchivePreview, ArchiveRange};
use airc_proto::lifecycle::{ArchiveBoundary, LifecycleStatement};
use airc_proto::migration::MigrationHistory;

use super::*;

#[derive(Default)]
pub(super) struct Example {
    preview: Option<Result<ArchivePreview, Error>>,
    statement: Option<(LifecycleStatement, ArchiveBoundary)>,
    verification: Option<Result<(), Error>>,
}

impl Example {
    fn preview(&self) -> &ArchivePreview {
        self.preview.as_ref().unwrap().as_ref().unwrap()
    }
}

#[when(
    regex = r#"^(\w+) (receives|replays) only "([^"]+)" from (\w+)( without optional causal parents)?$"#
)]
fn deliver_one(
    s: &mut Scenario,
    recipient: String,
    method: String,
    message: String,
    sender: String,
    omit: String,
) {
    let c = s.channel();
    let from = c.participants[&sender].0.clone();
    let to = c.participants[&recipient].0.clone();
    let entry = c
        .world
        .node(&from)
        .export(&c.id, &c.messages[&message])
        .unwrap();
    let entry = if omit.is_empty() {
        entry
    } else {
        let mut envelope = Envelope::open(&entry, &c.world.registry).unwrap().envelope;
        assert_eq!(envelope.author, c.participants[&sender].1);
        envelope.parents.clear();
        envelope.seal(&key(&sender).0, &c.world.registry).unwrap()
    };
    if method == "replays" {
        c.world.node(&to).restore(Stored::Envelope(entry)).unwrap();
    } else {
        c.world.inject(&from, &to, &Wire::Envelopes(vec![entry]));
    }
}

#[when(regex = r"^(\w+) previews an archive of the (group|direct channel)$")]
fn preview_archive(s: &mut Scenario, actor: String, kind: String) {
    let id = s.direct.clone();
    let c = s.channel();
    let peer = &c.participants[&actor].0;
    let group = if kind == "group" {
        &c.id
    } else {
        id.as_ref().unwrap()
    };
    s.archive.preview = Some(c.world.node(peer).preview_archive(group));
}

#[then("the archive preview is complete")]
fn complete_preview(s: &mut Scenario) {
    let preview = s.archive.preview();
    assert!(preview.gaps().is_empty());
    assert!(preview.excluded().is_empty());
    assert!(preview.missing_dependencies().is_empty());
    assert_eq!(preview.excluded_entries(), 0);
    assert!(preview.statement(false).is_ok());
}

#[then(
    regex = r"^the archive preview excludes (\d+) held entr(?:y|ies) and reports these ranges:$"
)]
fn archive_ranges(s: &mut Scenario, count: usize, #[step] step: &cucumber::gherkin::Step) {
    let c = s.channel.as_ref().unwrap();
    let preview = s.archive.preview();
    let mut gaps = Vec::new();
    let mut excluded = Vec::new();
    for [kind, author, first, last] in rows(step, ["Kind", "Author", "First", "Last"]) {
        let range = ArchiveRange {
            author: c.participants[author].1.clone(),
            first: first.parse().unwrap(),
            last: last.parse().unwrap(),
        };
        match kind.as_str() {
            "Gap" => gaps.push(range),
            "Excluded" => excluded.push(range),
            _ => panic!("invalid range kind {kind:?}"),
        }
    }
    gaps.sort_by(|a, b| (&a.author, a.first).cmp(&(&b.author, b.first)));
    excluded.sort_by(|a, b| (&a.author, a.first).cmp(&(&b.author, b.first)));
    assert_eq!(preview.gaps(), gaps);
    assert_eq!(preview.excluded(), excluded);
    assert_eq!(preview.excluded_entries(), count);
}

#[then("the partial archive preview requires explicit acceptance")]
fn partial_confirmation(s: &mut Scenario) {
    assert_eq!(
        s.archive.preview().statement(false),
        Err(
            airc_proto::Error::Invalid("partial archive boundary requires explicit acceptance")
                .into()
        )
    );
}

fn archive_history(s: &mut Scenario, step: &cucumber::gherkin::Step) -> MigrationHistory {
    let c = s.channel();
    let heads = rows(step, ["Author", "Entry"])
        .map(|[author, label]| {
            let (peer, key) = &c.participants[author];
            let id = &c.messages[label];
            let registry = c.world.registry.clone();
            let head = common::head_of(c.world.node(peer), &c.id, id, &registry);
            assert_eq!(&head.author, key);
            head
        })
        .collect();
    MigrationHistory::new(c.id.clone(), heads, &c.world.registry).unwrap()
}

#[then("the archive preview has these heads:")]
fn archive_heads(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let expected = archive_history(s, step);
    assert_eq!(s.archive.preview().boundary().history(), &expected);
}

#[when("an archive statement commits to these heads:")]
fn candidate_heads(s: &mut Scenario, #[step] step: &cucumber::gherkin::Step) {
    let boundary = archive_history(s, step);
    let statement = LifecycleStatement::archive(&boundary, &s.channel().world.registry).unwrap();
    s.archive.statement = Some((statement, boundary.into()));
}

#[when(regex = r"^the caller accepts the (partial|complete) archive preview$")]
fn accept_preview(s: &mut Scenario, acceptance: String) {
    let preview = s.archive.preview();
    s.archive.statement = Some((
        preview.statement(acceptance == "partial").unwrap().clone(),
        preview.boundary().clone(),
    ));
}

#[when(regex = r"^(\w+) checks the archive statement against (its original|the latest) boundary$")]
fn verify_archive(s: &mut Scenario, actor: String, kind: String) {
    let (statement, original) = s.archive.statement.as_ref().unwrap();
    let boundary = if kind == "its original" {
        original
    } else {
        s.archive.preview().boundary()
    };
    let c = s.channel.as_mut().unwrap();
    s.archive.verification = Some(
        c.world
            .node(&c.participants[&actor].0)
            .verify_archive_boundary(statement, boundary),
    );
}

#[then(
    regex = r"^the archive check (accepts the exact boundary|needs more history|refuses a different commitment|refuses a different branch|refuses a cut with a dependency outside it)$"
)]
fn archive_checked(s: &mut Scenario, result: String) {
    let expected = match result.as_str() {
        "accepts the exact boundary" => Ok(()),
        "needs more history" => Err(Error::NotSynced),
        "refuses a different commitment" => {
            Err(airc_proto::Error::Invalid("archive boundary does not match the statement").into())
        }
        "refuses a different branch" | "refuses a cut with a dependency outside it" => Err(
            airc_proto::Error::Invalid("archive boundary does not match the held history").into(),
        ),
        _ => unreachable!("archive check constrained by the step"),
    };
    assert_eq!(s.archive.verification.take().unwrap(), expected);
}

#[then(regex = r"^archive preview (needs the genesis|requires a group)$")]
fn no_archive_preview(s: &mut Scenario, reason: String) {
    let expected = if reason == "requires a group" {
        Error::from(airc_proto::Error::Invalid(
            "channel lifecycle decisions require a group",
        ))
    } else {
        Error::NotSynced
    };
    assert_eq!(s.archive.preview.take().unwrap().unwrap_err(), expected);
}

#[then(regex = r"^(\w+)'s lifecycle status of the direct channel requires a group$")]
fn direct_lifecycle_status(s: &mut Scenario, actor: String) {
    let direct = s.direct.clone().unwrap();
    let c = s.channel();
    let node = c.world.node(&c.participants[&actor].0);
    assert_eq!(
        node.lifecycle_status(&direct).map(drop),
        Err(airc_proto::Error::Invalid("channel lifecycle decisions require a group").into())
    );
}

#[when(
    regex = r#"^(\w+) receives a different signed entry at the position of "([^"]+)" from (\w+)$"#
)]
fn diverging_entry(s: &mut Scenario, recipient: String, message: String, sender: String) {
    let c = s.channel();
    let from = c.participants[&sender].0.clone();
    let to = c.participants[&recipient].0.clone();
    let entry = c
        .world
        .node(&from)
        .export(&c.id, &c.messages[&message])
        .unwrap();
    let mut envelope = Envelope::open(&entry, &c.world.registry).unwrap().envelope;
    assert_eq!(envelope.author, c.participants[&sender].1);
    envelope.timestamp_ms += 1;
    let secret = Identity::named(&c.world.registry, c.world.suite, &sender).secret;
    let other = envelope.seal(&secret, &c.world.registry).unwrap();
    c.world.inject(&from, &to, &Wire::Envelopes(vec![other]));
}

#[then(regex = r#"^the archive preview reports the missing (announcement|guide) "([^"]+)"$"#)]
fn archive_missing_dependency(s: &mut Scenario, kind: String, name: String) {
    let id = match kind.as_str() {
        "announcement" => &s.subchannels[&name],
        "guide" => &s.guides[&name].0,
        _ => unreachable!("known kinds of dependencies"),
    };
    assert_eq!(
        s.archive.preview().missing_dependencies(),
        std::slice::from_ref(id)
    );
}
