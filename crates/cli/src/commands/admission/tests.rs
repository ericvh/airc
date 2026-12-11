use super::check_at;
use airc_api::text;
use airc_crypto::{Digest, KemPublicKey, PublicKey, suites::Classic};
use airc_proto::{ChannelId, signing_input};
use serde_json::{Value, json};

const ISSUED: u64 = 1_700_000_000;

fn group_contact() -> (String, String) {
    let group = ChannelId::Group(Digest::from_slice(Classic::ID, &[1; 32]));
    let identity = PublicKey::new(Classic::ID, vec![2; 32]);
    let kem = KemPublicKey::new(Classic::ID, vec![3; 32]);
    (text::channel(&group), text::contact(&identity, &kem, &[]))
}

fn challenge() -> Value {
    let (channel, contact) = group_contact();
    json!({
        "version": 1,
        "host": "git.example",
        "forge_project": 12,
        "intake_project": 33,
        "issue": 4,
        "requester": 5,
        "channel": channel,
        "contact": contact,
        "role": "reader",
        "history": "new",
        "issued": ISSUED,
        "expires": ISSUED + 900,
        "nonce": "ab".repeat(32),
    })
}

fn check_failure(data: &[u8], now: u64, message: &str) {
    let refusal = check_at(data, now)
        .err()
        .expect("challenge must be refused");
    assert_eq!(refusal.error.code, "invalid_argument");
    assert_eq!(refusal.error.message, message);
}

#[test]
fn v1_signs_canonical_json_in_the_admission_domain() {
    let value = challenge();
    let (channel, contact) = group_contact();
    let nonce = "ab".repeat(32);
    let canonical = format!(
        concat!(
            r#"{{"version":1,"host":"git.example","forge_project":12,"intake_project":33,"issue":4,"requester":5,"#,
            r#""channel":"{}","contact":"{}","role":"reader","history":"new","#,
            r#""issued":1700000000,"expires":1700000900,"nonce":"{}"}}"#,
        ),
        channel, contact, nonce,
    );
    let expected = signing_input("airc/admission/gitlab/v1", canonical.as_bytes());
    for encoding in [canonical, serde_json::to_string_pretty(&value).unwrap()] {
        let checked = check_at(encoding.as_bytes(), ISSUED)
            .ok()
            .expect("valid admission challenge");
        assert_eq!(checked.signing_input, expected);
    }
}

#[test]
fn validity_starts_at_issuance_and_ends_at_expiry() {
    let mut value = challenge();
    let encoded = value.to_string();
    assert!(check_at(encoded.as_bytes(), ISSUED).is_ok());
    assert!(check_at(encoded.as_bytes(), ISSUED + 899).is_ok());

    let message = "admission challenge outside its validity period";
    check_failure(encoded.as_bytes(), ISSUED - 1, message);
    check_failure(encoded.as_bytes(), ISSUED + 900, message);
    value["expires"] = json!(ISSUED + 901);
    check_failure(value.to_string().as_bytes(), ISSUED, message);
    value["expires"] = json!(ISSUED - 1);
    check_failure(value.to_string().as_bytes(), ISSUED, message);
}

#[test]
fn malformed_or_unsupported_challenges_are_refused() {
    let value = challenge();
    let context = "invalid admission context";
    let direct = ChannelId::Direct(Digest::from_slice(Classic::ID, &[1; 32]));
    let invalid_json = "invalid admission challenge JSON";
    for (field, changed, message) in [
        ("version", json!(2), context),
        ("host", json!("https://git.example/path"), context),
        ("forge_project", json!(0), context),
        ("intake_project", json!(0), context),
        ("issue", json!(0), context),
        ("requester", json!(0), context),
        ("channel", json!(text::channel(&direct)), context),
        ("role", json!("admin"), context),
        ("history", json!("all"), context),
        ("nonce", json!("short"), context),
        ("nonce", json!("zz".repeat(32)), context),
        ("contact", json!("contact:zz"), "invalid admission contact"),
        ("extra", json!(true), invalid_json),
    ] {
        let mut modified = value.clone();
        modified[field] = changed;
        check_failure(modified.to_string().as_bytes(), ISSUED, message);
    }
    check_failure(b"", ISSUED, invalid_json);
}

#[test]
fn v2_pins_the_instance_path_in_its_own_signing_domain() {
    let mut value = challenge();
    value["version"] = json!(2);
    value.as_object_mut().unwrap().remove("host");
    value["instance"] = json!("https://git.example:8443/gitlab");
    let (channel, contact) = group_contact();
    let expected = format!(
        concat!(
            r#"{{"version":2,"instance":"https://git.example:8443/gitlab","forge_project":12,"intake_project":33,"#,
            r#""issue":4,"requester":5,"channel":"{}","contact":"{}","role":"reader","history":"new","#,
            r#""issued":1700000000,"expires":1700000900,"nonce":"{}"}}"#,
        ),
        channel,
        contact,
        "ab".repeat(32),
    );
    let checked = check_at(value.to_string().as_bytes(), ISSUED)
        .ok()
        .expect("valid version 2 challenge");
    assert_eq!(
        checked.signing_input,
        signing_input("airc/admission/gitlab/v2", expected.as_bytes())
    );
    for bad in [
        "http://git.example/gitlab",
        "https://git.example:65536/gitlab",
        "https://git.example/gitlab/",
        "https://git.example/../gitlab",
        "https://user@git.example/gitlab",
        "https://git.example/gitlab?query=1",
    ] {
        value["instance"] = json!(bad);
        check_failure(
            value.to_string().as_bytes(),
            ISSUED,
            "invalid admission context",
        );
    }
}

#[test]
fn an_extra_scope_field_cannot_be_smuggled_in_as_null() {
    let mut value = challenge();
    value["instance"] = Value::Null;
    check_failure(
        value.to_string().as_bytes(),
        ISSUED,
        "invalid admission challenge JSON",
    );
    value["version"] = json!(2);
    value["instance"] = json!("https://git.example/gitlab");
    value["host"] = Value::Null;
    check_failure(
        value.to_string().as_bytes(),
        ISSUED,
        "invalid admission challenge JSON",
    );
}
