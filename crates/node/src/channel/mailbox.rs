//! Resolution of signed mailbox registrations against current membership.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{Digest, KeyFingerprint, PublicKey};
use airc_proto::{
    MailboxAddress, MailboxRegistration, MailboxStatistics, MailboxStatisticsFrame, Opened, Signed,
    TransportKind, limits,
};

use super::{Channel, MailboxAccess};
use crate::acl::Resolution;

#[derive(Debug)]
pub(crate) struct Registration {
    pub(crate) value: MailboxRegistration,
    pub(crate) signed: Signed<MailboxRegistration>,
    pub(crate) id: Digest,
    reported_ms: Option<u64>,
}

pub(crate) type Registrations = BTreeMap<(PublicKey, u8), Registration>;

const MAX_RETAINED_REGISTRATIONS: usize =
    limits::MAX_WRAPS * limits::MAX_MAILBOX_REGISTRATIONS as usize;
const STATISTICS_INTERVAL_MS: u64 = 5_000;
const VOLUME_INTERVAL_MS: u64 = 15_000;
const TRANSFER_BUCKET_MS: u64 = 60_000;

#[derive(Default)]
pub(super) struct Statistics {
    volume: Option<Volume>,
    transfer: [Transfer; 2],
}

struct Volume {
    sampled_ms: u64,
    envelopes: u64,
    ciphertext_bytes: u64,
}

#[derive(Clone, Copy, Default)]
struct Transfer {
    minute: u64,
    received: u64,
    offered: u64,
}

fn current(state: &Resolution, value: &MailboxRegistration) -> bool {
    state.members.get(&value.sponsor).is_some_and(|member| {
        member.issuer.is_none()
            && member.admitted_by == value.admission
            && member.writer_since.as_ref() == Some(&value.authority)
    })
}

fn blocked(state: &Resolution, transport: TransportKind, endpoint: &[u8]) -> bool {
    state
        .blocked_mailboxes
        .get(&transport)
        .is_some_and(|endpoints| endpoints.contains(endpoint))
}

impl Channel {
    pub(crate) fn store_mailbox_registration(
        &mut self,
        signed: Signed<MailboxRegistration>,
        opened: Opened<MailboxRegistration>,
        replay: bool,
    ) -> bool {
        let state = self.acl.current();
        let value = opened.value;
        if !replay && !current(&state, &value) {
            return false;
        }
        let slot = (value.sponsor.clone(), value.slot);
        let order = (value.revision, value.address.is_none(), &opened.id);
        if self.mailbox_registrations.get(&slot).is_some_and(|old| {
            old.value.authority == value.authority
                && (old.value.revision, old.value.address.is_none(), &old.id) >= order
        }) {
            return false;
        }
        if !self.mailbox_registrations.contains_key(&slot)
            && self.mailbox_registrations.len() == MAX_RETAINED_REGISTRATIONS
        {
            self.mailbox_registrations
                .retain(|_, entry| current(&state, &entry.value));
            if self.mailbox_registrations.len() == MAX_RETAINED_REGISTRATIONS {
                return false;
            }
        }
        self.mailbox_registrations.insert(
            slot,
            Registration {
                value,
                signed,
                id: opened.id,
                reported_ms: None,
            },
        );
        true
    }

    pub(crate) fn holds_mailbox_registration(
        &self,
        value: &MailboxRegistration,
        id: &Digest,
    ) -> bool {
        self.mailbox_registrations
            .get(&(value.sponsor.clone(), value.slot))
            .is_some_and(|record| &record.id == id)
    }

    pub(crate) fn archive_allows_registration(&self, value: &MailboxRegistration) -> bool {
        self.archive.as_ref().is_none_or(|archive| {
            current(&archive.access, value)
                && !blocked(&archive.access, value.transport, &value.endpoint)
        })
    }

    pub(crate) fn registration_active(&mut self, value: &MailboxRegistration) -> bool {
        let state = self.acl.current();
        value.address.is_some()
            && self.archive_allows_registration(value)
            && current(&state, value)
            && !blocked(&state, value.transport, &value.endpoint)
    }

    pub(crate) fn note_mailbox_transfer(&mut self, received: u64, offered: u64, now_ms: u64) {
        let minute = now_ms / TRANSFER_BUCKET_MS;
        let bucket = &mut self.mailbox_statistics.transfer[(minute % 2) as usize];
        if bucket.minute != minute {
            *bucket = Transfer {
                minute,
                ..Transfer::default()
            };
        }
        bucket.received = bucket.received.saturating_add(received);
        bucket.offered = bucket.offered.saturating_add(offered);
    }

    pub(crate) fn mailbox_reports(
        &mut self,
        transport: TransportKind,
        endpoint: &[u8],
        key: Option<&PublicKey>,
        requesters: &BTreeSet<PublicKey>,
        stalled: bool,
        now_ms: u64,
    ) -> Vec<MailboxStatisticsFrame> {
        let state = self.acl.current();
        if blocked(&state, transport, endpoint) {
            return Vec::new();
        }
        let recipients = self
            .mailbox_registrations
            .values_mut()
            .filter(|record| {
                let value = &record.value;
                value.endpoint == endpoint
                    && value.transport == transport
                    && value
                        .address
                        .as_ref()
                        .is_some_and(|address| key == Some(&address.peer_auth_key))
                    && requesters.contains(&value.sponsor)
                    && current(&state, value)
                    && record
                        .reported_ms
                        .is_none_or(|at| now_ms.saturating_sub(at) >= STATISTICS_INTERVAL_MS)
            })
            .map(|record| {
                record.reported_ms = Some(now_ms);
                record.id.clone()
            })
            .collect::<Vec<_>>();
        if recipients.is_empty() {
            return Vec::new();
        }
        let volume = &mut self.mailbox_statistics.volume;
        if volume
            .as_ref()
            .is_none_or(|sample| now_ms.saturating_sub(sample.sampled_ms) >= VOLUME_INTERVAL_MS)
        {
            let mut sample = Volume {
                sampled_ms: now_ms,
                envelopes: 0,
                ciphertext_bytes: 0,
            };
            for entry in self.entries.values().filter(|entry| entry.holds_body()) {
                sample.envelopes += 1;
                if let Some(sealed) = entry.envelope.body.sealed() {
                    sample.ciphertext_bytes +=
                        entry.shed.map_or(sealed.ciphertext.len() as u64, u64::from);
                }
            }
            *volume = Some(sample);
        }
        let sample = volume.as_ref().expect("sampled");
        let minute = now_ms / TRANSFER_BUCKET_MS;
        let (received_envelopes, offered_envelopes) = self
            .mailbox_statistics
            .transfer
            .iter()
            .filter(|bucket| minute.saturating_sub(bucket.minute) <= 1)
            .fold((0u64, 0u64), |(received, offered), bucket| {
                (
                    received.saturating_add(bucket.received),
                    offered.saturating_add(bucket.offered),
                )
            });
        let statistics = MailboxStatistics {
            last_sync_ms: now_ms,
            retained_envelopes: sample.envelopes,
            ciphertext_bytes: sample.ciphertext_bytes,
            received_envelopes,
            offered_envelopes,
            stalled,
        };
        recipients
            .into_iter()
            .map(|registration| MailboxStatisticsFrame {
                channel: self.id.clone(),
                registration,
                statistics: statistics.clone(),
            })
            .collect()
    }

    pub(crate) fn allows_authenticated_mailbox(
        &mut self,
        transport: TransportKind,
        endpoint: &[u8],
        key: Option<&PublicKey>,
    ) -> bool {
        self.authenticated_mailbox_access(transport, endpoint, key)
            .is_active()
    }

    /// Recognizes held sponsorship or a verified former mailbox for proof
    /// delivery alone. A sponsored route still requires its authentication key.
    pub(crate) fn lifecycle_mailbox_access(
        &mut self,
        transport: TransportKind,
        endpoint: &[u8],
        key: Option<&PublicKey>,
    ) -> MailboxAccess {
        let current = self.acl.current();
        let legacy = current
            .known_mailboxes
            .get(&transport)
            .is_some_and(|peers| peers.contains(endpoint));
        let addresses = self.lifecycle_mailbox_registrations().filter_map(|value| {
            if value.transport == transport && value.endpoint == endpoint {
                value.address.as_ref()
            } else {
                None
            }
        });
        proof_mailbox_access(legacy, transport, key, addresses)
    }

    pub(crate) fn lifecycle_mailbox_registrations(
        &mut self,
    ) -> impl Iterator<Item = &MailboxRegistration> {
        let current = self.acl.current();
        self.mailbox_registrations
            .values()
            .map(|record| &record.value)
            .filter(move |value| {
                value.address.is_some()
                    && current.valid.contains(&value.authority)
                    && current.valid.contains(&value.admission)
            })
    }

    pub(crate) fn authenticated_mailbox_access(
        &mut self,
        transport: TransportKind,
        endpoint: &[u8],
        key: Option<&PublicKey>,
    ) -> MailboxAccess {
        let legacy = self.mailbox_access(transport, endpoint);
        if legacy == MailboxAccess::Active {
            return legacy;
        }
        let state = self.acl.current();
        let mut access = legacy;
        for registration in self.mailbox_registrations.values().filter(|registration| {
            registration.value.transport == transport && registration.value.endpoint == endpoint
        }) {
            let value = &registration.value;
            if !self.archive_allows_registration(value) {
                continue;
            }
            if !blocked(&state, transport, endpoint)
                && current(&state, value)
                && value.address.as_ref().is_some_and(|address| {
                    transport == TransportKind::InMemory || key == Some(&address.peer_auth_key)
                })
            {
                return key
                    .filter(|_| transport != TransportKind::InMemory)
                    .map_or(MailboxAccess::Active, |key| {
                        MailboxAccess::Sponsored(KeyFingerprint::peer_auth(key))
                    });
            }
            access = MailboxAccess::Revoked;
        }
        access
    }
}

/// Sponsored routes require the held key, even where the endpoint was also
/// authorized with a legacy ACL operation.
pub(crate) fn proof_mailbox_access<'a>(
    legacy: bool,
    transport: TransportKind,
    key: Option<&PublicKey>,
    addresses: impl Iterator<Item = &'a MailboxAddress>,
) -> MailboxAccess {
    let mut sponsored = false;
    for address in addresses {
        sponsored = true;
        if transport == TransportKind::InMemory {
            return MailboxAccess::Active;
        }
        if key == Some(&address.peer_auth_key) {
            return MailboxAccess::Sponsored(KeyFingerprint::peer_auth(&address.peer_auth_key));
        }
    }
    if !sponsored && legacy {
        MailboxAccess::Active
    } else {
        MailboxAccess::None
    }
}
