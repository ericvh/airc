//! Issuance and atomic redemption of compact capabilities.

use std::collections::BTreeMap;
use std::sync::Arc;

use airc_api::text::compact::{self, Capability, Contact, Invitation};
use airc_crypto::{CompactSecret, KeyFingerprint, PublicKey, Registry, suites::Hybrid};
use airc_net::{
    PeerId,
    iroh::{CompactResponse, IncomingCompact},
};
use airc_proto::compact::{CompactJoin, ContactBundle, ExchangeReply, ExchangeRequest};
use airc_proto::{ChannelId, HistoryAccess, MsgId, decode_strict, encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::join::{self, CompactStage};
use super::{Core, Request, Shared, api, channel, idem, node_error, now, result, text};
use crate::state::{self, Journal, Paths};

pub(super) const JOURNAL_FAILED: &str = "journal_failed";

const KEY: &[u8] = b"compact-capabilities/v1";
const MAX_ISSUED: usize = 128;
const MAX_PENDING: usize = 16;
const MAX_USES: u32 = 32;
const MAX_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct State {
    issued: BTreeMap<KeyFingerprint, Issued>,
    pending: BTreeMap<ChannelId, Pending>,
    pub(super) pins: BTreeMap<String, KeyFingerprint>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    invitation: Invitation,
    resume: bool,
    pins: PinPolicy,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PinPolicy {
    operator: Option<KeyFingerprint>,
    owners: std::collections::BTreeSet<KeyFingerprint>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Issued {
    expires_ms: u64,
    peer_auth: KeyFingerprint,
    authority: Authority,
}

#[derive(Clone, Serialize, Deserialize)]
enum Authority {
    Invite {
        channel: ChannelId,
        writer: bool,
        full_history: bool,
        remaining: u32,
        redeemed: BTreeMap<PublicKey, MsgId>,
    },
    Contact(ContactBundle),
}

impl Issued {
    fn redeemable(&self, at: u64, peer_auth: &PublicKey) -> bool {
        self.expires_ms > at && self.peer_auth == KeyFingerprint::peer_auth(peer_auth)
    }
}

impl State {
    pub(super) fn load(journal: &Journal, paths: &Paths) -> Result<Self, state::Error> {
        journal.private(KEY)?.map_or_else(
            || Ok(Self::default()),
            |bytes| decode_strict(&bytes).map_err(|_| state::Error::Malformed(paths.journal())),
        )
    }

    pub(super) fn store(
        &self,
        journal: &mut Journal,
        records: &[airc_node::Stored],
        observation: Option<airc_store::Change<'_>>,
    ) -> Result<(), state::Error> {
        let bytes = encode(self).map_err(|error| state::Error::Delegation(error.to_string()))?;
        journal.append_with_private(
            records,
            std::iter::once(airc_store::Change::Put(KEY, &bytes)).chain(observation),
        )
    }

    pub(super) fn after_restore(&mut self) {
        self.issued.clear();
        for pending in self.pending.values_mut() {
            pending.resume = false;
        }
    }

    pub(super) fn cancel_pending(&mut self, endpoint: &[u8]) -> bool {
        let before = self.pending.len();
        self.pending
            .retain(|_, pending| pending.invitation.capability.endpoint != endpoint);
        before != self.pending.len()
    }

    pub(super) fn pending_channels(&self) -> impl Iterator<Item = (&ChannelId, u64)> {
        self.pending
            .iter()
            .map(|(id, pending)| (id, pending.invitation.capability.expires_ms))
    }

    pub(super) fn pending_resume(&self, channel: &ChannelId) -> Option<bool> {
        self.pending.get(channel).map(|pending| pending.resume)
    }
}

impl Shared {
    pub(super) fn commit_compact(&self, core: &mut Core, state: State) -> Result<(), api::Error> {
        self.commit_compact_observation(core, state, None)
    }

    fn commit_compact_observation(
        &self,
        core: &mut Core,
        state: State,
        observations: Option<join::State>,
    ) -> Result<(), api::Error> {
        if core.journal_failed {
            return Err(journal_unavailable());
        }
        let stored = core.node.take_stored();
        let encoded = observations
            .as_ref()
            .map(|observations| observations.encode(&self.paths))
            .transpose();
        let written = encoded.and_then(|bytes| {
            let change = bytes
                .as_deref()
                .map(|bytes| airc_store::Change::Put(join::KEY, bytes));
            state.store(&mut core.journal, &stored, change)
        });
        if let Err(error) = written {
            tracing::error!(%error, "compact exchange journal write failed");
            self.fail_journal(core);
            return Err(journal_unavailable());
        }
        core.compact = state;
        if let Some(observations) = observations {
            core.join_observations = observations;
        }
        self.touch();
        Ok(())
    }

    fn make_capability(&self, ttl_ms: u64) -> Result<Capability, api::Error> {
        if !(1..=MAX_TTL_MS).contains(&ttl_ms) {
            return Err(api::Error::invalid(
                "compact capability lifetime must be within seven days",
            ));
        }
        let mut address = self.transport.addr();
        if !address.relays.is_empty() {
            address.direct.clear();
        }
        Ok(Capability {
            endpoint: address
                .peer
                .0
                .try_into()
                .map_err(|_| api::Error::internal("invalid local endpoint"))?,
            peer_auth: KeyFingerprint::peer_auth(&self.transport.peer_auth_key()),
            expires_ms: now().saturating_add(ttl_ms),
            secret: CompactSecret::generate().map_err(api::Error::internal)?,
            relays: address.relays,
            direct: address.direct,
        })
    }

    pub(super) async fn handle_compact(&self, request: Request) -> Result<Value, api::Error> {
        match request {
            Request::ChannelInviteCompact {
                channel: id,
                role,
                history,
                ttl_ms,
                uses,
            } => {
                let channel = channel(&id)?;
                if channel.is_direct()
                    || channel.suite() != Hybrid::ID
                    || !role.is_ordinary()
                    || !(1..=MAX_USES).contains(&uses)
                {
                    return Err(api::Error::invalid(
                        "compact invitations require a hybrid group, reader or writer, and 1 to 32 uses",
                    ));
                }
                let mut core = self.core();
                Self::check_inviter(&mut core, &self.me, &channel, history)?;
                let capability = self.make_capability(ttl_ms)?;
                let invitation = Invitation {
                    capability,
                    channel,
                };
                let invite = compact::invitation(&invitation).ok_or_else(too_long)?;
                self.issue_compact(
                    &mut core,
                    invitation.capability.secret.invitation_verifier(),
                    &invitation.capability,
                    Authority::Invite {
                        channel: invitation.channel.clone(),
                        writer: role == api::Role::Writer,
                        full_history: history == api::History::Full,
                        remaining: uses,
                        redeemed: BTreeMap::new(),
                    },
                )?;
                result(api::Invite {
                    invite,
                    channel: text::channel(&invitation.channel),
                    expires_ms: invitation.capability.expires_ms,
                    uses,
                })
            }
            Request::ContactIssue { ttl_ms } => {
                let mut core = self.core();
                let bundle = contact_bundle(&core);
                bundle.validate(&Registry::default()).map_err(|_| {
                    api::Error::invalid("a compact contact requires a hybrid identity")
                })?;
                let capability = self.make_capability(ttl_ms)?;
                let contact = Contact {
                    bundle: bundle.fingerprint().map_err(api::Error::internal)?,
                    capability,
                };
                let encoded = compact::contact(&contact).ok_or_else(too_long)?;
                let reference = contact.capability.secret.contact_verifier();
                self.issue_compact(
                    &mut core,
                    reference,
                    &contact.capability,
                    Authority::Contact(bundle),
                )?;
                result(
                    json!({"contact": encoded, "reference": compact::fingerprint(reference), "expires_ms": contact.capability.expires_ms}),
                )
            }
            Request::ContactResolve { token } => self.resolve_compact_contact(&token).await,
            Request::ContactWithdraw { reference } => {
                let reference = compact::parse_fingerprint(&reference)
                    .ok_or_else(|| api::Error::argument("contact reference"))?;
                let mut core = self.core();
                let mut state = core.compact.clone();
                if matches!(
                    state.issued.get(&reference).map(|i| &i.authority),
                    Some(Authority::Contact(_))
                ) {
                    state.issued.remove(&reference);
                    self.commit_compact(&mut core, state)?;
                }
                result(json!({}))
            }
            Request::ChannelJoinResume { channel: id } => {
                let id = channel(&id)?;
                {
                    let mut core = self.core();
                    check_compact_idle(&core, &id)?;
                    let mut state = core.compact.clone();
                    let pending = state.pending.get_mut(&id).ok_or_else(refused)?;
                    pending.pins = pin_policy(&core, &pending.invitation.capability.endpoint);
                    pending.resume = true;
                    self.commit_compact(&mut core, state)?;
                    core.compact_running.insert(id.clone(), None);
                }
                self.redeem_compact(id).await
            }
            Request::ChannelJoinCancel { channel: id } => {
                let id = channel(&id)?;
                let mut core = self.core();
                let Some(pending) = core.compact.pending.get(&id) else {
                    return result(json!({"cancelled": false}));
                };
                let expires_ms = pending.invitation.capability.expires_ms;
                let mut state = core.compact.clone();
                state.pending.remove(&id);
                if let Some(Some(cancellation)) = core.compact_running.get(&id) {
                    cancellation.cancel();
                }
                let observation = core.join_observations.update_compact(
                    &id,
                    expires_ms,
                    CompactStage::INVITATION_REQUIRED,
                );
                self.commit_compact_observation(&mut core, state, observation)?;
                result(json!({"cancelled": true}))
            }
            _ => unreachable!("request belongs to compact key sharing"),
        }
    }

    fn issue_compact(
        &self,
        core: &mut Core,
        verifier: KeyFingerprint,
        capability: &Capability,
        authority: Authority,
    ) -> Result<(), api::Error> {
        let mut state = core.compact.clone();
        let at = now();
        state.issued.retain(|_, issued| issued.expires_ms > at);
        if state.issued.len() >= MAX_ISSUED {
            return Err(api::Error::invalid(
                "too many outstanding compact capabilities",
            ));
        }
        state.issued.insert(
            verifier,
            Issued {
                expires_ms: capability.expires_ms,
                peer_auth: capability.peer_auth,
                authority,
            },
        );
        self.commit_compact(core, state)
    }

    pub(super) fn receive_compact(&self, incoming: IncomingCompact) {
        let mut core = self.core();
        if !incoming.is_open() || core.journal_failed {
            return;
        }
        let reply = match &incoming.request {
            ExchangeRequest::Join(signed) => signed
                .open(&Registry::default())
                .ok()
                .and_then(|opened| self.accept_compact_join(&mut core, opened.value).ok())
                .map_or(ExchangeReply::Refused, ExchangeReply::Joined),
            ExchangeRequest::Contact(secret) => {
                let bundle = core
                    .compact
                    .issued
                    .get(&secret.contact_verifier())
                    .filter(|issued| issued.redeemable(now(), &self.transport.peer_auth_key()))
                    .and_then(|issued| match &issued.authority {
                        Authority::Contact(bundle) if bundle == &contact_bundle(&core) => {
                            Some(bundle.clone())
                        }
                        _ => None,
                    });
                bundle.map_or(ExchangeReply::Refused, ExchangeReply::Contact)
            }
        };
        incoming.reply(reply);
    }

    fn accept_compact_join(
        &self,
        core: &mut Core,
        request: CompactJoin,
    ) -> Result<MsgId, api::Error> {
        let CompactJoin {
            issuer,
            channel,
            holder,
            secret,
        } = request;
        if self.transport.peer_id().0 != issuer {
            return Err(refused());
        }
        let verifier = secret.invitation_verifier();
        let at = now();
        let mut issued = core
            .compact
            .issued
            .get(&verifier)
            .filter(|issued| issued.redeemable(at, &self.transport.peer_auth_key()))
            .cloned()
            .ok_or_else(refused)?;
        let Authority::Invite {
            channel: issued_channel,
            writer,
            full_history,
            remaining,
            redeemed,
        } = &mut issued.authority
        else {
            return Err(refused());
        };
        if *issued_channel != channel {
            return Err(refused());
        }
        let members = core.node.members(&channel).map_err(node_error)?;
        if let Some(grant) = redeemed.get(&holder.identity) {
            return members
                .contains_key(&holder.identity)
                .then(|| grant.clone())
                .ok_or_else(refused);
        }
        if *remaining == 0
            || members.contains_key(&holder.identity)
            || core
                .node
                .removed(&channel, &holder.identity)
                .map_err(node_error)?
        {
            return Err(refused());
        }
        Self::check_inviter(
            core,
            &self.me,
            &channel,
            if *full_history {
                api::History::Full
            } else {
                api::History::New
            },
        )?;
        let grant = core
            .node
            .grant(
                &self.me,
                &channel,
                airc_node::MemberAdmission {
                    subject: &holder.identity,
                    kem_key: &holder.kem_key,
                    chain: &holder.chain,
                    role: if *writer {
                        airc_proto::Role::Writer
                    } else {
                        airc_proto::Role::Reader
                    },
                    history: if *full_history {
                        HistoryAccess::Full
                    } else {
                        HistoryAccess::FromGrant
                    },
                },
                idem(None)?,
                at,
            )
            .map_err(node_error)?;
        *remaining -= 1;
        redeemed.insert(holder.identity, grant.clone());
        let mut state = core.compact.clone();
        state.issued.insert(verifier, issued);
        tracing::debug!(name: "compact_grant_committing", "committing compact grant");
        self.commit_compact(core, state)?;
        tracing::debug!(name: "compact_grant_committed", "committed compact grant");
        Ok(grant)
    }

    pub(super) async fn join_compact(&self, token: &str) -> Result<Value, api::Error> {
        let invite = compact::parse_invitation(token)
            .ok_or_else(|| token_error(token, "compact invitation"))?;
        let id = invite.channel.clone();
        {
            let mut core = self.core();
            let at = now();
            if invite.capability.expires_ms <= at {
                return Err(api::Error::new(
                    "invitation_expired",
                    "the invitation has expired",
                ));
            }
            core.node
                .check_join_authority(&self.me, &id, at)
                .map_err(node_error)?;
            let mut state = core.compact.clone();
            state
                .pending
                .retain(|_, pending| pending.invitation.capability.expires_ms > at);
            if state.pending.len() >= MAX_PENDING && !state.pending.contains_key(&id) {
                return Err(api::Error::invalid("too many pending compact invitations"));
            }
            check_compact_idle(&core, &id)?;
            let expires_ms = invite.capability.expires_ms;
            let pins = pin_policy(&core, &invite.capability.endpoint);
            state.pending.insert(
                id.clone(),
                Pending {
                    invitation: invite,
                    resume: true,
                    pins,
                },
            );
            let observation = core.join_observations.observe_compact(
                &id,
                expires_ms,
                CompactStage::CONTACTING_ISSUER,
            );
            self.commit_compact_observation(&mut core, state, observation)?;
            core.compact_running.insert(id.clone(), None);
        }
        self.redeem_compact(id).await
    }

    /// Drives a join reserved under the same lock that selected its invitation.
    async fn redeem_compact(&self, id: ChannelId) -> Result<Value, api::Error> {
        let _attempt = Attempt {
            shared: self,
            channel: &id,
        };
        let (address, expires_ms, exchange) = {
            let mut core = self.core();
            let pending = core
                .compact
                .pending
                .get(&id)
                .filter(|pending| pending.resume)
                .ok_or_else(refused)?;
            let invitation = pending.invitation.clone();
            let capability = &invitation.capability;
            if pending.pins != pin_policy(&core, &capability.endpoint) {
                let mut state = core.compact.clone();
                state.pending.remove(&id);
                self.commit_compact(&mut core, state)?;
                return Err(refused());
            }
            let request = core
                .node
                .compact_join(
                    &self.me,
                    capability.endpoint,
                    id.clone(),
                    capability.secret.clone(),
                    now(),
                )
                .map_err(node_error)?;
            let address = capability.address();
            let (cancellation, exchange) = self.transport.prepare_compact_exchange(
                &address,
                capability.peer_auth,
                capability.expires_ms,
                ExchangeRequest::Join(request),
            );
            *core
                .compact_running
                .get_mut(&id)
                .expect("reserved compact join") = cancellation;
            (address, capability.expires_ms, exchange)
        };
        let CompactResponse { reply, route } = match exchange.await {
            Ok(reply) => reply,
            Err(error) => {
                let mut core = self.core();
                if !core.compact.pending.contains_key(&id) {
                    return Err(refused());
                }
                if core.compact.pending_resume(&id) == Some(true)
                    && let Some(observation) = core.join_observations.update_compact(
                        &id,
                        expires_ms,
                        exchange_stage(&error),
                    )
                {
                    self.commit_join_observations(&mut core, observation)?;
                }
                return Err(exchange_error(error));
            }
        };
        let mut core = self.core();
        if !core.compact.pending.contains_key(&id) {
            return Err(refused());
        }
        let mut state = core.compact.clone();
        state.pending.remove(&id);
        if !matches!(reply, ExchangeReply::Joined(_)) {
            let observation = core.join_observations.update_compact(
                &id,
                expires_ms,
                CompactStage::INVITATION_REQUIRED,
            );
            self.commit_compact_observation(&mut core, state, observation)?;
            return Err(refused());
        }
        let route = route.filter(|route| !self.transport.has_address(&route.peer));
        core.update_saved(&self.paths, |saved| {
            let token = text::channel(&id);
            if !saved.channels.contains(&token) {
                saved.channels.push(token);
            }
            if let Some(route) = &route {
                saved.remember_peer(&route.peer, text::peer_addr(route), now());
            }
        })?;
        if let Some(route) = route {
            self.transport.add_peer(&route).map_err(exchange_error)?;
        }
        core.node.join(&id);
        let observation =
            core.join_observations
                .update_compact(&id, expires_ms, CompactStage::AWAITING_GRANT);
        self.commit_compact_observation(&mut core, state, observation)?;
        core.node.sync(&address.peer, now()).map_err(node_error)?;
        result(self.channel_info(&mut core, &id))
    }

    pub(super) fn retry_compact(self: &Arc<Self>) {
        let mut core = self.core();
        if core.journal_failed {
            return;
        }
        let at = now();
        let expired = core
            .compact
            .pending_channels()
            .any(|(_, expiry)| expiry <= at)
            || core
                .compact
                .issued
                .values()
                .any(|issued| issued.expires_ms <= at);
        if expired {
            let mut state = core.compact.clone();
            state.pending.retain(|id, pending| {
                let valid = pending.invitation.capability.expires_ms > at;
                if !valid && let Some(Some(cancellation)) = core.compact_running.get(id) {
                    cancellation.cancel();
                }
                valid
            });
            state.issued.retain(|_, issued| issued.expires_ms > at);
            if self.commit_compact(&mut core, state).is_err() {
                return;
            }
        }
        if !core.compact_running.is_empty() {
            return;
        }
        let mut active = core
            .compact
            .pending
            .iter()
            .filter(|(_, pending)| pending.resume);
        let next = active
            .clone()
            .find(|(id, _)| {
                core.compact_retry_cursor
                    .as_ref()
                    .is_none_or(|last| *id > last)
            })
            .or_else(|| active.next())
            .map(|(id, _)| id.clone());
        if let Some(id) = next {
            core.compact_retry_cursor = Some(id.clone());
            core.compact_running.insert(id.clone(), None);
            let shared = Arc::clone(self);
            tokio::spawn(async move {
                let _ = shared.redeem_compact(id).await;
            });
        }
    }

    async fn resolve_compact_contact(&self, token: &str) -> Result<Value, api::Error> {
        let token =
            compact::parse_contact(token).ok_or_else(|| token_error(token, "compact contact"))?;
        let capability = token.capability;
        let reply = self
            .transport
            .compact_exchange(
                &capability.address(),
                capability.peer_auth,
                capability.expires_ms,
                ExchangeRequest::Contact(capability.secret.clone()),
            )
            .await
            .map_err(exchange_error)?;
        let ExchangeReply::Contact(bundle) = reply else {
            return Err(refused());
        };
        bundle
            .validate(&Registry::default())
            .map_err(|_| refused())?;
        if bundle.fingerprint().map_err(api::Error::internal)? != token.bundle {
            return Err(refused());
        }
        airc_proto::verify_chain(
            &bundle.chain,
            &bundle.identity,
            None,
            now(),
            &Registry::default(),
        )
        .map_err(|_| refused())?;
        result(json!({
            "contact": text::contact(&bundle.identity, &bundle.kem_key, &bundle.chain),
            "identity": text::identity(&bundle.identity),
        }))
    }
}

struct Attempt<'a> {
    shared: &'a Shared,
    channel: &'a ChannelId,
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        self.shared.core().compact_running.remove(self.channel);
    }
}

fn contact_bundle(core: &Core) -> ContactBundle {
    ContactBundle {
        identity: core.identity.public.clone(),
        kem_key: core.identity.kem.clone(),
        chain: core.identity.chain.clone(),
    }
}

fn pin_policy(core: &Core, endpoint: &[u8]) -> PinPolicy {
    let token = text::hex(endpoint);
    let operator = core.compact.pins.get(&token).copied().or_else(|| {
        core.saved
            .peer_pins
            .get(&token)
            .and_then(|key| text::parse_peer_auth_key(key))
            .as_ref()
            .map(KeyFingerprint::peer_auth)
    });
    PinPolicy {
        operator,
        owners: core
            .owner_pins
            .iter()
            .filter(|(id, _)| id.0 == endpoint)
            .map(|(_, key)| KeyFingerprint::peer_auth(key))
            .collect(),
    }
}

/// Selects a pin to add when the invitation agrees with the configured pins.
pub(super) fn invitation_pin(
    core: &Core,
    peer: &PeerId,
    key: Option<&PublicKey>,
) -> Result<Option<String>, api::Error> {
    let Some(key) = key else {
        return Ok(None);
    };
    let fingerprint = KeyFingerprint::peer_auth(key);
    let pins = pin_policy(core, &peer.0);
    if pins.operator.is_some_and(|pin| pin != fingerprint)
        || !pins.owners.is_empty() && !pins.owners.contains(&fingerprint)
    {
        return Err(api::Error::new(
            "peer_pin_conflict",
            "the invitation's peer authentication key conflicts with the inviter's pinned key",
        ));
    }
    Ok((pins.operator.is_none() && pins.owners.is_empty()).then(|| text::peer_auth_key(key)))
}

fn check_compact_idle(core: &Core, id: &ChannelId) -> Result<(), api::Error> {
    if core.compact_running.contains_key(id) {
        return Err(api::Error::new(
            "compact_pending",
            "compact admission is already in progress",
        ));
    }
    Ok(())
}

fn refused() -> api::Error {
    api::Error::new("compact_refused", "the compact capability was refused")
}

pub(super) fn journal_unavailable() -> api::Error {
    api::Error::new(JOURNAL_FAILED, "the journal is unavailable")
}

fn too_long() -> api::Error {
    api::Error::invalid("the routes do not fit a compact token")
}

fn token_error(token: &str, kind: &str) -> api::Error {
    if compact::unsupported_version(token) {
        return api::Error::new(
            "compact_version",
            "this daemon does not support the compact token version; check for an update",
        );
    }
    api::Error::argument(kind)
}

fn exchange_error(error: airc_net::iroh::Error) -> api::Error {
    match error {
        airc_net::iroh::Error::CompactRoute => api::Error::new(
            "compact_route",
            "configure the compact token's route before retrying",
        ),
        airc_net::iroh::Error::PeerAuthUnpinned | airc_net::iroh::Error::PeerAuthFailed(_) => {
            api::Error::new(
                "peer_auth_failed",
                "the compact peer did not prove the expected key",
            )
        }
        _ => api::Error::new(
            "compact_exchange",
            "the peer did not complete compact key sharing; check its route and version",
        ),
    }
}

fn exchange_stage(error: &airc_net::iroh::Error) -> CompactStage {
    use airc_net::iroh::Error;
    match error {
        Error::CompactRoute => CompactStage::ROUTE_APPROVAL_REQUIRED,
        error if error.is_peer_authentication_failure() => {
            CompactStage::ISSUER_AUTHENTICATION_FAILED
        }
        _ => CompactStage::EXCHANGE_INCOMPLETE,
    }
}

#[cfg(test)]
mod tests {
    use airc_crypto::{SeededEntropy, Suite};

    use super::*;

    #[test]
    fn an_issued_capability_requires_the_current_key_before_its_deadline() {
        let mut entropy = SeededEntropy::new(b"issued compact capability");
        let (_, issuing_key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        let (_, current_key) = Hybrid.sig_keygen(&mut entropy).unwrap();
        let issued = Issued {
            expires_ms: 1_000,
            peer_auth: KeyFingerprint::peer_auth(&issuing_key),
            authority: Authority::Invite {
                channel: ChannelId::Group(Hybrid.hash(&[b"group"])),
                writer: false,
                full_history: false,
                remaining: 1,
                redeemed: BTreeMap::new(),
            },
        };

        assert!(issued.redeemable(999, &issuing_key));
        assert!(!issued.redeemable(999, &current_key));
        assert!(!issued.redeemable(1_000, &issuing_key));
    }
}
