//! Channel membership, invitations, and retention requests, one function
//! per operation.

use airc_crypto::{Entropy, OsEntropy};
use airc_proto::{AclOp, Body, ChannelId, Observer};
use serde_json::{Value, json};

use super::{
    Core, Request, Shared, api, channel, contact, idem, identity_arg, kind_out, now, result, text,
};
use crate::state::IssuedInvite;

impl Shared {
    pub(super) fn handle_channel(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::ChannelCreate {
                name,
                observers,
                max_hops,
                sub_ttl_ms,
                max_subs,
                idem,
            } => {
                let defaults = airc_node::ChannelTerms::default();
                let terms = airc_node::ChannelTerms {
                    max_hops: max_hops.unwrap_or(defaults.max_hops),
                    sub_lifetime_ms: sub_ttl_ms.unwrap_or(defaults.sub_lifetime_ms),
                    max_subs: max_subs.unwrap_or(defaults.max_subs),
                };
                self.channel_create(&name, &observers, terms, idem.as_deref())
            }
            Request::ChannelInvite {
                channel,
                role,
                history,
                ttl_ms,
                uses,
                name,
            } => self.channel_invite(&channel, role, history, ttl_ms, uses, name),
            Request::ChannelJoin { channel } if text::is_invite(&channel) => {
                self.channel_join_invited(channel)
            }
            Request::ChannelMigrate {
                certificate,
                history,
                roster,
                bootstrap,
            } => result(self.migrate(&certificate, &history, &roster, bootstrap.as_deref())?),
            Request::ChannelJoin { channel } => self.channel_join(channel),
            Request::ChannelList => self.channel_list(),
            Request::ChannelDirect { identity } => self.channel_direct(&identity),
            Request::ChannelMembers { channel } => self.channel_members(&channel),
            Request::ChannelGrant {
                channel,
                contact,
                role,
                history,
                idem,
            } => self.channel_grant(&channel, &contact, role, history, idem.as_deref()),
            Request::ChannelChangeMemberRole {
                channel,
                identity,
                role,
                previous,
                idem,
            } => self.channel_change_member_role(
                &channel,
                &identity,
                role,
                previous,
                idem.as_deref(),
            ),
            Request::ChannelRevoke {
                channel,
                identity,
                idem,
            } => self.channel_revoke(&channel, &identity, idem.as_deref()),
            Request::ChannelRequestKeys { channel } => self.channel_request_keys(&channel),
            Request::ChannelLeave { channel, idem } => {
                self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
                    node.leave(me, id, key, at).map_err(super::node_error)
                })
            }
            Request::MailboxSet {
                channel,
                addr,
                enabled,
                idem,
            } => self.mailbox_set(&channel, &addr, enabled, idem.as_deref()),
            Request::ChannelRetention { channel: token } => {
                let retention = self
                    .core()
                    .node
                    .retention(&channel(&token)?)
                    .map_err(super::node_error)?;
                retention_out(retention)
            }
            Request::ChannelRetain {
                channel: token,
                since_ms,
                idem: key,
            } => {
                let retention = self
                    .core()
                    .node
                    .set_retention(&channel(&token)?, since_ms, idem(key.as_deref())?)
                    .map_err(super::node_error)?;
                retention_out(retention)
            }
            Request::HistoryExport { channel, recipient } => {
                result(self.history_export(&channel, recipient.as_deref())?)
            }
            Request::HistoryImport { archive } => result(self.history_import(&archive)?),
            _ => unreachable!("request belongs to the channel dispatcher"),
        }
    }

    fn channel_create(
        &self,
        name: &str,
        observers: &[String],
        terms: airc_node::ChannelTerms,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        let observers = observers
            .iter()
            .map(|token| {
                contact(token).map(|c| Observer {
                    identity: c.identity,
                    kem_key: c.kem,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut core = self.core();
        let id = core
            .node
            .create_channel_with(&self.me, name, &observers, terms, idem(key)?, now())
            .map_err(super::node_error)?;
        result(self.channel_info(&mut core, &id))
    }

    fn channel_invite(
        &self,
        token: &str,
        role: api::Role,
        history: api::History,
        ttl_ms: u64,
        uses: u32,
        name: bool,
    ) -> Result<Value, api::Error> {
        let me = &self.me;
        let id = channel(token)?;
        if !role.is_ordinary() || uses == 0 || ttl_ms == 0 {
            return Err(api::Error::invalid(
                "an invitation gives the reader or writer role, at least once",
            ));
        }
        let addr = self.transport.addr();
        let mut core = self.core();
        let actor = core
            .node
            .members(&id)
            .map_err(super::node_error)?
            .get(me)
            .map(|m| api::Role::from(m.role));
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
        let token = text::Invite {
            channel: id.clone(),
            inviter: me.clone(),
            addr,
            secret,
            expires_ms,
            peer_auth: Some(self.transport.peer_auth_key()),
            name: if name {
                core.token_name(me, &self.main)
            } else {
                None
            },
        };
        result(api::Invite {
            invite: text::invite(&token),
            channel: text::channel(&id),
            expires_ms,
            uses,
        })
    }

    /// Joins with an invitation token: asks the inviter to be admitted.
    fn channel_join_invited(&self, token: String) -> Result<Value, api::Error> {
        let me = &self.me;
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
        core.node
            .check_join_authority(me, &invite.channel, at)
            .map_err(super::node_error)?;
        // An invitation adds a pin and never replaces one: a pin of another
        // key for the inviter's endpoint is changed by `peer pin` only.
        if let Some(key) = &invite.peer_auth {
            let pinned = super::peers::pins(&core.owner_pins, &core.saved.peer_pins);
            let mut keys = pinned
                .iter()
                .filter(|(peer, _)| *peer == invite.addr.peer)
                .map(|(_, pinned)| pinned)
                .peekable();
            if keys.peek().is_some() && !keys.any(|pinned| pinned == key) {
                return Err(api::Error::new(
                    "peer_pin_conflict",
                    "the invitation names another peer authentication key than the pin of the inviter's endpoint",
                ));
            }
        }
        self.transport
            .add_peer(&invite.addr)
            .map_err(|_| api::Error::argument("invitation"))?;
        core.update_saved(&self.paths, |saved| {
            saved.remember_peer(&invite.addr.peer, text::peer_addr(&invite.addr), at);
            // The inviter's endpoint must prove possession of the key the
            // invitation names.
            if let Some(key) = &invite.peer_auth {
                saved
                    .peer_pins
                    .insert(text::peer(&invite.addr.peer), text::peer_auth_key(key));
            }
            let channel = text::channel(&invite.channel);
            if !saved.channels.contains(&channel) {
                saved.channels.push(channel);
            }
            if !saved.joins.contains(&token) {
                saved.joins.push(token);
            }
        })?;
        self.install_pins(&core);
        core.node
            .request_join(me, &invite.addr.peer, &invite.channel, invite.secret, at)
            .map_err(super::node_error)?;
        core.node
            .sync(&invite.addr.peer, now())
            .map_err(super::node_error)?;
        result(self.channel_info(&mut core, &invite.channel))
    }

    /// Tracks a channel by its token. A direct channel this identity is no
    /// party to, such as the source of a migration that seats it, starts
    /// with the key operation a peer serves.
    fn channel_join(&self, token: String) -> Result<Value, api::Error> {
        if text::parse_channel(&token).is_none()
            && text::parse_invite(&format!("invite:{token}")).is_some()
        {
            return Err(api::Error::argument(
                "channel: this is an invitation token without its 'invite:' prefix",
            ));
        }
        let id = channel(&token)?;
        let mut core = self.core();
        core.node.join(&id);
        if !core.saved.channels.contains(&token) {
            core.update_saved(&self.paths, |saved| saved.channels.push(token))?;
        }
        for peer in self.peers(&core) {
            core.node.sync(&peer, now()).map_err(super::node_error)?;
        }
        result(self.channel_info(&mut core, &id))
    }

    fn channel_list(&self) -> Result<Value, api::Error> {
        let mut core = self.core();
        let ids = self.scoped_channels(&core)?;
        let channels: Vec<api::Channel> = ids
            .iter()
            .map(|id| self.channel_info(&mut core, id))
            .collect();
        Ok(json!({ "channels": channels }))
    }

    fn channel_direct(&self, token: &str) -> Result<Value, api::Error> {
        let me = &self.me;
        let to = text::parse_identity(token)
            .filter(|to| to != me)
            .ok_or_else(|| api::Error::argument("identity"))?;
        let mut core = self.core();
        let id = core.node.direct(me, &to).map_err(super::node_error)?;
        result(self.channel_info(&mut core, &id))
    }

    fn channel_members(&self, token: &str) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let members = self.members(&mut self.core(), &id)?;
        Ok(json!({ "members": members }))
    }

    /// The current members of the channel `id`.
    pub(super) fn members(
        &self,
        core: &mut Core,
        id: &ChannelId,
    ) -> Result<Vec<api::Member>, api::Error> {
        let me = &self.me;
        Ok(core
            .node
            .members(id)
            .map_err(super::node_error)?
            .iter()
            .map(|(identity, member)| api::Member {
                identity: text::identity(identity),
                owner: text::identity(&member.owner),
                kind: kind_out(member.kind),
                role: member.role.into(),
                history: member.history.into(),
                permanent: member.permanent,
                me: identity == me,
                issuer: member.issuer.as_ref().map(text::identity),
                expires_ms: member.expires_ms,
            })
            .collect())
    }

    fn channel_grant(
        &self,
        channel: &str,
        subject: &str,
        role: api::Role,
        history: api::History,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let subject = contact(subject)?;
            let admission = airc_node::MemberAdmission {
                subject: &subject.identity,
                kem_key: &subject.kem,
                chain: &subject.chain,
                role: role.into(),
                history: history.into(),
            };
            node.grant(me, id, admission, key, at)
                .map_err(super::node_error)
        })
    }

    fn channel_change_member_role(
        &self,
        channel: &str,
        identity: &str,
        role: api::Role,
        previous: Option<api::Role>,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            use airc_node::MemberRoleChange;
            let subject = identity_arg(identity, "identity")?;
            let change = previous.map_or(MemberRoleChange::Promote, |previous| {
                MemberRoleChange::Demote {
                    previous: previous.into(),
                }
            });
            let update = airc_node::MemberRoleUpdate {
                subject: &subject,
                role: role.into(),
                change,
            };
            node.change_member_role(me, id, update, key, at)
                .map_err(super::node_error)
        })
    }

    fn channel_revoke(
        &self,
        channel: &str,
        identity: &str,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let subject = identity_arg(identity, "identity")?;
            node.revoke(me, id, &subject, key, at)
                .map_err(super::node_error)
        })
    }

    fn channel_request_keys(&self, token: &str) -> Result<Value, api::Error> {
        let id = channel(token)?;
        let written = self
            .core()
            .node
            .request_keys(&self.me, &id, None, now())
            .map_err(super::node_error)?;
        Self::written(&written, &id)
    }

    fn mailbox_set(
        &self,
        channel: &str,
        addr: &str,
        enabled: bool,
        key: Option<&str>,
    ) -> Result<Value, api::Error> {
        self.write(channel, key, |node, me, id, key, at| {
            let peer = text::parse_peer_addr(addr)
                .ok_or_else(|| api::Error::argument("mailbox address"))?
                .peer;
            node.set_mailbox(me, id, &peer, enabled, key, at)
                .map_err(super::node_error)
        })
    }

    /// The name in the channel's first entry, when this identity can read it.
    pub(super) fn channel_name(&self, core: &mut Core, id: &ChannelId) -> Option<String> {
        let first = core.node.read(&self.me, id, 0, 1).unwrap_or_default();
        first.first().and_then(|item| match &item.body {
            Body::Acl(AclOp::Create(genesis, _)) => Some(genesis.name.clone()),
            _ => None,
        })
    }

    pub(super) fn channel_info(&self, core: &mut Core, id: &ChannelId) -> api::Channel {
        let name = self.channel_name(core, id);
        let node = &mut core.node;
        let peer = node.direct_peer(&self.me, id);
        let cursor = node.cursor(&self.me, id);
        let succession = node.succession(id);
        let predecessor = node.predecessor(id).cloned();
        let missing_history = predecessor
            .as_ref()
            .and_then(|source| node.missing_history(&self.me, source).ok())
            .map(|missing| missing.len())
            .filter(|count| *count > 0);
        let forge = node
            .channel_settings(&self.me, id)
            .ok()
            .and_then(|settings| settings.forge)
            .map(Into::into);
        api::Channel {
            channel: text::channel(id),
            kind: api::ChannelKind::of(id),
            name,
            member: match id.is_direct() {
                true => peer.is_some(),
                false => node
                    .members(id)
                    .is_ok_and(|members| members.contains_key(&self.me)),
            },
            peer: peer.as_ref().map(text::identity),
            cursor,
            unread: node.unread(&self.me, id),
            successor: succession
                .as_ref()
                .filter(|succession| !succession.disputed)
                .map(|succession| text::channel(&succession.successor)),
            predecessor: predecessor.as_ref().map(text::channel),
            succession_disputed: succession.is_some_and(|succession| succession.disputed),
            missing_history,
            forge,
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
        let records = core
            .node
            .apply_migration(&certificate, &history, &roster, bootstrap.as_ref())
            .map_err(super::node_error)?;
        core.journal.append(&records)?;
        for record in records {
            core.node.restore(record).map_err(super::node_error)?;
        }
        self.tend_successions(&mut core);
        Ok(self.channel_info(&mut core, &source))
    }
}

impl Shared {
    /// Seals the source epoch keys this identity holds to `recipient`, or
    /// to its owner's successor seat.
    fn history_export(
        &self,
        token: &str,
        recipient: Option<&str>,
    ) -> Result<api::HistoryExport, api::Error> {
        let id = channel(token)?;
        let mut core = self.core();
        let kem = match recipient {
            Some(token) => contact(token)?.kem,
            None => core.node.history_recipient(&self.me, &id).ok_or_else(|| {
                api::Error::invalid(
                    "recipient: this identity's owner holds no successor seat of the channel; \
                     give the contact token of the identity that is to import the archive",
                )
            })?,
        };
        let export = core
            .node
            .history_export(&self.me, &id, &kem)
            .map_err(super::node_error)?;
        Ok(api::HistoryExport {
            channel: text::channel(&id),
            archive: text::hex(&export.archive),
            epochs: export.epochs,
            envelopes: export.envelopes,
        })
    }

    /// Imports a history archive, tracks its source, and keeps the archive
    /// in the state directory, so that the next start installs its keys
    /// again.
    fn history_import(&self, archive: &str) -> Result<api::HistoryImport, api::Error> {
        let bytes = text::unhex(archive).ok_or_else(|| api::Error::argument("archive"))?;
        let mut core = self.core();
        let imported = core
            .node
            .history_import(&bytes)
            .map_err(|error| match error {
                airc_node::Error::UnknownIdentity => api::Error::invalid(
                    "archive: it is sealed to a KEM key of no identity this daemon holds",
                ),
                error => super::node_error(error),
            })?;
        keep_history_archive(&self.paths, &bytes, core.node.registry())?;
        let token = text::channel(&imported.source);
        if !core.saved.channels.contains(&token) {
            core.update_saved(&self.paths, |saved| saved.channels.push(token))?;
        }
        let missing_history = core
            .node
            .missing_history(&imported.identity, &imported.source)
            .ok()
            .map(|missing| missing.len())
            .filter(|count| *count > 0);
        Ok(api::HistoryImport {
            channel: text::channel(&imported.source),
            identity: text::identity(&imported.identity),
            stored: imported.stored,
            installed: imported.installed,
            unchecked: imported.unchecked,
            missing_history,
        })
    }
}

/// Writes an imported archive to the state directory's `history`, named by
/// its hash. The same archive imported again replaces its own copy.
fn keep_history_archive(
    paths: &airc_state::Paths,
    bytes: &[u8],
    registry: &airc_crypto::Registry,
) -> Result<(), api::Error> {
    let dir = paths.history_archives();
    std::fs::create_dir_all(&dir).map_err(api::Error::internal)?;
    let suite = registry
        .get(airc_crypto::suites::Classic::ID)
        .map_err(api::Error::internal)?;
    let name = text::hex(&suite.hash(&[bytes]).bytes);
    airc_state::replace(&dir.join(format!("{name}.archive")), bytes).map_err(api::Error::internal)
}

/// Imports again the archives kept in the state directory, after the
/// journal is replayed. One that no longer imports is reported and left.
pub(crate) fn restore_history_archives(paths: &airc_state::Paths, node: &mut airc_node::Node) {
    let Ok(entries) = std::fs::read_dir(paths.history_archives()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|extension| extension != "archive")
        {
            continue;
        }
        let imported = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                node.history_import(&bytes)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = imported {
            tracing::warn!(path = %path.display(), %error, "history archive not imported");
        }
    }
}

fn retention_out(retention: airc_node::Retention) -> Result<Value, api::Error> {
    result(api::Retention {
        since_ms: retention.since_ms,
        epoch_ms: retention.epoch_ms,
    })
}
