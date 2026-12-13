//! Work the daemon does outside requests: datagrams received, and on its
//! schedule sync rounds, successions, admission through issued
//! invitations, and repeated join requests.

use std::time::Instant;

use airc_crypto::PublicKey;
use airc_net::{Datagram, PeerId};
use airc_node::Node;
use airc_proto::HistoryAccess;

use super::{Core, Shared, TICK, idem, now, profile, text};
use tokio::time::Instant as Deadline;

/// Ticks between maintenance rounds, including active sync.
const SYNC_EVERY: u32 = 4;
/// Ticks between writes of when peers were last connected: a minute.
const RECORD_CONTACTS_EVERY: u32 = 120;
/// After three unchanged rounds, batch established peers with release announcements.
const QUIET_ROUNDS: u32 = 3;
const RELEASE_EVERY: u32 = SYNC_EVERY * 3;

/// Only skip the intervening node ticks. Every maintenance boundary still
/// runs, so joins, profile publication, signing and cleanup keep their phase.
pub(super) struct Schedule {
    ticks: u32,
    next: Deadline,
    quiet_rounds: u32,
}

impl Schedule {
    pub(super) fn new() -> Self {
        Self {
            ticks: 0,
            next: Deadline::now(),
            quiet_rounds: 0,
        }
    }

    pub(super) fn quiet(&self) -> bool {
        self.quiet_rounds >= QUIET_ROUNDS
    }

    pub(super) fn deadline(&self) -> Deadline {
        if self.quiet() {
            self.next + TICK * (SYNC_EVERY - 1)
        } else {
            self.next
        }
    }

    pub(super) fn wake(&mut self, now: Deadline) {
        // Return to the next half-second boundary without replaying missed
        // ticks or postponing the maintenance round that was already due.
        if self.quiet() {
            for _ in 1..SYNC_EVERY {
                if self.next >= now {
                    break;
                }
                self.ticks = self.ticks.wrapping_add(1);
                self.next += TICK;
            }
        }
        self.quiet_rounds = 0;
    }

    fn advance(&mut self, now: Deadline, active: bool) {
        let due = self.deadline();
        self.ticks = self
            .ticks
            .wrapping_add(if self.quiet() { SYNC_EVERY } else { 1 });
        self.next = if due + TICK <= now {
            now + TICK
        } else {
            due + TICK
        };
        if active {
            self.quiet_rounds = 0;
        } else if self.ticks.is_multiple_of(SYNC_EVERY) {
            self.quiet_rounds = (self.quiet_rounds + 1).min(QUIET_ROUNDS);
        }
    }

    fn full_sync(&self) -> bool {
        !self.quiet() || self.ticks.is_multiple_of(RELEASE_EVERY)
    }
}

/// What clients read from the node apart from channels: version
/// observations and advertised names. A change moves the change counter.
fn revisions(node: &Node) -> (u64, u64) {
    (node.version_revision(), node.name_revision())
}

impl Shared {
    /// Hands `datagram` to the node: an endpoint reached only as an owner
    /// contact is limited to owner contact traffic. The time the node takes,
    /// verification included and whether it accepts the input or not, is
    /// charged to the sending endpoint's work allowance (ADR 0038).
    pub(super) fn receive(&self, datagram: &Datagram, peer_key: Option<PublicKey>) {
        // Read before the core lock: the outbox is never locked inside it.
        let waiting = self
            .outbox
            .lock()
            .expect("outbox")
            .bulk_waiting(&datagram.from);
        let mut core = self.core();
        let started = Instant::now();
        core.node.set_bulk_waiting(&datagram.from, waiting);
        let first = core.node.pending_records().len();
        let revision = revisions(&core.node);
        if self.owner_only(&core, &datagram.from) {
            core.node.handle_owner_contact(datagram, now());
        } else if airc_proto::introduction::delivery::Frame::recognizes(&datagram.bytes) {
            self.receive_introduction(&mut core, datagram, now());
        } else {
            core.node
                .handle_with_peer_key(datagram, peer_key, now(), || {
                    self.transport.has_address(&datagram.from)
                });
        }
        if revisions(&core.node) != revision {
            self.touch();
        }
        self.inspection.received(
            &datagram.from,
            &datagram.bytes,
            first..core.node.pending_records().len(),
        );
        drop(core);
        self.transport.charge(&datagram.from, started.elapsed());
    }

    /// Only a live connection needs a sync frame. The transport can start
    /// a handshake without asking the node to build or queue any payload.
    pub(super) fn connected_or_dial(&self, peer: &PeerId, at: Instant) -> bool {
        self.transport
            .connect_for_sync(peer, at, self.peer_retry_max_secs, &self.sync_ready)
    }

    pub(super) fn request_sync(
        &self,
        core: &mut Core,
        peer: &PeerId,
        at: u64,
    ) -> airc_node::Result<()> {
        if self.connected_or_dial(peer, Instant::now()) {
            core.node.sync(peer, at)?;
        }
        Ok(())
    }

    /// Recheck the live route and proof at delivery. Several completions can
    /// share one core lock and the event loop's journal flush.
    pub(super) fn sync_admitted(&self, ready: &mut Vec<PeerId>) {
        let mut core = self.core();
        core.node
            .set_mailbox_peer_keys(self.transport.proven_peer_keys());
        let at = now();
        for peer in ready.drain(..) {
            if self.transport.peer_connection(&peer).is_none() {
                continue;
            }
            if self.owner_only(&core, &peer) {
                let _ = core.node.sync_owner_contact(&peer, at);
            } else {
                let _ = core.node.sync(&peer, at);
            }
        }
    }

    /// Returns true on a maintenance round, when helpers are swept.
    pub(super) fn tick(&self, schedule: &mut Schedule, changed: bool) -> bool {
        let mut core = self.core();
        let revision = revisions(&core.node);
        let at = now();
        let idle_until = at.saturating_add((TICK * SYNC_EVERY).as_millis() as u64);
        let urgent = core.node.tick_with_idle_deadline(at, idle_until);
        if revisions(&core.node) != revision {
            self.touch();
        }
        let active = changed
            || urgent
            || !core.saved.joins.is_empty()
            || core.compact.pending_channels().next().is_some()
            || !core.node.pending_records().is_empty();
        let round = schedule.deadline().into_std();
        schedule.advance(Deadline::now(), active);
        let ticks = schedule.ticks;
        let mut connected = self.transport.connected();
        for peer in &connected {
            core.node.announce_name(peer, at);
        }
        let sync = ticks.is_multiple_of(SYNC_EVERY);
        if sync {
            connected.sort_unstable();
            let ready = |peer: &PeerId| {
                connected.binary_search(peer).is_ok() || self.connected_or_dial(peer, round)
            };
            let mut peers = self.peers_with_connections(&core, connected.iter().cloned());
            let mailboxes = self
                .transport
                .set_mailbox_routes(core.node.sponsored_mailbox_routes());
            peers.extend(mailboxes.iter().cloned());
            // Route owner-only exchanges before filtering out disconnected
            // peers, so no endpoint is dialled twice in the same round.
            let Core {
                node, owner_routes, ..
            } = &mut *core;
            for peer in owner_routes.difference(&peers).filter(|peer| ready(peer)) {
                let _ = node.sync_owner_contact(peer, at);
            }
            // Detached lifecycle claims below also need a live connection.
            peers.retain(ready);
            core.node
                .set_mailbox_peer_keys(self.transport.proven_peer_keys());
            // Keep the normal cadence for discovery, mailbox delivery and
            // owner exchanges. Inbound rounds are always answered immediately.
            for peer in &peers {
                if schedule.full_sync()
                    || connected.binary_search(peer).is_err()
                    || !core
                        .node
                        .peer_sync_version(peer)
                        .is_some_and(airc_proto::supports_wire_version)
                    || core.owner_routes.contains(peer)
                    || mailboxes.contains(peer)
                {
                    let _ = core.node.sync(peer, at);
                }
            }
            // Repeat detached claims every ten seconds, independently of
            // proof acknowledgements and without signing on peer demand.
            if ticks.is_multiple_of(SYNC_EVERY * 5) && !peers.is_empty() {
                let archives: Vec<_> = core
                    .node
                    .closed_channels()
                    .filter(|channel| core.node.archive_revision(channel).is_some())
                    .cloned()
                    .collect();
                let reclaimed: Vec<_> = core
                    .reclaimed_history
                    .iter()
                    .filter(|channel| core.deletion_reclaimed(channel))
                    .cloned()
                    .collect();
                let Core { node, identity, .. } = &mut *core;
                for channel in archives {
                    node.send_archive_claim(&channel, &identity.public, &peers, now());
                }
                for channel in reclaimed {
                    node.send_deletion_claim(&channel, &identity.public, &peers, now());
                }
            }
            self.drive_introductions(&mut core, ticks.is_multiple_of(SYNC_EVERY * 10), now());
            self.rejoin(&mut core, round);
            self.forget_join_observations(&mut core);
            core.lifecycle_uploads.expire(Instant::now());
        }
        if ticks.is_multiple_of(RELEASE_EVERY) {
            for peer in &connected {
                core.node.announce_release(peer);
            }
            self.tend_successions(&mut core);
            if core
                .history_export
                .as_ref()
                .is_some_and(|held| held.expired(now()))
            {
                core.history_export = None;
            }
        }
        if ticks.is_multiple_of(profile::PUBLISH_EVERY) {
            self.publish_profile(&mut core, true);
        }
        if ticks.is_multiple_of(RECORD_CONTACTS_EVERY) {
            self.record_contacts(&mut core);
            core.signing_due = true;
        }
        sync
    }

    /// After a successful journal flush: lowers the recorded positions the
    /// owner released, and records the node's own positions in
    /// `signing.json` when due and changed, for the signing hold of a later
    /// start (ADR 0037). Never after a failed journal write.
    pub(super) fn record_signing(&self, core: &mut Core) {
        if core.journal_failed {
            return;
        }
        let released = std::mem::take(&mut core.signing_released);
        if let Err(error) = crate::state::signing::lower(&self.paths, &core.node, &released) {
            tracing::warn!(%error, "signing marker not lowered after a release");
        }
        if !std::mem::take(&mut core.signing_due) {
            return;
        }
        let Core {
            node,
            signing_recorded,
            ..
        } = core;
        if let Err(error) = crate::state::signing::record(&self.paths, node, signing_recorded) {
            tracing::warn!(%error, "signing marker not written");
        }
    }

    /// Keeps the successions this replica applied going: tracks each
    /// undisputed successor, starts it when this identity holds its
    /// creator seat, and delivers the source's history keys this identity
    /// holds to the successor's other seats. Each step is idempotent.
    pub(super) fn tend_successions(&self, core: &mut Core) {
        let at = now();
        for (source, succession) in core.node.successions() {
            if succession.disputed
                || core
                    .node
                    .require_lifecycle_writable(&succession.successor)
                    .is_err()
            {
                continue;
            }
            core.node.join(&succession.successor);
            let token = text::channel(&succession.successor);
            if !core.saved.channels.contains(&token) {
                core.saved.channels.push(token);
                core.store_saved_or_warn(&self.paths, "successor channel");
            }
            if let Err(error) = core.node.activate_successor(&self.me, &source, at) {
                tracing::debug!(%error, "successor not started");
            }
            for seat in core.node.successor_seats(&source) {
                if seat != self.me {
                    // A holder that is no member of the successor yet, or
                    // holds no source key, delivers nothing.
                    let _ = core.node.deliver_history(&self.me, &source, &seat, at);
                }
            }
        }
    }

    /// Admits the identities whose join requests name an invitation this
    /// daemon still honours.
    pub(super) fn admit(&self) {
        let mut core = self.core();
        let requests = core.node.take_join_requests();
        if requests.is_empty() {
            return;
        }
        let at = now();
        let mut changed = false;
        for (peer, request) in requests {
            let channel = text::channel(&request.channel);
            if core
                .node
                .require_lifecycle_writable(&request.channel)
                .is_err()
            {
                if let Some(expires) = core.saved.closed_invitation(&channel, &request.secret, at) {
                    core.node
                        .offer_lifecycle_to_invitee(&peer, &request.channel, expires, at);
                }
                continue;
            }
            let Some(index) = core.saved.live_invitation(&channel, &request.secret, at) else {
                continue;
            };
            let Ok(members) = core.node.members(&request.channel) else {
                continue;
            };
            // An invitation does not bring back an identity the channel
            // removed; that takes a grant.
            if members.contains_key(&request.identity)
                || core
                    .node
                    .removed(&request.channel, &request.identity)
                    .unwrap_or(true)
            {
                continue;
            }
            let invite = core.saved.invites[index].clone();
            let Ok(key) = idem(None) else {
                continue;
            };
            let granted = core.node.grant(
                &self.me,
                &request.channel,
                airc_node::MemberAdmission {
                    subject: &request.identity,
                    kem_key: &request.kem_key,
                    chain: &request.chain,
                    role: if invite.writer {
                        airc_proto::Role::Writer
                    } else {
                        airc_proto::Role::Reader
                    },
                    history: if invite.full_history {
                        HistoryAccess::Full
                    } else {
                        HistoryAccess::FromGrant
                    },
                },
                key,
                at,
            );
            if granted.is_ok() {
                core.saved.invites[index].uses -= 1;
                changed = true;
            }
        }
        if changed {
            core.saved
                .invites
                .retain(|i| i.uses > 0 && i.expires_ms > at);
            core.store_saved_or_warn(&self.paths, "issued invitations");
        }
    }

    /// Repeats the join requests not yet answered and forgets the answered
    /// ones.
    fn rejoin(&self, core: &mut Core, round: Instant) {
        core.node.reset_invitation_lifecycle_expectations();
        if core.saved.joins.is_empty() {
            return;
        }
        let me = self.me.clone();
        let before = core.saved.joins.len();
        let mut pending = Vec::new();
        for token in std::mem::take(&mut core.saved.joins) {
            let Some(invite) = text::parse_invite(&token) else {
                continue;
            };
            let member = core
                .node
                .members(&invite.channel)
                .is_ok_and(|members| members.contains_key(&me));
            if member
                || invite.expires_ms <= now()
                || core
                    .node
                    .require_lifecycle_writable(&invite.channel)
                    .is_err()
            {
                continue;
            }
            if self.connected_or_dial(&invite.addr.peer, round) {
                let _ = core.node.request_join_until(
                    &me,
                    &invite.addr.peer,
                    &invite.channel,
                    invite.secret,
                    invite.expires_ms,
                    now(),
                );
            } else {
                // A delayed reply to an earlier request still has its
                // verified issuer route while the invitation is pending.
                core.node.expect_invitation_lifecycle(
                    &invite.addr.peer,
                    &invite.channel,
                    invite.expires_ms,
                    now(),
                );
            }
            pending.push(token);
        }
        let changed = pending.len() != before;
        core.saved.joins = pending;
        if changed {
            core.store_saved_or_warn(&self.paths, "pending joins");
            self.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_schedule() -> Schedule {
        let mut schedule = Schedule::new();
        for _ in 0..12 {
            assert!(!schedule.quiet());
            schedule.advance(schedule.deadline(), false);
        }
        assert!(schedule.quiet());
        schedule
    }

    #[test]
    fn quiet_ticks_keep_maintenance_and_batch_sync_with_releases() {
        let mut schedule = quiet_schedule();
        let start = schedule.deadline();
        for (round, ticks) in [16, 20, 24, 28, 32, 36].into_iter().enumerate() {
            let due = schedule.deadline();
            assert_eq!(
                due,
                start + std::time::Duration::from_secs(2 * round as u64)
            );
            schedule.advance(due, false);
            assert_eq!(schedule.ticks, ticks);
            assert_eq!(schedule.full_sync(), ticks == 24 || ticks == 36);
        }
    }

    #[test]
    fn changes_resume_fast_ticks_without_moving_the_next_round() {
        for elapsed in [0, 1, 499, 500, 501, 1499, 1999, 2000] {
            let mut schedule = quiet_schedule();
            let due = schedule.deadline();
            let changed = due - TICK * SYNC_EVERY + std::time::Duration::from_millis(elapsed);
            schedule.wake(changed);
            assert!(!schedule.quiet());
            assert!((changed..=changed + TICK).contains(&schedule.deadline()));
            while schedule.ticks < 16 {
                let next = schedule.deadline();
                schedule.advance(next, false);
                if schedule.ticks == 16 {
                    assert_eq!(next, due);
                    assert!(schedule.full_sync());
                }
            }
        }
    }

    #[test]
    fn a_deadline_or_concurrent_change_overrides_backoff() {
        let mut schedule = quiet_schedule();
        for _ in 0..20 {
            let due = schedule.deadline();
            schedule.advance(due, true);
            assert!(schedule.full_sync());
            assert_eq!(schedule.deadline(), due + TICK);
        }
    }
}
