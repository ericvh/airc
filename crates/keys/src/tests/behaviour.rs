//! Real key files and a private in-memory credential store for each scenario.
use super::*;
use airc_crypto::suites::PostQuantum;
use cucumber::{World, given, then, when};

#[derive(World)]
#[world(init = Self::new)]
struct Storage {
    _temp: tempfile::TempDir,
    paths: Paths,
    store: Entries,
    publish: PublishCredential,
    original: Zeroizing<Vec<u8>>,
    before: Option<Keys>,
    prior_peer: Option<PublicKey>,
    prior_credential: Option<CredentialRef>,
    opened: Option<Keys>,
    phrase: SecretString,
    sealed: bool,
    version: u32,
    removed: Vec<PathBuf>,
    failure: Option<Error>,
}

impl std::fmt::Debug for Storage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Storage")
            .field("version", &self.version)
            .field("sealed", &self.sealed)
            .field("error", &self.failure.as_ref().map(std::mem::discriminant))
            .finish()
    }
}

impl Storage {
    fn new() -> Self {
        let (_temp, paths) = scratch("scenario");
        Self {
            _temp,
            paths,
            store: Entries::default(),
            publish: publish_credential,
            original: Zeroizing::default(),
            before: None,
            prior_peer: None,
            prior_credential: None,
            opened: None,
            phrase: "fixture seal 42".into(),
            sealed: false,
            version: KEY_FILE_VERSION,
            removed: vec![],
            failure: None,
        }
    }
    fn password(&self) -> Option<&SecretString> {
        self.sealed.then_some(&self.phrase)
    }
    fn backup(&self) -> PathBuf {
        self.paths.dir.join(format!("keys.json.v{}", self.version))
    }
    fn bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(fs::read(self.paths.keys()).unwrap())
    }
    fn file(&self) -> KeyFile {
        Keys::read_file(&self.paths).unwrap()
    }
    fn load(&self) -> Result<Keys, Error> {
        Keys::load_with(&self.paths, self.password(), &self.store, self.publish)
    }
    fn check_identity(&self, keys: &Keys) {
        if let Some(before) = &self.before {
            assert!(keys.identity.expose() == before.identity.expose());
            assert!(keys.kem.expose() == before.kem.expose());
            assert!(keys.endpoint == before.endpoint);
        } else {
            assert!(keys.identity.expose() == [0x11; 32]);
            assert!(keys.kem.expose() == [0x22; 32]);
            assert!(keys.endpoint == [0x33; 32]);
        }
        let public = Keys::public(&self.paths).unwrap();
        let registry = Registry::default();
        let suite = registry.get(keys.identity.suite).unwrap();
        assert_eq!(suite.sig_public(&keys.identity).unwrap(), public.identity);
        assert_eq!(suite.kem_public(&keys.kem).unwrap(), public.kem);
        assert_eq!(
            Some(Hybrid.sig_public(&keys.peer_auth).unwrap()),
            public.peer_auth
        );
    }
}

fn suite(name: &str) -> SuiteId {
    match name {
        "classic" => Classic::ID,
        "post-quantum" => PostQuantum::ID,
        "hybrid" => Hybrid::ID,
        _ => panic!("unknown suite"),
    }
}

#[given(regex = r"^a (classic|post-quantum|hybrid) identity in clear$")]
fn create(s: &mut Storage, name: String) {
    s.before = Some(Keys::create_with_suite(&s.paths, suite(&name), None).unwrap());
    s.original = s.bytes();
}

#[given("a legacy identity")]
fn legacy(s: &mut Storage) {
    write_legacy_keys(&s.paths);
    s.version = 1;
    s.original = s.bytes();
}

#[given(
    regex = r"^a version 2 (classic|post-quantum|hybrid) identity in (clear|sealed|credentials) storage$"
)]
fn v2(s: &mut Storage, name: String, mode: String) {
    let keys = Keys::new_identity(&s.paths, suite(&name)).unwrap();
    s.sealed = mode == "sealed";
    s.version = V2;
    s.original = Zeroizing::new(write_v2(
        &s.paths,
        &keys,
        s.password(),
        (mode == "credentials").then_some(&s.store),
    ));
    s.prior_credential = s.file().credential;
    s.before = Some(keys);
}

#[given(regex = r"^a (classic|post-quantum|hybrid) identity in credential storage$")]
fn stored(s: &mut Storage, name: String) {
    create(s, name);
    Keys::move_to_credentials(&s.paths, None, &s.store).unwrap();
    s.original = s.bytes();
}

#[given("directory sync is unavailable")]
fn unavailable(s: &mut Storage) {
    s.publish = |paths, file, original| {
        write_key_file(&paths.keys(), file, original)?;
        Ok(false)
    };
}

#[given("directory sync is unsuccessful")]
fn fail_sync(s: &mut Storage) {
    s.publish = |paths, file, original| {
        write_key_file(&paths.keys(), file, original)?;
        Err(io_at(&paths.keys())(std::io::ErrorKind::StorageFull.into()))
    };
}

#[when("I restore the previous key file")]
fn restore(s: &mut Storage) {
    airc_state::replace(&s.paths.keys(), &s.original).unwrap();
    s.opened = None;
    s.publish = publish_credential;
}

#[then("the operation returns the same identity")]
fn completed(s: &mut Storage) {
    assert!(s.failure.is_none());
    s.check_identity(s.opened.as_ref().expect("returned keys"));
}

#[then("the operation reports the I/O error")]
fn sync_error(s: &mut Storage) {
    assert!(matches!(&s.failure, Some(Error::Io { path, source })
        if *path == s.paths.keys() && source.kind() == std::io::ErrorKind::StorageFull));
}

#[then("the new file opens the same identity with a new peer authentication key")]
fn replacement(s: &mut Storage) {
    let file = s.file();
    assert_eq!(file.version, KEY_FILE_VERSION);
    let old = s.prior_credential.as_ref().expect("previous credential");
    let current = file.credential.expect("replacement credential");
    assert!(current.id() != old.id());
    let keys = s.load().expect("open the replacement file");
    s.check_identity(&keys);
    if s.version == KEY_FILE_VERSION {
        assert_ne!(
            Hybrid.sig_public(&keys.peer_auth).unwrap(),
            *s.prior_peer.as_ref().unwrap()
        );
    }
    if let Some(opened) = &s.opened {
        assert!(keys.peer_auth.expose() == opened.peer_auth.expose());
    }
}

#[given("the credential store refuses writes")]
fn refuse(s: &mut Storage) {
    s.store.refuse = true;
}

#[when("the credential store accepts writes")]
fn accept(s: &mut Storage) {
    s.store.refuse = false;
}

#[when("I move the keys to the credential store")]
fn move_keys(s: &mut Storage) {
    match Keys::move_to_credentials(&s.paths, s.password(), &s.store) {
        Ok(removed) => {
            s.removed = removed;
            s.sealed = false;
            s.failure = None;
        }
        Err(e) => s.failure = Some(e),
    }
}

#[when("I delete the referenced credential")]
fn delete(s: &mut Storage) {
    s.store.delete(s.file().credential.as_ref().unwrap());
}

#[then(expr = "the store has {int} entries")]
fn count(s: &mut Storage, n: usize) {
    assert_eq!(s.store.data.borrow().len(), n);
}

#[then("the original key file is unchanged")]
fn unchanged(s: &mut Storage) {
    assert!(s.bytes() == s.original);
}

#[then(regex = r"^storage is (clear|sealed|credentials)$")]
fn mode(s: &mut Storage, expected: String) {
    assert!(s.failure.is_none());
    let file = s.file();
    let public = Keys::public(&s.paths).unwrap();
    assert_eq!(public.protected, file.sealed.is_some());
    assert_eq!(public.in_credential_store, file.credential.is_some());
    let actual = match (
        file.secrets.is_some(),
        file.sealed.is_some(),
        file.credential.is_some(),
    ) {
        (true, false, false) => "clear",
        (false, true, false) => {
            assert_eq!(file.passphrase_in_store, Some(false));
            "sealed"
        }
        (false, false, true) => "credentials",
        _ => panic!("ambiguous storage"),
    };
    assert_eq!(actual, expected);
    if actual != "clear" {
        let keys = Keys::load_from_file(&s.paths, &file, s.password(), &s.store)
            .expect("open protected keys");
        let bytes = s.bytes();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(!text.contains(&hex(keys.identity.expose())));
        assert!(!text.contains(&hex(keys.peer_auth.expose())));
    }
}

#[when("I open the keys")]
fn open(s: &mut Storage) {
    match s.load() {
        Ok(keys) => {
            s.opened = Some(keys);
            s.failure = None;
        }
        Err(e) => {
            s.opened = None;
            s.failure = Some(e);
        }
    }
}

#[then("the opened keys match the original identity and peer authentication key")]
fn restored(s: &mut Storage) {
    assert_eq!(s.version, KEY_FILE_VERSION);
    identity(s);
}

#[then("the opened keys match the original identity")]
fn identity(s: &mut Storage) {
    let opened = s.opened.as_ref().expect("opened keys");
    s.check_identity(opened);
    if s.version == KEY_FILE_VERSION {
        let original = s.before.as_ref().expect("original keys");
        assert!(opened.peer_auth.expose() == original.peer_auth.expose());
    }
}

#[then("reopening preserves all four keys and the file")]
fn reopen(s: &mut Storage) {
    s.check_identity(s.opened.as_ref().unwrap());
    let current = s.bytes();
    Keys::upgrade(&s.paths).unwrap();
    let keys = s.load().expect("reopen keys");
    s.check_identity(&keys);
    assert!(keys.peer_auth.expose() == s.opened.as_ref().unwrap().peer_auth.expose());
    assert!(current == s.bytes());
    if s.version < KEY_FILE_VERSION {
        backup(s);
    }
}

#[then("the upgrade succeeds")]
fn success(s: &mut Storage) {
    assert!(s.failure.is_none());
}

#[when("I request an upgrade")]
fn upgrade(s: &mut Storage) {
    s.failure = Keys::upgrade(&s.paths).err();
}

#[then("public inspection finds no peer authentication key")]
fn inspect(s: &mut Storage) {
    let public = Keys::public(&s.paths).unwrap();
    assert!(public.peer_auth.is_none());
    if s.version == 1 {
        assert_eq!(
            public.identity,
            Classic
                .sig_public(&SecretKey::new(Classic::ID, vec![0x11; 32]))
                .unwrap()
        );
        assert_eq!(
            public.kem,
            Classic
                .kem_public(&KemSecretKey::new(Classic::ID, vec![0x22; 32]))
                .unwrap()
        );
        assert!(!public.protected && !public.in_credential_store);
        assert!(!s.paths.dir.join("keys.lock").exists());
    }
}

#[then("the current file has a private original backup")]
fn backup(s: &mut Storage) {
    assert!(s.failure.is_none());
    assert_eq!(s.file().version, KEY_FILE_VERSION);
    assert!(fs::read(s.backup()).unwrap() == *s.original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [s.backup(), s.paths.keys()] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}

#[then("the new credential replaces the old one after directory sync")]
fn replaced(s: &mut Storage) {
    let old = s.prior_credential.as_ref().expect("previous credential");
    let current = s.file().credential.expect("replacement credential");
    let entries = s.store.data.borrow();
    assert!(current.id() != old.id());
    assert!(entries.contains_key(current.id()));
    assert_eq!(entries.contains_key(old.id()), !cfg!(unix));
    assert_eq!(entries.len(), if cfg!(unix) { 1 } else { 2 });
}

#[given("an identical private backup exists")]
fn interrupted(s: &mut Storage) {
    airc_state::replace(&s.backup(), &s.original).unwrap();
}

#[given("a different backup exists")]
fn conflict(s: &mut Storage) {
    fs::write(s.backup(), b"other").unwrap();
}

#[when("I remove the conflicting backup")]
fn remove_backup(s: &mut Storage) {
    fs::remove_file(s.backup()).unwrap();
}

#[then("the other backup is unchanged")]
fn untouched(s: &mut Storage) {
    assert!(fs::read(s.backup()).unwrap() == b"other");
}

#[then("there is no upgrade backup")]
fn absent(s: &mut Storage) {
    for version in 1..KEY_FILE_VERSION {
        assert!(!s.paths.dir.join(format!("keys.json.v{version}")).exists());
    }
}

#[then("only the clear backup was reported removed")]
fn removed(s: &mut Storage) {
    assert_eq!(s.removed, [s.backup()]);
}

#[when("I protect the keys with a new passphrase")]
fn protect(s: &mut Storage) {
    let next = SecretString::from("replacement fixture seal");
    s.removed = Keys::protect(&s.paths, s.password(), Some(&next)).unwrap();
    s.phrase = next;
    s.sealed = true;
}

#[when("I leave the keys in clear")]
fn clear(s: &mut Storage) {
    s.removed = Keys::protect(&s.paths, None, None).unwrap();
}

#[then("no backup was reported removed")]
fn kept(s: &mut Storage) {
    assert!(s.removed.is_empty());
}

#[given("the keys are sealed")]
#[when("I seal the keys")]
fn seal(s: &mut Storage) {
    s.load()
        .expect("current keys")
        .write(&s.paths, Some(&s.phrase), Some(false), (64, 1, 1), None)
        .unwrap();
    s.sealed = true;
}

#[when("I rotate the peer authentication key")]
fn rotate(s: &mut Storage) {
    s.prior_credential = s.file().credential;
    s.prior_peer = Keys::public(&s.paths).unwrap().peer_auth;
    match Keys::rotate_peer_auth_with(&s.paths, s.password(), &s.store, s.publish) {
        Ok(keys) => {
            s.opened = Some(keys);
            s.failure = None;
        }
        Err(e) => {
            s.opened = None;
            s.failure = Some(e);
        }
    }
}

#[then("the peer authentication key changed")]
fn changed(s: &mut Storage) {
    let current = Hybrid
        .sig_public(&s.opened.as_ref().unwrap().peer_auth)
        .unwrap();
    assert_ne!(&current, s.prior_peer.as_ref().unwrap());
}

#[then("rotation without a passphrase is locked")]
fn locked(s: &mut Storage) {
    assert!(matches!(
        Keys::rotate_peer_auth(&s.paths, None),
        Err(Error::Locked(_))
    ));
}

#[then("the original identity cannot be overwritten")]
fn exists(s: &mut Storage) {
    assert!(matches!(
        Keys::create(&s.paths, None),
        Err(Error::Initialized(_))
    ));
}

#[then("missing and incorrect passphrases are refused")]
fn denied(s: &mut Storage) {
    assert!(matches!(Keys::load(&s.paths, None), Err(Error::Locked(_))));
    assert!(matches!(
        Keys::load(&s.paths, Some(&"another".into())),
        Err(Error::Passphrase)
    ));
}

#[when("I replace the public identity")]
fn swap(s: &mut Storage) {
    let (_temp, other) = scratch("other");
    Keys::create(&other, None).unwrap();
    let mut file = s.file();
    file.identity = Keys::read_file(&other).unwrap().identity;
    fs::write(s.paths.keys(), serde_json::to_vec(&file).unwrap()).unwrap();
}

#[when("I set the requested memory cost above the limit")]
fn cost(s: &mut Storage) {
    let mut file = s.file();
    file.sealed.as_mut().unwrap().memory_kib = u32::MAX;
    fs::write(s.paths.keys(), serde_json::to_vec(&file).unwrap()).unwrap();
}

#[given(
    regex = r"^a key file with (null version|explicit version one|short secrets|future version)$"
)]
fn invalid(s: &mut Storage, kind: String) {
    let bytes = match kind.as_str() {
        "null version" => r#"{"version":null,"suite":1}"#,
        "explicit version one" => r#"{"version":1,"suite":1}"#,
        "short secrets" => r#"{"suite":1,"identity":"00","kem":"00","endpoint":"00"}"#,
        "future version" => r#"{"version":4,"unknown":{"secret":"future format"}}"#,
        _ => unreachable!(),
    };
    create_state_dir(&s.paths.dir).unwrap();
    fs::write(s.paths.keys(), bytes).unwrap();
    s.original = s.bytes();
}

#[when("I inspect the public keys")]
fn public(s: &mut Storage) {
    s.failure = Keys::public(&s.paths).err();
}

#[then(
    regex = r"^the failure is (malformed|future version|credential store|backup conflict|wrong passphrase)$"
)]
fn failed(s: &mut Storage, expected: String) {
    let actual = match &s.failure {
        Some(Error::Malformed(_)) => "malformed",
        Some(Error::NewerVersion {
            found: 4,
            supported: KEY_FILE_VERSION,
            ..
        }) => "future version",
        Some(Error::CredentialStore(_)) => "credential store",
        Some(Error::Io { source, .. }) if source.kind() == std::io::ErrorKind::AlreadyExists => {
            "backup conflict"
        }
        Some(Error::Passphrase) => "wrong passphrase",
        _ => "no matching failure",
    };
    assert_eq!(actual, expected);
}

#[test]
fn scenarios() {
    cucumber::Features::<Storage>::new("AIRC_KEYS_SCENARIO", FEATURES).run_blocking();
}
const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
cucumber::step_usage_test!(Storage, FEATURES);
