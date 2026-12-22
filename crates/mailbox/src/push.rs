//! Asks a push gateway to notify devices that are away.
//!
//! A device registers an opaque push handle for channels it belongs to.
//! Once the mailbox stores an entry for one of them and the device stays
//! silent, the mailbox posts the handle to the gateway its operator
//! configured. It asks again only after the device was heard from.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use airc_crypto::{PublicKey, Registry};
use airc_net::PeerId;
use airc_node::{Node, PushRequest, Stored};
use airc_proto::{ChannelId, Envelope, Signed, decode_strict, encode};
use airc_runtime::Journal;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::Error;

const KEY: &[u8] = b"push-registrations/v1";
/// Most devices with a registration.
const MAX_DEVICES: usize = 1024;
/// Most devices with a registration that share an identity.
const MAX_DEVICES_PER_IDENTITY: usize = 4;
/// A device heard from this long after an entry was stored has it: the
/// mailbox offers new entries at once, and devices answer its sync rounds.
const RECEIVED_AFTER_MS: u64 = 3_000;
/// How long an entry waits for that. More than [`RECEIVED_AFTER_MS`] by a
/// sync round of two seconds.
const AWAY_AFTER_MS: u64 = 6_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IN_FLIGHT: usize = 16;
const FIRST_RETRY_MS: u64 = 30_000;
/// Apple asks for this pause after it failed to take a notification.
const REFUSED_RETRY_MS: u64 = 15 * 60 * 1000;
const MAX_RETRY_MS: u64 = 60 * 60 * 1000;

/// A registration as the journal keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Registration {
    #[serde(with = "airc_crypto::bytes")]
    endpoint: Vec<u8>,
    handle: String,
    channels: BTreeSet<ChannelId>,
    identities: BTreeSet<PublicKey>,
    registered_ms: u64,
}

/// Where a device stands. Kept in memory: a restarted mailbox may push
/// once more to a device that is still away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It has everything, as far as the mailbox knows.
    Current,
    /// An entry was stored for it and not yet seen to arrive.
    Waiting { since_ms: u64 },
    /// The gateway is being asked.
    Asking { failures: u32 },
    /// The gateway could not be asked. Ask again at a time.
    Retrying { at_ms: u64, failures: u32 },
    /// It was pushed to and has not been heard from since.
    Pushed,
}

struct Device {
    registration: Registration,
    state: State,
}

/// How a gateway answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Accepted,
    /// The handle no longer reaches a device.
    Gone,
    /// The gateway answered that it could not notify the device now.
    Refused,
    /// The gateway did not answer.
    Failed,
}

/// The registered devices and when to push to them.
#[derive(Default)]
struct Devices(BTreeMap<PeerId, Device>);

impl Devices {
    fn restore(registrations: Vec<Registration>) -> Self {
        Self(
            registrations
                .into_iter()
                .map(|registration| {
                    let device = Device {
                        registration,
                        state: State::Current,
                    };
                    (PeerId(device.registration.endpoint.clone()), device)
                })
                .collect(),
        )
    }

    fn registrations(&self) -> Vec<&Registration> {
        self.0.values().map(|device| &device.registration).collect()
    }

    /// Applies a request. True if the registrations to keep changed.
    fn register(&mut self, request: PushRequest, now_ms: u64) -> bool {
        let PushRequest {
            peer,
            handle,
            channels,
            identities,
        } = request;
        let Some(handle) = handle else {
            return self.0.remove(&peer).is_some();
        };
        if let Some(device) = self.0.get_mut(&peer) {
            let held = &mut device.registration;
            if held.handle == handle && held.channels == channels && held.identities == identities {
                return false;
            }
            (held.handle, held.channels, held.identities) = (handle, channels, identities);
            held.registered_ms = now_ms;
            return true;
        }
        let mut shared: Vec<_> = self
            .0
            .iter()
            .filter(|(_, device)| !device.registration.identities.is_disjoint(&identities))
            .map(|(peer, device)| (device.registration.registered_ms, peer.clone()))
            .collect();
        shared.sort_unstable();
        let excess = (shared.len() + 1).saturating_sub(MAX_DEVICES_PER_IDENTITY);
        for (_, peer) in shared.into_iter().take(excess) {
            self.0.remove(&peer);
        }
        if self.0.len() == MAX_DEVICES {
            tracing::warn!(max = MAX_DEVICES, "a push registration was refused");
            return excess > 0;
        }
        let registration = Registration {
            endpoint: peer.0.clone(),
            handle,
            channels,
            identities,
            registered_ms: now_ms,
        };
        self.0.insert(
            peer,
            Device {
                registration,
                state: State::Current,
            },
        );
        true
    }

    /// Notes that `peer` sent something.
    fn heard(&mut self, peer: &PeerId, now_ms: u64) {
        let Some(device) = self.0.get_mut(peer) else {
            return;
        };
        match device.state {
            State::Waiting { since_ms } if now_ms.saturating_sub(since_ms) < RECEIVED_AFTER_MS => {}
            // The answer decides whether the handle is still good.
            State::Asking { .. } => {}
            _ => device.state = State::Current,
        }
    }

    /// Notes that an entry of `author` was stored in `channel`. `allowed`
    /// tells whether identities are still members there.
    fn stored(
        &mut self,
        channel: &ChannelId,
        author: &PublicKey,
        now_ms: u64,
        mut allowed: impl FnMut(&BTreeSet<PublicKey>) -> bool,
    ) {
        for device in self.0.values_mut() {
            let registration = &device.registration;
            if device.state == State::Current
                && registration.channels.contains(channel)
                && !registration.identities.contains(author)
                && allowed(&registration.identities)
            {
                device.state = State::Waiting { since_ms: now_ms };
            }
        }
    }

    /// The devices to push to now, at most `limit`, with their handles.
    fn due(&mut self, now_ms: u64, limit: usize) -> Vec<(PeerId, String)> {
        self.0
            .iter_mut()
            .filter_map(|(peer, device)| {
                let failures = match device.state {
                    State::Waiting { since_ms }
                        if now_ms.saturating_sub(since_ms) >= AWAY_AFTER_MS =>
                    {
                        0
                    }
                    State::Retrying { at_ms, failures } if now_ms >= at_ms => failures,
                    _ => return None,
                };
                Some((peer, device, failures))
            })
            .take(limit)
            .map(|(peer, device, failures)| {
                device.state = State::Asking { failures };
                (peer.clone(), device.registration.handle.clone())
            })
            .collect()
    }

    /// Applies the gateway's answer for `handle`. True if the registration
    /// was dropped.
    fn answered(&mut self, peer: &PeerId, handle: &str, answer: Answer, now_ms: u64) -> bool {
        let Some(device) = self.0.get_mut(peer) else {
            return false;
        };
        let State::Asking { failures } = device.state else {
            return false;
        };
        match answer {
            Answer::Accepted => device.state = State::Pushed,
            Answer::Gone if device.registration.handle == handle => {
                self.0.remove(peer);
                return true;
            }
            // The device registered another handle while this one was tried.
            Answer::Gone => {
                device.state = State::Retrying {
                    at_ms: now_ms,
                    failures: 0,
                };
            }
            Answer::Refused | Answer::Failed => {
                let first = if answer == Answer::Refused {
                    REFUSED_RETRY_MS
                } else {
                    FIRST_RETRY_MS
                };
                let wait = first
                    .saturating_mul(1 << failures.min(16))
                    .min(MAX_RETRY_MS);
                device.state = State::Retrying {
                    at_ms: now_ms.saturating_add(wait),
                    failures: failures.saturating_add(1),
                };
            }
        }
        false
    }
}

/// The channel and author of an entry with content sealed to the members.
/// The mailbox cannot tell a message from a reaction, a status or an
/// attachment part.
fn sealed_entry(signed: &Signed<Envelope>, registry: &Registry) -> Option<(ChannelId, PublicKey)> {
    let peeked = signed.peek(registry).ok()?;
    let envelope = peeked.value();
    (envelope.body.sealed().is_some() && envelope.body.retracts().is_none())
        .then(|| (envelope.channel.clone(), envelope.author.clone()))
}

/// The configured gateway and the devices that registered with the mailbox.
pub(crate) struct Pusher {
    url: Url,
    client: Client,
    devices: Devices,
    requests: JoinSet<(PeerId, String, Answer)>,
}

impl Pusher {
    /// Restores the registrations and uses the gateway at `gateway`: an
    /// `https` URL, or `http` on this machine.
    pub(crate) fn open(gateway: &str, journal: &Journal) -> Result<Self, Error> {
        let invalid =
            || Error::Options("the push gateway needs an https URL without a query or credentials");
        let mut url = Url::parse(gateway).map_err(|_| invalid())?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
        if !(url.scheme() == "https" || url.scheme() == "http" && local)
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid());
        }
        url.path_segments_mut()
            .map_err(|()| invalid())?
            .pop_if_empty()
            .extend(["v1", "push"]);
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Options("the push gateway client could not start"))?;
        let registrations = journal
            .private(KEY)?
            .map(|bytes| decode_strict(&bytes))
            .transpose()
            .map_err(|_| Error::PushRegistrations)?
            .unwrap_or_default();
        Ok(Self {
            url,
            client,
            devices: Devices::restore(registrations),
            requests: JoinSet::new(),
        })
    }

    /// Takes what the node learnt from one datagram of `from`.
    pub(crate) fn received(
        &mut self,
        node: &mut Node,
        journal: &mut Journal,
        from: &PeerId,
        now_ms: u64,
    ) -> Result<(), Error> {
        self.devices.heard(from, now_ms);
        let mut changed = false;
        for request in node.take_push_requests() {
            changed |= self.devices.register(request, now_ms);
        }
        if changed {
            self.save(journal)?;
        }
        Ok(())
    }

    /// Notes the entries just recorded.
    pub(crate) fn stored(
        &mut self,
        node: &mut Node,
        stored: &[Stored],
        registry: &Registry,
        now_ms: u64,
    ) {
        if self.devices.0.is_empty() {
            return;
        }
        for entry in stored {
            let (Stored::Envelope(signed) | Stored::TimedEnvelope { signed, .. }) = entry else {
                continue;
            };
            if let Some((channel, author)) = sealed_entry(signed, registry) {
                self.devices
                    .stored(&channel, &author, now_ms, |identities| {
                        node.push_allowed(&channel, identities)
                    });
            }
        }
    }

    /// Takes the gateway's answers and asks it for the devices that are due.
    pub(crate) fn tick(&mut self, journal: &mut Journal, now_ms: u64) -> Result<(), Error> {
        let mut dropped = false;
        while let Some(done) = self.requests.try_join_next() {
            if let Ok((peer, handle, answer)) = done {
                dropped |= self.devices.answered(&peer, &handle, answer, now_ms);
            }
        }
        if dropped {
            self.save(journal)?;
        }
        let free = MAX_IN_FLIGHT.saturating_sub(self.requests.len());
        for (peer, handle) in self.devices.due(now_ms, free) {
            let request = self
                .client
                .post(self.url.clone())
                .json(&serde_json::json!({ "handle": handle }));
            self.requests.spawn(async move {
                let answer = match request.send().await.map(|response| response.status()) {
                    Ok(status) if status.is_success() => Answer::Accepted,
                    Ok(StatusCode::GONE | StatusCode::BAD_REQUEST) => Answer::Gone,
                    Ok(status) => {
                        tracing::warn!(%status, "the push gateway refused a request");
                        Answer::Refused
                    }
                    Err(error) => {
                        tracing::warn!(error = %error.without_url(), "the push gateway did not answer");
                        Answer::Failed
                    }
                };
                (peer, handle, answer)
            });
        }
        Ok(())
    }

    fn save(&self, journal: &mut Journal) -> Result<(), Error> {
        let bytes = encode(&self.devices.registrations()).map_err(|_| Error::PushRegistrations)?;
        journal.append_with_private(&[], Some(airc_store::Change::Put(KEY, &bytes)))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::SuiteId;

    use super::*;

    fn key(byte: u8) -> PublicKey {
        PublicKey::new(SuiteId(1), vec![byte; 32])
    }

    fn peer(byte: u8) -> PeerId {
        PeerId(vec![byte; 32])
    }

    fn channel(byte: u8) -> ChannelId {
        ChannelId::Group(airc_crypto::Digest::new(SuiteId(1), vec![byte; 32]))
    }

    fn request(device: u8, identity: u8, handle: Option<&str>) -> PushRequest {
        PushRequest {
            peer: peer(device),
            handle: handle.map(str::to_owned),
            channels: BTreeSet::from([channel(1)]),
            identities: BTreeSet::from([key(identity)]),
        }
    }

    fn due(devices: &mut Devices, now_ms: u64) -> Vec<String> {
        devices
            .due(now_ms, 9)
            .into_iter()
            .map(|(_, handle)| handle)
            .collect()
    }

    /// Stores an entry of identity 9 in channel 1.
    fn store(devices: &mut Devices, now_ms: u64) {
        devices.stored(&channel(1), &key(9), now_ms, |_| true);
    }

    #[test]
    fn a_device_that_is_away_is_pushed_to_once_until_it_is_heard_from() {
        let mut devices = Devices::default();
        assert!(devices.register(request(1, 1, Some("a")), 0));
        store(&mut devices, 10_000);
        assert!(due(&mut devices, 12_000).is_empty());
        assert_eq!(due(&mut devices, 16_000), ["a"]);
        devices.answered(&peer(1), "a", Answer::Accepted, 16_100);
        store(&mut devices, 60_000);
        assert!(due(&mut devices, 70_000).is_empty());

        devices.heard(&peer(1), 80_000);
        store(&mut devices, 90_000);
        assert_eq!(due(&mut devices, 96_000), ["a"]);
    }

    #[test]
    fn a_device_that_answers_after_an_entry_is_not_pushed_to() {
        let mut devices = Devices::default();
        devices.register(request(1, 1, Some("a")), 0);
        store(&mut devices, 10_000);
        devices.heard(&peer(1), 10_500);
        assert_eq!(
            devices.0[&peer(1)].state,
            State::Waiting { since_ms: 10_000 }
        );
        devices.heard(&peer(1), 13_000);
        assert!(due(&mut devices, 20_000).is_empty());
    }

    #[test]
    fn own_entries_other_channels_and_former_members_are_not_pushed() {
        let mut devices = Devices::default();
        devices.register(request(1, 1, Some("a")), 0);
        devices.stored(&channel(1), &key(1), 0, |_| true);
        devices.stored(&channel(2), &key(9), 0, |_| true);
        devices.stored(&channel(1), &key(9), 0, |_| false);
        assert!(due(&mut devices, 60_000).is_empty());
    }

    #[test]
    fn a_failed_request_is_retried_and_a_dead_handle_dropped() {
        let mut devices = Devices::default();
        devices.register(request(1, 1, Some("a")), 0);
        store(&mut devices, 0);
        assert_eq!(due(&mut devices, 6_000), ["a"]);
        assert!(!devices.answered(&peer(1), "a", Answer::Failed, 6_000));
        assert!(due(&mut devices, 35_000).is_empty());
        assert_eq!(due(&mut devices, 36_000), ["a"]);
        assert!(!devices.answered(&peer(1), "a", Answer::Failed, 36_000));
        assert!(due(&mut devices, 95_000).is_empty());
        assert_eq!(due(&mut devices, 96_000), ["a"]);
        assert!(!devices.answered(&peer(1), "a", Answer::Refused, 96_000));
        assert!(due(&mut devices, 96_000 + 60 * 60 * 1000 - 1).is_empty());
        assert_eq!(due(&mut devices, 96_000 + 60 * 60 * 1000), ["a"]);
        // It registered again while the old handle was tried.
        devices.register(request(1, 1, Some("b")), 96_000);
        assert!(!devices.answered(&peer(1), "a", Answer::Gone, 3_700_100));
        assert_eq!(due(&mut devices, 3_700_100), ["b"]);
        assert!(devices.answered(&peer(1), "b", Answer::Gone, 3_700_200));
        assert!(devices.0.is_empty());
    }

    #[test]
    fn an_identity_keeps_its_latest_devices_and_can_withdraw() {
        let mut devices = Devices::default();
        for device in 1..=5 {
            devices.register(request(device, 1, Some("a")), u64::from(device));
        }
        devices.register(request(6, 2, Some("a")), 6);
        let held: Vec<_> = devices.0.keys().cloned().collect();
        assert_eq!(held, [2, 3, 4, 5, 6].map(peer));
        assert!(devices.register(request(6, 2, None), 7));
        assert!(!devices.register(request(6, 2, None), 8));
        assert!(!devices.register(request(2, 1, Some("a")), 9), "unchanged");
    }

    #[test]
    fn a_gateway_is_reached_over_tls_or_on_this_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (journal, _) = Journal::open(&airc_state::Paths::at(dir.path())).unwrap();
        let open = |url| Pusher::open(url, &journal).map(|pusher| pusher.url.to_string());
        assert_eq!(
            open("https://push.example/airc/").unwrap(),
            "https://push.example/airc/v1/push"
        );
        assert_eq!(
            open("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080/v1/push"
        );
        for url in [
            "http://push.example",
            "https://user:secret@push.example",
            "https://push.example/?key=1",
            "file:///etc/passwd",
            "push.example",
        ] {
            assert!(open(url).is_err(), "{url}");
        }
    }

    #[test]
    fn registrations_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = airc_state::Paths::at(dir.path());
        let (mut journal, _) = Journal::open(&paths).unwrap();
        let mut pusher = Pusher::open("https://push.example", &journal).unwrap();
        pusher.devices.register(request(1, 1, Some("a")), 5);
        pusher.save(&mut journal).unwrap();
        drop(journal);
        let (journal, _) = Journal::open(&paths).unwrap();
        let restored = Pusher::open("https://push.example", &journal).unwrap();
        assert_eq!(
            restored.devices.registrations(),
            pusher.devices.registrations()
        );
    }
}
