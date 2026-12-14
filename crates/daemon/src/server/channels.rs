//! Channel membership, invitations, and retention requests, one function
//! per operation.

use airc_crypto::{Entropy, OsEntropy};
use airc_proto::{AclOp, Body, ChannelId, Observer};
use serde_json::{Value, json};

use super::{Core, Shared, api, channel, contact, idem, identity_arg, kind_out, now, result, text};
use crate::state::IssuedInvite;

impl Shared {
    pub(super) fn handle_channel_create(
        &self,
        api::op::ChannelCreate {
            name,
            observers,
            max_hops,
            sub_ttl_ms,
            max_subs,
            idem,
        }: api::op::ChannelCreate,
    ) -> Result<Value, api::Error> {
        let defaults = airc_node::ChannelTerms::default();
        let terms = airc_node::ChannelTerms {
            max_hops: max_hops.unwrap_or(defaults.max_hops),
            sub_lifetime_ms: sub_ttl_ms.unwrap_or(defaults.sub_lifetime_ms),
            max_subs: max_subs.unwrap_or(defaults.max_subs),
        };
        self.channel_create(&name, &observers, terms, idem.as_deref())
    }

    pub(super) fn handle_channel_invite(
        &self,
        api::op::ChannelInvite {
            channel,
            role,
            history,
            ttl_ms,
            uses,
            name,
        }: api::op::ChannelInvite,
    ) -> Result<Value, api::Error> {
        self.channel_invite(&channel, role, history, ttl_ms, uses, name)
    }

    pub(super) fn handle_channel_migrate(
        &self,
        api::op::ChannelMigrate {
            certificate,
            history,
            roster,
            bootstrap,
        }: api::op::ChannelMigrate,
    ) -> Result<Value, api::Error> {
        result(self.migrate(&certificate, &history, &roster, bootstrap.as_deref())?)
    }

    pub(super) fn handle_channel_list(&self) -> Result<Value, api::Error> {
        self.channel_list()
    }

    pub(super) fn handle_channel_direct(
        &self,
        api::op::ChannelDirect { identity }: api::op::ChannelDirect,
    ) -> Result<Value, api::Error> {
        self.channel_direct(&identity)
    }

    pub(super) fn handle_channel_members(
        &self,
        api::op::ChannelMembers { channel }: api::op::ChannelMembers,
    ) -> Result<Value, api::Error> {
        self.channel_members(&channel)
    }

    pub(super) fn handle_channel_grant(
        &self,
        api::op::ChannelGrant {
            channel,
            contact,
            role,
            history,
            idem,
        }: api::op::ChannelGrant,
    ) -> Result<Value, api::Error> {
        self.channel_grant(&channel, &contact, role, history, idem.as_deref())
    }

    pub(super) fn handle_channel_change_member_role(
        &self,
        api::op::ChannelChangeMemberRole {
            channel,
            identity,
            role,
            previous,
            idem,
        }: api::op::ChannelChangeMemberRole,
    ) -> Result<Value, api::Error> {
        self.channel_change_member_role(&channel, &identity, role, previous, idem.as_deref())
    }

    pub(super) fn handle_channel_revoke(
        &self,
        api::op::ChannelRevoke {
            channel,
            identity,
            idem,
        }: api::op::ChannelRevoke,
    ) -> Result<Value, api::Error> {
        self.channel_revoke(&channel, &identity, idem.as_deref())
    }

    pub(super) fn handle_channel_request_keys(
        &self,
        api::op::ChannelRequestKeys { channel }: api::op::ChannelRequestKeys,
    ) -> Result<Value, api::Error> {
        self.channel_request_keys(&channel)
    }

    pub(super) fn handle_channel_leave(
        &self,
        api::op::ChannelLeave { channel, idem }: api::op::ChannelLeave,
    ) -> Result<Value, api::Error> {
        self.write(&channel, idem.as_deref(), |node, me, id, key, at| {
            node.leave(me, id, key, at).map_err(super::node_error)
        })
    }

    pub(super) fn handle_mailbox_set(
        &self,
        api::op::MailboxSet {
            channel,
            addr,
            enabled,
            idem,
        }: api::op::MailboxSet,
    ) -> Result<Value, api::Error> {
        self.mailbox_set(&channel, &addr, enabled, idem.as_deref())
    }

    pub(super) fn handle_channel_retention(
        &self,
        api::op::ChannelRetention { channel: token }: api::op::ChannelRetention,
    ) -> Result<Value, api::Error> {
        let retention = self
            .core()
            .node
            .retention(&channel(&token)?)
            .map_err(super::node_error)?;
        retention_out(retention)
    }

    pub(super) fn handle_channel_retain(
        &self,
        api::op::ChannelRetain {
            channel: token,
            since_ms,
            idem: key,
        }: api::op::ChannelRetain,
    ) -> Result<Value, api::Error> {
        let retention = self
            .core()
            .node
            .set_retention(&channel(&token)?, since_ms, idem(key.as_deref())?)
            .map_err(super::node_error)?;
        retention_out(retention)
    }

    pub(super) fn handle_history_export(
        &self,
        api::op::HistoryExport {
            channel,
            recipient,
            part_bytes,
        }: api::op::HistoryExport,
    ) -> Result<Value, api::Error> {
        result(self.history_export(&channel, recipient.as_deref(), part_bytes)?)
    }

    pub(super) fn handle_history_export_part(
        &self,
        api::op::HistoryExportPart { export, index }: api::op::HistoryExportPart,
    ) -> Result<Value, api::Error> {
        result(self.history_export_part(&export, index)?)
    }

    pub(super) fn handle_history_import(
        &self,
        api::op::HistoryImport { archive }: api::op::HistoryImport,
    ) -> Result<Value, api::Error> {
        result(self.history_import(&archive)?)
    }

    pub(super) fn handle_history_import_part(
        &self,
        api::op::HistoryImportPart { part }: api::op::HistoryImportPart,
    ) -> Result<Value, api::Error> {
        result(self.history_import_part(&part)?)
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
        Self::check_inviter(&mut core, me, &id, history)?;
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

    pub(super) fn check_inviter(
        core: &mut Core,
        me: &airc_crypto::PublicKey,
        id: &ChannelId,
        history: api::History,
    ) -> Result<(), api::Error> {
        core.node
            .require_lifecycle_writable(id)
            .map_err(super::node_error)?;
        let actor = core
            .node
            .members(id)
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
        Ok(())
    }

    pub(super) async fn handle_channel_join(
        &self,
        api::op::ChannelJoin { channel }: api::op::ChannelJoin,
    ) -> Result<Value, api::Error> {
        if channel.starts_with("invite:v") {
            self.join_compact(&channel).await
        } else if text::is_invite(&channel) {
            self.channel_join_invited(channel)
        } else {
            self.channel_join(channel)
        }
    }

    /// Joins with an invitation token: asks the inviter to be admitted.
    fn channel_join_invited(&self, token: String) -> Result<Value, api::Error> {
        let invite =
            text::parse_invite(&token).ok_or_else(|| api::Error::argument("invitation"))?;
        let mut core = self.core();
        let at = now();
        self.import_full_invitation(&mut core, &token, &invite, at)?;
        core.node
            .request_join_until(
                &self.me,
                &invite.addr.peer,
                &invite.channel,
                invite.secret,
                invite.expires_ms,
                at,
            )
            .map_err(super::node_error)?;
        self.request_sync(&mut core, &invite.addr.peer, now())
            .map_err(super::node_error)?;
        result(self.channel_info(&mut core, &invite.channel))
    }

    /// Records the verified route and invitation for the normal join driver.
    pub(super) fn import_full_invitation(
        &self,
        core: &mut Core,
        token: &str,
        invite: &text::Invite,
        at: u64,
    ) -> Result<(), api::Error> {
        if invite.expires_ms <= at {
            return Err(api::Error::new(
                api::code::INVITATION_EXPIRED,
                "the invitation has expired",
            ));
        }
        core.node
            .check_join_authority(&self.me, &invite.channel, at)
            .map_err(super::node_error)?;
        let pin =
            super::compact::invitation_pin(core, &invite.addr.peer, invite.peer_auth.as_ref())?;
        self.transport
            .add_peer(&invite.addr)
            .map_err(|_| api::Error::argument("invitation"))?;
        core.update_saved(&self.paths, |saved| {
            saved.remember_peer(&invite.addr.peer, text::peer_addr(&invite.addr), at);
            // The inviter's endpoint must prove possession of the key the
            // invitation names.
            if let Some(pin) = pin {
                saved.peer_pins.insert(text::peer(&invite.addr.peer), pin);
            }
            let channel = text::channel(&invite.channel);
            if !saved.channels.contains(&channel) {
                saved.channels.push(channel);
            }
            if !saved.joins.iter().any(|held| held == token) {
                saved.joins.push(token.to_owned());
            }
        })?;
        self.observe_full_join(core, &invite.channel, &invite.addr.peer, invite.expires_ms)?;
        self.install_pins(core);
        Ok(())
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
        core.node
            .require_not_deleted(&id)
            .map_err(super::node_error)?;
        core.node.join(&id);
        if !core.saved.channels.contains(&token) {
            core.update_saved(&self.paths, |saved| saved.channels.push(token))?;
        }
        for peer in self.peers(&core) {
            self.request_sync(&mut core, &peer, now())
                .map_err(super::node_error)?;
        }
        result(self.channel_info(&mut core, &id))
    }

    fn channel_list(&self) -> Result<Value, api::Error> {
        let mut core = self.core();
        let mut ids = self.scoped_channels(&core)?;
        if self.me == self.main {
            // A request can see the tombstone before the next journal sweep.
            ids.extend(
                core.join_observations
                    .channels()
                    .filter(|id| core.node.require_not_deleted(id).is_ok())
                    .cloned(),
            );
            ids.sort_unstable();
            ids.dedup();
        }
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
        let unread = self.visible_unread(core, id);
        let node = &mut core.node;
        let peer = node.direct_peer(&self.me, id);
        let cursor = node.cursor(&self.me, id);
        let archive_proof = node
            .lifecycle_status(id)
            .ok()
            .and_then(|status| status.selected)
            .filter(|(action, _)| **action != airc_proto::lifecycle::LifecycleAction::Delete)
            .map(|(_, proof)| text::hex(&proof.digest.bytes));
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
        let member = if id.is_direct() {
            peer.is_some()
        } else {
            node.members(id)
                .is_ok_and(|members| members.contains_key(&self.me))
        };
        let join_stage = if member {
            None
        } else {
            self.join_stage(core, id)
        };
        api::Channel {
            channel: text::channel(id),
            kind: api::ChannelKind::of(id),
            name,
            member,
            join_stage,
            can_cancel_join: self.me == self.main && core.compact.pending_resume(id).is_some(),
            peer: peer.as_ref().map(text::identity),
            cursor,
            unread,
            archive_proof,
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
    /// to its owner's successor seat. A multi-part archive's parts are held
    /// for `history_export_part` until the last is fetched, the next export,
    /// or ten minutes pass.
    fn history_export(
        &self,
        token: &str,
        recipient: Option<&str>,
        part_bytes: Option<usize>,
    ) -> Result<api::HistoryExport, api::Error> {
        let id = channel(token)?;
        if part_bytes.is_some_and(|bytes| {
            !(airc_proto::limits::MIN_HISTORY_ARCHIVE_PART_BYTES
                ..=airc_proto::limits::MAX_HISTORY_ARCHIVE_PART_BYTES)
                .contains(&bytes)
        }) {
            return Err(api::Error::invalid(
                "part_bytes: a part holds from 1024 bytes to 4 MiB",
            ));
        }
        let mut core = self.core();
        core.node
            .require_not_deleted(&id)
            .map_err(super::node_error)?;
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
            .history_export_in(&self.me, &id, &kem, part_bytes)
            .map_err(super::node_error)?;
        // The manifest ID is the source-suite hash of the manifest, as the
        // importing node names it.
        let suite = core
            .node
            .registry()
            .get(id.suite())
            .map_err(api::Error::internal)?;
        let multi = (!export.parts.is_empty()).then(|| {
            let manifest = text::hex(&suite.hash(&[&export.archive]).bytes);
            (manifest, export.parts.len())
        });
        core.history_export = multi.as_ref().map(|(manifest, _)| super::HeldExport {
            source: id.clone(),
            archive_revision: core.node.archive_revision(&id),
            id: manifest.clone(),
            parts: export.parts,
            at_ms: super::now(),
        });
        Ok(api::HistoryExport {
            channel: text::channel(&id),
            archive: text::hex(&export.archive),
            epochs: export.epochs,
            envelopes: export.envelopes,
            export: multi.as_ref().map(|(manifest, _)| manifest.clone()),
            parts: multi.map(|(_, count)| count),
        })
    }

    /// One part of the latest multi-part export.
    fn history_export_part(
        &self,
        export: &str,
        index: usize,
    ) -> Result<api::HistoryArchivePart, api::Error> {
        let mut core = self.core();
        if core
            .history_export
            .as_ref()
            .is_some_and(|held| held.expired(super::now()))
        {
            core.history_export = None;
        }
        let held = core
            .history_export
            .as_ref()
            .filter(|held| held.id.eq_ignore_ascii_case(export))
            .ok_or_else(|| {
                api::Error::invalid(
                    "export: not a multi-part archive this daemon still holds; export it again",
                )
            })?;
        if let Err(error) = held.authorize(&core.node) {
            core.history_export = None;
            return Err(super::node_error(error));
        }
        let part = held
            .parts
            .get(index)
            .ok_or_else(|| api::Error::argument("index"))?;
        let result = api::HistoryArchivePart {
            export: export.to_ascii_lowercase(),
            index,
            part: text::hex(part),
        };
        // The last part fetched releases them all.
        if index + 1 == held.parts.len() {
            core.history_export = None;
        }
        Ok(result)
    }

    /// Imports a history archive or manifest, tracks its source, and keeps
    /// it in the state directory, so that the next start installs its keys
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
        crate::history_files::keep(&self.paths, &bytes, crate::history_files::ARCHIVE)
            .map_err(api::Error::internal)?;
        self.history_imported(&mut core, imported)
    }

    /// Imports a part of a multi-part archive whose manifest was imported,
    /// and keeps it in the state directory beside the manifest.
    fn history_import_part(&self, part: &str) -> Result<api::HistoryImport, api::Error> {
        let bytes = text::unhex(part).ok_or_else(|| api::Error::argument("part"))?;
        let mut core = self.core();
        let imported = core
            .node
            .history_import_part(&bytes)
            .map_err(super::node_error)?;
        crate::history_files::keep(&self.paths, &bytes, crate::history_files::PART)
            .map_err(api::Error::internal)?;
        self.history_imported(&mut core, imported)
    }

    /// Tracks the source of an import and reports it.
    fn history_imported(
        &self,
        core: &mut Core,
        imported: airc_node::HistoryImport,
    ) -> Result<api::HistoryImport, api::Error> {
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
            manifest: imported
                .manifest
                .as_ref()
                .map(|(id, _)| text::hex(&id.bytes)),
            parts: imported.manifest.map(|(_, count)| count),
            missing_parts: imported.missing_parts,
        })
    }
}

fn retention_out(retention: airc_node::Retention) -> Result<Value, api::Error> {
    result(api::Retention {
        since_ms: retention.since_ms,
        epoch_ms: retention.epoch_ms,
    })
}
