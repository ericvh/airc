use std::process::Output;

use airc_api::text as token;
use airc_crypto::{Digest, suites::Classic};
use airc_proto::ChannelId;
use cucumber::{given, then, when};
use serde_json::{Value, json};

use super::Scenario;
use crate::common::{Party, parse_answer, succeeded, text};

pub(super) struct Exchange {
    requester: Party,
    verifier: Party,
    files: tempfile::TempDir,
    challenge: Value,
    signature: Option<String>,
    answer: Option<Output>,
}

impl Scenario {
    fn admission(&mut self) -> &mut Exchange {
        self.admission.as_mut().expect("prepare a challenge first")
    }
}

impl Exchange {
    fn save(&self, challenge: &Value) -> String {
        let path = self.files.path().join("challenge.json");
        std::fs::write(&path, challenge.to_string()).unwrap();
        path.into_os_string().into_string().unwrap()
    }

    fn sign(&mut self, format: &str) {
        let file = self.save(&self.challenge);
        let mut args = format_flags(format).to_vec();
        args.extend(["identity", "sign-admission", &file]);
        let output = self.requester.run(&args);
        let signature = if format == "JSON" {
            let result = succeeded(parse_answer(&output), "sign-admission");
            let signature = text(&result, "signature");
            assert_eq!(result, json!({"signature": signature}));
            signature
        } else {
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert!(output.stderr.is_empty(), "{output:?}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            stdout
                .strip_suffix('\n')
                .expect("one signature line")
                .to_owned()
        };
        assert!(!token::unhex(&signature).unwrap().is_empty());
        self.signature = Some(signature);
    }

    fn verify(&self, flags: &[&str], challenge: &Value) -> Output {
        let file = self.save(challenge);
        let signature = self.signature.as_deref().expect("sign the challenge first");
        let mut args = flags.to_vec();
        args.extend(["identity", "verify-admission", &file, signature]);
        self.verifier.run(&args)
    }
}

fn group_channel(byte: u8) -> String {
    token::channel(&ChannelId::Group(Digest::from_slice(
        Classic::ID,
        &[byte; 32],
    )))
}

#[given(
    regex = r"^Rae has a fresh version (1|2) challenge for Rae's (classic|post-quantum|hybrid) contact$"
)]
fn challenge(s: &mut Scenario, version: u8, suite: String) {
    let requester = Party::uninitialized("requester");
    let contact = requester.json(&["init", "--suite", &suite])["contact"].clone();
    let now = token::now_ms() / 1000;
    let mut challenge = json!({
        "version": version,
        "forge_project": 2,
        "intake_project": 3,
        "issue": 4,
        "requester": 5,
        "channel": group_channel(1),
        "contact": contact,
        "role": "reader",
        "history": "new",
        "issued": now - 60,
        "expires": now + 600,
        "nonce": "12".repeat(32),
    });
    if version == 1 {
        challenge["host"] = json!("git.example");
    } else {
        challenge["instance"] = json!("https://git.example/gitlab");
    }
    s.admission = Some(Exchange {
        requester,
        verifier: Party::uninitialized("public-verifier"),
        files: tempfile::tempdir().unwrap(),
        challenge,
        signature: None,
        answer: None,
    });
}

#[given("Rae has signed the challenge")]
fn signed_challenge(s: &mut Scenario) {
    s.admission().sign("JSON");
}

#[when(regex = r"^Rae signs the challenge in (JSON|plain|text) mode$")]
fn sign(s: &mut Scenario, format: String) {
    s.admission().sign(&format);
}

fn format_flags(format: &str) -> &[&str] {
    match format {
        "JSON" => &["--json"],
        "plain" => &["--plain"],
        "text" => &[],
        _ => unreachable!(),
    }
}

#[when(regex = r"^Noor verifies the signature in (JSON|plain|text) mode$")]
fn verify(s: &mut Scenario, format: String) {
    let exchange = s.admission();
    exchange.answer = Some(exchange.verify(format_flags(&format), &exchange.challenge));
}

#[then(regex = r"^the CLI reports a verified signature in (JSON|plain|text) mode$")]
fn verified(s: &mut Scenario, format: String) {
    let output = s.admission().answer.take().unwrap();
    if format == "JSON" {
        assert_eq!(
            succeeded(parse_answer(&output), "verify-admission"),
            json!({"verified": true}),
        );
    } else {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let expected = if format == "plain" {
            "verified\n"
        } else {
            "Verified admission signature.\n"
        };
        assert_eq!(output.stdout, expected.as_bytes());
    }
}

#[when(
    regex = r"^Noor verifies the signature with a different (GitLab instance path|forge project|intake project|issue|requester|channel|contact token|role|expiry|nonce)$"
)]
fn verify_changed(s: &mut Scenario, field: String) {
    let exchange = s.admission();
    let mut challenge = exchange.challenge.clone();
    let (key, value) = match field.as_str() {
        "GitLab instance path" => ("instance", json!("https://git.example/other")),
        "forge project" => ("forge_project", json!(12)),
        "intake project" => ("intake_project", json!(13)),
        "issue" => ("issue", json!(14)),
        "requester" => ("requester", json!(15)),
        "channel" => ("channel", json!(group_channel(2))),
        "contact token" => {
            let original = token::parse_contact(&text(&challenge, "contact")).unwrap();
            let other = Party::new("other-contact").json(&["identity", "show"]);
            let other = token::parse_contact(&text(&other, "contact")).unwrap();
            // Keep the verification key constant so the contact binding is observable.
            let contact = token::contact(&original.identity, &other.kem, &original.chain);
            ("contact", json!(contact))
        }
        "role" => ("role", json!("writer")),
        "expiry" => ("expires", json!(challenge["expires"].as_u64().unwrap() - 1)),
        "nonce" => ("nonce", json!("34".repeat(32))),
        _ => unreachable!(),
    };
    challenge[key] = value;
    exchange.answer = Some(exchange.verify(&["--json"], &challenge));
}

#[when("Noor verifies the signature with an expired challenge")]
fn verify_expired(s: &mut Scenario) {
    let exchange = s.admission();
    let mut challenge = exchange.challenge.clone();
    challenge["expires"] = json!(challenge["issued"].as_u64().unwrap() + 1);
    exchange.answer = Some(exchange.verify(&["--json"], &challenge));
}

#[when("Kai tries to sign Rae's challenge")]
fn wrong_signer(s: &mut Scenario) {
    let exchange = s.admission();
    let file = exchange.save(&exchange.challenge);
    let kai = Party::new("other-signer");
    exchange.answer = Some(kai.run(&["--json", "identity", "sign-admission", &file]));
}

#[then(regex = r#"^the CLI refuses (?:verification|signing) with "([^"]+)"$"#)]
fn refused(s: &mut Scenario, message: String) {
    let output = s.admission().answer.take().unwrap();
    let (reply, exit) = parse_answer(&output);
    assert_eq!(exit, 1, "{reply}");
    assert_eq!(
        reply,
        json!({
            "ok": false,
            "error": {"code": "invalid_argument", "message": message, "retryable": false}
        })
    );
}
