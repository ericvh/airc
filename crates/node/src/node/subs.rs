//! Sub-identities: helper identities a member admits, renews, and removes
//! itself. See `docs/protocol.md`, "Sub-identities".

use airc_crypto::{KemSecretKey, PublicKey, SecretKey};
use airc_proto::{
    AclOp, Body, ChannelId, ChannelScope, Delegation, Dependent, HistoryAccess, IdemKey, MsgId,
    ParticipantKind, Role, Signed, limits,
};

use super::{Error, Node};

/// How long after the end of a sub-delegation other authorized members wait
/// for the issuer to write the removal before one of them does.
const SUB_REMOVAL_GRACE_MS: u64 = 30_000;

/// Admission or renewal of a sub-identity.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SubGrant {
    /// The sub-identity the grant names. A retried admission returns the
    /// subject of the first one.
    pub subject: PublicKey,
    /// Its delegation chain, root first, ending in the sub-delegation.
    pub chain: Vec<Signed<Delegation>>,
    /// End of the sub-delegation, Unix milliseconds.
    pub expires_ms: u64,
    /// The grant.
    pub id: MsgId,
}

/// The keys and limits supplied when admitting a sub-identity.
pub struct SubIdentityAdmission {
    /// New identity's signing secret.
    pub secret: SecretKey,
    /// New identity's encryption secret.
    pub kem_secret: KemSecretKey,
    /// Kind requested by the issuer.
    pub kind: ParticipantKind,
    /// Role to grant to the sub-identity.
    pub role: Role,
    /// Lifetime in milliseconds from admission.
    pub lifetime_ms: u64,
}

impl Node {
    /// The grant an earlier call with the same retry key wrote.
    fn earlier_sub_grant(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        idem: IdemKey,
    ) -> crate::Result<Option<SubGrant>> {
        let Some(id) = self.existing(me, channel, Some(idem))? else {
            return Ok(None);
        };
        let registry = self.registry.clone();
        let replica = self.replica(channel)?;
        let Some(Body::Acl(AclOp::Grant(grant))) = replica.entry(&id).map(|e| &e.envelope.body)
        else {
            return Err(airc_proto::Error::Invalid("retry key names another operation").into());
        };
        let expires_ms = grant
            .chain
            .last()
            .and_then(|link| link.open(&registry).ok())
            .and_then(|link| link.value.not_after_ms)
            .unwrap_or_default();
        Ok(Some(SubGrant {
            subject: grant.subject.clone(),
            chain: grant.chain.clone(),
            expires_ms,
            id,
        }))
    }

    /// Signs a sub-delegation of `me` for `subject` in `channel`, valid for
    /// `lifetime_ms` from `now_ms`, and returns the subject's chain.
    fn sub_chain(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        kind: ParticipantKind,
        lifetime_ms: u64,
        now_ms: u64,
    ) -> crate::Result<(Vec<Signed<Delegation>>, u64)> {
        if lifetime_ms == 0 || lifetime_ms > self.replica(channel)?.sub_lifetime_ms() {
            return Err(Error::SubLimit("lifetime exceeds the channel's limit"));
        }
        let local = self.locals.get(me).ok_or(Error::UnknownIdentity)?;
        if local.chain.len() >= limits::MAX_CHAIN_LINKS {
            return Err(Error::SubLimit("the delegation chain is at its longest"));
        }
        let expires_ms = now_ms.saturating_add(lifetime_ms);
        let link = Delegation {
            issuer: me.clone(),
            subject: subject.clone(),
            // An agent's helper is an agent, so that the hop limit holds.
            kind: if local.agent {
                ParticipantKind::Agent
            } else {
                kind
            },
            may_delegate: false,
            channels: ChannelScope::Only(vec![channel.clone()]),
            not_before_ms: now_ms,
            not_after_ms: Some(expires_ms),
            sub: true,
        };
        let mut chain = local.chain.clone();
        chain.push(Signed::seal(&link, &local.secret, &self.registry)?);
        self.require_current_signer(me)?;
        self.verify_current_delegation(&chain, subject, Some(channel), now_ms)
            .map_err(|error| match error {
                Error::UnavailableSigner => error,
                _ => Error::SubLimit("the issuer's delegation does not permit it"),
            })?;
        Ok((chain, expires_ms))
    }

    /// Admits a new sub-identity of local member `me`, given its secret
    /// keys: signs its sub-delegation, holds the keys as a local identity,
    /// and writes the grant with a new key epoch.
    ///
    /// The sub-identity reads content from this epoch on. `role` is at most
    /// the role of `me` and at most writer. `lifetime_ms` is at most the
    /// channel's limit. An agent's sub-identity is an agent whatever `kind`
    /// says. A retry with the same key returns the first grant, whose
    /// subject is then another identity than these keys.
    pub fn admit_sub(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        admission: SubIdentityAdmission,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<SubGrant> {
        let SubIdentityAdmission {
            secret,
            kem_secret,
            kind,
            role,
            lifetime_ms,
        } = admission;
        if let Some(earlier) = self.earlier_sub_grant(me, channel, idem)? {
            return Ok(earlier);
        }
        let suite = self.registry.get(secret.suite)?;
        let subject = suite.sig_public(&secret)?;
        let kem_key = suite.kem_public(&kem_secret)?;
        let limit = usize::from(self.replica(channel)?.max_subs());
        let members = self.members(channel)?;
        let issuer = members.get(me).ok_or(Error::SubLimit("not a member"))?;
        if issuer.issuer.is_some() {
            return Err(Error::SubLimit("a sub-identity admits no sub-identity"));
        }
        if role > issuer.role.min(Role::Writer) {
            return Err(Error::SubLimit(
                "a helper must be a reader or writer within its issuer's role",
            ));
        }
        if members.contains_key(&subject) || self.locals.contains_key(&subject) {
            return Err(Error::SubLimit("the identity is in use"));
        }
        let live = members
            .values()
            .filter(|member| member.issued_by(me))
            .count();
        if live >= limit {
            return Err(Error::SubLimit(
                "the issuer has as many sub-identities as the channel allows",
            ));
        }
        let (chain, expires_ms) =
            self.sub_chain(me, channel, &subject, kind, lifetime_ms, now_ms)?;
        // Held before the grant is written, so that its key wrap opens.
        self.add_identity(secret, kem_secret, &chain, now_ms)?;
        let granted = self.grant(
            me,
            channel,
            super::MemberAdmission {
                subject: &subject,
                kem_key: &kem_key,
                chain: &chain,
                role,
                history: HistoryAccess::FromGrant,
            },
            idem,
            now_ms,
        );
        match granted {
            Ok(id) => Ok(SubGrant {
                subject,
                chain,
                expires_ms,
                id,
            }),
            Err(error) => {
                self.remove_identity(&subject);
                Err(error)
            }
        }
    }

    /// Extends the membership of sub-identity `subject` of local member
    /// `me` by a new sub-delegation valid for `lifetime_ms` from `now_ms`.
    /// Creates no key epoch.
    pub fn renew_sub(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        subject: &PublicKey,
        lifetime_ms: u64,
        idem: IdemKey,
        now_ms: u64,
    ) -> crate::Result<SubGrant> {
        if let Some(earlier) = self.earlier_sub_grant(me, channel, idem)? {
            return Ok(earlier);
        }
        let members = self.members(channel)?;
        let member = members
            .get(subject)
            .filter(|member| member.issued_by(me))
            .ok_or(Error::SubLimit("not a sub-identity of this member"))?;
        let kind = member.kind.unwrap_or(ParticipantKind::Agent);
        let (role, kem_key) = (member.role, member.kem_key.clone());
        let (chain, expires_ms) =
            self.sub_chain(me, channel, subject, kind, lifetime_ms, now_ms)?;
        let id = self.grant(
            me,
            channel,
            super::MemberAdmission {
                subject,
                kem_key: &kem_key,
                chain: &chain,
                role,
                history: HistoryAccess::FromGrant,
            },
            idem,
            now_ms,
        )?;
        if self.locals.contains_key(subject) {
            self.set_delegation(subject, &chain, now_ms)?;
        }
        Ok(SubGrant {
            subject: subject.clone(),
            chain,
            expires_ms,
            id,
        })
    }

    /// The longest lifetime of a sub-delegation in `channel`, in
    /// milliseconds, and the number of sub-identities one member may have.
    pub fn sub_limits(&mut self, channel: &ChannelId) -> crate::Result<(u64, u8)> {
        let replica = self.replica(channel)?;
        Ok((replica.sub_lifetime_ms(), replica.max_subs()))
    }

    /// Forgets local identity `identity` and its keys. Its entries stay.
    pub fn remove_identity(&mut self, identity: &PublicKey) {
        self.locals.remove(identity);
        self.kem_secrets.remove(identity);
    }

    /// Sub-identities of `subject` under the membership of `auth`, with the
    /// last position of each one's log held here.
    pub(super) fn dependents(
        &mut self,
        channel: &ChannelId,
        auth: &[MsgId],
        subject: &PublicKey,
    ) -> crate::Result<Vec<Dependent>> {
        let replica = self.replica(channel)?;
        let members = replica.members_at(auth);
        Ok(members
            .iter()
            .filter(|(_, member)| member.issued_by(subject))
            .map(|(identity, _)| Dependent {
                identity: identity.clone(),
                through_seq: replica.last_seq(identity).map(|(seq, _)| seq),
            })
            .collect())
    }

    fn random_idem(&mut self) -> crate::Result<IdemKey> {
        let mut bytes = [0u8; 16];
        self.entropy.fill(&mut bytes)?;
        Ok(IdemKey(bytes))
    }

    /// Removes the sub-identities of local member `me`, each with the
    /// cutoff of an ordinary revoke. Called before `me` leaves or rotates,
    /// where the operation itself carries no cutoffs.
    pub(super) fn remove_subs(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        now_ms: u64,
    ) -> crate::Result<()> {
        let subs: Vec<PublicKey> = self
            .members(channel)?
            .into_iter()
            .filter(|(_, member)| member.issued_by(me))
            .map(|(identity, _)| identity)
            .collect();
        for sub in subs {
            let idem = self.random_idem()?;
            self.revoke(me, channel, &sub, idem, now_ms)?;
        }
        Ok(())
    }

    /// Writes the removal of every sub-identity whose sub-delegation has
    /// ended. The issuer acts at the end time. Other authorized members act
    /// [`SUB_REMOVAL_GRACE_MS`] later, so that an absent issuer does not
    /// keep a sub-identity in the channel.
    pub(super) fn expire_subs(&mut self, now_ms: u64, idle_until_ms: u64) -> bool {
        let mut active = false;
        let channels: Vec<ChannelId> = self.lifecycle_open_channels().cloned().collect();
        let locals: Vec<PublicKey> = self.locals.keys().cloned().collect();
        for channel in channels {
            let Ok(members) = self.members(&channel) else {
                continue;
            };
            for (identity, member) in &members {
                let (Some(issuer), Some(end)) = (&member.issuer, member.expires_ms) else {
                    continue;
                };
                if end > now_ms {
                    active |= end <= idle_until_ms;
                    continue;
                }
                let grace = end.saturating_add(SUB_REMOVAL_GRACE_MS);
                let late = grace <= now_ms;
                active |= !late && grace <= idle_until_ms;
                let Some(replica) = self.channels.get_mut(&channel) else {
                    continue;
                };
                // The removal is written only by a member the ACL lets
                // remove this sub-identity.
                let remover = locals
                    .iter()
                    .find(|local| {
                        members.get(*local).is_some_and(|me| {
                            (*local == issuer || late)
                                && replica.may_revoke(local, me.role, identity)
                        })
                    })
                    .cloned();
                let Some(remover) = remover else {
                    continue;
                };
                active = true;
                let Ok(idem) = self.random_idem() else {
                    continue;
                };
                // A failure is retried at the next tick.
                let _ = self.revoke(&remover, &channel, identity, idem, now_ms);
            }
        }
        active
    }
}
