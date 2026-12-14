//! Executable examples for copying a daemon state directory.

#[path = "common/files.rs"]
mod files;

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use airc_crypto::{OsEntropy, PublicKey, Registry};
use airc_daemon::state::{Journal, Keys, Paths};
use airc_daemon::{Backup, BackupError, backup};
use airc_net::PeerId;
use airc_node::{Checkpoint, Node, Stored};
use airc_proto::{ChannelId, Content, IdemKey, TransportKind};
use cucumber::{World, gherkin::Step, given, then, when};
use files::private;

const OCCUPIED: &[u8] = b"existing destination data";

struct JournalAtBackup {
    writer: Journal,
    node: Node,
    identity: PublicKey,
    channel: ChannelId,
    checkpoint: Checkpoint,
    messages: Vec<Vec<Stored>>,
}

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    source: Paths,
    destination: PathBuf,
    occupied_file: Option<PathBuf>,
    journal: Option<JournalAtBackup>,
    result: Option<Result<Backup, BackupError>>,
    directory: tempfile::TempDir,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scenario")
            .field("source", &self.source.dir)
            .field("destination", &self.destination)
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        Self {
            source: Paths::at(directory.path().join("state")),
            destination: directory.path().join("backup"),
            occupied_file: None,
            journal: None,
            result: None,
            directory,
        }
    }
}

#[given(
    regex = r"^the source has (no keys|keys|keys, saved state, settings, and history archives)$"
)]
fn initialized(s: &mut Scenario, files: String) {
    assert!(!s.source.keys().exists());
    if files == "no keys" {
        return;
    }
    Keys::create(&s.source, None).unwrap();
    if files == "keys" {
        return;
    }
    fs::write(s.source.saved(), br#"{"version":5}"#).unwrap();
    fs::write(s.source.settings(), b"version: 2\n").unwrap();
    let history = s.source.history_archives();
    fs::create_dir(&history).unwrap();
    fs::write(history.join("ab.archive"), b"sealed").unwrap();
    fs::write(history.join("cd.part"), b"part").unwrap();
    fs::write(history.join("ignored.tmp"), b"temporary").unwrap();
    fs::write(s.source.dir.join("state.json.v4"), b"original").unwrap();
}

#[given(
    regex = r"^the backup destination is (an absent path|an empty directory|a file|a non-empty directory)$"
)]
fn destination(s: &mut Scenario, kind: String) {
    let file = match kind.as_str() {
        "an absent path" => {
            assert!(!s.destination.exists());
            return;
        }
        "a file" => s.destination.clone(),
        directory => {
            fs::create_dir(&s.destination).unwrap();
            if directory == "an empty directory" {
                #[cfg(unix)]
                fs::set_permissions(&s.destination, fs::Permissions::from_mode(0o755)).unwrap();
                return;
            }
            s.destination.join("existing")
        }
    };
    fs::write(&file, OCCUPIED).unwrap();
    s.occupied_file = Some(file);
}

#[when("the operator backs up the state directory")]
fn make_backup(s: &mut Scenario) {
    s.result = Some(backup(&s.source, &s.destination));
}

#[then(
    "the backup lists these files in order and contains only these files with private Unix permissions"
)]
fn reported_files(s: &mut Scenario, step: &Step) {
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
    let mut expected = Vec::new();
    for [file, contents] in cucumber::arguments::rows(step, ["file", "contents"]) {
        expected.push(file.as_str());
        let copy = s.destination.join(file);
        match contents.as_str() {
            "original bytes" => {
                let source = if file == "daemon.yaml" {
                    s.source.settings()
                } else {
                    s.source.dir.join(file)
                };
                // Keep key bytes out of failure output.
                assert!(
                    fs::read(copy).unwrap() == fs::read(source).unwrap(),
                    "backup changed {file}"
                );
            }
            "journal snapshot" => assert_eq!(file, "journal.db"),
            _ => panic!("unknown contents for {file}: {contents}"),
        }
    }
    assert_eq!(result.dir, s.destination);
    assert_eq!(result.files, expected);
    assert_eq!(
        files_under(&s.destination),
        expected.into_iter().map(PathBuf::from).collect()
    );
}

fn files_under(root: &Path) -> BTreeSet<PathBuf> {
    let mut directories = vec![root.to_owned()];
    let mut files = BTreeSet::new();
    while let Some(dir) = directories.pop() {
        private(&dir, true);
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                directories.push(path);
            } else {
                private(&path, false);
                files.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files
}

#[then(
    regex = r"^the backup is refused because (the destination is invalid|the source is not initialized)$"
)]
fn refused(s: &mut Scenario, reason: String) {
    let error = s.result.take().unwrap().unwrap_err();
    if reason == "the destination is invalid" {
        assert!(
            matches!(&error, BackupError::Destination(path) if path == &s.destination),
            "{error}"
        );
        assert_eq!(error.code(), "invalid_argument");
    } else {
        assert_eq!(error.code(), "not_initialized", "{error}");
    }
}

#[then("the backup destination stays unchanged")]
fn destination_unchanged(s: &mut Scenario) {
    let Some(file) = &s.occupied_file else {
        assert!(!s.destination.exists());
        return;
    };
    assert_eq!(fs::read(file).unwrap(), OCCUPIED);
    if file != &s.destination {
        assert_eq!(fs::read_dir(&s.destination).unwrap().count(), 1);
    }
}

#[given("the source journal holds a checkpoint and a committed message in its write-ahead log")]
fn live_journal(s: &mut Scenario) {
    let keys = Keys::load(&s.source, None).unwrap();
    let (mut writer, _) = Journal::open(&s.source).unwrap();
    let mut node = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    let identity = node.add_identity(keys.identity, keys.kem, &[], 1).unwrap();
    let channel = node
        .create_channel(&identity, "Backup", &[], IdemKey([1; 16]), 1)
        .unwrap();
    writer.append(&node.take_stored()).unwrap();
    writer.checkpoint(&mut node).unwrap();
    writer.compact().unwrap();
    let wal = s.source.dir.join("journal.db-wal");
    assert_eq!(fs::metadata(&wal).unwrap().len(), 0);
    let (_, before) = Journal::open(&s.source).unwrap();
    assert!(before.records.is_empty());
    let checkpoint = before.checkpoint.unwrap();
    let mut live = JournalAtBackup {
        writer,
        node,
        identity,
        channel,
        checkpoint,
        messages: Vec::new(),
    };
    live.commit("Before backup", 2);
    assert!(fs::metadata(wal).unwrap().len() > 0);

    // Non-empty WAL frames can already have been applied to the main file.
    // Keep the writer open and verify that omitting the WAL loses the tail.
    let without_wal = Paths::at(s.directory.path().join("without-wal"));
    fs::create_dir(&without_wal.dir).unwrap();
    fs::copy(s.source.journal(), without_wal.journal()).unwrap();
    let (_, main_file) = Journal::open(&without_wal).unwrap();
    assert_eq!(main_file.checkpoint.as_ref(), Some(&live.checkpoint));
    assert!(main_file.records.is_empty());
    s.journal = Some(live);
}

impl JournalAtBackup {
    fn commit(&mut self, text: &str, sequence: u8) {
        self.node
            .send(
                &self.identity,
                &self.channel,
                Content::text(text),
                None,
                IdemKey([sequence; 16]),
                sequence.into(),
            )
            .unwrap();
        let records = self.node.take_stored();
        assert!(!records.is_empty(), "no records for {text}");
        self.writer.append(&records).unwrap();
        self.messages.push(records);
    }
}

#[then(regex = r"^the backup reports (no journal version|the version of the copied journal)$")]
fn journal_version(s: &mut Scenario, expected: String) {
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
    let copied = expected == "the version of the copied journal";
    assert_eq!(
        result.journal_version,
        copied.then_some(airc_store::VERSION)
    );
    if !copied {
        return;
    }
    assert_eq!(
        airc_store::inspect(&s.destination.join("journal.db")).unwrap(),
        result.journal_version
    );
}

#[when("the source journal commits another message")]
fn later_message(s: &mut Scenario) {
    s.journal.as_mut().unwrap().commit("After backup", 3);
}

#[then("the backed-up journal holds the checkpoint and the first message")]
fn journal_snapshot(s: &mut Scenario) {
    let expected = s.journal.as_ref().unwrap();
    assert_eq!(expected.messages.len(), 2);
    let (_, source) = Journal::open(&s.source).unwrap();
    assert_eq!(source.records, expected.messages.concat());
    let (_, copy) = Journal::open(&Paths::at(s.destination.clone())).unwrap();
    assert_eq!(copy.checkpoint.as_ref(), Some(&expected.checkpoint));
    assert_eq!(copy.records, expected.messages[0]);
}

#[test]
fn scenarios() {
    cucumber::Features::<Scenario>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/backup");
cucumber::step_usage_test!(Scenario, FEATURES);

mod common;

fn ended_quorum_activity(node: &mut Node, owner: &PublicKey, channel: &ChannelId) -> String {
    use airc_node::{ActivityPreview, QuorumLeaseRequest};
    use airc_proto::{
        Consistency, Electorate, QuorumDeclaration, QuorumKind, QuorumRequest, Role, Threshold,
    };
    use airc_runtime::fixtures::retry_key;

    let contract = node
        .declare_quorum(
            owner,
            channel,
            QuorumDeclaration {
                name: "slot".into(),
                electorate: Electorate::Role(Role::Writer),
                threshold: Threshold::Majority,
                consistency: Consistency::Strict,
                kind: QuorumKind::Leases {
                    slots: 1,
                    lease_ms: 5000,
                    margin_ms: 50,
                },
            },
            retry_key(7),
            3,
        )
        .unwrap();
    let request = |node: &mut Node, request, retry, now| {
        node.request_quorum_lease(
            owner,
            channel,
            QuorumLeaseRequest {
                contract: &contract,
                request,
                auto_renew: false,
            },
            retry_key(retry),
            now,
        )
        .unwrap();
    };
    request(node, QuorumRequest::Acquire("build".into()), 8, 3);
    for now in 3..10 {
        node.tick(now);
    }
    let grant = node
        .quorums(owner, channel)
        .unwrap()
        .remove(0)
        .leases
        .into_keys()
        .next()
        .unwrap();
    request(node, QuorumRequest::Release(grant), 9, 10);
    for now in 10..17 {
        node.tick(now);
    }
    let end = node
        .activity_entries_in(owner, Some(channel), 17)
        .unwrap()
        .into_iter()
        .find(|event| matches!(event.preview, ActivityPreview::QuorumLeaseEnded))
        .expect("the certified release produces activity");
    assert!(node.channel_holding(&end.order.event).is_none());
    airc_api::text::message(&end.order.event)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn running_and_stopped_snapshots_gate_deleted_history() {
    use airc_api::{
        api::{self, Request, op},
        client, text,
    };
    use airc_daemon::state::Saved;
    use airc_proto::limits::MIN_HISTORY_ARCHIVE_PART_BYTES;
    use airc_runtime::{LifecycleReceiptOutcome, fixtures};

    let directory = common::directory("airc-deletion-backup-");
    let source = Paths::at(directory.path().join("state"));
    let keys = Keys::create(&source, None).unwrap();
    let mut node = Node::new(
        Registry::default(),
        PeerId(Vec::new()),
        TransportKind::InMemory,
        Box::new(OsEntropy),
    );
    let owner = node
        .add_identity(keys.identity.clone(), keys.kem, &[], 1)
        .unwrap();
    let deleted = node
        .create_channel(&owner, "Deleted", &[], fixtures::retry_key(1), 1)
        .unwrap();
    let live = node
        .create_channel(&owner, "Live", &[], fixtures::retry_key(2), 1)
        .unwrap();
    let proof = fixtures::deletion_proof(&node, &deleted, &keys.identity);
    // Force the message into a separate part from the channel creation.
    let mut write_event = |channel: &ChannelId, n| {
        node.send(
            &owner,
            channel,
            Content::text("A".repeat(MIN_HISTORY_ARCHIVE_PART_BYTES)),
            None,
            fixtures::retry_key(n),
            2,
        )
        .map(|id| text::message(&id))
        .unwrap()
    };
    let legacy_deleted_event = write_event(&deleted, 3);
    let legacy_live_event = write_event(&live, 4);
    let scoped_deleted_event = write_event(&deleted, 5);
    let scoped_live_event = write_event(&live, 6);
    let live_lease_end = ended_quorum_activity(&mut node, &owner, &live);
    let recipient = node.kem_key(&owner).unwrap();
    let mut export = |channel: &ChannelId, size| {
        node.history_export_in(&owner, channel, &recipient, size)
            .unwrap()
    };
    let deleted_archive = export(&deleted, None).archive;
    let live_archive = export(&live, None).archive;
    let deleted_import = export(&deleted, Some(MIN_HISTORY_ARCHIVE_PART_BYTES));
    let live_import = export(&live, Some(MIN_HISTORY_ARCHIVE_PART_BYTES));
    let part = &deleted_import.parts[0];
    let history = source.history_archives();
    fs::create_dir(&history).unwrap();
    fs::write(history.join("deleted.archive"), deleted_archive).unwrap();
    fs::write(
        history.join("deleted-manifest.archive"),
        deleted_import.archive,
    )
    .unwrap();
    fs::write(history.join("deleted.part"), part).unwrap();
    fs::write(history.join("live.archive"), &live_archive).unwrap();
    let stage = history.join(".tmpaBc123");
    fs::write(&stage, part).unwrap();
    let saved_stage = source.dir.join(".airc-daemon-aBc123");
    let desktop_stage = source.dir.join(".airc-desktop-abC987");
    let legacy = source.dir.join(".tmpaBc123");
    for file in [&saved_stage, &desktop_stage] {
        fs::write(file, b"interrupted write").unwrap();
    }
    let unreadable = history.join("needs-repair.archive");
    fs::write(&unreadable, b"damaged import").unwrap();

    let deleted_token = text::channel(&deleted);
    let live_token = text::channel(&live);
    let mut saved = Saved {
        channels: vec![deleted_token.clone(), live_token.clone()],
        ..Saved::default()
    };
    saved
        .cursors
        .extend([(deleted_token.clone(), 2), (live_token.clone(), 1)]);
    let original_gui = serde_json::to_vec(&serde_json::json!({
        "version": 13,
        "countdowns": [
            {"at_ms": 60000, "channel": deleted_token, "text": "retired countdown"},
            {"at_ms": 60001, "channel": live_token, "text": "live countdown"},
            {"at_ms": 60002, "text": "personal countdown"}
        ],
        "muted": [{"channel": deleted_token}, {"channel": live_token}],
        "mute_imports": [
            {
                "target": {"location": {"kind": "local", "directory": source.dir}, "identity": "local"},
                "handled": [{"channel": deleted_token}, {"channel": live_token}]
            },
            {
                "target": {"location": {"kind": "ssh", "host": "peer", "socket": "daemon.sock"}, "identity": "remote"},
                "handled": [{"channel": deleted_token}]
            }
        ],
        "remote_countdowns": {
            "remote": [{"at_ms": 60003, "channel": deleted_token, "text": "remote countdown"}]
        }
    })).unwrap();
    fs::write(source.gui_settings(), &original_gui).unwrap();
    // A generic name outside history/ can belong to another writer even
    // when its contents match the desktop settings exactly.
    fs::write(&legacy, &original_gui).unwrap();

    let actor = text::identity(&owner);
    saved.activity_reads.insert(
        actor.clone(),
        BTreeSet::from([
            legacy_deleted_event.clone(),
            legacy_live_event.clone(),
            live_lease_end.clone(),
        ]),
    );
    saved.activity_reads_in.insert(
        actor.clone(),
        [
            (
                deleted_token.clone(),
                BTreeSet::from([scoped_deleted_event.clone()]),
            ),
            (
                live_token.clone(),
                BTreeSet::from([scoped_live_event.clone()]),
            ),
        ]
        .into(),
    );
    saved.store(&source).unwrap();

    let (mut journal, _) = Journal::open(&source).unwrap();
    assert_eq!(
        journal
            .record_lifecycle_receipt(&mut node, &deleted, &proof)
            .unwrap(),
        LifecycleReceiptOutcome::Authorized
    );
    drop(journal);
    let blocked = directory.path().join("blocked");
    let error = backup(&source, &blocked).unwrap_err().api();
    assert_eq!(error.code, "history_purge_pending");
    assert!(error.retryable);
    assert!(!blocked.exists());

    let desktop_lock = airc_state::upgrade::lock(&source.dir.join("gui.yaml.lock")).unwrap();
    let daemon = common::Daemon::start(&source).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        client::call(&source, &Request::Status),
    )
    .await
    .expect("the desktop writer does not block the daemon")
    .unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::Running)
    ));
    let request = |path: &Path| {
        Request::DaemonBackup(op::DaemonBackup {
            to: api::BackupPath::from_path(path),
        })
    };
    match client::call(&source, &request(&blocked)).await.unwrap_err() {
        client::Error::Api(error) => {
            assert_eq!(error.code, "history_purge_pending");
            assert!(error.retryable);
        }
        error => panic!("expected the purge refusal, got {error}"),
    }
    assert!(!blocked.exists());
    fs::remove_file(unreadable).unwrap();
    assert!(
        desktop_stage.exists(),
        "desktop writer still holds its lock"
    );
    drop(desktop_lock);
    let recovered = directory.path().join("recovered");
    let admitted = |recovered: PathBuf| {
        let source = &source;
        async move {
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                loop {
                    match client::call(source, &request(&recovered)).await {
                        Ok(response) => break response,
                        Err(client::Error::Api(error)) if error.code == "history_purge_pending" => {
                            assert!(!recovered.exists());
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        }
                        Err(error) => panic!("unexpected backup error: {error}"),
                    }
                }
            })
            .await
            .unwrap()
        }
    };
    let reply = admitted(recovered.clone()).await;
    let reply: api::Backup = serde_json::from_value(reply).unwrap();
    assert_eq!(reply.journal_version, Some(airc_store::VERSION));
    assert!(!stage.exists());
    assert!(!saved_stage.exists());
    assert!(!desktop_stage.exists());
    assert_eq!(fs::read(&legacy).unwrap(), original_gui);
    assert_eq!(
        airc_state::files::temporary_files(&source.dir).unwrap(),
        [".tmpaBc123"]
    );
    assert!(!recovered.join(".tmpaBc123").exists());
    assert!(!history.join("deleted.archive").exists());
    assert!(!history.join("deleted-manifest.archive").exists());
    assert!(!history.join("deleted.part").exists());
    assert_eq!(
        reply
            .files
            .iter()
            .filter(|file| file.starts_with("history/"))
            .collect::<Vec<_>>(),
        ["history/live.archive"]
    );

    let restored = Paths::at(recovered);
    assert_eq!(
        fs::read(restored.history_archives().join("live.archive")).unwrap(),
        live_archive
    );
    let desktop = fs::read_to_string(restored.gui_settings()).unwrap();
    assert!(desktop.contains(&format!(
        "version: {}",
        airc_state::settings::desktop::VERSION
    )));
    assert!(desktop.contains("deleted_local_channels:"));
    assert!(!desktop.contains("retired countdown"));
    for text in ["live countdown", "personal countdown", "remote countdown"] {
        assert!(desktop.contains(text), "{text}");
    }
    assert_eq!(desktop, fs::read_to_string(source.gui_settings()).unwrap());
    let settings: airc_state::settings::Mapping = airc_state::settings::inspect(
        &restored.gui_settings(),
        airc_state::settings::desktop::VERSION,
        airc_state::settings::desktop::UPGRADES,
    )
    .unwrap();
    assert_eq!(settings["muted"].as_sequence().unwrap().len(), 1);
    assert_eq!(
        settings["muted"][0]["channel"].as_str(),
        Some(live_token.as_str())
    );
    assert_eq!(
        settings["mute_imports"][0]["handled"]
            .as_sequence()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        settings["mute_imports"][0]["handled"][0]["channel"].as_str(),
        Some(live_token.as_str())
    );
    assert_eq!(
        settings["mute_imports"][1]["handled"][0]["channel"].as_str(),
        Some(deleted_token.as_str())
    );
    assert_eq!(
        fs::read(source.dir.join("gui.yaml.v13")).unwrap(),
        original_gui
    );
    assert!(!restored.dir.join("gui.yaml.v13").exists());
    let restored_saved = Saved::load(&restored).unwrap();
    assert_eq!(restored_saved.channels.as_slice(), [live_token.as_str()]);
    assert_eq!(restored_saved.cursors.get(&live_token), Some(&1));
    assert!(!restored_saved.cursors.contains_key(&deleted_token));
    assert!(restored_saved.activity_reads.is_empty());
    let live_activity = BTreeSet::from([legacy_live_event, scoped_live_event, live_lease_end]);
    assert_eq!(
        restored_saved.activity_reads_in[&actor],
        [(live_token, live_activity)].into(),
    );
    let serialized = fs::read_to_string(restored.saved()).unwrap();
    assert!(!serialized.contains(&legacy_deleted_event));
    assert!(!serialized.contains(&scoped_deleted_event));
    assert_eq!(
        Journal::inspect_history_purge(&restored).unwrap(),
        (BTreeSet::from([deleted]), false),
    );
    let countdown_context = Request::MessageContext(op::MessageContext {
        include_ignored: true,
        channel: deleted_token.clone(),
        message: scoped_deleted_event,
        radius: Some(0),
    });
    match client::call(&source, &countdown_context).await.unwrap_err() {
        client::Error::Api(error) => assert_eq!(error.code, "deleted_channel"),
        error => panic!("expected the deleted group refusal, got {error}"),
    }
    let ignore = Request::IgnoreSet(op::IgnoreSet {
        scope: api::IgnoreScope::Identity {
            identity: text::identity(&owner),
            channel: Some(deleted_token),
        },
        active: true,
    });
    match client::call(&source, &ignore).await.unwrap_err() {
        client::Error::Api(error) => assert_eq!(error.code, "deleted_channel"),
        error => panic!("expected the deleted group refusal, got {error}"),
    }
    // A stage restored after a successful sweep must restart reclamation.
    fs::write(&saved_stage, b"restored stage").unwrap();
    assert!(matches!(
        client::call(&source, &request(&blocked)).await,
        Err(client::Error::Api(error)) if error.code == "history_purge_pending"
    ));
    assert!(!blocked.exists());
    admitted(directory.path().join("retried")).await;
    assert!(!saved_stage.exists());
    daemon.stop().await;
    let stopped = directory.path().join("stopped");
    assert_eq!(backup(&source, &stopped).unwrap().files, reply.files);
    assert!(!stopped.join(".tmpaBc123").exists());
    assert_eq!(fs::read(&legacy).unwrap(), original_gui);

    // An unscoped legacy marker cannot be attributed offline.
    let mut needs_upgrade = Saved::load(&source).unwrap();
    needs_upgrade.activity_reads = [(actor, BTreeSet::from([legacy_deleted_event]))].into();
    needs_upgrade.store(&source).unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::PurgePending)
    ));
    assert!(!blocked.exists());
    restored_saved.store(&source).unwrap();

    // A stopped backup checks the exact desktop settings it would write.
    fs::write(source.gui_settings(), original_gui).unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::PurgePending)
    ));
    assert!(!blocked.exists());
    fs::write(source.gui_settings(), desktop).unwrap();

    for file in [&saved_stage, &desktop_stage] {
        fs::write(file, b"interrupted write").unwrap();
        assert!(matches!(
            backup(&source, &blocked),
            Err(BackupError::PurgePending)
        ));
        assert!(!blocked.exists());
        fs::remove_file(file).unwrap();
    }

    // With only live imports left, a truncated part still prevents a
    // stopped snapshot until its source can be identified.
    let live_path = history.join("a.part");
    let live_part = &live_import.parts[1];
    let prefix = &live_part[..live_part.len() / 2];
    fs::write(&live_path, prefix).unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::State(airc_state::Error::Malformed(path))) if path == live_path
    ));
    assert!(!blocked.try_exists().unwrap());
    assert_eq!(fs::read(&live_path).unwrap(), prefix);

    airc_state::replace(&live_path, live_part).unwrap();
    backup(&source, &blocked).unwrap();
    let repaired = Paths::at(blocked);
    assert_eq!(
        fs::read(repaired.history_archives().join("a.part")).unwrap(),
        *live_part
    );

    // Model an interrupted sweep with only later parts left on disk.
    // The live part sorts first so admission must look past it.
    let blocked = directory.path().join("blocked-parts");
    fs::write(history.join("b.part"), &deleted_import.parts[1]).unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::PurgePending)
    ));
    assert!(!blocked.exists());

    // The damaged part sorts before both intact parts. A failed sweep
    // must still remove the identifiable deleted part before repair.
    let damaged = history.join("0.part");
    let truncated = &part[..part.len() / 2];
    fs::write(&damaged, truncated).unwrap();
    let restarted = common::Daemon::start(&source).await;
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        while history.join("b.part").try_exists().unwrap() {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the sweep skipped the deleted part after a damaged part");
    assert_eq!(fs::read(&damaged).unwrap(), truncated);
    assert_eq!(
        fs::read(history.join("a.part")).unwrap(),
        live_import.parts[1]
    );
    assert!(matches!(
        client::call(&source, &request(&blocked)).await,
        Err(client::Error::Api(error)) if error.code == "history_purge_pending" && error.retryable
    ));
    assert!(!blocked.try_exists().unwrap());

    // Repair reveals the deleted source to the next sweep.
    airc_state::replace(&damaged, part).unwrap();
    let resumed = directory.path().join("resumed");
    admitted(resumed.clone()).await;
    restarted.stop().await;
    backup(&source, &blocked).unwrap();
    for dir in [source, Paths::at(resumed), Paths::at(blocked)] {
        let history = dir.history_archives();
        assert!(!history.join("0.part").try_exists().unwrap());
        assert!(!history.join("b.part").try_exists().unwrap());
        assert_eq!(
            fs::read(history.join("a.part")).unwrap(),
            live_import.parts[1]
        );
    }
}
