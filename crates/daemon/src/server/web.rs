//! Browser access is local to this journal and a specific helper grant.
use airc_crypto::PublicKey;
use airc_node::Stored;
use airc_proto::{ChannelId, MsgId, Role, decode_strict, encode};
use airc_web::{LoginId, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{Core, Shared, api, channel, compact, idem, identity_arg, node_error, now, text};
use crate::state::{self, Journal, Paths};

// The browser refuses a draft over its limit before sending it.
const _: () = assert!(airc_web::MAX_TEXT_BYTES == airc_proto::limits::MAX_TEXT_BYTES);

mod guest;
mod socket;
mod view;
pub(super) use socket::start;

const KEY: &[u8] = b"browser-access";
const HOUR: u64 = 3_600_000;

#[derive(Clone, Serialize, Deserialize)]
enum Version {
    V1(State),
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct State {
    logins: BTreeMap<LoginId, Login>,
    offers: BTreeMap<ChannelId, Offer>,
    // A seat with no login stays charged until absence of membership is confirmed.
    seats: BTreeMap<LoginId, Seat>,
    grants: Vec<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Login {
    key: String,
    origin: String,
    group: ChannelId,
    helper: PublicKey,
    issuer: PublicKey,
    grant: MsgId,
    writer: bool,
    expires_ms: u64,
    guest: Option<LoginId>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Offer {
    id: LoginId,
    revision: LoginId,
    origin: String,
    issuer: PublicKey,
    ttl_ms: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Seat {
    group: ChannelId,
    helper: PublicKey,
    issuer: PublicKey,
}

fn live_until(at: u64, login: u64, admission: u64) -> Option<u64> {
    let deadline = login.min(admission);
    (at < deadline).then_some(deadline)
}

fn origin_ok(origin: &str) -> bool {
    origin.len() <= 512
        && url::Url::parse(origin)
            .is_ok_and(|u| u.scheme() == "https" && u.origin().ascii_serialization() == origin)
}

fn refused() -> api::Error {
    api::Error::new(
        "web_refused",
        "browser registration unavailable for this admission or origin",
    )
}

impl State {
    pub(super) fn load(journal: &Journal, paths: &Paths) -> Result<Self, state::Error> {
        let Some(bytes) = journal.private(KEY)? else {
            return Ok(Self::default());
        };
        let Version::V1(value) =
            decode_strict(&bytes).map_err(|_| state::Error::Malformed(paths.journal()))?;
        Ok(value)
    }

    pub(super) fn store(
        &self,
        journal: &mut Journal,
        records: &[Stored],
    ) -> Result<(), state::Error> {
        let bytes = encode(&Version::V1(self.clone()))
            .map_err(|e| state::Error::Delegation(e.to_string()))?;
        journal.append_with_private(records, [airc_store::Change::Put(KEY, &bytes)])
    }

    pub(super) fn invalidate_all(&mut self) {
        self.logins.clear();
        self.offers.clear();
    }

    fn withdraw(&mut self, group: &ChannelId) {
        self.offers.remove(group);
        self.logins
            .retain(|_, l| l.guest.is_none() || &l.group != group);
    }
}

impl Core {
    fn browser_status(&mut self, id: &LoginId, at: u64) -> Option<Status> {
        let l = self.web.logins.get(id)?;
        if self.journal_failed || at >= l.expires_ms || l.issuer != self.identity.public {
            return None;
        }
        let held = self.subs.get(&l.helper)?;
        if held.channel != l.group
            || held.issuer != l.issuer
            || held.generation.as_ref() != Some(&l.grant)
        {
            return None;
        }
        let (generation, end) = held.effective_admission(&mut self.node, &l.helper)?;
        let expires_ms = live_until(at, l.expires_ms, end)?;
        if generation != l.grant {
            return None;
        }
        self.node.require_not_deleted(&l.group).ok()?;
        let archived = self.node.require_lifecycle_writable(&l.group).is_err();
        if archived && self.node.archive_revision(&l.group).is_none() {
            return None;
        }
        if let Some(revision) = l.guest {
            let offer = self.web.offers.get(&l.group)?;
            let seat = self.web.seats.get(id)?;
            if archived
                || revision != offer.revision
                || offer.origin != l.origin
                || offer.issuer != l.issuer
                || seat.group != l.group
                || seat.helper != l.helper
                || seat.issuer != l.issuer
            {
                return None;
            }
        }
        let role = self
            .node
            .member_role(&l.group, &l.helper)?
            .min(self.node.member_role(&l.group, &l.issuer)?);
        Some(Status {
            group: text::channel(&l.group),
            identity: text::identity(&l.helper),
            issuer: text::identity(&l.issuer),
            writer: l.writer && l.guest.is_none() && !archived && role >= Role::Writer,
            archived,
            guest: l.guest.is_some(),
            expires_ms,
        })
    }
}

impl Shared {
    fn commit_web(&self, core: &mut Core) -> Result<(), api::Error> {
        if core.journal_failed {
            return Err(compact::journal_unavailable());
        }
        let (records, ids) = core.take_stored();
        if let Err(error) = core.web.store(&mut core.journal, &records) {
            tracing::error!(%error,"browser journal write failed");
            self.fail_journal(core);
            return Err(compact::journal_unavailable());
        }
        self.recorded(core, &records, ids);
        self.touch();
        Ok(())
    }

    pub(super) fn sweep_web(&self, core: &mut Core) -> Result<(), api::Error> {
        let at = now();
        let ids: Vec<_> = core.web.logins.keys().copied().collect();
        let old = (ids.len(), core.web.offers.len());
        for id in ids {
            if core.browser_status(&id, at).is_none() {
                core.web.logins.remove(&id);
            }
        }
        core.web.offers.retain(|group, o| {
            o.issuer == self.main
                && core.node.require_lifecycle_writable(group).is_ok()
                && core.node.member_role(group, &o.issuer).is_some()
        });
        let removed = old != (core.web.logins.len(), core.web.offers.len());
        if removed {
            // Commit invalidation even when local helper cleanup has to retry.
            self.commit_web(core)?;
        }
        let released = self.reconcile_guests(core)?;
        if released {
            self.commit_web(core)?;
        }
        if (released || removed) && core.node.deleted_channels().next().is_some() {
            let bytes = encode(&Version::V1(core.web.clone())).map_err(api::Error::internal)?;
            if core.journal.replace_private_for_purge(KEY, &bytes).is_err() {
                self.fail_journal(core);
                return Err(compact::journal_unavailable());
            }
        }
        Ok(())
    }

    pub(super) fn handle_web_issue(
        &self,
        api::op::WebIssue {
            identity,
            origin,
            ttl_ms,
            public_key,
            replace,
        }: api::op::WebIssue,
    ) -> Result<Value, api::Error> {
        self.change_web(|core| {
            let helper = identity_arg(&identity, "identity")?;
            if !origin_ok(&origin)
                || !airc_web::valid_key(&public_key)
                || ttl_ms == Some(0)
                || core.web.seats.values().any(|s| s.helper == helper)
            {
                return Err(refused());
            }
            let Core { subs, node, .. } = &mut *core;
            let held = subs.get(&helper).ok_or_else(refused)?;
            let group = held.channel.clone();
            node.require_lifecycle_writable(&group)
                .map_err(node_error)?;
            let (grant, end) = held
                .effective_admission(node, &helper)
                .ok_or_else(refused)?;
            let at = now();
            if held.generation.as_ref() != Some(&grant) || held.issuer != self.main || at >= end
            {
                return Err(refused());
            }
            let expires_ms = end.min(at.saturating_add(ttl_ms.unwrap_or(u64::MAX)));
            let writer = node
                .member_role(&group, &helper)
                .ok_or_else(refused)?
                .min(node.member_role(&group, &self.main).ok_or_else(refused)?)
                >= Role::Writer;
            let id = idem(None)?.0;
            if core.web.logins.contains_key(&id) || core.web.seats.contains_key(&id) {
                return Err(refused());
            }
            if let Some(previous) = replace {
                let previous = idem(Some(&previous))?.0;
                if !core
                    .web
                    .logins
                    .get(&previous)
                    .is_some_and(|l| l.helper == helper && l.guest.is_none())
                {
                    return Err(refused());
                }
                core.web.logins.remove(&previous);
            } else if core.web.logins.len() >= 128 {
                return Err(refused());
            }
            let result = json!({"id":text::hex(&id),"expires_ms":expires_ms,"writer":writer,"channel":text::channel(&group)});
            core.web.logins.insert(
                id,
                Login {
                    key: public_key,
                    origin,
                    group,
                    helper,
                    issuer: self.main.clone(),
                    grant,
                    writer,
                    expires_ms,
                    guest: None,
                },
            );
            Ok(result)
        })
    }

    pub(super) fn handle_web_revoke(
        &self,
        api::op::WebRevoke { id }: api::op::WebRevoke,
    ) -> Result<Value, api::Error> {
        self.change_web(|core| {
            core.web.logins.remove(&idem(Some(&id))?.0);
            Ok(json!({}))
        })
    }

    pub(super) fn handle_web_offer(
        &self,
        api::op::WebOffer {
            channel: token,
            origin,
            ttl_ms,
        }: api::op::WebOffer,
    ) -> Result<Value, api::Error> {
        self.change_web(|core| {
            let group = channel(&token)?;
            core.node
                .require_lifecycle_writable(&group)
                .map_err(node_error)?;
            if !origin_ok(&origin)
                || ttl_ms == 0
                || core.node.member_role(&group, &self.main).is_none()
                || (core.web.offers.len() >= 16 && !core.web.offers.contains_key(&group))
            {
                return Err(refused());
            }
            let (limit, count) = core.node.sub_limits(&group).map_err(node_error)?;
            if count == 0 || limit == 0 {
                return Err(refused());
            }
            let ttl_ms = ttl_ms.min(limit).min(HOUR);
            let id = idem(None)?.0;
            let revision = idem(None)?.0;
            core.web.withdraw(&group);
            core.web.offers.insert(
                group,
                Offer {
                    id,
                    revision,
                    origin,
                    issuer: self.main.clone(),
                    ttl_ms,
                },
            );
            Ok(json!({"id":text::hex(&id),"channel":token,"ttl_ms":ttl_ms}))
        })
    }

    pub(super) fn handle_web_withdraw(
        &self,
        api::op::WebWithdraw { channel: token }: api::op::WebWithdraw,
    ) -> Result<Value, api::Error> {
        self.change_web(|core| {
            core.web.withdraw(&channel(&token)?);
            Ok(json!({}))
        })
    }

    pub(super) fn handle_web_list(&self) -> Result<Value, api::Error> {
        let mut core = self.core();
        self.sweep_web(&mut core)?;
        let mut entries = Vec::new();
        for (group, o) in &core.web.offers {
            entries.push(json!({"kind":"offer","id":text::hex(&o.id),"channel":text::channel(group),"origin":o.origin}));
        }
        for (id, l) in &core.web.logins {
            entries.push(json!({"kind":if l.guest.is_some(){"guest"}else{"login"},"id":text::hex(id),"channel":text::channel(&l.group),"origin":l.origin}));
        }
        Ok(json!({"entries":entries}))
    }

    /// Applies a change to the browser registrations and offers and
    /// commits it.
    fn change_web(
        &self,
        change: impl FnOnce(&mut Core) -> Result<Value, api::Error>,
    ) -> Result<Value, api::Error> {
        let mut core = self.core();
        self.sweep_web(&mut core)?;
        let answer = change(&mut core)?;
        self.commit_web(&mut core)?;
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expiry_is_exclusive_and_renewal_cannot_extend_a_login() {
        for (login, admission) in [(100, 100), (100, 200), (200, 100)] {
            assert_eq!(live_until(99, login, admission), Some(100));
            for at in [100, 101] {
                assert_eq!(live_until(at, login, admission), None);
            }
        }
    }

    #[test]
    fn only_exact_canonical_https_origins() {
        assert!(origin_ok("https://test.example:444"));
        for bad in [
            "http://test.example",
            "https://test.example/",
            "https://who@test.example",
            "https://test.example:443",
            "https://test.example?foo",
            "null",
        ] {
            assert!(!origin_ok(bad));
        }
    }
}
