//! Executable examples for copying a daemon state directory.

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

const OCCUPIED: &[u8] = b"existing destination data";

struct JournalAtBackup {
    writer: Journal,
    node: Node,
    identity: PublicKey,
    channel: ChannelId,
    checkpoint: Checkpoint,
    before_backup: Vec<Stored>,
    after_backup: Vec<Stored>,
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

    fn files(&self) -> &[String] {
        &self.result.as_ref().unwrap().as_ref().unwrap().files
    }
}

#[given(regex = r"^an initialized daemon( with saved state, settings, and history archives)?$")]
fn initialized(s: &mut Scenario, files: String) {
    Keys::create(&s.source, None).unwrap();
    if files.is_empty() {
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

#[given("the source has no keys")]
fn no_keys(s: &mut Scenario) {
    assert!(!s.source.keys().exists());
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

#[then("the backup destination is absent")]
fn absent_destination(s: &mut Scenario) {
    assert!(!s.destination.exists());
}

#[when("the operator backs up the state directory")]
fn make_backup(s: &mut Scenario) {
    s.result = Some(backup(&s.source, &s.destination));
}

#[then("the backup reports and contains exactly these files in the reported order")]
fn reported_files(s: &mut Scenario, step: &Step) {
    let expected: Vec<_> = cucumber::arguments::rows(step, ["file"])
        .map(|[file]| file.as_str())
        .collect();
    let result = s.result.as_ref().unwrap().as_ref().unwrap();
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
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                directories.push(path);
            } else {
                assert!(
                    kind.is_file(),
                    "expected a regular file at {}",
                    path.display()
                );
                files.insert(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files
}

#[then("those files match their originals")]
fn matching_files(s: &mut Scenario) {
    for file in s.files() {
        let source = if file == "daemon.yaml" {
            s.source.settings()
        } else {
            s.source.dir.join(file)
        };
        // The original key bytes must match, but must not appear in a failure.
        assert!(
            fs::read(s.destination.join(file)).unwrap() == fs::read(source).unwrap(),
            "backup changed {file}"
        );
    }
}

#[then("the backup directories and files are private on Unix")]
fn private_files(s: &mut Scenario) {
    private(&s.destination, true);
    if s.files().iter().any(|file| file.starts_with("history/")) {
        private(&s.destination.join("history"), true);
    }
    for file in s.files() {
        private(&s.destination.join(file), false);
    }
}

fn private(path: &Path, directory: bool) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(
        if directory {
            metadata.is_dir()
        } else {
            metadata.is_file()
        },
        "unexpected file type at {}",
        path.display()
    );
    #[cfg(unix)]
    {
        let mode = if directory { 0o700 } else { 0o600 };
        assert_eq!(
            metadata.permissions().mode() & 0o777,
            mode,
            "{}",
            path.display()
        );
    }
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

#[then("the destination still holds only its original data")]
fn destination_unchanged(s: &mut Scenario) {
    let file = s.occupied_file.as_ref().unwrap();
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
    node.send(
        &identity,
        &channel,
        Content::text("Before backup"),
        None,
        IdemKey([2; 16]),
        2,
    )
    .unwrap();
    let before_backup = node.take_stored();
    assert!(!before_backup.is_empty());
    writer.append(&before_backup).unwrap();
    assert!(fs::metadata(wal).unwrap().len() > 0);

    // Non-empty WAL frames can already have been applied to the main file.
    // Keep the writer open and verify that omitting the WAL loses the tail.
    let without_wal = Paths::at(s.directory.path().join("without-wal"));
    fs::create_dir(&without_wal.dir).unwrap();
    fs::copy(s.source.journal(), without_wal.journal()).unwrap();
    let (_, main_file) = Journal::open(&without_wal).unwrap();
    assert_eq!(main_file.checkpoint.as_ref(), Some(&checkpoint));
    assert!(main_file.records.is_empty());
    s.journal = Some(JournalAtBackup {
        writer,
        node,
        identity,
        channel,
        checkpoint,
        before_backup,
        after_backup: Vec::new(),
    });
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
    let live = s.journal.as_mut().unwrap();
    live.node
        .send(
            &live.identity,
            &live.channel,
            Content::text("After backup"),
            None,
            IdemKey([3; 16]),
            3,
        )
        .unwrap();
    live.after_backup = live.node.take_stored();
    live.writer.append(&live.after_backup).unwrap();
}

#[then("the backed-up journal holds the checkpoint and the first message")]
fn journal_snapshot(s: &mut Scenario) {
    let expected = s.journal.as_ref().unwrap();
    assert!(
        !expected.after_backup.is_empty(),
        "the source commits a message after backup"
    );
    let (_, source) = Journal::open(&s.source).unwrap();
    let written = [&expected.before_backup[..], &expected.after_backup[..]].concat();
    assert_eq!(source.records, written);
    let (_, copy) = Journal::open(&Paths::at(s.destination.clone())).unwrap();
    assert_eq!(copy.checkpoint.as_ref(), Some(&expected.checkpoint));
    assert_eq!(copy.records, expected.before_backup);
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
        api::{self, Request},
        client, text,
    };
    use airc_daemon::state::Saved;
    use airc_proto::migration::{HistoryArchive, HistoryArchivePart, HistoryManifest};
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
    let mut write_event = |channel: &ChannelId, n| {
        node.send(
            &owner,
            channel,
            Content::text("Activity"),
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
    let registry = node.registry();
    let recipient = node.kem_key(&owner).unwrap();
    let archive = |channel: &ChannelId| {
        HistoryArchive::seal(
            channel.clone(),
            &recipient,
            &[],
            Vec::new(),
            registry,
            &mut OsEntropy,
        )
        .unwrap()
        .to_bytes()
        .unwrap()
    };
    let deleted_archive = archive(&deleted);
    let live_archive = archive(&live);
    let mut parts = HistoryArchivePart::split(&deleted, Vec::new(), 1024, registry).unwrap();
    let part = parts.pop().unwrap().to_bytes().unwrap();
    let manifest = HistoryManifest::seal(
        deleted.clone(),
        None,
        &recipient,
        &[],
        std::slice::from_ref(&part),
        registry,
        &mut OsEntropy,
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    let history = source.history_archives();
    fs::create_dir(&history).unwrap();
    fs::write(history.join("deleted.archive"), deleted_archive).unwrap();
    fs::write(history.join("deleted-manifest.archive"), manifest).unwrap();
    fs::write(history.join("deleted.part"), &part).unwrap();
    fs::write(history.join("live.archive"), &live_archive).unwrap();
    let stage = history.join(".tmpaBc123");
    fs::write(&stage, &part).unwrap();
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
    let request = |path: &Path| Request::DaemonBackup {
        to: api::BackupPath::from_path(path),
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
    drop(desktop_lock);
    let recovered = directory.path().join("recovered");
    let reply = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            match client::call(&source, &request(&recovered)).await {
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
    .unwrap();
    let reply: api::Backup = serde_json::from_value(reply).unwrap();
    assert_eq!(reply.journal_version, Some(airc_store::VERSION));
    assert!(!stage.exists());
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
    assert!(desktop.contains("version: 14"));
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
    let countdown_context = Request::MessageContext {
        include_ignored: true,
        channel: deleted_token.clone(),
        message: scoped_deleted_event,
        radius: Some(0),
    };
    match client::call(&source, &countdown_context).await.unwrap_err() {
        client::Error::Api(error) => assert_eq!(error.code, "deleted_channel"),
        error => panic!("expected the deleted group refusal, got {error}"),
    }
    let ignore = Request::IgnoreSet {
        scope: api::IgnoreScope::Identity {
            identity: text::identity(&owner),
            channel: Some(deleted_token),
        },
        active: true,
    };
    match client::call(&source, &ignore).await.unwrap_err() {
        client::Error::Api(error) => assert_eq!(error.code, "deleted_channel"),
        error => panic!("expected the deleted group refusal, got {error}"),
    }
    daemon.stop().await;
    let stopped = directory.path().join("stopped");
    assert_eq!(backup(&source, &stopped).unwrap().files, reply.files);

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

    // A managed part may survive by itself after an interrupted sweep.
    fs::write(history.join("deleted.part"), part).unwrap();
    assert!(matches!(
        backup(&source, &blocked),
        Err(BackupError::PurgePending)
    ));
    assert!(!blocked.exists());
}
