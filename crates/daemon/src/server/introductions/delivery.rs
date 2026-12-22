//! Best effort delivery. Only the local journal decides which step is legal.
//! All caches can be lost on disconnect or restart without granting consent.
use super::{
    Core, IntroductionRecord, RecipientRequest, Response, ResponseStatus as Status, Shared, api,
    now,
};
use crate::introduction::{IntroducedPeers, IntroductionRoutes};
use airc_crypto::{Digest, PublicKey};
use airc_net::Datagram;
use airc_node::introduction::{
    Action, Challenge, Progress, SavedIntroduction, decode_contact, encode_contact,
};
use airc_proto::introduction::{
    Contact, Relay,
    delivery::{Control, Frame, Message},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const DAY: u64 = 86_400_000;
const LIMIT: usize = 1024;
type Selector = [u8; 48];

struct Attempt {
    decision: Digest,
    nonce: [u8; 32],
    until: u64,
}

#[derive(Default)]
pub(in crate::server) struct State {
    pub(in crate::server) routes: IntroductionRoutes,
    /// Endpoints of received introduced contacts, synced with while their
    /// endpoint claims are current.
    pub(in crate::server) introduced: IntroducedPeers,
    /// Counts the capabilities recorded in `routes`, which wakes a start
    /// waiting for route-hint support.
    pub(in crate::server) routes_seen: tokio::sync::watch::Sender<u64>,
    exchanges: BTreeMap<Digest, Selector>,
    challenges: BTreeMap<Digest, (Challenge, u64)>,
    attempts: BTreeMap<Digest, Attempt>,
    retries: BTreeSet<Digest>,
    after: Option<Selector>,
    refresh_pass: bool,
    next_refresh: u64,
    offers: BTreeMap<PublicKey, (u64, u8)>,
}

impl State {
    fn allow_offer(&mut self, sender: &PublicKey, at: u64) -> bool {
        self.offers.retain(|_, (until, _)| *until > at);
        if self.offers.len() >= LIMIT && !self.offers.contains_key(sender) {
            return false;
        }
        let (_, remaining) = self
            .offers
            .entry(sender.clone())
            .or_insert((at.saturating_add(3_600_000), 16));
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        true
    }
}

const ACK: &[u8] = b"received v1";
const ENDED: &[u8] = b"ended v1";

fn acknowledgement(message: &Message, committed: bool, closed: bool) -> Option<&'static [u8]> {
    match message {
        // A late receipt can still prove delivery before the deadline.
        Message::Received if committed => Some(ACK),
        Message::Ended if closed => Some(ENDED),
        _ => None,
    }
}

fn both_received(receipts: [Option<&[u8]>; 2]) -> bool {
    receipts == [Some(ACK), Some(ACK)]
}

const PRIVATE: &[u8] = b"private v1";
impl Shared {
    fn delivery(&self, core: &mut Core, id: &Digest) -> Result<Option<Vec<u8>>, api::Error> {
        let key = core
            .node
            .introduction_delivery_key(&self.main, id)
            .map_err(super::node_error)?;
        let row = core.journal.private(&key).map_err(|_| {
            self.fail_journal(core);
            super::journal_failed()
        })?;
        row.map(|row| {
            core.node
                .open_introduction_delivery(&self.main, &key, &row)
                .map_err(super::node_error)
        })
        .transpose()
    }

    fn store_delivery(&self, core: &mut Core, id: &Digest, value: &[u8]) -> Result<(), api::Error> {
        if let Some(previous) = self.delivery(core, id)? {
            if previous != value {
                return Err(api::Error::invalid("changed introduction delivery"));
            }
            return Ok(());
        }
        let key = core
            .node
            .introduction_delivery_key(&self.main, id)
            .map_err(super::node_error)?;
        let sealed = core
            .node
            .seal_introduction_delivery(&self.main, &key, value)
            .map_err(super::node_error)?;
        core.journal
            .append_with_private(&[], [airc_store::Change::Put(&key, &sealed)])
            .map_err(|_| {
                self.fail_journal(core);
                super::journal_failed()
            })?;
        self.touch();
        Ok(())
    }

    fn record_handoff(&self, core: &mut Core, id: &Digest, status: Status) -> bool {
        let Status::Received {
            identity,
            peer,
            route_hints,
        } = status
        else {
            return false;
        };
        if identity != self.main {
            return self.store_delivery(core, id, PRIVATE).is_ok();
        }
        let Ok(contact) = encode_contact(&peer, &route_hints) else {
            return false;
        };
        let stored = self.store_delivery(core, id, &contact).is_ok();
        if stored {
            self.use_introduced_contact(core, &peer, &route_hints);
        }
        stored
    }

    /// Makes an introduced contact's endpoint a sync target while its
    /// endpoint claim is current, and lets a dial reach it through the
    /// route hints it carried when no other address for it is known.
    /// Without a hinted route, discovery finds the address.
    pub(in crate::server) fn use_introduced_contact(
        &self,
        core: &mut Core,
        peer: &Contact,
        route_hints: &[String],
    ) {
        let endpoint = airc_net::PeerId(peer.route.node_id.clone());
        let known = self.transport.has_address(&endpoint);
        if let Some(route) =
            core.introductions
                .introduced
                .receive(peer, route_hints, &self.relays, known, now())
        {
            let _ = self.transport.add_private_peer(&route);
        }
    }

    /// Uses the introduced contacts this daemon holds, as
    /// [`Self::use_introduced_contact`] does: the primary identity's
    /// handoffs, and the contact installed for a private identity. Run
    /// once at start.
    pub(in crate::server) fn use_introduced_contacts(&self, core: &mut Core) {
        if let Ok(key) = core.node.private_contact_selector(&self.main)
            && let Ok(Some(row)) = core.journal.private(&key)
            && let Ok((peer, route_hints)) = core.node.open_private_contact(&self.main, &row)
        {
            self.use_introduced_contact(core, &peer, &route_hints);
        }
        let Ok(reader) = core.node.introduction_reader(&self.main) else {
            return;
        };
        let mut after = None;
        let mut handoffs = Vec::new();
        loop {
            let Ok(Ok(page)) = core.journal.introduction_page(&reader, after.as_ref()) else {
                break;
            };
            for record in page.records {
                if let IntroductionRecord::Recipient(handle) = record {
                    handoffs.push(handle.id().clone());
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        drop(reader);
        for id in handoffs {
            if let Ok(Some(bytes)) = self.delivery(core, &id)
                && bytes != PRIVATE
                && let Ok((peer, route_hints)) = decode_contact(&bytes)
            {
                self.use_introduced_contact(core, &peer, &route_hints);
            }
        }
    }

    pub(super) fn handoff(
        &self,
        core: &mut Core,
        handle: &RecipientRequest,
    ) -> Result<Option<api::IntroductionHandoff>, api::Error> {
        let Some(bytes) = self.delivery(core, handle.id())? else {
            return Ok(None);
        };
        let request = super::text::hex(&handle.journal_key());
        if bytes == PRIVATE {
            return Ok(
                (now() < handle.request().expires_ms).then_some(api::IntroductionHandoff {
                    request,
                    contact: None,
                    endpoint: None,
                    route_hints: Vec::new(),
                }),
            );
        }
        let (peer, route_hints) = decode_contact(&bytes).map_err(api::Error::internal)?;
        let contact = super::text::contact(&peer.route.identity, &peer.kem_key, &[]);
        let endpoint = (peer.route.not_after_ms > now())
            .then(|| super::text::peer(&airc_net::PeerId(peer.route.node_id)));
        Ok(Some(api::IntroductionHandoff {
            request,
            contact: Some(contact),
            endpoint,
            route_hints,
        }))
    }

    pub(super) fn delivered(&self, core: &mut Core, saved: &SavedIntroduction) -> bool {
        saved.committed && {
            let receipts = saved
                .requests
                .each_ref()
                .map(|id| self.delivery(core, id.as_ref()?).ok().flatten());
            both_received(receipts.each_ref().map(Option::as_deref))
        }
    }
    fn post_introduction(&self, core: &mut Core, to: &PublicKey, id: &Digest, msg: Message) {
        if !core.journal_failed
            && let Some(route) = core.introductions.routes.get(to)
        {
            let _ = core
                .node
                .send_introduction_frame(&self.main, route, id, msg, now());
        }
    }

    fn resume(
        &self,
        core: &mut Core,
        saved: &SavedIntroduction,
        action: Action<'_>,
    ) -> Result<Progress, api::Error> {
        let result = core
            .journal
            .resume_introduction(&mut core.node, saved, action, now());
        self.introduction_result(core, result)
    }

    pub(in crate::server) fn drive_introductions(&self, core: &mut Core, refresh: bool, at: u64) {
        if core.journal_failed {
            return;
        }
        let state = &mut core.introductions;
        state.routes.expire(at);
        state.attempts.retain(|_, a| a.until > at);
        state.challenges.retain(|_, (_, until)| *until > at);
        for peer in self.transport.connected() {
            if !self.owner_only(core, &peer)
                && (refresh
                    || !core
                        .introductions
                        .routes
                        .routes()
                        .any(|cap| cap.route.node_id == peer.0))
            {
                let _ = core.node.advertise_introductions(&self.main, &peer, at);
            }
        }
        let Ok(reader) = core.node.introduction_reader(&self.main) else {
            return;
        };
        // A periodic tick can always fall on the same page. Schedule
        // recovery across a complete scan so later pages cannot starve.
        let state = &mut core.introductions;
        if state.after.is_none() {
            state.refresh_pass = at >= state.next_refresh;
            if state.refresh_pass {
                state.next_refresh = at.saturating_add(20_000);
            }
        }
        let recover = state.refresh_pass;
        let page = core
            .journal
            .introduction_page(&reader, state.after.as_ref());
        let Ok(page) = self.introduction_result(core, page) else {
            return;
        };
        core.introductions.after = page.next;
        for record in page.records {
            if core.journal_failed {
                break;
            }
            match record {
                IntroductionRecord::Coordinator(saved) => self.retry_exchange(core, &saved, at),
                IntroductionRecord::Recipient(handle) => {
                    if !matches!(self.delivery(core, handle.id()), Ok(None)) {
                        continue;
                    }
                    let status = self.respond(core, &handle, Response::Receive);
                    if let Ok(Status::Accepted { released, .. }) = status {
                        if released
                            && let Ok(received) =
                                self.respond(core, &handle, Response::RecoverContact)
                            && self.record_handoff(core, handle.id(), received)
                        {
                            continue;
                        }
                        if recover {
                            self.post_introduction(
                                core,
                                &handle.request().introducer,
                                handle.id(),
                                Message::Retry,
                            );
                        }
                    }
                    if matches!(status, Ok(Status::RefusalPending))
                        && at < handle.request().expires_ms.saturating_add(DAY)
                        && (at < handle.request().expires_ms || recover)
                        && let Ok(Status::Decision(d) | Status::Withdrawing(d)) =
                            self.respond(core, &handle, Response::Decline)
                    {
                        self.post_introduction(
                            core,
                            &handle.request().introducer,
                            handle.id(),
                            Message::Answer(d),
                        );
                    }
                }
            }
        }
    }

    fn retry_exchange(&self, core: &mut Core, saved: &SavedIntroduction, at: u64) {
        let state = &mut core.introductions;
        if state.exchanges.len() + 2 > LIMIT {
            state.exchanges.clear()
        }
        for id in saved.requests.iter().flatten() {
            state.exchanges.insert(id.clone(), saved.journal_key());
        }
        let retry = saved.requests[0]
            .as_ref()
            .is_some_and(|id| state.retries.remove(id));
        if saved.closed.is_some() && at >= saved.expires_ms
            || (!retry && self.delivered(core, saved))
        {
            return;
        }
        if at < saved.expires_ms
            && saved.closed.is_none()
            && !saved.committed
            && saved.recipients.iter().any(|key| {
                !core
                    .introductions
                    .routes
                    .get(key)
                    .is_some_and(|route| core.node.introduction_route(&self.main, route, at))
            })
        {
            return;
        }
        let send = |core: &mut Core, i: usize, msg| {
            if let Some(id) = &saved.requests[i] {
                self.post_introduction(core, &saved.recipients[i], id, msg)
            }
        };
        match self.resume(core, saved, Action::Resume) {
            Ok(Progress::First(r)) => send(core, 0, Message::Offer(r)),
            Ok(Progress::Second(r)) => send(core, 1, Message::Offer(r)),
            Ok(Progress::Committed(_)) => {
                for i in 0..2 {
                    send(core, i, Message::Ready)
                }
            }
            Ok(Progress::Closed(_)) if at < saved.expires_ms => {
                for (i, request) in saved.requests.iter().enumerate() {
                    if request
                        .as_ref()
                        .is_some_and(|id| matches!(self.delivery(core, id), Ok(None)))
                    {
                        send(core, i, Message::Closed)
                    }
                }
            }
            _ => {}
        }
    }

    pub(in crate::server) fn receive_introduction(
        &self,
        core: &mut Core,
        packet: &Datagram,
        at: u64,
    ) {
        if core.journal_failed {
            return;
        }
        let frame = core.node.open_introduction_frame(&self.main, packet, at);
        match frame {
            Ok(Frame::Advertise(cap)) => {
                let state = &mut core.introductions;
                if state.routes.len() < LIMIT || state.routes.contains(&cap.route.identity) {
                    let reply = state.routes.observe(cap, at);
                    state
                        .routes_seen
                        .send_modify(|seen| *seen = seen.wrapping_add(1));
                    if reply {
                        let _ = core
                            .node
                            .advertise_introductions(&self.main, &packet.from, at);
                    }
                }
            }
            Ok(Frame::Sealed(control))
                if core
                    .introductions
                    .routes
                    .get(&control.sender)
                    .is_some_and(|cap| {
                        cap.route.node_id == packet.from.0 && cap.route.not_after_ms > at
                    }) =>
            {
                match control.message {
                    Message::Challenge(..)
                    | Message::Checked(_)
                    | Message::Answer(_)
                    | Message::Forward(_)
                    | Message::Retry
                    | Message::Ended
                    | Message::Received => {
                        self.coordinate_packet(core, control, at);
                    }
                    _ => self.recipient_packet(core, control, at),
                }
            }
            _ => {}
        }
    }

    fn recipient_packet(&self, core: &mut Core, control: Control, at: u64) {
        let Control {
            sender,
            request: id,
            message,
            ..
        } = control;
        let selector = RecipientRequest::selector(&id);
        let Ok(row) = core.journal.private(&selector) else {
            self.fail_journal(core);
            return;
        };
        if let Message::Offer(signed) = message {
            let Ok(handle) = RecipientRequest::new(signed, &self.main, core.node.registry()) else {
                return;
            };
            if handle.id() != &id
                || handle.request().introducer != sender
                || handle.request().expires_ms <= at
                || handle.request().expires_ms > at.saturating_add(DAY + 60_000)
                || (row.is_none() && !core.introductions.allow_offer(&sender, at))
            {
                return;
            }
            match self.respond(core, &handle, Response::Receive) {
                Ok(Status::Waiting) if row.is_none() => self.touch(),
                Ok(Status::Accepted { .. }) => {
                    if let Ok(Status::Decision(answer)) =
                        self.respond(core, &handle, Response::ResumeDecision)
                    {
                        self.post_introduction(core, &sender, &id, Message::Answer(answer));
                    }
                }
                _ => {}
            }
            return;
        }
        let Some(row) = row else { return };
        let Ok(handle) = core
            .node
            .recover_introduction_request(&self.main, &selector, &row)
        else {
            return;
        };
        if handle.id() != &id || handle.request().introducer != sender {
            return;
        }
        let respond = |core: &mut Core, action| self.respond(core, &handle, action);
        let reply = match message {
            Message::Receipt(receipt) => {
                if matches!(
                    respond(core, Response::Acknowledge(&receipt)),
                    Ok(Status::Acknowledged(_))
                ) {
                    self.touch()
                }
                return;
            }
            Message::Closed => {
                if !matches!(respond(core, Response::End), Ok(Status::Closed)) {
                    return;
                }
                self.touch();
                Message::Ended
            }
            Message::Ready => {
                let Ok(Status::Accepted {
                    released, decision, ..
                }) = respond(core, Response::Receive)
                else {
                    return;
                };
                if released
                    && let Ok(status) = respond(core, Response::RecoverContact)
                    && self.record_handoff(core, &id, status)
                {
                    self.post_introduction(core, &sender, &id, Message::Received);
                }
                let pending = &mut core.introductions.challenges;
                if pending.len() >= LIMIT || pending.contains_key(&id) {
                    return;
                }
                let Ok(challenge) = core.node.introduction_challenge() else {
                    return;
                };
                let nonce = challenge.nonce();
                pending.insert(id.clone(), (challenge, at.saturating_add(10_000)));
                Message::Challenge(decision, nonce)
            }
            Message::Check(binding, challenge) => {
                let Ok(Status::Revalidated(proof)) = respond(
                    core,
                    Response::Revalidate {
                        binding: &binding,
                        challenge: &challenge,
                    },
                ) else {
                    return;
                };
                Message::Checked(proof)
            }
            Message::Confirm(binding, proof) => {
                let Some((challenge, until)) = core.introductions.challenges.remove(&id) else {
                    return;
                };
                if until <= at {
                    return;
                }
                let Ok(Status::Outbound(relay)) = respond(
                    core,
                    Response::Release {
                        binding: &binding,
                        proof: &proof,
                        challenge,
                    },
                ) else {
                    return;
                };
                let Ok(bytes) = relay.to_bytes() else { return };
                Message::Forward(bytes)
            }
            Message::Deliver(bytes) => {
                let Ok(relay) = Relay::from_bytes(&bytes) else {
                    return;
                };
                let Ok(status) = respond(core, Response::Deliver(&relay)) else {
                    return;
                };
                if !self.record_handoff(core, &id, status) {
                    return;
                }
                Message::Received
            }
            _ => return,
        };
        self.post_introduction(core, &sender, &id, reply);
    }

    fn coordinate_packet(&self, core: &mut Core, control: Control, at: u64) {
        let Control {
            sender,
            request: id,
            message,
            ..
        } = control;
        let Some(key) = core.introductions.exchanges.get(&id).copied() else {
            return;
        };
        let row = match core.journal.private(&key) {
            Ok(Some(row)) => row,
            Ok(None) => return,
            Err(_) => {
                self.fail_journal(core);
                return;
            }
        };
        let Ok(reader) = core.node.introduction_reader(&self.main) else {
            return;
        };
        let Ok(Some(IntroductionRecord::Coordinator(saved))) = reader.identify(&key, &row) else {
            return;
        };
        let Some(i) = saved.requests.iter().position(|r| r.as_ref() == Some(&id)) else {
            return;
        };
        if sender != saved.recipients[i] {
            return;
        }
        if let Message::Answer(answer) = message {
            let Ok(open) = answer.open(core.node.registry()) else {
                return;
            };
            if open.value.request != id || open.value.recipient != sender {
                return;
            }
            let action = if open.value.acceptance.is_some() {
                Action::Answer(&answer)
            } else {
                Action::Refuse(&answer)
            };
            let updated = self.resume(core, &saved, action);
            if let Ok(progress) = updated {
                if let Progress::Receipt(receipt) = progress {
                    self.post_introduction(core, &sender, &id, Message::Receipt(receipt))
                }
                self.touch()
            }
            return;
        }
        if let Some(marker) = acknowledgement(&message, saved.committed, saved.closed.is_some()) {
            let _ = self.store_delivery(core, &id, marker);
            return;
        }
        if matches!(message, Message::Retry)
            && saved.committed
            && saved.closed.is_none()
            && at < saved.expires_ms
        {
            if let Some(first) = &saved.requests[0]
                && core.introductions.retries.len() < LIMIT
            {
                core.introductions.retries.insert(first.clone());
            }
            return;
        }
        let Some(other) = &saved.requests[1 - i] else {
            return;
        };
        let Ok(Progress::Committed(pair)) = self.resume(core, &saved, Action::Resume) else {
            return;
        };
        let reply = match message {
            Message::Challenge(decision, nonce) => {
                let Ok(binding) = pair[i].open(core.node.registry()) else {
                    return;
                };
                if binding.value.decision != decision || core.introductions.attempts.len() >= LIMIT
                {
                    return;
                }
                let action = Action::Confirm {
                    decision: &decision,
                    challenge: nonce,
                    revalidation: None,
                };
                let Ok(Progress::Revalidate { binding, challenge }) =
                    self.resume(core, &saved, action)
                else {
                    return;
                };
                core.introductions.attempts.insert(
                    other.clone(),
                    Attempt {
                        decision,
                        nonce,
                        until: at.saturating_add(10_000),
                    },
                );
                Message::Check(binding, challenge)
            }
            Message::Checked(check) => {
                let Some(attempt) = core.introductions.attempts.remove(&id) else {
                    return;
                };
                if attempt.until <= at {
                    return;
                }
                let action = Action::Confirm {
                    decision: &attempt.decision,
                    challenge: attempt.nonce,
                    revalidation: Some(&check),
                };
                let Ok(Progress::Confirmed { binding, proof }) = self.resume(core, &saved, action)
                else {
                    return;
                };
                Message::Confirm(binding, proof)
            }
            Message::Forward(bytes) if Relay::from_bytes(&bytes).is_ok() => Message::Deliver(bytes),
            _ => return,
        };
        self.post_introduction(core, &saved.recipients[1 - i], other, reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_both_legs_after_commitment_is_not_contact_delivery() {
        let closed = acknowledgement(&Message::Ended, true, true);
        let received = acknowledgement(&Message::Received, true, true);
        assert!(closed.is_some());
        assert!(!both_received([closed, closed]));
        assert!(!both_received([received, closed]));
        assert!(both_received([received, received]));
        assert_eq!(acknowledgement(&Message::Received, false, true), None);
        assert_eq!(acknowledgement(&Message::Ended, true, false), None);
    }
}
