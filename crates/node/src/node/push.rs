//! Push registrations: what a device asks of its mailboxes, and what a
//! mailbox was asked.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_net::PeerId;
use airc_proto::{ChannelId, PushRegistration, limits};

use super::Node;
use super::bounded::{MAX_PEERS, make_room};

/// Interval between two sendings of an unchanged registration to one mailbox.
const RESEND_MS: u64 = 60_000;
/// Sendings before [`RESEND_MS`] applies. A mailbox drops a registration
/// that arrives before the device's transport binding.
const EAGER_SENDS: u8 = 3;
/// Most registrations held until the driver takes them.
const MAX_RECEIVED: usize = 1024;

/// What the device asks for.
#[derive(Clone, PartialEq, Eq)]
struct Wish {
    handle: Option<String>,
    muted: BTreeSet<ChannelId>,
}

/// The registration last sent to one mailbox.
struct Sent {
    frame: Vec<u8>,
    at_ms: u64,
    times: u8,
}

/// A device's own wish and the requests a mailbox received.
#[derive(Default)]
pub(super) struct Push {
    wish: Option<Wish>,
    sent: BTreeMap<PeerId, Sent>,
    received: Vec<PushRequest>,
}

/// A push registration a mailbox accepted from a connected device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushRequest {
    /// The device's endpoint.
    pub peer: PeerId,
    /// Opaque handle for the push gateway, or none to withdraw.
    pub handle: Option<String>,
    /// Channels to push for, of those the mailbox serves to the device.
    pub channels: BTreeSet<ChannelId>,
    /// Identities the endpoint was bound to when it asked.
    pub identities: BTreeSet<PublicKey>,
}

impl Node {
    /// Asks every mailbox of the joined group channels to push through
    /// `handle`, except for the `muted` channels, or withdraws that when
    /// `handle` is absent. The mailboxes learn it in their next sync round.
    pub fn set_push(&mut self, handle: Option<String>, muted: BTreeSet<ChannelId>) {
        self.push.wish = Some(Wish { handle, muted });
    }

    /// Changes the muted channels of the wish set with [`Self::set_push`],
    /// if there is one.
    pub fn set_push_mutes(&mut self, muted: BTreeSet<ChannelId>) {
        if let Some(wish) = &mut self.push.wish {
            wish.muted = muted;
        }
    }

    /// The registrations a mailbox received since the last call.
    pub fn take_push_requests(&mut self) -> Vec<PushRequest> {
        std::mem::take(&mut self.push.received)
    }

    /// Whether one of `identities` is a current member of `channel`, so
    /// that a mailbox may still tell its device about new entries.
    pub fn push_allowed(&mut self, channel: &ChannelId, identities: &BTreeSet<PublicKey>) -> bool {
        self.channels
            .get_mut(channel)
            .is_some_and(|replica| replica.shared_with(identities))
    }

    /// Sends the wish to `to` if it is an authorized mailbox.
    pub(super) fn send_push_registration(&mut self, to: &PeerId, now_ms: u64) {
        if self.mailbox {
            return;
        }
        let Some(wish) = self.push.wish.clone() else {
            return;
        };
        let key = self.mailbox_peer_keys.get(to);
        let mut proof = None;
        let mut mailbox = false;
        let mut channels = Vec::new();
        for (id, replica) in &mut self.channels {
            if id.is_direct() || !replica.shared_with(self.locals.keys()) {
                continue;
            }
            let access = replica.authenticated_mailbox_access(self.transport, &to.0, key);
            if !access.is_active() {
                continue;
            }
            mailbox = true;
            proof = proof.or_else(|| access.required_proof());
            if wish.handle.is_some()
                && !wish.muted.contains(id)
                && channels.len() < limits::MAX_PUSH_CHANNELS
            {
                channels.push(id.clone());
            }
        }
        if !mailbox {
            return;
        }
        let Ok(frame) = (PushRegistration {
            handle: wish.handle,
            channels,
        })
        .to_bytes() else {
            return;
        };
        let times = match self.push.sent.get(to) {
            Some(sent) if sent.frame == frame => {
                if sent.times >= EAGER_SENDS && now_ms.saturating_sub(sent.at_ms) < RESEND_MS {
                    return;
                }
                sent.times.saturating_add(1)
            }
            _ => 1,
        };
        if !make_room(&mut self.push.sent, to, MAX_PEERS, |sent| Some(sent.at_ms)) {
            return;
        }
        self.push.sent.insert(
            to.clone(),
            Sent {
                frame: frame.clone(),
                at_ms: now_ms,
                times,
            },
        );
        self.send_bytes_with_proof(to, frame, proof);
    }

    /// Accepts a registration for the channels whose current members the
    /// sending endpoint is bound to.
    pub(super) fn receive_push_registration(
        &mut self,
        from: &PeerId,
        frame: PushRegistration,
        now_ms: u64,
    ) {
        if !self.mailbox || self.push.received.len() == MAX_RECEIVED {
            return;
        }
        let identities: BTreeSet<_> = super::sync::peer_signers(&self.peers, from, now_ms)
            .cloned()
            .collect();
        let channels: BTreeSet<_> = frame
            .channels
            .into_iter()
            .filter(|channel| self.push_allowed(channel, &identities))
            .collect();
        // Without a binding the sender's channels are not known yet.
        if frame.handle.is_some() && identities.is_empty() {
            return;
        }
        self.push.received.push(PushRequest {
            peer: from.clone(),
            handle: frame.handle,
            channels,
            identities,
        });
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Registry, SeededEntropy, Suite, suites::Classic};
    use airc_net::Datagram;
    use airc_proto::{IdemKey, MailboxAddress, TransportKind};

    use super::*;

    const DEVICE: u8 = 1;
    const MAILBOX: u8 = 2;

    fn peer(byte: u8) -> PeerId {
        PeerId(vec![byte; 32])
    }

    /// A device with two groups that both use the mailbox, its identity,
    /// and the groups.
    fn device() -> (Node, PublicKey, [ChannelId; 2]) {
        let mut entropy = SeededEntropy::new(b"push registration");
        let (signing, _) = Classic.sig_keygen(&mut entropy).unwrap();
        let (kem, _) = Classic.kem_keygen(&mut entropy).unwrap();
        let (_, peer_auth_key) = Classic.sig_keygen(&mut entropy).unwrap();
        let mut node = Node::new(
            Registry::default(),
            peer(DEVICE),
            TransportKind::InMemory,
            Box::new(entropy),
        );
        let me = node.add_identity(signing, kem, &[], 0).unwrap();
        let channels = [1, 2].map(|byte| {
            let channel = node
                .create_channel(&me, "group", &[], IdemKey([byte; 16]), 1)
                .unwrap();
            let address = MailboxAddress {
                peer_auth_key: peer_auth_key.clone(),
                relays: Vec::new(),
                direct: Vec::new(),
            };
            node.register_mailbox(&me, &channel, &peer(MAILBOX), Some(address))
                .unwrap();
            channel
        });
        node.take_outbound();
        (node, me, channels)
    }

    /// The registration sent to `to` at `now_ms`, if one is.
    fn sent(node: &mut Node, to: u8, now_ms: u64) -> Option<PushRegistration> {
        node.send_push_registration(&peer(to), now_ms);
        let mut frames = node.take_outbound().into_iter();
        let frame = frames
            .next()
            .map(|outbound| PushRegistration::from_bytes(&outbound.datagram.bytes).unwrap());
        assert!(frames.next().is_none());
        frame
    }

    #[test]
    fn a_device_asks_its_mailboxes_alone_and_leaves_out_muted_channels() {
        let (mut node, _, [first, second]) = device();
        assert_eq!(sent(&mut node, MAILBOX, 0), None, "it has no handle");
        node.set_push(Some("handle".into()), BTreeSet::from([first.clone()]));
        assert_eq!(sent(&mut node, 3, 0), None, "not a mailbox");
        let frame = sent(&mut node, MAILBOX, 0).unwrap();
        assert_eq!(frame.handle.as_deref(), Some("handle"));
        assert_eq!(frame.channels, std::slice::from_ref(&second));

        assert!(sent(&mut node, MAILBOX, 2_000).is_some());
        assert!(sent(&mut node, MAILBOX, 4_000).is_some());
        assert_eq!(sent(&mut node, MAILBOX, 6_000), None);
        node.set_push_mutes(BTreeSet::new());
        let frame = sent(&mut node, MAILBOX, 6_000).unwrap();
        assert_eq!(BTreeSet::from_iter(frame.channels), [first, second].into());
        node.set_push(None, BTreeSet::new());
        let withdrawal = sent(&mut node, MAILBOX, 6_000).unwrap();
        assert_eq!((withdrawal.handle, withdrawal.channels), (None, Vec::new()));
    }

    #[test]
    fn a_mailbox_accepts_a_registration_for_the_channels_of_the_bound_member() {
        let (mut node, me, [first, _]) = device();
        // The replica of a mailbox, reduced to the membership it resolves.
        node.mailbox = true;
        let unknown = ChannelId::Group(airc_crypto::Digest::new(me.suite, vec![9; 32]));
        let frame = PushRegistration {
            handle: Some("handle".into()),
            channels: vec![first.clone(), unknown],
        };
        let datagram = Datagram {
            from: peer(3),
            to: peer(DEVICE),
            bytes: frame.to_bytes().unwrap().into(),
        };
        node.handle(&datagram, 5);
        assert!(node.take_push_requests().is_empty(), "no binding yet");

        node.peers
            .entry(peer(3))
            .or_default()
            .insert(me.clone(), 10);
        node.handle(&datagram, 5);
        let expected = PushRequest {
            peer: peer(3),
            handle: Some("handle".into()),
            channels: BTreeSet::from([first]),
            identities: BTreeSet::from([me]),
        };
        assert_eq!(node.take_push_requests(), [expected]);
        node.handle(&datagram, 20);
        assert!(node.take_push_requests().is_empty(), "the binding expired");

        node.mailbox = false;
        node.handle(&datagram, 5);
        assert!(node.take_push_requests().is_empty(), "not a mailbox");
    }
}
