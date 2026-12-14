//! Verify separately signed grants against the subject, channel and clock.
use super::{Protocol, support::*};
use airc_crypto::suites::{Classic, insecure::Insecure};
use airc_proto::{ChannelScope, Error, ParticipantKind, Signed, encode, limits, verify_chain};
use cucumber::{then, when};

#[when(
    regex = r"^the owner signs a delegation (to itself|across suites|without channels|with an empty window)$"
)]
fn invalid(w: &mut Protocol, defect: String) {
    let (secret, owner) = key(Classic::ID, "owner");
    let mut link = delegation(&owner, &key(Classic::ID, "agent").1);
    match defect.as_str() {
        "to itself" => link.subject = owner,
        "across suites" => link.subject = key(Insecure::ID, "agent").1,
        "without channels" => link.channels = ChannelScope::Only(vec![]),
        "with an empty window" => link.not_after_ms = Some(link.not_before_ms),
        _ => unreachable!(),
    }
    w.outcome = Some(Signed::seal(&link, &secret, &registry()).map(|_| ()));
}

#[when(
    regex = r"^the recipient checks (0|1|2|the most|1 more than the most) delegation links at (\d+) ms (.+)$"
)]
fn check(w: &mut Protocol, count: String, now: u64, context: String) {
    let count = match count.as_str() {
        "the most" => limits::MAX_CHAIN_LINKS,
        "1 more than the most" => limits::MAX_CHAIN_LINKS + 1,
        n => n.parse().unwrap(),
    };
    let registry = registry();
    let (_, owner) = key(Classic::ID, "owner");
    let channel = group(&owner);
    let mut chain = Vec::new();
    let mut issuer = key(Classic::ID, "owner");
    for i in 0..count {
        let next = key(Classic::ID, &format!("agent-{i}"));
        if i == 1 && context == "with a disconnected issuer" {
            issuer = key(Classic::ID, "owner");
        }
        let mut link = delegation(&issuer.1, &next.1);
        if i == 0 && count > 1 {
            link.channels = ChannelScope::Only(vec![channel.clone()]);
        }
        link.may_delegate = i + 1 < count && context != "without onward permission";
        let signed = Signed::seal(&link, &issuer.0, &registry).unwrap();
        chain.push(signed);
        issuer = next;
    }
    let mut subject = issuer.1;
    let scope = match context.as_str() {
        "in the allowed channel" => Some(channel),
        "in another channel" => Some(genesis(&owner, 7).channel_id(&registry).unwrap()),
        "with another issuer's signature" => {
            let onward = delegation(&subject, &key(Classic::ID, "sub").1);
            let signed = Signed::seal(&onward, &issuer.0, &registry).unwrap();
            subject = key(Classic::ID, "stranger").1;
            chain[0] = Signed::from_parts(
                encode(&delegation(&owner, &subject)).unwrap(),
                signed.signature().clone(),
            );
            None
        }
        "for a stranger" | "with a substituted subject" => {
            subject = key(Classic::ID, "stranger").1;
            if context == "with a substituted subject" {
                chain[0] = Signed::from_parts(
                    encode(&delegation(&owner, &subject)).unwrap(),
                    chain[0].signature().clone(),
                );
            }
            None
        }
        "without channel scope" | "without onward permission" | "with a disconnected issuer" => {
            None
        }
        _ => panic!("unknown delegation case {context}"),
    };
    w.principal = Some(verify_chain(
        &chain,
        &subject,
        scope.as_ref(),
        now,
        &registry,
    ));
}

#[then(regex = r"^the principal is the (owner|owner's agent)$")]
fn accepted(w: &mut Protocol, who: String) {
    let principal = w.principal.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(principal.owner, key(Classic::ID, "owner").1);
    assert_eq!(
        principal.kind,
        (who != "owner").then_some(ParticipantKind::Agent)
    );
}

#[then(regex = r#"^chain verification refuses "([^"]+)"$"#)]
fn refused(w: &mut Protocol, reason: String) {
    let error = w.principal.as_ref().unwrap().as_ref().unwrap_err();
    match error {
        Error::Chain(actual) => assert_eq!(*actual, reason),
        Error::Crypto(airc_crypto::Error::InvalidSignature) => {
            assert_eq!(reason, "invalid signature")
        }
        Error::TooLarge {
            what: "delegation chain",
            ..
        } => assert_eq!(reason, "too many links"),
        other => panic!("unexpected error {other:?}"),
    }
}
