//! Channel membership, invitations, and retention requests.

use airc_crypto::{Entropy, OsEntropy};
use airc_proto::{AclOp, Body, ChannelId, HistoryAccess, Observer};
use serde_json::{Value, json};

use super::{
    Core, Request, Shared, api, channel, contact, idem, kind_out, now, result, role_in, role_out,
    text,
};
use crate::state::IssuedInvite;

impl Shared {
    pub(super) fn handle_channel(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::ChannelCreate {
                name,
                observers,
                max_hops,
                sub_ttl_ms,
                max_subs,
                idem: key,
            } => {
                let observers = observers
                    .iter()
                    .map(|token| {
                        contact(token).map(|c| Observer {
                            identity: c.identity,
                            kem_key: c.kem,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let defaults = airc_node::ChannelTerms::default();
                let terms = airc_node::ChannelTerms {
                    max_hops: max_hops.unwrap_or(defaults.max_hops),
                    sub_lifetime_ms: sub_ttl_ms.unwrap_or(defaults.sub_lifetime_ms),
                    max_subs: max_subs.unwrap_or(defaults.max_subs),
                };
                let mut core = self.core();
                let id = core.node.create_channel_with(
                    me,
                    &name,
                    &observers,
                    terms,
                    idem(key.as_deref())?,
                    now(),
                )?;
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelInvite {
                channel: token,
                role,
                history,
                ttl_ms,
                uses,
            } => {
                let id = channel(&token)?;
                if !role.is_ordinary() || uses == 0 || ttl_ms == 0 {
                    return Err(api::Error::argument(
                        "an invitation gives the reader or writer role, at least once",
                    ));
                }
                let addr = self.transport.addr();
                let mut core = self.core();
                let actor = core.node.members(&id)?.get(me).map(|m| role_out(m.role));
                if !actor.is_some_and(api::Role::manages_channel) {
                    return Err(api::Error::new(
                        "rejected",
                        "only an operator or admin of the channel can invite",
                    ));
                }
                if actor == Some(api::Role::Operator) && matches!(history, api::History::Full) {
                    return Err(api::Error::new(
                        "rejected",
                        "only an admin can invite with full history",
                    ));
                }
                let mut secret = [0u8; 16];
                OsEntropy.fill(&mut secret).map_err(api::Error::internal)?;
                let expires_ms = now().saturating_add(ttl_ms);
                let at = now();
                core.update_saved(&self.paths, |saved| {
                    saved.invites.retain(|i| i.expires_ms > at && i.uses > 0);
                    saved.invites.push(IssuedInvite {
                        secret: text::hex(&secret),
                        channel: text::channel(&id),
                        writer: matches!(role, api::Role::Writer),
                        full_history: matches!(history, api::History::Full),
                        expires_ms,
                        uses,
                    });
                })?;
                result(api::Invite {
                    invite: text::invite(&text::Invite {
                        channel: id.clone(),
                        inviter: me.clone(),
                        addr,
                        secret,
                        expires_ms,
                    }),
                    channel: text::channel(&id),
                    expires_ms,
                    uses,
                })
            }
            Request::ChannelJoin { channel: token } if text::is_invite(&token) => {
                let invite =
                    text::parse_invite(&token).ok_or_else(|| api::Error::argument("invitation"))?;
                if invite.expires_ms <= now() {
                    return Err(api::Error::new(
                        "invitation_expired",
                        "the invitation has expired",
                    ));
                }
                let mut core = self.core();
                let at = now();
                core.node.check_join_authority(me, &invite.channel, at)?;
                self.transport
                    .add_peer(&invite.addr)
                    .map_err(|_| api::Error::argument("invitation"))?;
                core.update_saved(&self.paths, |saved| {
                    saved.remember_peer(&invite.addr.peer, text::peer_addr(&invite.addr), at);
                    let channel = text::channel(&invite.channel);
                    if !saved.channels.contains(&channel) {
                        saved.channels.push(channel);
                    }
                    if !saved.joins.contains(&token) {
                        saved.joins.push(token);
                    }
                })?;
                core.node.request_join(
                    me,
                    &invite.addr.peer,
                    &invite.channel,
                    invite.secret,
                    at,
                )?;
                core.node.sync(&invite.addr.peer, now())?;
                result(self.channel_info(&mut core, &invite.channel))
            }
            Request::ChannelMigrate {
                certificate,
                history,
                roster,
                bootstrap,
            } => result(self.migrate(&certificate, &history, &roster, bootstrap.as_deref())?),
            Request::ChannelJoin { channel: token } => {
                if text::parse_channel(&token).is_none()
                    && text::parse_invite(&format!("invite:{token}")).is_some()
                {
                    return Err(api::Error::argument(
                        "channel: this is an invitation token without its 'invite:' prefix",
                    ));
                }
                let id = channel(&token)?;
                if id.is_direct() {
                    return Err(api::Error::argument("channel: not a group channel"));
                }
                let mut core = self.core();
                core.node.join(&id);
                if !core.saved.channels.contains(&token) {
                    core.update_saved(&self.paths, |saved| saved.channels.push(token))?;
                }
                for peer in self.peers(&core) {
                    core.node.sync(&peer, now())?;
                }
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelList => {
                let mut core = self.core();
                let ids = self.scoped_channels(&core)?;
                let channels: Vec<api::Channel> = ids
                    .iter()
                    .map(|id| self.channel_info(&mut core, id))
                    .collect();
                Ok(json!({ "channels": channels }))
            }
            Request::ChannelDirect { identity: token } => {
                let to = text::parse_identity(&token)
                    .filter(|to| to != me)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                let mut core = self.core();
                let id = core.node.direct(me, &to)?;
                result(self.channel_info(&mut core, &id))
            }
            Request::ChannelMembers { channel: token } => {
                let id = channel(&token)?;
                let members: Vec<api::Member> = self
                    .core()
                    .node
                    .members(&id)?
                    .iter()
                    .map(|(identity, member)| api::Member {
                        identity: text::identity(identity),
                        owner: text::identity(&member.owner),
                        kind: kind_out(member.kind),
                        role: role_out(member.role),
                        history: history_out(member.history),
                        permanent: member.permanent,
                        me: identity == me,
                        issuer: member.issuer.as_ref().map(text::identity),
                        expires_ms: member.expires_ms,
                    })
                    .collect();
                Ok(json!({ "members": members }))
            }
            Request::ChannelGrant {
                channel: token,
                contact: subject,
                role,
                history,
                idem: key,
            } => {
                let id = channel(&token)?;
                let subject = contact(&subject)?;
                let role = role_in(role);
                let history = match history {
                    api::History::New => HistoryAccess::FromGrant,
                    api::History::Full => HistoryAccess::Full,
                };
                let key = idem(key.as_deref())?;
                let written = self.core().node.grant(
                    me,
                    &id,
                    airc_node::MemberAdmission {
                        subject: &subject.identity,
                        kem_key: &subject.kem,
                        chain: &subject.chain,
                        role,
                        history,
                    },
                    key,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::ChannelChangeMemberRole {
                channel: token,
                identity,
                role,
                previous,
                idem: key,
            } => {
                let channel = channel(&token)?;
                let subject = text::parse_identity(&identity)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                use airc_node::MemberRoleChange;
                let change = previous.map_or(MemberRoleChange::Promote, |previous| {
                    MemberRoleChange::Demote {
                        previous: role_in(previous),
                    }
                });
                let written = self.core().node.change_member_role(
                    me,
                    &channel,
                    airc_node::MemberRoleUpdate {
                        subject: &subject,
                        role: role_in(role),
                        change,
                    },
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &channel)
            }
            Request::ChannelRevoke {
                channel: token,
                identity,
                idem: key,
            } => {
                let id = channel(&token)?;
                let subject = text::parse_identity(&identity)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.revoke(me, &id, &subject, key, now())?;
                Self::written(&written, &id)
            }
            Request::ChannelRequestKeys { channel: token } => {
                let id = channel(&token)?;
                let written = self.core().node.request_keys(me, &id, None, now())?;
                Self::written(&written, &id)
            }
            Request::ChannelLeave {
                channel: token,
                idem: key,
            } => {
                let id = channel(&token)?;
                let key = idem(key.as_deref())?;
                let written = self.core().node.leave(me, &id, key, now())?;
                Self::written(&written, &id)
            }
            Request::MailboxSet {
                channel: token,
                addr,
                enabled,
                idem: key,
            } => {
                let id = channel(&token)?;
                let peer = text::parse_peer_addr(&addr)
                    .ok_or_else(|| api::Error::argument("mailbox address"))?
                    .peer;
                let written = self.core().node.set_mailbox(
                    me,
                    &id,
                    &peer,
                    enabled,
                    idem(key.as_deref())?,
                    now(),
                )?;
                Self::written(&written, &id)
            }
            Request::ChannelRetention { channel: token } => {
                let retention = self.core().node.retention(&channel(&token)?)?;
                retention_out(retention)
            }
            Request::ChannelRetain {
                channel: token,
                since_ms,
                idem: key,
            } => {
                let retention = self.core().node.set_retention(
                    &channel(&token)?,
                    since_ms,
                    idem(key.as_deref())?,
                )?;
                retention_out(retention)
            }
            _ => unreachable!("request belongs to the channel dispatcher"),
        }
    }

    /// The name in the channel's first entry, when this identity can read it.
    pub(super) fn channel_name(&self, core: &mut Core, id: &ChannelId) -> Option<String> {
        let first = core.node.read(&self.me, id, 0, 1).unwrap_or_default();
        first.first().and_then(|item| match &item.body {
            Body::Acl(AclOp::Create(genesis, _)) => Some(genesis.name.clone()),
            _ => None,
        })
    }

    fn channel_info(&self, core: &mut Core, id: &ChannelId) -> api::Channel {
        let name = self.channel_name(core, id);
        let node = &mut core.node;
        let cursor = node.cursor(&self.me, id);
        let succession = node.succession(id);
        let predecessor = node.predecessor(id).cloned();
        let missing_history = predecessor
            .as_ref()
            .and_then(|source| node.missing_history(&self.me, source).ok())
            .map(|missing| missing.len())
            .filter(|count| *count > 0);
        api::Channel {
            channel: text::channel(id),
            kind: if id.is_direct() { "direct" } else { "group" }.to_owned(),
            name,
            peer: node.direct_peer(&self.me, id).as_ref().map(text::identity),
            member: id.is_direct()
                || node
                    .members(id)
                    .is_ok_and(|members| members.contains_key(&self.me)),
            cursor,
            unread: node.unread(&self.me, id),
            successor: succession
                .as_ref()
                .filter(|succession| !succession.disputed)
                .map(|succession| text::channel(&succession.successor)),
            predecessor: predecessor.as_ref().map(text::channel),
            succession_disputed: succession.is_some_and(|succession| succession.disputed),
            missing_history,
        }
    }

    /// Applies a certified cutover from its hexadecimal evidence. The
    /// records are journaled before they take effect.
    fn migrate(
        &self,
        certificate: &str,
        history: &str,
        roster: &str,
        bootstrap: Option<&str>,
    ) -> Result<api::Channel, api::Error> {
        use airc_proto::migration::{
            MigrationBootstrap, MigrationCertificate, MigrationHistory, MigrationRoster,
        };
        let bytes =
            |what: &str, value: &str| text::unhex(value).ok_or_else(|| api::Error::argument(what));
        let mut core = self.core();
        let registry = core.node.registry().clone();
        let certificate = MigrationCertificate::from_bytes(&bytes("certificate", certificate)?)
            .map_err(|_| api::Error::argument("certificate"))?;
        let history = MigrationHistory::from_bytes(&bytes("history", history)?, &registry)
            .map_err(|_| api::Error::argument("history"))?;
        let roster = MigrationRoster::from_bytes(&bytes("roster", roster)?, &registry)
            .map_err(|_| api::Error::argument("roster"))?;
        let bootstrap = bootstrap
            .map(|value| {
                MigrationBootstrap::from_bytes(&bytes("bootstrap", value)?)
                    .map_err(|_| api::Error::argument("bootstrap"))
            })
            .transpose()?;
        let source = certificate.proposal().source.clone();
        let records =
            core.node
                .apply_migration(&certificate, &history, &roster, bootstrap.as_ref())?;
        core.journal.append(&records)?;
        for record in records {
            core.node.restore(record)?;
        }
        self.tend_successions(&mut core);
        Ok(self.channel_info(&mut core, &source))
    }

    /// Keeps the successions this replica applied going: tracks each
    /// undisputed successor, starts it when this identity holds its
    /// creator seat, and delivers the source's history keys this identity
    /// holds to the successor's other seats. Each step is idempotent.
    pub(super) fn tend_successions(&self, core: &mut Core) {
        let at = now();
        for (source, succession) in core.node.successions() {
            if succession.disputed {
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
        for request in requests {
            let channel = text::channel(&request.channel);
            let secret = text::hex(&request.secret);
            let Some(index) = core.saved.invites.iter().position(|i| {
                // The comparison takes the same time wherever the secrets differ.
                let differing = i
                    .secret
                    .bytes()
                    .zip(secret.bytes())
                    .fold(i.secret.len() ^ secret.len(), |d, (a, b)| {
                        d | usize::from(a ^ b)
                    });
                differing == 0 && i.channel == channel && i.expires_ms > at && i.uses > 0
            }) else {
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
            if member || invite.expires_ms <= now() {
                continue;
            }
            let _ = core.node.request_join(
                &me,
                &invite.addr.peer,
                &invite.channel,
                invite.secret,
                now(),
            );
            pending.push(token);
        }
        let changed = pending.len() != before;
        core.saved.joins = pending;
        if changed {
            core.store_saved_or_warn(&self.paths, "pending joins");
        }
    }
}

fn history_out(history: HistoryAccess) -> api::History {
    match history {
        HistoryAccess::FromGrant => api::History::New,
        HistoryAccess::Full => api::History::Full,
    }
}

fn retention_out(retention: airc_node::Retention) -> Result<Value, api::Error> {
    result(api::Retention {
        since_ms: retention.since_ms,
        epoch_ms: retention.epoch_ms,
    })
}
