//! Seal a run of chats once and open each entry alone (ADR 0090).
use super::{Protocol, signing::suite, support::*};
use airc_crypto::{Digest, PublicKey, SecretKey, SuiteId};
use airc_proto::{
    DETACHABLE_ENVELOPE_VERSION, Envelope, Error, RUN_ENVELOPE_VERSION, RunProof, Signed, Verified,
    limits,
};
use cucumber::{given, then, when};

#[derive(Debug, Default)]
pub(super) struct Case {
    prepared: Vec<Envelope>,
    sealed: Vec<(Signed<Envelope>, Verified)>,
    result: Option<Result<(), Error>>,
}

fn case(w: &mut Protocol) -> &mut Case {
    w.runs.get_or_insert_with(Default::default)
}

/// A detachable chat of `author` at `seq` of its log in a group channel,
/// of `version`.
fn chat_at(suite: SuiteId, seq: u64, version: u8, text: &str) -> Envelope {
    let (_, author) = key(suite, "alice");
    detachable_chat(&group(&author), &author, seq, version, text)
}

fn author(suite: SuiteId) -> (SecretKey, PublicKey) {
    key(suite, "alice")
}

fn run(suite: SuiteId, first: u64, count: usize, text: &str) -> Vec<Envelope> {
    (first..first + count as u64)
        .map(|seq| chat_at(suite, seq, RUN_ENVELOPE_VERSION, text))
        .collect()
}

#[given(regex = r"^a run of (\d+) chats signed with the (classic|hybrid) suite$")]
fn signed(w: &mut Protocol, count: usize, name: String) {
    let suite = suite(&name);
    let sealed =
        Envelope::seal_run(run(suite, 0, count, "hello"), &author(suite).0, &registry()).unwrap();
    case(w).sealed = sealed;
}

#[then("each entry of the run opens alone with the ID its sealing gave")]
fn opens(w: &mut Protocol) {
    for (signed, verified) in &case(w).sealed {
        // As a recipient receives it: decoded from its bytes alone.
        let received: Signed<Envelope> =
            airc_proto::decode_strict(&airc_proto::encode(signed).unwrap()).unwrap();
        assert_eq!(&Envelope::open(&received, &registry()).unwrap(), verified);
        assert_eq!(verified.envelope.version, RUN_ENVELOPE_VERSION);
    }
}

#[when(
    regex = r"^the recipient opens the third entry with (the proof of the second entry|its run's first position moved by one|its run's count changed|a hash of its path changed|a changed run signature|the proof of another run of the author)$"
)]
fn forged(w: &mut Protocol, change: String) {
    let c = case(w);
    let (third, _) = &c.sealed[2];
    let mut proof = RunProof::decode(third.signature()).unwrap();
    match change.as_str() {
        "the proof of the second entry" => {
            proof = RunProof::decode(c.sealed[1].0.signature()).unwrap();
        }
        "its run's first position moved by one" => proof.first += 1,
        "its run's count changed" => proof.count += 1,
        "a hash of its path changed" => {
            let hash = &proof.path[0];
            let mut bytes = hash.bytes.to_vec();
            bytes[0] ^= 1;
            proof.path[0] = Digest::new(hash.suite, bytes);
        }
        "a changed run signature" => proof.signature.bytes[0] ^= 1,
        "the proof of another run of the author" => {
            let suite = third.signature().suite;
            let other =
                Envelope::seal_run(run(suite, 0, 5, "other"), &author(suite).0, &registry())
                    .unwrap();
            proof = RunProof::decode(other[2].0.signature()).unwrap();
        }
        _ => unreachable!(),
    }
    let forged = Signed::from_parts(third.payload().to_vec(), proof.to_signature().unwrap());
    c.result = Some(Envelope::open(&forged, &registry()).map(|_| ()));
}

#[then("opening the run entry fails")]
fn refused(w: &mut Protocol) {
    assert!(case(w).result.as_ref().unwrap().is_err());
}

#[given(
    regex = r"^the author prepares (no entries|two chats of version 21|chats at positions 0 and 2|more chats than a run holds)$"
)]
fn prepare(w: &mut Protocol, run_kind: String) {
    let suite = suite("classic");
    case(w).prepared = match run_kind.as_str() {
        "no entries" => Vec::new(),
        "two chats of version 21" => (0..2)
            .map(|seq| chat_at(suite, seq, DETACHABLE_ENVELOPE_VERSION, "hello"))
            .collect(),
        "chats at positions 0 and 2" => [0, 2]
            .into_iter()
            .map(|seq| chat_at(suite, seq, RUN_ENVELOPE_VERSION, "hello"))
            .collect(),
        "more chats than a run holds" => run(suite, 0, limits::MAX_RUN_ENTRIES + 1, "hello"),
        _ => unreachable!(),
    };
}

#[when("the author seals them as a run")]
fn seal(w: &mut Protocol) {
    let suite = suite("classic");
    let c = case(w);
    let prepared = std::mem::take(&mut c.prepared);
    c.result = Some(Envelope::seal_run(prepared, &author(suite).0, &registry()).map(|_| ()));
}

#[then(regex = r#"^the protocol refuses the run: "([^"]+)"$"#)]
fn refuses(w: &mut Protocol, reason: String) {
    let error = case(w)
        .result
        .as_ref()
        .unwrap()
        .as_ref()
        .expect_err("must refuse");
    let found = match error {
        Error::Invalid(message) => (*message).to_owned(),
        Error::TooLarge { what, .. } => format!("too many {what}"),
        other => format!("{other:?}"),
    };
    assert_eq!(found, reason);
}
