//! Offline key-control evidence. The forge reviewer owns eligibility and single use.
use std::path::Path;

use airc_api::text;
use airc_crypto::{Registry, Signature};
use airc_daemon::{identity, state::Keys};
use airc_state::Paths;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::Passphrases;
use crate::files::read_limited;
use crate::output::{Failure, Output, failure, now_ms};

/// Field order is part of both signing representations.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Challenge {
    version: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    forge_project: u64,
    intake_project: u64,
    issue: u64,
    requester: u64,
    channel: String,
    contact: String,
    role: String,
    history: String,
    issued: u64,
    expires: u64,
    nonce: String,
}

struct Checked {
    contact: text::Contact,
    bytes: Vec<u8>,
}

fn invalid(message: &'static str) -> Failure {
    failure("invalid_argument", message)
}

fn check(path: &Path) -> Result<Checked, Failure> {
    let data = read_limited(path, 512 * 1024, "admission challenge")?;
    check_at(&data, now_ms() / 1000)
}

fn valid_instance(instance: &str) -> bool {
    let Some(rest) = instance.strip_prefix("https://") else {
        return false;
    };
    let mut segments = rest.split('/');
    let authority = segments.next().unwrap_or_default();
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    let valid_host = host.len() <= 253
        && host
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-".contains(&b));
    let valid_port = !authority.contains(':')
        || (port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port > 0));
    valid_host
        && valid_port
        && instance.len() <= airc_proto::limits::MAX_FORGE_URL_BYTES
        && segments.all(|segment| {
            segment
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
}

fn check_at(data: &[u8], now: u64) -> Result<Checked, Failure> {
    let c: Challenge =
        serde_json::from_slice(data).map_err(|_| invalid("invalid admission challenge JSON"))?;
    let domain = match (c.version, c.host.as_deref(), c.instance.as_deref()) {
        (1, Some(host), None)
            if !host.is_empty()
                && host.len() <= 253
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b)) =>
        {
            "airc/admission/gitlab/v1"
        }
        (2, None, Some(instance)) if valid_instance(instance) => "airc/admission/gitlab/v2",
        _ => return Err(invalid("invalid admission context")),
    };
    if [c.forge_project, c.intake_project, c.issue, c.requester].contains(&0)
        || !matches!(c.role.as_str(), "reader" | "writer")
        || c.history != "new"
        || !text::parse_channel(&c.channel).is_some_and(|id| !id.is_direct())
        || c.nonce.len() != 64
        || !c.nonce.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid("invalid admission context"));
    }
    if c.issued > now || now >= c.expires || c.expires.saturating_sub(c.issued) > 900 {
        return Err(invalid("admission challenge outside its validity period"));
    }
    let contact =
        text::parse_contact(&c.contact).ok_or_else(|| invalid("invalid admission contact"))?;
    let payload =
        serde_json::to_vec(&c).map_err(|_| invalid("cannot encode admission challenge"))?;
    Ok(Checked {
        contact,
        bytes: airc_proto::signing_input(domain, &payload),
    })
}

pub(super) fn sign(path: &Path, paths: &Paths, input: &Passphrases) -> Result<Output, Failure> {
    let checked = check(path)?;
    let local = identity::load(paths, now_ms())?;
    if local.public != checked.contact.identity
        || local.kem != checked.contact.kem
        || local.chain != checked.contact.chain
    {
        return Err(invalid("admission contact differs from this identity"));
    }
    let passphrase = input.unlock(paths)?;
    let keys = Keys::load(paths, passphrase.as_ref())?;
    let registry = Registry::default();
    let suite = registry
        .get(local.public.suite)
        .map_err(|_| invalid("unknown identity suite"))?;
    let sig = suite
        .sign_as(&keys.identity, &local.public, &checked.bytes)
        .map_err(|_| invalid("admission signing failed"))?
        .ok_or_else(|| invalid("identity changed during signing"))?;
    let signature = text::hex(&sig.bytes);
    Ok(Output::single(
        json!({"signature":signature}),
        signature.clone(),
        signature,
    ))
}

pub(super) fn verify(path: &Path, signature: &str) -> Result<Output, Failure> {
    let checked = check(path)?;
    let pk = &checked.contact.identity;
    let bytes = text::unhex(signature).ok_or_else(|| invalid("invalid signature encoding"))?;
    Registry::default()
        .get(pk.suite)
        .map_err(|_| invalid("unknown identity suite"))?
        .verify(pk, &checked.bytes, &Signature::new(pk.suite, bytes))
        .map_err(|_| invalid("admission signature did not verify"))?;
    Ok(Output::single(
        json!({"verified":true}),
        "verified".into(),
        "Verified admission signature.".into(),
    ))
}

#[cfg(test)]
mod tests;
