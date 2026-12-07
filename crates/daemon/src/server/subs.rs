//! Sub-identities: creating, renewing, listing, and forgetting them.

use std::sync::Arc;

use airc_crypto::{KemSecretKey, OsEntropy, PublicKey, Registry, SecretKey};
use airc_node::{SubGrant, Subscription};
use airc_proto::{ChannelId, Delegation, ParticipantKind, Signed, verify_chain};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::{Core, Held, Shared, channel, idem, message, now, result};
use crate::api::{self, Request};
use crate::identity::Identity;
use crate::state::SubRecord;
use crate::text;

/// The validity window of the last link of `chain`, in milliseconds.
fn window_ms(chain: &[Signed<Delegation>], registry: &Registry) -> u64 {
    chain
        .last()
        .and_then(|link| link.open(registry).ok())
        .and_then(|link| {
            link.value
                .not_after_ms
                .map(|end| end.saturating_sub(link.value.not_before_ms))
        })
        .unwrap_or_default()
}

/// The fraction of a sub-identity's lifetime during which `message_wait`
/// reports that the end is near.
const WARN_FRACTION: u64 = 5;

impl Held {
    fn expires_ms(&self) -> u64 {
        *self.admission.borrow()
    }

    /// The helper may only use the overlap of its held chain and the
    /// membership the node has accepted for the same issuer.
    pub(super) fn effective_admission(
        &self,
        node: &mut airc_node::Node,
        identity: &PublicKey,
    ) -> Option<(airc_proto::MsgId, u64)> {
        node.helper_admission(&self.channel, identity, &self.issuer)
            .map(|(generation, end)| (generation, end.min(self.expires_ms())))
    }

    /// When `message_wait` starts to report the end, Unix milliseconds.
    pub(super) fn warn_at_ms(&self) -> u64 {
        self.expires_ms()
            .saturating_sub(self.window_ms / WARN_FRACTION)
    }
}

/// Builds the record of a sub-identity this daemon holds from what was
/// stored. `None` if the stored chain does not verify now, as after its
/// sub-delegation ended.
pub(super) fn held(
    record: &SubRecord,
    secret: &SecretKey,
    kem: &KemSecretKey,
    now_ms: u64,
) -> Option<(PublicKey, Held)> {
    let registry = Registry::default();
    let suite = registry.get(secret.suite).ok()?;
    let public = suite.sig_public(secret).ok()?;
    let chain = text::parse_delegation(&record.chain)?;
    let channel = text::parse_channel(&record.channel)?;
    let principal = verify_chain(&chain, &public, Some(&channel), now_ms, &registry).ok()?;
    let terms = principal.sub?;
    let held = Held {
        identity: Identity {
            public: public.clone(),
            kem: suite.kem_public(kem).ok()?,
            owner: principal.owner,
            kind: principal.kind,
            chain,
        },
        channel,
        issuer: terms.issuer,
        generation: None,
        admission: watch::Sender::new(terms.not_after_ms),
        window_ms: terms.not_after_ms.saturating_sub(terms.not_before_ms),
        warned: false,
    };
    Some((public, held))
}

impl Shared {
    /// Token of the acting identity when it is a sub-identity.
    pub(super) fn sub_token(&self) -> Option<String> {
        (self.me != self.main).then(|| text::identity(&self.me))
    }

    /// This daemon acting as the identity `given` names: its own when
    /// absent, or a sub-identity it holds.
    pub(super) fn as_identity(
        self: &Arc<Self>,
        given: Option<&str>,
    ) -> Result<Arc<Self>, api::Error> {
        let Some(given) = given else {
            return Ok(Arc::clone(self));
        };
        let unknown = || api::Error::new("unknown_identity", "this daemon holds no such identity");
        let identity = text::parse_identity(given).ok_or_else(unknown)?;
        if identity == self.main {
            return Ok(Arc::clone(self));
        }
        if !self.core().subs.contains_key(&identity) {
            return Err(unknown());
        }
        Ok(Arc::new(Self {
            me: identity,
            inner: Arc::clone(&self.inner),
        }))
    }

    /// Keys, chain, owner, and kind of the acting identity.
    pub(super) fn acting<'a>(&self, core: &'a Core) -> Result<&'a Identity, api::Error> {
        if self.me == self.main {
            return Ok(&core.identity);
        }
        Ok(&self.held_sub(core)?.identity)
    }

    pub(super) fn held_sub<'a>(&self, core: &'a Core) -> Result<&'a Held, api::Error> {
        core.subs
            .get(&self.me)
            .ok_or_else(|| api::Error::new("unknown_identity", "the sub-identity was removed"))
    }

    pub(super) fn active_helper<'a>(&self, core: &'a mut Core) -> Result<&'a Held, api::Error> {
        let Core { subs, node, .. } = core;
        subs.get(&self.me)
            .filter(|held| {
                held.effective_admission(node, &self.me)
                    .is_some_and(|(generation, end)| {
                        held.generation.as_ref() == Some(&generation) && end > now()
                    })
            })
            .ok_or_else(|| {
                api::Error::new(
                    "unknown_identity",
                    "this daemon holds no active helper with that identity",
                )
            })
    }

    /// The admitted group for a helper, or unrestricted access for the daemon's identity.
    pub(super) fn channel_scope<'a>(
        &self,
        core: &'a Core,
    ) -> Result<Option<&'a ChannelId>, api::Error> {
        if self.me == self.main {
            return Ok(None);
        }
        Ok(Some(&self.held_sub(core)?.channel))
    }

    /// Tracked channels visible through the acting identity's local API.
    pub(super) fn scoped_channels(&self, core: &Core) -> Result<Vec<ChannelId>, api::Error> {
        Ok(match self.channel_scope(core)? {
            Some(channel) => vec![channel.clone()],
            None => core.node.channels().cloned().collect(),
        })
    }

    /// A held sub-identity as the API reports it.
    pub(super) fn sub_out(&self, core: &mut Core, identity: &PublicKey) -> Option<api::Sub> {
        let held = core.subs.get(identity)?;
        let (channel, issuer, expires_ms) =
            (held.channel.clone(), held.issuer.clone(), held.expires_ms());
        let member = core.node.has_member(&channel, identity);
        Some(api::Sub {
            identity: text::identity(identity),
            channel: text::channel(&channel),
            issuer: text::identity(&issuer),
            expires_ms,
            remaining_ms: expires_ms.saturating_sub(now()),
            member,
        })
    }

    /// The notice a `message_wait` of a sub-identity returns once when
    /// little of its lifetime is left. `Err` holds the time at which the
    /// notice becomes due, if it is not yet.
    pub(super) fn expiring(&self, core: &mut Core) -> Result<Option<api::Sub>, u64> {
        let Some(held) = core.subs.get_mut(&self.me) else {
            return Ok(None);
        };
        if held.warned {
            return Ok(None);
        }
        let due = held.warn_at_ms();
        if now() < due {
            return Err(due);
        }
        held.warned = true;
        let me = self.me.clone();
        Ok(self.sub_out(core, &me))
    }

    /// Forgets the sub-identities that are no longer members of their
    /// channel: removed by their issuer, with their issuer, or at the end
    /// of their lifetime.
    pub(super) fn forget_removed_subs(
        &self,
        core: &mut Core,
        in_scope: impl Fn(&ChannelId) -> bool,
    ) {
        let Core { subs, node, .. } = &mut *core;
        let mut gone = Vec::new();
        for (identity, held) in subs.iter().filter(|(_, held)| in_scope(&held.channel)) {
            match held.effective_admission(node, identity) {
                Some((generation, end)) if held.generation.as_ref() == Some(&generation) => {
                    if end < held.expires_ms() {
                        held.admission.send_replace(end);
                    }
                }
                _ => gone.push(identity.clone()),
            }
        }
        if gone.is_empty() {
            if let Err(error) = core.store.retry_removals(&self.paths) {
                tracing::warn!(%error, "could not flush removed helper keys");
            }
            return;
        }
        let tokens: Vec<String> = gone.iter().map(text::identity).collect();
        for (identity, token) in gone.iter().zip(&tokens) {
            core.subs.remove(identity);
            core.node.remove_identity(identity);
            core.saved.subs.remove(token);
            core.saved.activity_reads.remove(token);
        }
        self.invalidate_streams(|stream| gone.contains(&stream.reader));
        if let Err(error) = core
            .store
            .remove(&self.paths, |identity| tokens.iter().any(|t| t == identity))
        {
            tracing::warn!(%error);
        }
        if let Err(error) = core.saved.store(&self.paths) {
            tracing::warn!(%error);
        }
    }

    fn record(
        &self,
        core: &mut Core,
        channel: &ChannelId,
        granted: &SubGrant,
        kem: airc_crypto::KemPublicKey,
    ) -> Result<(), api::Error> {
        let registry = Registry::default();
        let principal = verify_chain(
            &granted.chain,
            &granted.subject,
            Some(channel),
            now(),
            &registry,
        )
        .map_err(|e| api::Error::new("internal", e.to_string()))?;
        let (generation, end) = core
            .node
            .helper_admission(channel, &granted.subject, &self.me)
            .ok_or_else(|| {
                api::Error::new("unknown_identity", "the helper has no current admission")
            })?;
        let expires_ms = end.min(granted.expires_ms);
        let admission = match core.subs.remove(&granted.subject) {
            Some(previous)
                if previous.generation.as_ref() == Some(&generation)
                    && previous.expires_ms() > now() =>
            {
                previous.admission.send_replace(expires_ms);
                previous.admission
            }
            _ => watch::Sender::new(expires_ms),
        };
        core.subs.insert(
            granted.subject.clone(),
            Held {
                identity: Identity {
                    public: granted.subject.clone(),
                    kem,
                    owner: principal.owner,
                    kind: principal.kind,
                    chain: granted.chain.clone(),
                },
                channel: channel.clone(),
                issuer: self.me.clone(),
                generation: Some(generation),
                admission,
                window_ms: window_ms(&granted.chain, &registry),
                warned: false,
            },
        );
        Ok(())
    }

    pub(super) fn handle_sub(&self, request: Request) -> Result<Value, api::Error> {
        let me = &self.me;
        match request {
            Request::SubCreate {
                channel: token,
                role,
                kind,
                ttl_ms,
                subscribe,
                idem: key,
            } => {
                let id = channel(&token)?;
                let key = idem(key.as_deref())?;
                let retry = text::hex(&key.0);
                let patterns = subscribe
                    .into_iter()
                    .map(|pattern| {
                        if pattern.starts_with("msg:") {
                            message(&pattern).map(Subscription::Exact)
                        } else {
                            Ok(Subscription::Pattern(pattern))
                        }
                    })
                    .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
                let role = match role {
                    None | Some(api::Role::Writer) => airc_proto::Role::Writer,
                    Some(api::Role::Reader) => airc_proto::Role::Reader,
                    Some(api::Role::Operator | api::Role::Admin) => {
                        return Err(api::Error::argument(
                            "role: a sub-identity is a reader or a writer",
                        ));
                    }
                };
                let kind = match kind {
                    Some(api::Kind::Human) => ParticipantKind::Human,
                    Some(api::Kind::Agent) | None => ParticipantKind::Agent,
                };
                let mut core = self.core();
                // A retry returns the sub-identity the first call made.
                let earlier = core
                    .store
                    .records
                    .iter()
                    .find(|record| record.idem == retry)
                    .and_then(|record| text::parse_identity(&record.identity));
                if let Some(earlier) = earlier
                    && let Some(sub) = self.sub_out(&mut core, &earlier)
                {
                    return result(sub);
                }
                let lifetime = match ttl_ms {
                    Some(ttl) => ttl,
                    None => core.node.sub_limits(&id)?.0,
                };
                let registry = Registry::default();
                let suite = registry
                    .get(me.suite)
                    .map_err(|e| api::Error::new("internal", e.to_string()))?;
                let internal = |e: airc_crypto::Error| api::Error::new("internal", e.to_string());
                let (secret, public) = suite.sig_keygen(&mut OsEntropy).map_err(internal)?;
                let (kem_secret, kem_public) =
                    suite.kem_keygen(&mut OsEntropy).map_err(internal)?;
                let stored = (
                    SecretKey::new(secret.suite, secret.expose().to_vec()),
                    KemSecretKey::new(kem_secret.suite, kem_secret.expose().to_vec()),
                );
                let granted = core.node.admit_sub(
                    me,
                    &id,
                    airc_node::SubIdentityAdmission {
                        secret,
                        kem_secret,
                        kind,
                        role,
                        lifetime_ms: lifetime,
                    },
                    key,
                    now(),
                )?;
                if granted.subject != public {
                    return Err(api::Error::new(
                        "not_found",
                        "the sub-identity this retry key created is no longer held",
                    ));
                }
                // The keys are on disk before the grant leaves this daemon.
                // If they cannot be written, the admission is withdrawn.
                let written = core.store.put(
                    &self.paths,
                    text::identity(&public),
                    text::channel(&id),
                    text::delegation(&granted.chain),
                    retry,
                    granted.expires_ms,
                    &stored.0,
                    &stored.1,
                );
                if let Err(error) = written {
                    let withdrawn = idem(None)
                        .and_then(|key| Ok(core.node.revoke(me, &id, &public, key, now())?));
                    if let Err(error) = withdrawn {
                        tracing::warn!(%error.message, "a sub-identity without stored keys remains a member");
                    }
                    core.node.remove_identity(&public);
                    return Err(error.into());
                }
                self.record(&mut core, &id, &granted, kem_public)?;
                if !patterns.is_empty() {
                    let key = idem(None)?;
                    core.node.set_subscriptions(&public, &id, key, patterns)?;
                }
                result(self.sub_out(&mut core, &public))
            }
            Request::SubRenew {
                channel: token,
                identity,
                ttl_ms,
                idem: key,
            } => {
                let id = channel(&token)?;
                let subject = text::parse_identity(&identity)
                    .ok_or_else(|| api::Error::argument("identity"))?;
                let key = idem(key.as_deref())?;
                let mut core = self.core();
                let kem = core
                    .subs
                    .get(&subject)
                    .filter(|held| held.issuer == *me && held.channel == id)
                    .map(|held| held.identity.kem.clone())
                    .ok_or_else(|| {
                        api::Error::new(
                            "not_found",
                            "no such sub-identity of this identity in the channel",
                        )
                    })?;
                let lifetime = match ttl_ms {
                    Some(ttl) => ttl,
                    None => core.node.sub_limits(&id)?.0,
                };
                let granted = core
                    .node
                    .renew_sub(me, &id, &subject, lifetime, key, now())?;
                // A retry leaves what the first call recorded.
                if core.subs[&subject].expires_ms() < granted.expires_ms {
                    core.store.renew(
                        &self.paths,
                        &text::identity(&subject),
                        text::delegation(&granted.chain),
                        granted.expires_ms,
                    )?;
                    self.record(&mut core, &id, &granted, kem)?;
                    self.publish_addresses([subject.clone()]);
                }
                result(self.sub_out(&mut core, &subject))
            }
            Request::SubList => {
                let mut core = self.core();
                let mine: Vec<PublicKey> = core
                    .subs
                    .iter()
                    .filter(|(_, held)| held.issuer == *me)
                    .map(|(identity, _)| identity.clone())
                    .collect();
                let subs: Vec<api::Sub> = mine
                    .iter()
                    .filter_map(|identity| self.sub_out(&mut core, identity))
                    .collect();
                Ok(json!({ "subs": subs }))
            }
            _ => unreachable!("only sub-identity requests are routed here"),
        }
    }
}
