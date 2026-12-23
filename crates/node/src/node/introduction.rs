//! Coordinator and recipient state for private introductions. A successful
//! conditional journal update precedes every outgoing statement and relay.

mod handoff;
mod recipient;
mod sealed;
mod suggestion;
mod transport;
pub use handoff::{decode_contact, encode_contact};
pub use recipient::{
    Challenge, ContactChoice, PreparedResponse, PrivateIdentity, RecipientRequest, Response,
    ResponseStatus,
};
use sealed::Sealed;
pub use transport::ROUTE_MS;

use airc_crypto::{Digest, KeyFingerprint, PublicKey, Registry, SecretKey, Suite, SymmetricKey};
use airc_proto::introduction::{
    Binding, Confirmation, Decision, Leg, Link, RefusalOutcome, RefusalReceipt, Request,
    Revalidation, bindings,
};
use airc_proto::{Error::Invalid, IdemKey, Opened, Signed, decode_strict, encode};
use serde::{Deserialize, Serialize};

use super::{Error, Node};

/// Maximum encrypted coordinator or recipient row. The recipient can
/// retain five signed statements, a relay, a peer contact, a private
/// reservation and a sealed secret, including their signatures and framing.
/// Enforce the same bound on writes and on journal discovery.
pub const MAX_INTRODUCTION_ROW_BYTES: u32 = 256 * 1024;

const SEAL: &str = "airc introduction coordinator v1";
const INDEX: &str = "airc introduction coordinator row v1";

/// Local retry key for an explicit start. Never transmitted. A restart
/// without it can resume an existing row using [`SavedIntroduction`].
pub struct Introduction {
    /// Identity that initiated the exchange.
    pub introducer: PublicKey,
    /// Fresh local retry key for this exchange.
    pub exchange: IdemKey,
}

impl Introduction {
    /// Opaque journal row selector, also authenticated as associated data.
    pub fn journal_key(&self) -> [u8; 48] {
        KeyFingerprint::of(
            INDEX,
            &[
                &self.introducer.suite.0.to_be_bytes(),
                &self.introducer.bytes,
                &self.exchange.0,
            ],
        )
        .to_bytes()
    }
}

/// Authenticated coordinator row rediscovered without the initial retry key.
/// It can be resumed but cannot be used to start a replacement exchange.
#[derive(Clone)]
pub struct SavedIntroduction {
    /// The two local routing identities. Never forward this pair.
    pub recipients: [PublicKey; 2],
    /// Request digests in order of issue. Earlier journals may lack the second.
    pub requests: [Option<Digest>; 2],
    /// Exclusive deadline for this pair.
    pub expires_ms: u64,
    /// Whether both approvals had committed when this row was read.
    pub committed: bool,
    /// Terminal outcome at the time of discovery.
    pub closed: Option<Closure>,
    actor: PublicKey,
    selector: [u8; 48],
}

impl SavedIntroduction {
    /// Opaque selector for a conditional update of this existing exchange.
    pub fn journal_key(&self) -> [u8; 48] {
        self.selector
    }
}

/// A local journal entry. Discovery conveys no authority to send, release
/// a contact or act on stale approval. Recheck the row on each operation.
pub enum IntroductionRecord {
    /// The local participant initiated this exchange.
    Coordinator(Box<SavedIntroduction>),
    /// The local participant received this verified request. Check current
    /// status with [`Response::Receive`] before presenting it.
    Recipient(Box<RecipientRequest>),
}

/// A retry of a start must supply the original pair, order and expiry.
pub enum Action<'a> {
    /// Ask the first participant before contacting the second.
    Start {
        /// Only this participant sees the first request.
        first: &'a PublicKey,
        /// The intended recipient of the second request.
        second: &'a PublicKey,
        /// Exclusive expiry time for both requests.
        expires_ms: u64,
        /// Issue both requests in version 2, which lets each recipient
        /// release a contact with route hints (ADR 0094). Set it only when
        /// both recipients advertised route-hint support.
        route_hints: bool,
    },
    /// A signed decision without a receipt. A decline stops further
    /// delivery, preserving any prior commitment.
    Answer(&'a Signed<Decision>),
    /// Process a signed decline or withdrawal. Return a receipt for that
    /// leg only after the journal confirms the result. A signing hold
    /// permits closing the exchange but withholds the receipt.
    Refuse(&'a Signed<Decision>),
    /// Reconfirm only this decision, using a fresh recipient challenge.
    Confirm {
        /// Digest of the recipient's signed acceptance.
        decision: &'a Digest,
        /// Unpredictable nonce provided by this recipient.
        challenge: [u8; 32],
        /// Start with None. Retry with the signed answer from the opposite leg.
        revalidation: Option<&'a Signed<Revalidation>>,
    },
    /// Close outstanding delivery after restoring potentially stale consent.
    Restore,
    /// Retrieve the pending request or the previously committed result.
    Resume,
}

/// Coordinator outcome. Keep the two bindings separate on delivery.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    /// A request for the first participant alone.
    First(Signed<Request>),
    /// The first participant consented. This request is for the second.
    Second(Signed<Request>),
    /// Only after durable commitment, one binding for each participant
    /// in request order. A retry produces the same signed statements.
    Committed(Box<[Signed<Binding>; 2]>),
    /// Signed outcome of a refusal. Send only to the refusing participant.
    Receipt(Signed<RefusalReceipt>),
    /// Send only to the opposite recipient. Do not forward the answer.
    Revalidate {
        /// The opposite recipient's own binding.
        binding: Signed<Binding>,
        /// Opaque challenge scoped to this release attempt.
        challenge: Digest,
    },
    /// Response to a challenge. Send only to the requesting leg.
    Confirmed {
        /// Previously committed binding.
        binding: Signed<Binding>,
        /// Fresh signed proof of the binding.
        proof: Signed<Confirmation>,
    },
    /// No contact or binding may be sent.
    Closed(Closure),
}

/// Why an exchange can no longer produce a request or binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Closure {
    /// A recipient declined before accepting.
    Declined,
    /// A participant retracted consent before the second approval committed.
    Withdrawn,
    /// The delivery deadline passed before both participants agreed.
    Expired,
    /// Both approvals committed. A deadline or signed withdrawal ended delivery.
    DeliveryExpired,
}

#[derive(Serialize, Deserialize)]
struct Exchange {
    first: Signed<Request>,
    intended: PublicKey,
    nonce: [u8; 32],
    salt: [u8; 32],
    phase: Phase,
    delivery_expired: bool,
}

#[derive(Serialize, Deserialize)]
enum Phase {
    First,
    Second {
        approval: Signed<Decision>,
        request: Signed<Request>,
        // Written together with the first approval and both requests.
        commitment: Option<Signed<Decision>>,
    },
    Closed(Closure),
    // Journal 36. Keep the exact second request for refusal retries even
    // after discarding the approval and the request itself on closure.
    ClosedSecond {
        reason: Closure,
        request: Digest,
    },
}

enum Pending {
    Ready(Progress),
    Receipt(RefusalReceipt),
    Bind(Box<[Binding; 2]>),
    Revalidate(Box<Binding>, Digest),
    Confirm(Box<Binding>, [u8; 32]),
}

/// A proposed transition with no externally available message. The driver
/// must compare the previous ciphertext and commit the new one atomically.
pub struct PreparedIntroduction<'a> {
    sealed: Option<Vec<u8>>,
    pending: Pending,
    secret: &'a SecretKey,
    registry: &'a Registry,
}

impl PreparedIntroduction<'_> {
    /// Returns the result only after the driver's conditional write succeeds.
    /// With no changed bytes the driver must still confirm the previous
    /// value remains current. A competing write requires reloading.
    pub fn commit<E>(
        self,
        write: impl FnOnce(Option<&[u8]>) -> Result<bool, E>,
    ) -> Result<crate::Result<Progress>, E> {
        if !write(self.sealed.as_deref())? {
            return Ok(Err(Invalid("stale introduction state").into()));
        }
        Ok(self.finish())
    }

    fn finish(self) -> crate::Result<Progress> {
        match self.pending {
            Pending::Ready(progress) => Ok(progress),
            Pending::Receipt(receipt) => Ok(Progress::Receipt(Signed::seal(
                &receipt,
                self.secret,
                self.registry,
            )?)),
            Pending::Revalidate(value, challenge) => Ok(Progress::Revalidate {
                binding: Signed::seal(&*value, self.secret, self.registry)?,
                challenge,
            }),
            Pending::Confirm(value, challenge) => {
                let (binding, opened) = Signed::seal_opened(*value, self.secret, self.registry)?;
                let proof = Signed::seal(
                    &Confirmation {
                        introducer: opened.value.introducer,
                        binding: opened.id,
                        challenge,
                    },
                    self.secret,
                    self.registry,
                )?;
                Ok(Progress::Confirmed { binding, proof })
            }
            Pending::Bind(pair) => Ok(Progress::Committed(Box::new([
                Signed::seal(&pair[0], self.secret, self.registry)?,
                Signed::seal(&pair[1], self.secret, self.registry)?,
            ]))),
        }
    }
}

/// Authenticates one actor's coordinator and recipient rows during local
/// discovery. The two keys are derived once per scan and never exported.
pub struct IntroductionReader<'a> {
    node: &'a Node,
    actor: &'a PublicKey,
    suite: &'a dyn Suite,
    coordinator: SymmetricKey,
    recipient: SymmetricKey,
}

impl IntroductionReader<'_> {
    /// Unrelated or unauthenticated bytes yield no handle. A direct lookup
    /// of a known row still fails on corruption. Never overwrite a row
    /// because it did not appear in a scan.
    pub fn identify(
        &self,
        selector: &[u8; 48],
        bytes: &[u8],
    ) -> crate::Result<Option<IntroductionRecord>> {
        let Ok(row) = Sealed::decode(bytes) else {
            return Ok(None);
        };
        if let Ok(plain) = row.open(self.suite, &self.coordinator, selector) {
            let exchange: Exchange = decode_strict(&plain)?;
            let first = exchange.first.open(&self.node.registry)?;
            if first.value.introducer != *self.actor {
                return Err(Invalid("wrong introduction coordinator").into());
            }
            let second = match &exchange.phase {
                Phase::Second { request, .. } => Some(request.open(&self.node.registry)?.id),
                Phase::ClosedSecond { request, .. } => Some(request.clone()),
                _ => None,
            };
            return Ok(Some(IntroductionRecord::Coordinator(Box::new(
                SavedIntroduction {
                    committed: exchange.committed(),
                    closed: exchange.closed(),
                    recipients: [first.value.recipient, exchange.intended],
                    requests: [Some(first.id), second],
                    expires_ms: first.value.expires_ms,
                    actor: self.actor.clone(),
                    selector: *selector,
                },
            ))));
        }
        let Ok(plain) = row.open(self.suite, &self.recipient, selector) else {
            return Ok(None);
        };
        let request = self.node.open_saved_request(self.actor, selector, &plain)?;
        Ok(Some(IntroductionRecord::Recipient(Box::new(request))))
    }
}

impl Node {
    /// Scan for introductions with only the participant's local identity.
    /// This never signs a statement, advances consent or releases a contact.
    pub fn introduction_reader<'a>(
        &'a self,
        actor: &'a PublicKey,
    ) -> crate::Result<IntroductionReader<'a>> {
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        let suite = self.registry.get(actor.suite)?;
        let key = |domain| suite.derive_key(domain, local.secret.expose(), suite.aead_key_len());
        Ok(IntroductionReader {
            node: self,
            actor,
            suite,
            coordinator: key(SEAL),
            recipient: key(recipient::SEAL),
        })
    }

    /// Resume a discovered coordinator row. A missing or substituted row
    /// must never initialise a new exchange under a recovered selector.
    pub fn prepare_saved_introduction(
        &mut self,
        handle: &SavedIntroduction,
        action: Action<'_>,
        previous: &[u8],
        now_ms: u64,
    ) -> crate::Result<PreparedIntroduction<'_>> {
        if matches!(action, Action::Start { .. }) {
            return Err(Invalid("cannot start an introduction from a saved row").into());
        }
        self.prepare_coordinator_row(
            &handle.actor,
            handle.selector,
            action,
            Some(previous),
            now_ms,
        )
    }

    /// Prepare a conditional journal update. The stored value must come
    /// from this handle's journal row. Refuse a missing row on resume,
    /// corrupt ciphertext, a signing hold or a retired participant.
    pub fn prepare_introduction(
        &mut self,
        handle: &Introduction,
        action: Action<'_>,
        previous: Option<&[u8]>,
        now_ms: u64,
    ) -> crate::Result<PreparedIntroduction<'_>> {
        self.prepare_coordinator_row(
            &handle.introducer,
            handle.journal_key(),
            action,
            previous,
            now_ms,
        )
    }

    fn prepare_coordinator_row(
        &mut self,
        actor: &PublicKey,
        aad: [u8; 48],
        action: Action<'_>,
        previous: Option<&[u8]>,
        now_ms: u64,
    ) -> crate::Result<PreparedIntroduction<'_>> {
        let held = self.signing_hold().is_some();
        if held && previous.is_none() {
            return Err(Error::SigningHeld);
        }
        let local = self.locals.get(actor).ok_or(Error::UnknownIdentity)?;
        if !matches!(action, Action::Restore) {
            self.verify_current_delegation(&local.chain, actor, None, now_ms)?;
        }
        if !local.chain.is_empty() {
            return Err(Invalid("introduction requires a primary introducer").into());
        }
        let suite = self.registry.get(actor.suite)?;
        let key = suite.derive_key(SEAL, local.secret.expose(), suite.aead_key_len());
        let original = previous
            .map(|bytes| Sealed::decode(bytes)?.open(suite, &key, &aad))
            .transpose()?;
        let mut exchange: Exchange = if let Some(plain) = &original {
            decode_strict(plain)?
        } else {
            let Action::Start {
                first,
                second,
                expires_ms,
                route_hints,
            } = action
            else {
                return Err(Invalid("unknown introduction").into());
            };
            if first == second || expires_ms <= now_ms {
                return Err(Invalid("invalid introduction pair or deadline").into());
            }
            let mut first_nonce = [0; 32];
            let mut nonce = [0; 32];
            let mut salt = [0; 32];
            self.entropy.fill(&mut first_nonce)?;
            self.entropy.fill(&mut nonce)?;
            self.entropy.fill(&mut salt)?;
            if first_nonce == nonce {
                return Err(Invalid("duplicate introduction nonce").into());
            }
            let request = Request {
                introducer: actor.clone(),
                recipient: first.clone(),
                nonce: first_nonce,
                expires_ms,
                link: Link::first(second, &nonce, &salt, actor, &self.registry)?,
                route_hints,
            };
            Exchange {
                first: Signed::seal(&request, &local.secret, &self.registry)?,
                intended: second.clone(),
                nonce,
                salt,
                phase: Phase::First,
                delivery_expired: false,
            }
        };
        let first = exchange.first.open(&self.registry)?;
        if first.value.introducer != *actor {
            return Err(Invalid("wrong introduction coordinator").into());
        }
        if !matches!(action, Action::Restore) {
            self.require_current_signer(&first.value.recipient)?;
            self.require_current_signer(&exchange.intended)?;
        }
        if let Action::Start {
            first: a,
            second: b,
            expires_ms,
            route_hints,
        } = action
            && (a != &first.value.recipient
                || b != &exchange.intended
                || expires_ms != first.value.expires_ms
                || route_hints != first.value.route_hints)
        {
            return Err(Invalid("introduction retry changes the request").into());
        }
        // Record a deadline even under a signing hold. Before the deadline
        // only a refusal can advance the exchange while signing is held.
        if exchange.closed().is_none()
            && (matches!(action, Action::Restore) || now_ms >= first.value.expires_ms)
        {
            if exchange.committed() {
                exchange.delivery_expired = true;
            } else {
                exchange.close(Closure::Expired, &self.registry)?;
            }
        }
        if exchange.closed().is_none() {
            match action {
                Action::Answer(signed) => {
                    let answer = signed.open(&self.registry)?;
                    if answer.value.acceptance.is_none() {
                        exchange.refusal(answer, &self.registry)?;
                    } else if held {
                        return Err(Error::SigningHeld);
                    } else {
                        exchange.accept(signed, &answer, now_ms, &local.secret, &self.registry)?;
                    }
                }
                Action::Refuse(_) => {}
                _ if held => return Err(Error::SigningHeld),
                _ => {}
            }
        }
        let receipt = if let Action::Refuse(answer) = action {
            self.require_current_signer(actor)?;
            Some(exchange.refusal(answer.open(&self.registry)?, &self.registry)?)
        } else {
            None
        };
        let pending = if held {
            Pending::Ready(Progress::Closed(
                exchange.closed().ok_or(Error::SigningHeld)?,
            ))
        } else if let Some(receipt) = receipt {
            Pending::Receipt(receipt)
        } else {
            match (exchange.pending(now_ms, &self.registry)?, action) {
                (
                    Pending::Bind(pair),
                    Action::Confirm {
                        decision,
                        challenge,
                        revalidation,
                    },
                ) => {
                    let [a, b] = *pair;
                    let (own, opposite, recipient) = if &a.decision == decision {
                        (a, b, &exchange.intended)
                    } else if &b.decision == decision {
                        (b, a, &first.value.recipient)
                    } else {
                        return Err(Invalid("unrelated introduction challenge").into());
                    };
                    let check = Revalidation::challenge(decision, &challenge, &self.registry)?;
                    if let Some(proof) = revalidation {
                        Revalidation::verify(proof, recipient, &opposite, &check, &self.registry)?;
                        Pending::Confirm(Box::new(own), challenge)
                    } else {
                        Pending::Revalidate(Box::new(opposite), check)
                    }
                }
                (
                    Pending::Ready(Progress::First(_) | Progress::Second(_)),
                    Action::Confirm { .. },
                ) => {
                    return Err(Invalid("introduction not committed").into());
                }
                (pending, _) => pending,
            }
        };
        let updated = encode(&exchange)?;
        let sealed = if original.as_ref() == Some(&updated) {
            None
        } else {
            Some(Sealed::new(suite, &key, &aad, &updated, &mut *self.entropy)?.row()?)
        };
        Ok(PreparedIntroduction {
            sealed,
            pending,
            secret: &local.secret,
            registry: &self.registry,
        })
    }
}

impl Exchange {
    fn committed(&self) -> bool {
        matches!(
            self.phase,
            Phase::Second {
                commitment: Some(_),
                ..
            }
        )
    }

    // Delivery can close while the commitment remains durable. A hold
    // prevents signing a receipt but must still persist this deadline.
    fn closed(&self) -> Option<Closure> {
        if self.delivery_expired {
            return Some(Closure::DeliveryExpired);
        }
        match &self.phase {
            Phase::Closed(reason) | Phase::ClosedSecond { reason, .. } => Some(*reason),
            _ => None,
        }
    }

    fn close(&mut self, reason: Closure, registry: &Registry) -> crate::Result<()> {
        self.phase = match &self.phase {
            Phase::Second {
                request,
                commitment: None,
                ..
            } => Phase::ClosedSecond {
                reason,
                request: request.open(registry)?.id,
            },
            Phase::First => Phase::Closed(reason),
            _ => return Err(Invalid("cannot close a settled introduction").into()),
        };
        Ok(())
    }

    // Never attest to an unissued request or expose the opposite leg's
    // identity, acceptance, delivery status or reason for closing.
    fn refusal(
        &mut self,
        answer: Opened<Decision>,
        registry: &Registry,
    ) -> crate::Result<RefusalReceipt> {
        let first = self.first.open(registry)?;
        let issued = if answer.value.recipient == first.value.recipient {
            answer.value.request == first.id
        } else if answer.value.recipient == self.intended {
            match &self.phase {
                Phase::Second { request, .. } => answer.value.request == request.open(registry)?.id,
                Phase::ClosedSecond { request, .. } => &answer.value.request == request,
                _ => false,
            }
        } else {
            false
        };
        if !issued || answer.value.acceptance.is_some() {
            return Err(Invalid("expected a refusal of an issued introduction request").into());
        }
        let outcome = if self.committed() {
            // A late withdrawal cannot undo commitment. End delivery early
            // so restoring the withdrawing recipient cannot release a contact.
            self.delivery_expired = true;
            RefusalOutcome::AlreadyCommitted
        } else {
            if self.closed().is_none() {
                let withdrawing = matches!(self.phase, Phase::Second { .. })
                    && answer.value.recipient == first.value.recipient;
                self.close(
                    if withdrawing {
                        Closure::Withdrawn
                    } else {
                        Closure::Declined
                    },
                    registry,
                )?;
            }
            RefusalOutcome::Closed
        };
        Ok(RefusalReceipt {
            introducer: first.value.introducer,
            request: answer.value.request,
            refusal: answer.id,
            outcome,
        })
    }

    fn accept(
        &mut self,
        signed: &Signed<Decision>,
        answer: &Opened<Decision>,
        now_ms: u64,
        secret: &SecretKey,
        registry: &Registry,
    ) -> crate::Result<()> {
        let first = self.first.open(registry)?;
        let to_first =
            answer.value.request == first.id && answer.value.recipient == first.value.recipient;
        match &mut self.phase {
            Phase::First if to_first => {
                let next = Leg {
                    request: &self.first,
                    decision: signed,
                }
                .second_request(
                    self.intended.clone(),
                    self.nonce,
                    &self.salt,
                    now_ms,
                    registry,
                )?;
                self.phase = Phase::Second {
                    approval: signed.clone(),
                    request: Signed::seal(&next, secret, registry)?,
                    commitment: None,
                };
            }
            Phase::Second {
                approval,
                request,
                commitment,
            } => {
                if to_first {
                    if answer.id != approval.open(registry)?.id {
                        return Err(Invalid("first introduction decision already committed").into());
                    }
                    return Ok(());
                }
                if answer.value.request != request.open(registry)?.id
                    || answer.value.recipient != self.intended
                {
                    return Err(Invalid("unrelated introduction decision").into());
                }
                if let Some(previous) = commitment {
                    if previous.open(registry)?.id != answer.id {
                        return Err(
                            Invalid("second introduction decision already committed").into()
                        );
                    }
                } else {
                    // pending() must validate both decisions before any bytes are saved.
                    *commitment = Some(signed.clone());
                }
            }
            _ => return Err(Invalid("unrelated introduction decision").into()),
        }
        Ok(())
    }

    fn pending(&self, now_ms: u64, registry: &Registry) -> crate::Result<Pending> {
        if self.delivery_expired {
            return Ok(Pending::Ready(Progress::Closed(Closure::DeliveryExpired)));
        }
        let progress = match &self.phase {
            Phase::First => Progress::First(self.first.clone()),
            Phase::Closed(reason) | Phase::ClosedSecond { reason, .. } => Progress::Closed(*reason),
            Phase::Second {
                request,
                commitment: None,
                ..
            } => Progress::Second(request.clone()),
            Phase::Second {
                approval,
                request,
                commitment: Some(second),
            } => {
                return Ok(Pending::Bind(Box::new(bindings(
                    Leg {
                        request: &self.first,
                        decision: approval,
                    },
                    Leg {
                        request,
                        decision: second,
                    },
                    &self.salt,
                    now_ms,
                    registry,
                )?)));
            }
        };
        Ok(Pending::Ready(progress))
    }
}
