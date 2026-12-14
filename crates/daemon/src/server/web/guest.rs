//! Staging and recovery under the same core lock as local admissions.
use airc_crypto::{OsEntropy, Registry};
use airc_node::SubIdentityAdmission;
use airc_proto::ParticipantKind;
use airc_web::Offer as PublicOffer;
use tokio::time::Instant;

use crate::state::NewSub;

use super::*;

impl State {
    pub(super) fn offers(&self, origin: &str) -> Vec<PublicOffer> {
        self.offers
            .iter()
            .filter(|(_, o)| o.origin == origin)
            .map(|(group, o)| PublicOffer {
                id: o.id,
                revision: o.revision,
                group: text::channel(group),
            })
            .collect()
    }

    fn capacity(&self, group: &ChannelId, at: u64) -> bool {
        self.seats.len() < 8
            && self.seats.values().filter(|s| &s.group == group).count() < 4
            && self
                .grants
                .iter()
                .filter(|t| at.saturating_sub(**t) < HOUR)
                .count()
                < 8
    }
}

impl Shared {
    pub(super) fn register_guest(
        &self,
        id: LoginId,
        offer: &PublicOffer,
        origin: &str,
        key: String,
        deadline: Instant,
    ) -> Result<(), api::Error> {
        let mut core = self.core();
        let group = channel(&offer.group)?;
        let terms = core
            .web
            .offers
            .get(&group)
            .filter(|o| {
                o.id == offer.id
                    && o.revision == offer.revision
                    && o.origin == origin
                    && o.issuer == self.main
            })
            .cloned()
            .ok_or_else(refused)?;
        if core.journal_failed
            || Instant::now() >= deadline
            || core.web.logins.contains_key(&id)
            || core.web.seats.contains_key(&id)
            || !core.web.capacity(&group, now())
        {
            return Err(refused());
        }
        core.node
            .require_lifecycle_writable(&group)
            .map_err(node_error)?;
        let (ttl, max) = core.node.sub_limits(&group).map_err(node_error)?;
        let members = core.node.members(&group).map_err(node_error)?;
        if !members.get(&self.main).is_some_and(|m| m.issuer.is_none())
            || members.values().filter(|m| m.issued_by(&self.main)).count() >= usize::from(max)
        {
            return Err(refused());
        }
        let registry = Registry::default();
        let suite = registry
            .get(self.main.suite)
            .map_err(api::Error::internal)?;
        let (secret, helper) = suite
            .sig_keygen(&mut OsEntropy)
            .map_err(api::Error::internal)?;
        let (kem_secret, kem) = suite
            .kem_keygen(&mut OsEntropy)
            .map_err(api::Error::internal)?;
        let retry = idem(None)?;
        let identity = text::identity(&helper);
        core.web.seats.insert(
            id,
            Seat {
                group: group.clone(),
                helper: helper.clone(),
                issuer: self.main.clone(),
            },
        );
        self.commit_web(&mut core)?;
        tracing::debug!(name: "web_seat_pending", "reserved a guest seat");
        // An empty chain cannot pass startup's sub-delegation check.
        let sub = NewSub {
            identity: identity.clone(),
            channel: offer.group.clone(),
            chain: String::new(),
            idem: text::hex(&retry.0),
            expires_ms: 0,
        };
        core.store.put(&self.paths, sub, &secret, &kem_secret)?;
        if Instant::now() >= deadline {
            return Err(refused());
        }
        tracing::debug!(name: "web_helper_staged", "staged a guest helper");
        let at = now();
        let admission = SubIdentityAdmission {
            secret,
            kem_secret,
            kind: ParticipantKind::Human,
            role: Role::Reader,
            lifetime_ms: terms.ttl_ms.min(ttl).min(HOUR),
        };
        let grant = core
            .node
            .admit_sub(&self.main, &group, admission, retry, at)
            .map_err(node_error)?;
        // A signed but uncommitted grant may never reach sync or a checkpoint.
        if grant.subject != helper
            || core
                .store
                .renew(
                    &self.paths,
                    &identity,
                    text::delegation(&grant.chain),
                    grant.expires_ms,
                )
                .is_err()
            || self.record(&mut core, &group, &grant, kem).is_err()
        {
            self.fail_journal(&mut core);
            return Err(compact::journal_unavailable());
        }
        tracing::debug!(name: "web_grant_committing", "committing a guest grant");
        core.web.grants.retain(|t| at.saturating_sub(*t) < HOUR);
        core.web.grants.push(at);
        core.web.logins.insert(
            id,
            Login {
                key,
                origin: terms.origin,
                group,
                helper,
                issuer: self.main.clone(),
                grant: grant.id,
                writer: false,
                expires_ms: grant.expires_ms,
                guest: Some(terms.revision),
            },
        );
        core.signing_due = true;
        self.commit_web(&mut core)?;
        tracing::debug!(name: "web_grant_committed", "committed a guest grant");
        Ok(())
    }

    pub(super) fn reconcile_guests(&self, core: &mut Core) -> Result<bool, api::Error> {
        let mut released = false;
        let orphaned: Vec<_> = core
            .web
            .seats
            .iter()
            .filter(|(id, _)| !core.web.logins.contains_key(*id))
            .map(|(id, s)| (*id, s.clone()))
            .collect();
        for (id, seat) in orphaned {
            let closed = core.node.require_lifecycle_writable(&seat.group).is_err();
            if !closed {
                // An untracked group cannot prove that the guest is gone.
                if !core.node.tracks(&seat.group) {
                    continue;
                }
                if core.node.has_member(&seat.group, &seat.helper) {
                    if seat.issuer != self.main
                        || core
                            .node
                            .revoke(&self.main, &seat.group, &seat.helper, idem(None)?, now())
                            .is_err()
                    {
                        continue;
                    }
                    core.signing_due = true;
                    // The outer flush has already recorded its batch. Keep the
                    // seat charged and persist this removal before attempting
                    // fallible key cleanup or allowing outbound delivery.
                    self.commit_web(core)?;
                    if core.node.has_member(&seat.group, &seat.helper) {
                        continue;
                    }
                }
            }
            let token = text::identity(&seat.helper);
            if let Err(error) = core.store.remove(&self.paths, |s| s == token) {
                tracing::warn!(name: "web_key_removal_pending", %error, "guest key removal pending");
                continue;
            }
            core.node.remove_identity(&seat.helper);
            core.subs.remove(&seat.helper);
            core.web.seats.remove(&id);
            released = true;
        }
        Ok(released)
    }
}
