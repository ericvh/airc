//! Issuance and atomic redemption of compact capabilities.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use airc_api::text::compact::{self, Capability, Contact, Invitation};
use airc_crypto::{CompactSecret, KeyFingerprint, PublicKey, Registry, suites::Hybrid};
use airc_net::{
    DatagramPermit, PeerId,
    iroh::{CompactResponse, IncomingCompact},
};
use airc_proto::compact::{CompactJoin, ContactBundle, ExchangeReply, ExchangeRequest};
use airc_proto::lifecycle::LifecycleProofRef;
use airc_proto::{ChannelId, HistoryAccess, MsgId, decode_strict, encode};
use airc_runtime::LifecycleReceiptOutcome;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::join::{self, CompactStage};
use super::{Core, Request, Shared, api, channel, idem, node_error, now, result, text};
use crate::state::{self, Journal, Paths};

pub(super) const JOURNAL_FAILED: &str = "journal_failed";

const KEY: &[u8] = b"compact-capabilities/v1";
const MAX_ISSUED: usize = 128;
const MAX_PENDING: usize = 16;
const MAX_CONTACT_REFERENCES: usize = 16;
const CONTACT_REFERENCE_TTL_MS: u64 = 5 * 60 * 1000;
const MAX_USES: u32 = 32;
const MAX_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct State {
    issued: BTreeMap<KeyFingerprint, Issued>,
    pending: BTreeMap<ChannelId, Pending>,
    pub(super) pins: BTreeMap<String, KeyFingerprint>,
}

#[derive(Default)]
pub(super) struct ContactReferences(BTreeMap<String, StagedContact>);

struct StagedContact {
    token: Contact,
    expires_ms: u64,
    deadline: Instant,
}

impl ContactReferences {
    fn stage(
        &mut self,
        token: Contact,
        at: u64,
        clock: Instant,
    ) -> Result<api::ContactReference, api::Error> {
        self.expire(at, clock);
        let expires_ms = token
            .capability
            .expires_ms
            .min(at.saturating_add(CONTACT_REFERENCE_TTL_MS));
        if expires_ms <= at {
            return Err(expired_contact());
        }
        if let Some((reference, staged)) = self.0.iter().find(|(_, staged)| staged.token == token) {
            return Ok(api::ContactReference {
                reference: reference.clone(),
                expires_ms: staged.expires_ms,
            });
        }
        if self.0.len() >= MAX_CONTACT_REFERENCES {
            return Err(api::Error::new(
                "compact_reference_limit",
                "too many staged contact references; resolve one or wait for it to expire",
            ));
        }
        let reference = format!("contact-ref:{}", text::hex(&idem(None)?.0));
        let std::collections::btree_map::Entry::Vacant(slot) = self.0.entry(reference.clone())
        else {
            return Err(api::Error::internal(
                "could not allocate a contact reference",
            ));
        };
        slot.insert(StagedContact {
            token,
            expires_ms,
            deadline: clock + Duration::from_millis(expires_ms - at),
        });
        Ok(api::ContactReference {
            reference,
            expires_ms,
        })
    }

    fn take(&mut self, reference: &str, at: u64, clock: Instant) -> Result<Contact, api::Error> {
        self.expire(at, clock);
        self.0
            .remove(reference)
            .map(|staged| staged.token)
            .ok_or_else(|| {
                api::Error::new(
                    "compact_refused",
                    "this daemon has no live staged contact for that reference; stage it again",
                )
            })
    }

    fn expire(&mut self, at: u64, clock: Instant) {
        self.0
            .retain(|_, staged| staged.expires_ms > at && staged.deadline > clock);
    }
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
    owners: BTreeSet<KeyFingerprint>,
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

enum JoinReply {
    Granted(MsgId),
    Lifecycle {
        reference: LifecycleProofRef,
        bytes: Arc<Vec<u8>>,
        expires_ms: u64,
        permit: DatagramPermit,
    },
}

impl Issued {
    fn redeemable(&self, at: u64, peer_auth: &PublicKey) -> bool {
        self.expires_ms > at && self.peer_auth == KeyFingerprint::peer_auth(peer_auth)
    }
}

impl State {
    pub(super) fn load(journal: &Journal, paths: &Paths) -> Result<Self, state::Error> {
        Self::decode(journal.private(KEY)?, paths)
    }

    fn decode(bytes: Option<Vec<u8>>, paths: &Paths) -> Result<Self, state::Error> {
        bytes.map_or_else(
            || Ok(Self::default()),
            |bytes| decode_strict(&bytes).map_err(|_| state::Error::Malformed(paths.journal())),
        )
    }

    pub(super) fn has_closed_residue(&self, closed: impl Fn(&ChannelId) -> bool) -> bool {
        self.pending.keys().any(&closed)
            || self.issued.values().any(|issued| match &issued.authority {
                Authority::Invite {
                    channel,
                    writer,
                    full_history,
                    remaining,
                    redeemed,
                } => {
                    closed(channel)
                        && (*writer || *full_history || *remaining != 1 || !redeemed.is_empty())
                }
                Authority::Contact(_) => false,
            })
    }

    fn retire_closed(&mut self, closed: impl Fn(&ChannelId) -> bool, at: u64) {
        self.pending.retain(|channel, _| !closed(channel));
        self.issued.retain(|_, issued| {
            if let Authority::Invite {
                channel,
                writer,
                full_history,
                remaining,
                redeemed,
            } = &mut issued.authority
                && closed(channel)
            {
                if *remaining == 0 || issued.expires_ms <= at {
                    return false;
                }
                // The selected proof is the durable closure. Keep only the
                // original verifier, its scope, and whether a use was left.
                *writer = false;
                *full_history = false;
                *remaining = 1;
                redeemed.clear();
            }
            true
        });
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

pub(super) fn stopped_reclamation_pending(
    paths: &Paths,
    closed: &BTreeSet<ChannelId>,
) -> Result<bool, state::Error> {
    if closed.is_empty() {
        return Ok(false);
    }
    let state = State::decode(airc_store::read_private(&paths.journal(), KEY)?, paths)?;
    Ok(state.has_closed_residue(|channel| closed.contains(channel)))
}

impl Shared {
    pub(super) fn reclaim_compact(&self, core: &mut Core) -> Result<(), api::Error> {
        let closed = |channel: &ChannelId| core.node.require_lifecycle_writable(channel).is_err();
        if !core.compact.has_closed_residue(closed) {
            return Ok(());
        }
        let mut state = core.compact.clone();
        state.retire_closed(closed, now());
        for (id, cancellation) in &core.compact_running {
            if let Some(cancellation) = cancellation
                && closed(id)
            {
                cancellation.cancel();
            }
        }
        let written = encode(&state)
            .map_err(|error| state::Error::Delegation(error.to_string()))
            .and_then(|bytes| core.journal.replace_private_for_purge(KEY, &bytes));
        if let Err(error) = written {
            tracing::error!(%error, "compact invitation reclamation failed");
            self.fail_journal(core);
            return Err(journal_unavailable());
        }
        core.compact = state;
        self.touch();
        Ok(())
    }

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
        let (stored, ids) = core.take_stored();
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
        self.recorded(core, &stored, ids);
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
        let address = self.transport.compact_addr();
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
            Request::ContactResolve { token } => {
                self.resolve_compact_contact(parse_contact_token(&token)?)
                    .await
            }
            Request::ContactStage { token } => {
                let token = parse_contact_token(&token)?;
                result(
                    self.core()
                        .contact_references
                        .stage(token, now(), Instant::now())?,
                )
            }
            Request::ContactResolveReference { reference } => {
                let token =
                    self.core()
                        .contact_references
                        .take(&reference, now(), Instant::now())?;
                self.resolve_compact_contact(token).await
            }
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
            ExchangeRequest::Join(signed) => match signed
                .open(&Registry::default())
                .ok()
                .and_then(|opened| self.accept_compact_join(&mut core, opened.value).ok())
            {
                Some(JoinReply::Granted(grant)) => ExchangeReply::Joined(grant),
                Some(JoinReply::Lifecycle {
                    reference,
                    bytes,
                    expires_ms,
                    permit,
                }) => {
                    incoming.reply_lifecycle(reference, bytes, expires_ms, permit);
                    return;
                }
                None => ExchangeReply::Refused,
            },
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
    ) -> Result<JoinReply, api::Error> {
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
        if core.node.require_lifecycle_writable(&channel).is_err() {
            let (reference, bytes, permit) = core
                .node
                .lifecycle_reply(&channel)
                .filter(|_| *remaining > 0)
                .ok_or_else(refused)?;
            return Ok(JoinReply::Lifecycle {
                reference,
                bytes,
                expires_ms: issued.expires_ms,
                permit,
            });
        }
        let members = core.node.members(&channel).map_err(node_error)?;
        if let Some(grant) = redeemed.get(&holder.identity) {
            return members
                .contains_key(&holder.identity)
                .then(|| JoinReply::Granted(grant.clone()))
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
        Ok(JoinReply::Granted(grant))
    }

    pub(super) async fn join_compact(&self, token: &str) -> Result<Value, api::Error> {
        let invite = parse_invitation_token(token)?;
        let id = invite.channel.clone();
        {
            let mut core = self.core();
            self.import_compact_invitation(&mut core, invite, now())?;
            core.compact_running.insert(id.clone(), None);
        }
        self.redeem_compact(id).await
    }

    /// Records a pending invitation for the compact join driver.
    pub(super) fn import_compact_invitation(
        &self,
        core: &mut Core,
        invite: Invitation,
        at: u64,
    ) -> Result<(), api::Error> {
        if invite.capability.expires_ms <= at {
            return Err(api::Error::new(
                "invitation_expired",
                "the invitation has expired",
            ));
        }
        let id = invite.channel.clone();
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
        check_compact_idle(core, &id)?;
        let expires_ms = invite.capability.expires_ms;
        let pins = pin_policy(core, &invite.capability.endpoint);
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
        self.commit_compact_observation(core, state, observation)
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
        let CompactResponse {
            reply,
            route,
            lifecycle_proof,
        } = match exchange.await {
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
        if core.journal_failed {
            return Err(journal_unavailable());
        }
        if let Err(error) = core.node.require_lifecycle_writable(&id) {
            self.reclaim_compact(&mut core)?;
            return Err(node_error(error));
        }
        let valid = core.compact.pending.get(&id).is_some_and(|pending| {
            pending.resume
                && expires_ms > now()
                && pending.pins == pin_policy(&core, &pending.invitation.capability.endpoint)
        });
        if !valid {
            return Err(refused());
        }
        if let ExchangeReply::Lifecycle(reference) = &reply {
            let proof = lifecycle_proof
                .filter(|_| reference.channel == id)
                .ok_or_else(refused)?;
            return Err(self.record_compact_lifecycle(&mut core, &id, &proof));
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
        self.request_sync(&mut core, &address.peer, now())
            .map_err(node_error)?;
        result(self.channel_info(&mut core, &id))
    }

    fn record_compact_lifecycle(
        &self,
        core: &mut Core,
        id: &ChannelId,
        proof: &[u8],
    ) -> api::Error {
        let Core { node, journal, .. } = core;
        match journal.record_invitation_lifecycle_receipt(node, id, proof) {
            Ok(LifecycleReceiptOutcome::Authorized) => {
                if let Err(error) = self.reclaim_compact(core) {
                    return error;
                }
                core.node
                    .require_lifecycle_writable(id)
                    .err()
                    .map_or_else(refused, node_error)
            }
            Ok(LifecycleReceiptOutcome::AwaitingHistory) => {
                node_error(airc_node::Error::ArchivedChannel)
            }
            Ok(LifecycleReceiptOutcome::Refused(error)) => node_error(error),
            Err(error) => {
                tracing::error!(%error, "compact lifecycle receipt journal write failed");
                self.fail_journal(core);
                journal_unavailable()
            }
        }
    }

    pub(super) fn retry_compact(self: &Arc<Self>) {
        let mut core = self.core();
        let at = now();
        let clock = Instant::now();
        core.contact_references.expire(at, clock);
        core.invitation_approvals.expire(at, clock);
        if core.journal_failed {
            return;
        }
        if self.reclaim_compact(&mut core).is_err() {
            return;
        }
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

    async fn resolve_compact_contact(&self, token: Contact) -> Result<Value, api::Error> {
        let capability = token.capability;
        if capability.expires_ms <= now() {
            return Err(expired_contact());
        }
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

fn parse_contact_token(token: &str) -> Result<Contact, api::Error> {
    compact::parse_contact(token).ok_or_else(|| token_error(token, "compact contact"))
}

pub(super) fn parse_invitation_token(token: &str) -> Result<Invitation, api::Error> {
    compact::parse_invitation(token).ok_or_else(|| token_error(token, "compact invitation"))
}

fn expired_contact() -> api::Error {
    api::Error::new(
        "compact_refused",
        "the compact contact has expired; ask for a new one",
    )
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
    fn staged_contacts_share_a_bounded_table_and_keep_the_earlier_deadline() {
        let at = 1_000;
        let clock = Instant::now();
        let mut references = ContactReferences::default();
        let mut token = Contact {
            capability: Capability {
                endpoint: [0; 32],
                peer_auth: KeyFingerprint::of("test peer key", &[]),
                expires_ms: at + 50,
                secret: CompactSecret::generate().unwrap(),
                relays: Vec::new(),
                direct: Vec::new(),
            },
            bundle: KeyFingerprint::of("test contact bundle", &[]),
        };
        let short = references.stage(token.clone(), at, clock).unwrap();
        assert_eq!(short.expires_ms, at + 50);
        assert_eq!(
            references.stage(token.clone(), at + 1, clock).unwrap(),
            short
        );
        assert!(references.take(&short.reference, at + 50, clock).is_err());
        assert!(references.stage(token.clone(), at + 50, clock).is_err());

        token.capability.expires_ms = at + 2 * CONTACT_REFERENCE_TTL_MS;
        for _ in 0..MAX_CONTACT_REFERENCES {
            token.capability.secret = CompactSecret::generate().unwrap();
            let staged = references.stage(token.clone(), at, clock).unwrap();
            assert_eq!(staged.expires_ms, at + CONTACT_REFERENCE_TTL_MS);
        }
        let existing = references.stage(token.clone(), at, clock).unwrap();
        token.capability.secret = CompactSecret::generate().unwrap();
        assert_eq!(
            references.stage(token.clone(), at, clock).unwrap_err().code,
            "compact_reference_limit"
        );
        references.take(&existing.reference, at, clock).unwrap();
        assert!(references.take(&existing.reference, at, clock).is_err());
        references.stage(token, at, clock).unwrap();

        references.expire(
            at - 1,
            clock + Duration::from_millis(CONTACT_REFERENCE_TTL_MS),
        );
        // A wall-clock adjustment cannot prolong the local reference.
        assert!(references.0.is_empty());
    }

    #[test]
    fn retiring_a_closed_group_preserves_each_invitation_deadline() {
        let group = ChannelId::Group(Hybrid.hash(&[b"group"]));
        let closed = |channel: &ChannelId| channel == &group;
        let mut state = State::default();
        let invitations = [
            (KeyFingerprint::from_bytes([1; 48]), 10_000),
            (KeyFingerprint::from_bytes([2; 48]), 300_000),
        ];
        for (verifier, expires_ms) in invitations {
            state.issued.insert(
                verifier,
                Issued {
                    expires_ms,
                    peer_auth: KeyFingerprint::of("test peer key", &[]),
                    authority: Authority::Invite {
                        channel: group.clone(),
                        writer: true,
                        full_history: true,
                        remaining: 2,
                        redeemed: BTreeMap::new(),
                    },
                },
            );
        }

        state.retire_closed(closed, 1_000);

        assert!(!state.has_closed_residue(closed));
        for (verifier, expires_ms) in invitations {
            assert_eq!(state.issued[&verifier].expires_ms, expires_ms);
        }
    }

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
