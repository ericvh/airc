//! One local recipient. No contact or decision leaves before the journal
//! confirms the transition. A binding alone cannot release a contact.
use super::{Error, Node, Sealed};
use airc_crypto::{Digest, KemPublicKey, KemSecretKey, KeyFingerprint, PublicKey, Registry};
use airc_proto::introduction::{
    Binding, Choice, Confirmation, Contact, Decision, Disclosure, Leg, Permission, RefusalOutcome,
    RefusalReceipt, Relay, Request, Revalidation,
};
use airc_proto::{
    Error::Invalid, IdemKey, Signed, TransportBinding, TransportKind, decode_strict, encode,
};
use serde::{Deserialize, Serialize};

const BLOCK: &str = "airc introduction block v1";
const INDEX: &str = "airc introduction recipient row v1";
pub(super) const SEAL: &str = "airc introduction recipient v1";
const SECRET: &str = "airc introduction exchange secret v1";

/// Verified handle for one recipient and one signed request.
pub struct RecipientRequest {
    signed: Signed<Request>,
    request: Request,
    id: Digest,
    // Only a newly arrived signed request may initialise a journal row.
    recovered: bool,
}

impl RecipientRequest {
    /// Locate one saved leg by its authenticated request ID.
    pub fn selector(id: &Digest) -> [u8; 48] {
        KeyFingerprint::of(INDEX, &[&id.suite.0.to_be_bytes(), id.bytes.as_slice()]).to_bytes()
    }

    /// Verify the request against the intended local identity.
    pub fn new(
        signed: Signed<Request>,
        recipient: &PublicKey,
        registry: &Registry,
    ) -> crate::Result<Self> {
        let opened = signed.open(registry)?;
        if &opened.value.recipient != recipient {
            return Err(Invalid("wrong introduction recipient").into());
        }
        Ok(Self {
            signed,
            request: opened.value,
            id: opened.id,
            recovered: false,
        })
    }

    /// Signed request for the local owner's review. Never share with the opposite participant.
    pub fn evidence(&self) -> &Signed<Request> {
        &self.signed
    }

    /// The authenticated request to display when asking for consent.
    pub fn request(&self) -> &Request {
        &self.request
    }

    /// The request ID used for explicit owner permission and local retries.
    pub fn id(&self) -> &Digest {
        &self.id
    }

    /// Row selector, authenticated as associated data.
    pub fn journal_key(&self) -> [u8; 48] {
        Self::selector(&self.id)
    }
}

/// The identity whose contact the recipient explicitly selects.
pub enum ContactChoice<'a> {
    /// The identity addressed by the request.
    Primary,
    /// A separate node with its own signing, encryption and endpoint keys.
    Private(&'a Node, &'a PublicKey),
}

/// Local reservation of an independently provisioned identity. Only the
/// chosen contact enters the relay. The directory identifier remains local.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateIdentity {
    /// Random directory identifier within the private state root.
    pub directory: IdemKey,
    /// The new identity. It has no delegation chain.
    pub identity: PublicKey,
    /// The private identity's independent direct channel key.
    pub kem: KemPublicKey,
    /// The endpoint type for this relationship.
    pub transport: TransportKind,
    /// Independent endpoint ID.
    #[serde(with = "airc_crypto::bytes")]
    pub endpoint: Vec<u8>,
}

/// One outstanding recipient challenge. Consume it once. Never save it
/// in the journal or accept it from the network.
pub struct Challenge([u8; 32]);

impl Challenge {
    /// The value to send to the coordinator with the decision ID.
    pub fn nonce(&self) -> [u8; 32] {
        self.0
    }
}

/// A local choice or incoming evidence for one verified request.
pub enum Response<'a> {
    /// Save the request without answering it. Duplicates return local status.
    Receive,
    /// Retrieve an already signed choice after interrupted delivery.
    /// Never creates a new decision or returns contact material.
    ResumeDecision,
    /// Look up the local identity reserved for this request, if any.
    PrivateIdentity,
    /// Locate a previously installed journal after expiry. Returns only
    /// the local reservation, never a decision or contact.
    ExpiredPrivateIdentity,
    /// Pin an independent identity before asking for permission or consent.
    PreparePrivate {
        /// Opaque local directory identifier.
        directory: IdemKey,
        /// Fresh independent node.
        node: &'a Node,
        /// Signing key held by the fresh node.
        identity: &'a PublicKey,
    },
    /// Invalidate stale requests and approvals on detected restore.
    Restore,
    /// A verified closure sent by the coordinator. Never discard a delivered contact.
    End,
    /// Dismiss a pending request without informing anyone.
    Dismiss,
    /// Decline or request withdrawal of an uncommitted approval.
    Decline,
    /// Record the coordinator's signed receipt for a local refusal.
    Acknowledge(&'a Signed<RefusalReceipt>),
    /// Trust this specific introducer for this specific request.
    Accept {
        /// The verified key the participant explicitly selected.
        trusted_introducer: &'a PublicKey,
        /// Contact the other participant may receive.
        contact: ContactChoice<'a>,
        /// Required for agents. Never forwarded to either other party.
        permission: Option<&'a Signed<Permission>>,
    },
    /// Check this leg for a release attempt on the opposite leg.
    Revalidate {
        /// This participant's committed binding, signed by the introducer.
        binding: &'a Signed<Binding>,
        /// Opaque challenge from the introducer.
        challenge: &'a Digest,
    },
    /// Release only against a fresh signed confirmation of both decisions.
    Release {
        /// Outstanding local challenge, consumed even on failure.
        challenge: Challenge,
        /// Binding for this leg.
        binding: &'a Signed<Binding>,
        /// Confirmation from the coordinator.
        proof: &'a Signed<Confirmation>,
    },
    /// Verify and retain a contact after local commitment.
    Deliver(&'a Relay),
    /// Recover a committed incoming contact after an interrupted local handoff.
    /// This never produces an outgoing relay.
    RecoverContact,
}

/// Result available only after successful journal persistence.
pub enum ResponseStatus {
    /// The local recipient has blocked this introducer.
    Blocked,
    /// Waiting for an explicit local choice.
    Waiting,
    /// Local identity reservation. This conveys no permission to accept.
    PrivateIdentity(Box<PrivateIdentity>),
    /// Already accepted. A duplicate request alone sends no response.
    Accepted {
        /// True once the outgoing contact has been committed for delivery.
        released: bool,
        /// Decision ID to use in a challenge to the coordinator.
        decision: Digest,
        /// Local identity for this relationship.
        identity: PublicKey,
    },
    /// Locally closed. Retry Decline to send the refusal or withdrawal.
    RefusalPending,
    /// A verified outcome recorded locally. Neither outcome permits release.
    Acknowledged(RefusalOutcome),
    /// Chosen decision for the coordinator, including a refusal.
    Decision(Signed<Decision>),
    /// The recipient has withdrawn locally. Await coordinator acknowledgement.
    Withdrawing(Signed<Decision>),
    /// No action is permitted after dismissal or refusal.
    Closed,
    /// No contact can be released, including after clock reversal.
    Expired,
    /// Return to the introducer alone. This never contains a contact.
    Revalidated(Signed<Revalidation>),
    /// Only these opaque bytes may be relayed to the other recipient.
    Outbound(Relay),
    /// Authenticated peer contact, still requiring endpoint authentication.
    Received {
        /// Only this local identity should receive the peer contact.
        identity: PublicKey,
        /// Contact for use by the chosen identity.
        peer: Box<Contact>,
    },
}

/// A proposed local update. The result is inaccessible before persistence.
pub struct PreparedResponse {
    unless: Option<[u8; 48]>,
    sealed: Option<Vec<u8>>,
    status: ResponseStatus,
}

impl PreparedResponse {
    /// Persist changed bytes or confirm that the original row remains current.
    /// The second argument is a blocking key that must still be absent
    /// in the same transaction, including on a retry without a write.
    pub fn commit<E>(
        self,
        write: impl FnOnce(Option<&[u8]>, Option<&[u8]>) -> Result<bool, E>,
    ) -> Result<crate::Result<ResponseStatus>, E> {
        if !write(
            self.sealed.as_deref(),
            self.unless.as_ref().map(|key| key.as_slice()),
        )? {
            return Ok(Err(Invalid("stale introduction response").into()));
        }
        Ok(Ok(self.status))
    }
}

#[derive(Serialize, Deserialize)]
struct Received {
    private: Option<PrivateIdentity>,
    request: Signed<Request>,
    state: State,
}

#[derive(Serialize, Deserialize)]
enum State {
    Waiting,
    Dismissed,
    Declined(Signed<Decision>),
    Withdrawing(Signed<Decision>),
    Accepted(Box<Approval>),
    Expired,
    RefusalPending {
        withdrawal: bool,
    },
    // Appended in journal 36. Do not renumber earlier variants.
    Acknowledged {
        refusal: Signed<Decision>,
        receipt: Signed<RefusalReceipt>,
    },
}

#[derive(Serialize, Deserialize)]
struct Approval {
    decision: Signed<Decision>,
    permission: Option<Signed<Permission>>,
    disclosure: Disclosure,
    secret: Sealed,
    delivery: Option<Delivery>,
}

#[derive(Serialize, Deserialize)]
struct Delivery {
    binding: Signed<Binding>,
    #[serde(with = "airc_crypto::bytes")]
    outbound: Vec<u8>,
    received: Option<Contact>,
}

impl Node {
    /// Opaque marker scoped to the receiving identity and introducer.
    /// The local secret prevents guessing pairs from public keys alone.
    pub fn introduction_block_key(&self, handle: &RecipientRequest) -> crate::Result<[u8; 48]> {
        let actor = &handle.request.recipient;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let key = suite.derive_key(BLOCK, local.secret.expose(), suite.aead_key_len());
        let other = &handle.request.introducer;
        Ok(KeyFingerprint::of(
            BLOCK,
            &[
                key.expose(),
                &actor.suite.0.to_be_bytes(),
                &actor.bytes,
                &other.suite.0.to_be_bytes(),
                &other.bytes,
            ],
        )
        .to_bytes())
    }

    /// Reopen a recipient row after restart using only the local actor and
    /// opaque selector retained by the driver. Call Response::Receive to
    /// check expiry and recover local status before acting.
    pub fn recover_introduction_request(
        &self,
        actor: &PublicKey,
        selector: &[u8; 48],
        bytes: &[u8],
    ) -> crate::Result<RecipientRequest> {
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let key = suite.derive_key(SEAL, local.secret.expose(), suite.aead_key_len());
        let plain = Sealed::decode(bytes)?.open(suite, &key, selector)?;
        self.open_saved_request(actor, selector, &plain)
    }

    pub(super) fn open_saved_request(
        &self,
        actor: &PublicKey,
        selector: &[u8; 48],
        plain: &[u8],
    ) -> crate::Result<RecipientRequest> {
        let held: Received = decode_strict(plain)?;
        let mut handle = RecipientRequest::new(held.request, actor, &self.registry)?;
        handle.recovered = true;
        if &handle.journal_key() != selector {
            return Err(Invalid("wrong introduction selector").into());
        }
        Ok(handle)
    }

    /// Generate an in-memory challenge for a fresh confirmation, also
    /// required when retrying delivery after a restart.
    pub fn introduction_challenge(&mut self) -> crate::Result<Challenge> {
        let mut bytes = [0; 32];
        self.entropy.fill(&mut bytes)?;
        if bytes == [0; 32] {
            return Err(Invalid("empty introduction challenge").into());
        }
        Ok(Challenge(bytes))
    }

    /// Validate one transition. Only receiving a verified request can
    /// create a new row. The caller must commit before sending anything.
    pub fn prepare_response(
        &mut self,
        handle: &RecipientRequest,
        action: Response<'_>,
        previous: Option<&[u8]>,
        now_ms: u64,
    ) -> crate::Result<PreparedResponse> {
        let actor = &handle.request.recipient;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let key = suite.derive_key(SEAL, local.secret.expose(), suite.aead_key_len());
        let aad = handle.journal_key();
        let original = previous
            .map(|bytes| Sealed::decode(bytes)?.open(suite, &key, &aad))
            .transpose()?;
        let unless = match action {
            Response::Decline | Response::Dismiss | Response::Acknowledge(_) => None,
            _ => Some(self.introduction_block_key(handle)?),
        };
        let mut held: Received = match &original {
            Some(bytes) => decode_strict(bytes)?,
            None if !handle.recovered && matches!(action, Response::Receive) => Received {
                private: None,
                request: handle.signed.clone(),
                state: State::Waiting,
            },
            None => return Err(Invalid("unknown introduction request").into()),
        };
        if held.request.open(&self.registry)?.id != handle.id {
            return Err(Invalid("wrong introduction request").into());
        }
        // An already signed refusal can be settled after expiry. It has
        // erased any approval and cannot authorise a new delivery.
        let terminal = matches!(
            held.state,
            State::Declined(_) | State::Withdrawing(_) | State::Acknowledged { .. }
        );
        let status = if matches!(action, Response::Restore) {
            // Restore cannot tell whether the missing changes included a
            // withdrawal. Signed refusals still need their original receipt.
            if matches!(held.state, State::Waiting | State::Accepted(_)) {
                held.state = State::Expired;
            }
            ResponseStatus::Closed
        } else if matches!(held.state, State::Expired)
            && held.private.is_some()
            && matches!(action, Response::ExpiredPrivateIdentity)
        {
            // Expiry must already be durable. Apply the normal identity,
            // signing hold and block checks without reopening delivery.
            self.respond(handle, &mut held, Response::PrivateIdentity, now_ms)?
        } else if !terminal
            && (now_ms >= handle.request.expires_ms || matches!(held.state, State::Expired))
        {
            held.state = State::Expired;
            ResponseStatus::Expired
        } else {
            self.respond(handle, &mut held, action, now_ms)?
        };
        let updated = encode(&held)?;
        let sealed = if original.as_ref() == Some(&updated) {
            None
        } else {
            let suite = self.registry.get(actor.suite)?;
            Some(Sealed::new(suite, &key, &aad, &updated, &mut *self.entropy)?.row()?)
        };
        Ok(PreparedResponse {
            sealed,
            status,
            unless,
        })
    }

    fn respond(
        &mut self,
        handle: &RecipientRequest,
        held: &mut Received,
        action: Response<'_>,
        now_ms: u64,
    ) -> crate::Result<ResponseStatus> {
        use ResponseStatus as Status;
        let state = &mut held.state;
        let actor = &handle.request.recipient;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        // A refusal also closes the request, but it is not a silent dismissal.
        if matches!(action, Response::Dismiss) {
            if !matches!(state, State::Waiting | State::Dismissed) {
                return Err(Invalid("introduction request already answered").into());
            }
            *state = State::Dismissed;
            return Ok(Status::Closed);
        }
        if let State::Acknowledged { refusal, receipt } = state {
            let verify = |proof| {
                RefusalReceipt::verify(
                    proof,
                    Leg {
                        request: &handle.signed,
                        decision: refusal,
                    },
                    &self.registry,
                )
            };
            let outcome = verify(receipt)?;
            return match action {
                Response::Acknowledge(other) if verify(other)? != outcome => {
                    Err(Invalid("conflicting introduction refusal receipt").into())
                }
                Response::Acknowledge(_)
                | Response::Receive
                | Response::ResumeDecision
                | Response::Decline => Ok(Status::Acknowledged(outcome)),
                _ => Ok(Status::Closed),
            };
        }
        if let Response::Acknowledge(receipt) = action {
            let (State::Declined(refusal) | State::Withdrawing(refusal)) = state else {
                return Err(Invalid("no signed introduction refusal pending").into());
            };
            let outcome = RefusalReceipt::verify(
                receipt,
                Leg {
                    request: &handle.signed,
                    decision: refusal,
                },
                &self.registry,
            )?;
            *state = State::Acknowledged {
                refusal: refusal.clone(),
                receipt: receipt.clone(),
            };
            return Ok(Status::Acknowledged(outcome));
        }
        if matches!(action, Response::Decline)
            && matches!(state, State::Declined(_) | State::Withdrawing(_))
            && (self.signing_hold().is_some()
                || self
                    .verify_current_delegation(&local.chain, actor, None, now_ms)
                    .is_err())
        {
            return Ok(Status::RefusalPending);
        }
        if matches!(action, Response::ResumeDecision) {
            if self.signing_hold().is_some() {
                return Err(Error::SigningHeld);
            }
            self.verify_current_delegation(&local.chain, actor, None, now_ms)?;
            self.require_current_direct_parties(actor, &handle.request.introducer)?;
        }
        match (&*state, &action) {
            (State::Accepted(approval), Response::ResumeDecision) => {
                self.check_approval(handle, approval)?;
                return Ok(Status::Decision(approval.decision.clone()));
            }
            (
                State::Declined(_) | State::Withdrawing(_) | State::RefusalPending { .. },
                Response::Receive,
            ) => return Ok(Status::RefusalPending),
            (State::Dismissed, _) => return Ok(Status::Closed),
            (State::Declined(value), Response::Decline | Response::ResumeDecision) => {
                return Ok(Status::Decision(value.clone()));
            }
            (State::Declined(_), _) => return Ok(Status::Closed),
            (State::Withdrawing(value), Response::Decline | Response::ResumeDecision) => {
                return Ok(Status::Withdrawing(value.clone()));
            }
            (State::RefusalPending { .. }, Response::Decline) => {}
            (State::Withdrawing(_) | State::RefusalPending { .. }, _) => return Ok(Status::Closed),
            (State::Accepted(approval), Response::End) if approval.delivery.is_none() => {
                *state = State::Dismissed;
                return Ok(Status::Closed);
            }
            (State::Waiting, Response::End) => {
                *state = State::Dismissed;
                return Ok(Status::Closed);
            }
            (State::Waiting, Response::Receive | Response::ResumeDecision) => {
                return Ok(Status::Waiting);
            }
            (State::Accepted(a), Response::Receive) => {
                return Ok(Status::Accepted {
                    released: a.delivery.is_some(),
                    decision: a.decision.open(&self.registry)?.id,
                    identity: a
                        .disclosure
                        .contact
                        .open(&self.registry)?
                        .value
                        .route
                        .identity,
                });
            }
            _ => {}
        }
        let authority = self.verify_current_delegation(&local.chain, actor, None, now_ms);
        if matches!(action, Response::Decline) {
            let withdraw = matches!(
                state,
                State::Accepted(_) | State::RefusalPending { withdrawal: true }
            );
            if matches!(state, State::Accepted(a) if a.delivery.is_some()) {
                return Err(Invalid("introduction already committed").into());
            }
            if self.signing_hold().is_some() || authority.is_err() {
                *state = State::RefusalPending {
                    withdrawal: withdraw,
                };
                return Ok(Status::RefusalPending);
            }
            let decision = Signed::seal(
                &Decision {
                    recipient: actor.clone(),
                    request: handle.id.clone(),
                    acceptance: None,
                    trusted_introducer: None,
                },
                &local.secret,
                &self.registry,
            )?;
            return Ok(if withdraw {
                *state = State::Withdrawing(decision.clone());
                Status::Withdrawing(decision)
            } else {
                *state = State::Declined(decision.clone());
                Status::Decision(decision)
            });
        }
        if self.signing_hold().is_some() {
            return Err(Error::SigningHeld);
        }
        authority?;
        self.require_current_direct_parties(actor, &handle.request.introducer)?;
        match action {
            Response::PrivateIdentity => match &held.private {
                Some(private) => Ok(Status::PrivateIdentity(Box::new(private.clone()))),
                None if matches!(state, State::Waiting) => Ok(Status::Waiting),
                None => Err(Invalid("introduction has no private identity").into()),
            },
            Response::PreparePrivate {
                directory,
                node,
                identity,
            } => {
                if !matches!(state, State::Waiting) || directory.0 == [0; 16] {
                    return Err(Invalid("invalid private identity reservation").into());
                }
                let proposed = self.private_identity(handle, directory, node, identity)?;
                if held
                    .private
                    .as_ref()
                    .is_some_and(|previous| previous != &proposed)
                {
                    return Err(Invalid("private identity already reserved").into());
                }
                held.private = Some(proposed.clone());
                Ok(Status::PrivateIdentity(Box::new(proposed)))
            }
            Response::Accept {
                trusted_introducer,
                contact,
                permission,
            } => {
                if trusted_introducer != &handle.request.introducer {
                    return Err(Invalid("introducer not trusted for this request").into());
                }
                let chosen = match &contact {
                    ContactChoice::Primary => actor,
                    ContactChoice::Private(_, identity) => identity,
                };
                self.check_permission(handle, chosen, permission)?;
                match (&contact, &held.private) {
                    (ContactChoice::Primary, None) => {}
                    (ContactChoice::Private(node, identity), Some(saved))
                        if self.private_identity(handle, saved.directory, node, identity)?
                            == *saved => {}
                    _ => {
                        return Err(
                            Invalid("contact differs from private identity reservation").into()
                        );
                    }
                }
                if let State::Accepted(approval) = state {
                    let original = self.check_approval(handle, approval)?;
                    if &original != chosen
                        || matches!(contact, ContactChoice::Primary) != (actor == chosen)
                    {
                        return Err(Invalid("changed introduction identity").into());
                    }
                    return Ok(Status::Decision(approval.decision.clone()));
                }
                let approval = self.approve(handle, contact, permission)?;
                let result = Status::Decision(approval.decision.clone());
                *state = State::Accepted(Box::new(approval));
                Ok(result)
            }
            Response::Revalidate { binding, challenge } => {
                let State::Accepted(a) = state else {
                    return Err(Invalid("introduction not accepted").into());
                };
                self.checked_leg(handle, a, binding, now_ms)?;
                let evidence = Revalidation {
                    recipient: actor.clone(),
                    binding: binding.peek(&self.registry)?.id().clone(),
                    challenge: challenge.clone(),
                };
                Ok(Status::Revalidated(Signed::seal(
                    &evidence,
                    &local.secret,
                    &self.registry,
                )?))
            }
            Response::Release {
                challenge,
                binding,
                proof,
            } => {
                let State::Accepted(a) = state else {
                    return Err(Invalid("introduction not accepted").into());
                };
                Confirmation::verify(proof, binding, &challenge.0, &self.registry)?;
                let leg = self.checked_leg(handle, a, binding, now_ms)?;
                if let Some(old) = &a.delivery {
                    return Ok(Status::Outbound(Relay::from_bytes(&old.outbound)?));
                }
                let relay = leg.seal_contact(
                    binding,
                    &a.disclosure,
                    now_ms,
                    &self.registry,
                    &mut *self.entropy,
                )?;
                a.delivery = Some(Delivery {
                    binding: binding.clone(),
                    outbound: relay.to_bytes()?,
                    received: None,
                });
                Ok(Status::Outbound(relay))
            }
            Response::Deliver(_) | Response::RecoverContact => {
                let State::Accepted(a) = state else {
                    return Err(Invalid("introduction not accepted").into());
                };
                let identity = self.check_approval(handle, a)?;
                let d = a
                    .delivery
                    .as_mut()
                    .ok_or(Invalid("no committed introduction binding"))?;
                let contact = if let Response::Deliver(relay) = action {
                    let suite = self.registry.get(actor.suite)?;
                    let key = suite.derive_key(SECRET, local.secret.expose(), suite.aead_key_len());
                    let secret = KemSecretKey::new(
                        actor.suite,
                        a.secret.open(suite, &key, &handle.journal_key())?,
                    );
                    let leg = Leg {
                        request: &handle.signed,
                        decision: &a.decision,
                    };
                    let (contact, _) =
                        leg.open_contact(&d.binding, relay, &secret, now_ms, &self.registry)?;
                    if d.received.as_ref().is_some_and(|held| held != &contact) {
                        return Err(Invalid("changed introduction contact").into());
                    }
                    if self.locals.contains_key(&contact.route.identity)
                        || contact.route.identity == identity
                    {
                        return Err(Invalid("opposite introduction contact is local").into());
                    }
                    d.received = Some(contact.clone());
                    contact
                } else {
                    d.received
                        .clone()
                        .ok_or(Invalid("no received introduction contact"))?
                };
                self.require_current_signer(&contact.route.identity)?;
                Ok(Status::Received {
                    identity,
                    peer: Box::new(contact),
                })
            }
            _ => Err(Invalid("invalid introduction response").into()),
        }
    }
    fn check_permission(
        &self,
        handle: &RecipientRequest,
        chosen: &PublicKey,
        permission: Option<&Signed<Permission>>,
    ) -> crate::Result<()> {
        let actor = &handle.request.recipient;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        if let Some(signed) = permission {
            let p = signed.open(&self.registry)?.value;
            if p.owner != local.owner
                || p.agent != *actor
                || p.request != handle.id
                || p.contact != *chosen
            {
                return Err(Invalid("wrong introduction permission").into());
            }
        } else if local.agent {
            return Err(Invalid("agent needs introduction permission").into());
        }
        Ok(())
    }

    // Both proving current consent and sending contact material must
    // use the same saved choice, owner permission and committed peer.
    fn checked_leg<'a>(
        &self,
        handle: &'a RecipientRequest,
        approval: &'a Approval,
        binding: &Signed<Binding>,
        now_ms: u64,
    ) -> crate::Result<Leg<'a>> {
        self.check_approval(handle, approval)?;
        let leg = Leg {
            request: &handle.signed,
            decision: &approval.decision,
        };
        let peer = leg.verify_binding(binding, now_ms, &self.registry)?;
        if let Some(old) = &approval.delivery
            && old.binding.open(&self.registry)?.value.peer != peer
        {
            return Err(Invalid("changed introduction binding").into());
        }
        Ok(leg)
    }

    fn check_approval(
        &self,
        handle: &RecipientRequest,
        approval: &Approval,
    ) -> crate::Result<PublicKey> {
        let chosen = approval.disclosure.contact.open(&self.registry)?.value;
        self.require_current_signer(&chosen.route.identity)?;
        self.check_permission(handle, &chosen.route.identity, approval.permission.as_ref())?;
        Ok(chosen.route.identity)
    }

    fn private_identity(
        &self,
        handle: &RecipientRequest,
        directory: IdemKey,
        node: &Node,
        identity: &PublicKey,
    ) -> crate::Result<PrivateIdentity> {
        let request = &handle.request;
        let actor = &request.recipient;
        let signer = node.locals.get(identity).ok_or(Error::UnknownIdentity)?;
        if node.signing_hold().is_some()
            || !signer.chain.is_empty()
            || node.locals.len() != 1
            || !node.channels.is_empty()
            || node.peer == self.peer
            || node.transport != self.transport
            || self.locals.contains_key(identity)
            || identity == &request.introducer
            || self
                .locals
                .values()
                .any(|p| p.kem_public == signer.kem_public)
            || identity.suite != actor.suite
        {
            return Err(Invalid("introduction requires an independent private identity").into());
        }
        node.require_current_signer(identity)?;
        self.require_current_signer(identity)?;
        Ok(PrivateIdentity {
            directory,
            identity: identity.clone(),
            kem: signer.kem_public.clone(),
            transport: node.transport,
            endpoint: node.peer.0.clone(),
        })
    }

    fn approve(
        &mut self,
        handle: &RecipientRequest,
        selection: ContactChoice<'_>,
        permission: Option<&Signed<Permission>>,
    ) -> crate::Result<Approval> {
        let request = &handle.request;
        let actor = &request.recipient;
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let (secret, exchange) = suite.kem_keygen(&mut *self.entropy)?;
        let mut salt = [0; 32];
        self.entropy.fill(&mut salt)?;
        let (kind, endpoint, chosen, signer) = match selection {
            ContactChoice::Primary => (Choice::Primary, &*self, actor, local),
            ContactChoice::Private(node, identity) => {
                let signer = node.locals.get(identity).ok_or(Error::UnknownIdentity)?;
                (Choice::Private, node, identity, signer)
            }
        };
        let contact = Contact {
            route: TransportBinding {
                identity: chosen.clone(),
                transport: endpoint.transport,
                node_id: endpoint.peer.0.clone(),
                not_after_ms: request.expires_ms,
            },
            kem_key: signer.kem_public.clone(),
            exchange,
        };
        let disclosure = Disclosure {
            contact: Signed::seal(&contact, &signer.secret, &self.registry)?,
            salt,
        };
        let decision = Signed::seal(
            &Decision {
                recipient: actor.clone(),
                request: handle.id.clone(),
                acceptance: Some((kind, disclosure.offer(&self.registry)?)),
                trusted_introducer: Some(request.introducer.clone()),
            },
            &local.secret,
            &self.registry,
        )?;
        let key = suite.derive_key(SECRET, local.secret.expose(), suite.aead_key_len());
        let secret = Sealed::new(
            suite,
            &key,
            &handle.journal_key(),
            secret.expose(),
            &mut *self.entropy,
        )?;
        Ok(Approval {
            decision,
            permission: permission.cloned(),
            disclosure,
            secret,
            delivery: None,
        })
    }
}

impl Node {
    /// Owner authorisation for exactly one agent, verified request and selected contact.
    /// The agent must still accept explicitly. Its current delegation determines the owner.
    pub fn permit_introduction(
        &self,
        owner: &PublicKey,
        handle: &RecipientRequest,
        contact: PublicKey,
        trusted: &PublicKey,
        at: u64,
    ) -> crate::Result<Signed<Permission>> {
        if self.signing_hold().is_some() {
            return Err(Error::SigningHeld);
        }
        let local = self.locals.get(owner).ok_or(Error::UnknownIdentity)?;
        let request = handle.request();
        if local.owner != *owner
            || !local.chain.is_empty()
            || &request.introducer != trusted
            || request.expires_ms <= at
            || contact.suite != owner.suite
            || contact == *owner
            || contact == *trusted
        {
            return Err(Invalid("invalid introduction permission").into());
        }
        self.require_current_direct_parties(owner, &request.recipient)?;
        let permission = Permission {
            owner: owner.clone(),
            agent: request.recipient.clone(),
            request: handle.id().clone(),
            contact,
        };
        Ok(Signed::seal(&permission, &local.secret, &self.registry)?)
    }
}
