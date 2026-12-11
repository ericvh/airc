//! Tokens a person or an agent pastes: identities, contacts, delegations,
//! channels, messages, addresses, invitations. Parsing must not panic.
#![no_main]

use airc_api::text;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &str| {
    let _ = text::parse_identity(data);
    let _ = text::parse_contact(data);
    let _ = text::parse_delegation(data);
    let _ = text::parse_channel(data);
    let _ = text::parse_message(data);
    let _ = text::parse_peer_addr(data);
    let _ = text::parse_invite(data);
    let _ = text::compact::parse_invitation(data);
    let _ = text::compact::parse_contact(data);
    let _ = text::compact::parse_fingerprint(data);
    let _ = text::parse_idem(data);
});
