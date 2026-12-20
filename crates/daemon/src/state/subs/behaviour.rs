//! The live helper keys and the encrypted file seen by a reopened store.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

use airc_crypto::SeededEntropy;
use cucumber::{World, arguments::names, given, then, when};

use super::{Error, KemSecretKey, NewSub, Paths, Registry, SecretKey, SubStore, fs};
use crate::state::{Keys, scratch};

struct Helper {
    identity: String,
    signing: SecretKey,
    encapsulation: KemSecretKey,
}

#[derive(World)]
#[world(init = Self::new)]
struct Removal {
    paths: Paths,
    main: SecretKey,
    live: SubStore,
    helpers: BTreeMap<String, Helper>,
    original: Option<Vec<u8>>,
    operation: Option<Result<(), Error>>,
    _directory: tempfile::TempDir,
}

impl fmt::Debug for Removal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Removal")
            .field("file", &self.paths.subs())
            .field("helpers", &self.helpers.keys())
            .finish_non_exhaustive()
    }
}

impl Removal {
    fn new() -> Self {
        let (directory, paths) = scratch("helper-removal");
        let main = Keys::create(&paths, None).unwrap().identity;
        let live = SubStore::open(&paths, &main).unwrap();
        Self {
            paths,
            main,
            live,
            helpers: BTreeMap::new(),
            original: None,
            operation: None,
            _directory: directory,
        }
    }

    fn previous_file(&self) -> PathBuf {
        self.paths.dir.join("previous-subs.json")
    }
}

#[given(regex = r"^the key store holds the keys for (.+)$")]
fn held(s: &mut Removal, helpers: String) {
    let registry = Registry::default();
    let suite = registry.get(s.main.suite).unwrap();
    let mut entropy = SeededEntropy::new(b"stored helper keys");
    for name in names(&helpers) {
        let (signing, public) = suite.sig_keygen(&mut entropy).unwrap();
        let (encapsulation, _) = suite.kem_keygen(&mut entropy).unwrap();
        let identity = crate::text::identity(&public);
        s.live
            .put(
                &s.paths,
                NewSub {
                    identity: identity.clone(),
                    channel: "channel".into(),
                    chain: "delegation".into(),
                    idem: "retry key".into(),
                    expires_ms: 1000,
                },
                &signing,
                &encapsulation,
            )
            .unwrap();
        let helper = Helper {
            identity,
            signing,
            encapsulation,
        };
        assert!(
            s.helpers.insert(name.into(), helper).is_none(),
            "duplicate helper {name}"
        );
    }
}

#[when("a directory blocks replacement of the helper key file")]
fn block_replacement(s: &mut Removal) {
    let file = s.paths.subs();
    s.original = Some(fs::read(&file).unwrap());
    fs::rename(&file, s.previous_file()).unwrap();
    fs::create_dir(&file).unwrap();
}

#[when(regex = r"^the daemon removes ([[:alnum:]]+)'s keys$")]
fn remove(s: &mut Removal, name: String) {
    let identity = &s.helpers[&name].identity;
    s.operation = Some(s.live.remove(&s.paths, |token| token == identity));
}

#[then(regex = r"^the key store reports (success|a file replacement failure)$")]
fn result(s: &mut Removal, expected: String) {
    let result = s.operation.take().unwrap();
    if expected == "success" {
        return result.unwrap();
    }
    let error = result.unwrap_err();
    assert!(
        matches!(&error, Error::Io { path, .. } if path == &s.paths.subs()),
        "{error}"
    );
}

#[then(regex = r"^(the live key store|a reopened key store) holds only the keys for (.+)$")]
fn keys(s: &mut Removal, reader: String, helpers: String) {
    let reopened;
    let store = if reader == "the live key store" {
        &s.live
    } else {
        reopened = SubStore::open(&s.paths, &s.main).unwrap();
        &reopened
    };
    let expected: BTreeMap<_, _> = names(&helpers)
        .into_iter()
        .map(|name| {
            let helper = &s.helpers[name];
            (helper.identity.as_str(), helper)
        })
        .collect();
    let actual: BTreeSet<_> = store
        .records
        .iter()
        .map(|record| record.identity.as_str())
        .collect();
    assert_eq!(actual, expected.keys().copied().collect());
    assert_eq!(store.records.len(), expected.len());
    for record in &store.records {
        let helper = expected[record.identity.as_str()];
        let (signing, encapsulation) = store.keys(record).expect("the stored keys decrypt");
        assert!(signing.expose() == helper.signing.expose());
        assert!(encapsulation.expose() == helper.encapsulation.expose());
    }
}

#[when("the original helper key file is restored")]
fn restore_file(s: &mut Removal) {
    let file = s.paths.subs();
    assert_eq!(
        fs::read(s.previous_file()).unwrap(),
        *s.original.as_ref().unwrap()
    );
    fs::remove_dir(&file).unwrap();
    fs::rename(s.previous_file(), file).unwrap();
}

#[when("the live key store retries its pending removals")]
fn retry(s: &mut Removal) {
    s.operation = Some(s.live.retry_removals(&s.paths));
}

#[test]
fn scenarios() {
    cucumber::Features::<Removal>::new("AIRC_DAEMON_SCENARIO", FEATURES).run_blocking();
}

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features/helpers");
cucumber::step_usage_test!(Removal, FEATURES);
