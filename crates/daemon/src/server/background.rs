//! Work the daemon does outside requests: datagrams received, and on its
//! schedule sync rounds, successions, admission through issued
//! invitations, and repeated join requests.

use std::time::Instant;

use airc_crypto::PublicKey;
use airc_net::Datagram;
use airc_node::Node;
use airc_proto::HistoryAccess;

use super::{Core, Shared, idem, now, profile, text};

/// Ticks between sync rounds with every known peer.
const SYNC_EVERY: u32 = 4;
/// Ticks between writes of when peers were last connected: a minute.
const RECORD_CONTACTS_EVERY: u32 = 120;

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
        let mut core = self.core();
        let started = Instant::now();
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

    /// Advances the node for tick number `ticks` and runs the work due at
    /// it. True after a sync round, when removed helpers are swept.
    pub(super) fn tick(&self, ticks: u32) -> bool {
        let mut core = self.core();
        let revision = revisions(&core.node);
        core.node.tick(now());
        if revisions(&core.node) != revision {
            self.touch();
        }
        // At most one frame every five seconds per endpoint: a new
        // connection gets the name within a tick.
        for peer in self.transport.connected() {
            core.node.announce_name(&peer, now());
        }
        let sync = ticks.is_multiple_of(SYNC_EVERY);
        if sync {
            let mut peers = self.peers(&core);
            peers.extend(
                self.transport
                    .set_mailbox_routes(core.node.sponsored_mailbox_routes()),
            );
            core.node
                .set_mailbox_peer_keys(self.transport.proven_peer_keys());
            for peer in &peers {
                let _ = core.node.sync(peer, now());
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
            let Core {
                node, owner_routes, ..
            } = &mut *core;
            for peer in owner_routes.difference(&peers) {
                let _ = node.sync_owner_contact(peer, now());
            }
            self.drive_introductions(&mut core, ticks.is_multiple_of(SYNC_EVERY * 10), now());
            self.rejoin(&mut core);
            self.forget_join_observations(&mut core);
            core.lifecycle_uploads.expire(Instant::now());
        }
        if ticks.is_multiple_of(SYNC_EVERY * 3) {
            for peer in self.transport.connected() {
                core.node.announce_release(&peer);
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
    pub(super) fn rejoin(&self, core: &mut Core) {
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
            let _ = core.node.request_join_until(
                &me,
                &invite.addr.peer,
                &invite.channel,
                invite.secret,
                invite.expires_ms,
                now(),
            );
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
