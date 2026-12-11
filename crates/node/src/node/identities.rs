//! Local identities: keys, delegation chains, and KEM key confirmation.

use airc_crypto::{KemPublicKey, KemSecretKey, PublicKey, SecretKey};
use airc_proto::{ChannelId, Delegation, MsgId, ParticipantKind, Signed, TransportBinding};

use super::{Error, Node};
use crate::channel::Reader;

/// A local identity: its keys, owner, delegation chain, and transport
/// binding.
pub(super) struct Local {
    pub(super) secret: SecretKey,
    pub(super) kem_public: KemPublicKey,
    pub(super) owner: PublicKey,
    /// The identity's delegation chain, root first.
    pub(super) chain: Vec<Signed<Delegation>>,
    /// Whether the identity's owner declares it an agent.
    pub(super) agent: bool,
    pub(super) binding: Option<(u64, Signed<TransportBinding>)>,
}

impl Local {
    pub(super) fn reader<'a>(&'a self, identity: &'a PublicKey) -> Reader<'a> {
        Reader {
            identity,
            owner: &self.owner,
            agent: self.agent,
        }
    }
}

impl Node {
    /// Adds an identity with its signing key and the KEM key that channel
    /// keys are wrapped to. `chain` is its delegation chain, root first, and
    /// is empty for an owner key.
    pub fn add_identity(
        &mut self,
        secret: SecretKey,
        kem_secret: KemSecretKey,
        chain: &[Signed<Delegation>],
        now_ms: u64,
    ) -> crate::Result<PublicKey> {
        if self.mailbox {
            return Err(
                airc_proto::Error::Invalid("mailboxes hold no application identities").into(),
            );
        }
        let suite = self.registry.get(secret.suite)?;
        let public = suite.sig_public(&secret)?;
        let kem_public = suite.kem_public(&kem_secret)?;
        let principal = self.verify_current_delegation(chain, &public, None, now_ms)?;
        self.kem_secrets.insert(public.clone(), kem_secret);
        self.locals.insert(
            public.clone(),
            Local {
                secret,
                kem_public,
                owner: principal.owner,
                chain: chain.to_vec(),
                agent: principal.kind == Some(ParticipantKind::Agent),
                binding: None,
            },
        );
        Ok(public)
    }

    /// Replaces the delegation chain of local identity `me`.
    pub fn set_delegation(
        &mut self,
        me: &PublicKey,
        chain: &[Signed<Delegation>],
        now_ms: u64,
    ) -> crate::Result<()> {
        let principal = self.verify_current_delegation(chain, me, None, now_ms)?;
        let local = self.locals.get_mut(me).ok_or(Error::UnknownIdentity)?;
        local.owner = principal.owner;
        local.chain = chain.to_vec();
        local.agent = principal.kind == Some(ParticipantKind::Agent);
        for replica in self.channels.values_mut() {
            replica.invalidate_addressing_for(me);
            if replica.refresh_addressed(local.reader(me), &self.registry) {
                self.addressed_changes.insert(me.clone());
            }
            if replica.refresh_sub_addresses(local.reader(me), &self.registry) {
                self.sub_addressed_changes.insert(me.clone());
            }
        }
        Ok(())
    }

    /// KEM public key of a local identity, to hand to whoever grants it
    /// access or opens a direct channel with it.
    pub fn kem_key(&self, me: &PublicKey) -> crate::Result<KemPublicKey> {
        Ok(self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .kem_public
            .clone())
    }

    /// The KEM key that `who` has confirmed as a current member of a group
    /// channel held here.
    ///
    /// A member's KEM key is stated by whoever admitted it. It is confirmed
    /// once the member has written an entry under that admission: an entry
    /// signs the membership it was written under, and a node writes none
    /// where the key recorded for its identity is not its own
    /// ([`Error::WrongKey`]). A creator states its own key. `None` when no
    /// channel confirms a key, and when two channels confirm different
    /// ones.
    pub fn kem_of(&mut self, who: &PublicKey) -> Option<KemPublicKey> {
        let mut confirmed: Option<KemPublicKey> = None;
        for channel in self.channels.values_mut() {
            let Some(key) = channel.confirmed_kem(who) else {
                continue;
            };
            if confirmed.as_ref().is_some_and(|held| *held != key) {
                return None;
            }
            confirmed = Some(key);
        }
        confirmed
    }

    /// Refuses an entry of `me` under a membership that records a KEM key
    /// for it other than its own.
    pub(super) fn own_key(
        &mut self,
        me: &PublicKey,
        channel: &ChannelId,
        auth: &[MsgId],
    ) -> crate::Result<()> {
        let own = &self
            .locals
            .get(me)
            .ok_or(Error::UnknownIdentity)?
            .kem_public;
        let replica = self
            .channels
            .get_mut(channel)
            .ok_or(Error::UnknownChannel)?;
        if replica.is_direct() || auth.is_empty() {
            return Ok(());
        }
        match replica.members_at(auth).get(me) {
            Some(member) if member.kem_key != *own => Err(Error::WrongKey),
            _ => Ok(()),
        }
    }
}
