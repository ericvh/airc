use airc_crypto::{PublicKey, Registry, SecretKey};
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{
    AclOp, Body, Chain, ChannelId, Electorate, Error, IdemKey, MentionTarget, MsgId, Peeked,
    QuorumOp, Result, Role, Signable, Signed, limits,
};

/// Protocol revision implemented by this build. Revision 22 adds an
/// encrypted channel guide while keeping the version-20 outer envelope.
/// Revision 23 adds envelope version 22, whose key updates name their
/// recipients. Revision 24 adds envelope version 23, signed in runs.
pub const PROTOCOL_VERSION: u8 = 24;

/// Envelope version signed as one of a run of its author's entries: its
/// signature is a [`crate::RunProof`], which places the entry in a run
/// the author signed once (ADR 0090). It holds the bodies of version 21.
pub const RUN_ENVELOPE_VERSION: u8 = 23;

/// Envelope version whose key updates name each recipient by a 48-byte
/// fingerprint of its key, which the channel's membership holds, instead
/// of carrying the key: a group channel's membership and key operations
/// (ADR 0089).
pub const NAMED_RECIPIENTS_ENVELOPE_VERSION: u8 = 22;

/// First envelope version whose sealed bodies are detachable, with edits,
/// retractions, moderation notices, and channel policies.
pub const DETACHABLE_ENVELOPE_VERSION: u8 = 21;

/// Envelope version reserved for signed channel settings, including forges
/// and channel guides.
pub const FORGE_ENVELOPE_VERSION: u8 = 20;

/// Envelope version reserved for history-key deliveries in a successor.
pub const HISTORY_KEYS_ENVELOPE_VERSION: u8 = 19;

/// Envelope version reserved for in-place role demotions.
pub const DEMOTION_ENVELOPE_VERSION: u8 = 18;

/// First version whose authors must confirm the KEM key recorded for them.
pub const KEM_CONFIRMATION_VERSION: u8 = 17;

/// First envelope version supporting Operators and checking sub-grant authority on admission.
pub const OPERATOR_ENVELOPE_VERSION: u8 = 17;

/// Historical envelope version reserved for [`Body::Forward`].
pub const FORWARD_VERSION: u8 = 16;

/// Historical version for earlier bodies other than forwards.
pub const LEGACY_ENVELOPE_VERSION: u8 = 15;

/// Highest envelope version this build can open.
pub const MAX_ENVELOPE_VERSION: u8 = RUN_ENVELOPE_VERSION;

/// One entry in an author's log of one channel.
///
/// Each author keeps a separate hash-chained log per channel: `seq` counts
/// from 0 and `prev` names the author's previous entry. `parents` links the
/// logs of different authors into a causal graph.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Envelope {
    /// Format version of the signed content.
    #[serde(deserialize_with = "version_names_recipients")]
    pub version: u8,
    /// Channel the entry belongs to.
    pub channel: ChannelId,
    /// Identity that wrote and signed the entry.
    pub author: PublicKey,
    /// Position in the author's log of this channel.
    pub seq: u64,
    /// The author's entry `seq - 1`. `None` exactly when `seq` is 0.
    pub prev: Option<MsgId>,
    /// The author's latest encrypted control entry before this position.
    /// A reader uses this to check the control log across omitted content.
    pub control_prev: Option<MsgId>,
    /// Latest entries by other authors that the author had seen, strictly
    /// ascending.
    pub parents: Vec<MsgId>,
    /// ACL entries the author had seen, strictly ascending. For an ACL
    /// operation these are its predecessors in the ACL graph. For any other
    /// entry they select the membership state it is authorized under. Empty
    /// in direct channels and on the genesis; required otherwise.
    pub auth: Vec<MsgId>,
    /// Sub-channel the entry belongs to: the ID of the entry that announced
    /// it. `None` for the channel itself. Always `None` in direct channels
    /// and on ACL operations.
    ///
    /// The tag sits in the unencrypted header so that a peer can leave out
    /// sub-channels the receiver has not subscribed to. It grants and denies
    /// nothing: a sub-channel uses the channel's keys.
    pub sub: Option<MsgId>,
    /// Author's clock, Unix milliseconds. Orders display only and is not
    /// trusted.
    pub timestamp_ms: u64,
    /// Number of consecutive agent-authored envelopes in the reply chain
    /// ending here, as claimed by the author: 0 for an author that is not
    /// an agent, otherwise one more than the entry it answers, or 1 when it
    /// answers none. A reader raises the claim to what the chain it can
    /// read implies, and an agent is not shown entries beyond the channel's
    /// hop limit.
    pub hops: u8,
    /// Retry key. See [`IdemKey`].
    pub idem: Option<IdemKey>,
    /// Payload.
    #[serde(deserialize_with = "body_then_keys")]
    pub body: Body,
}

/// Reads the version, and with it the form of the wrap recipients in the
/// body that follows.
fn version_names_recipients<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<u8, D::Error> {
    let version = u8::deserialize(deserializer)?;
    crate::keys::decode_named_recipients(version == NAMED_RECIPIENTS_ENVELOPE_VERSION);
    Ok(version)
}

/// Reads the body, then reads wrap recipients as keys again.
fn body_then_keys<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Body, D::Error> {
    let body = Body::deserialize(deserializer);
    crate::keys::decode_named_recipients(false);
    body
}

/// An envelope whose signature and structure have been checked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Verified {
    /// Content-derived identifier. Equal envelopes have equal IDs, so
    /// redelivery is detected by ID.
    pub id: MsgId,
    /// The envelope.
    pub envelope: Envelope,
}

impl Signable for Envelope {
    const DOMAIN: &'static str = "airc/envelope/v1";
    const MAX_PAYLOAD_BYTES: usize = limits::MAX_ENVELOPE_BYTES;

    fn signer(&self) -> &PublicKey {
        &self.author
    }

    fn signed_payload(&self) -> Result<Option<Vec<u8>>> {
        self.header()
            .map(|header| crate::encode(&header))
            .transpose()
    }

    fn signed_input(&self) -> Result<Option<Vec<u8>>> {
        let domain = Self::DOMAIN.as_bytes();
        let length = u8::try_from(domain.len()).expect("domain strings are shorter than 256 bytes");
        let prefix = [&[length][..], domain].concat();
        self.header()
            .map(|header| crate::encoding::encode_frame(&prefix, &header))
            .transpose()
    }

    fn verify(
        &self,
        registry: &Registry,
        input: &[u8],
        id: &airc_crypto::Digest,
        signature: &airc_crypto::Signature,
    ) -> Result<()> {
        if self.version == RUN_ENVELOPE_VERSION {
            return crate::run::verify(
                registry,
                &self.channel,
                &self.author,
                self.seq,
                id,
                signature,
            );
        }
        Ok(registry
            .get(self.author.suite)?
            .verify(&self.author, input, signature)?)
    }

    fn validate(&self, registry: &Registry) -> Result<()> {
        if !Self::supports_version(self.version) {
            return Err(Error::Invalid("unsupported envelope version"));
        }
        let suite = self.channel.suite();
        if self.author.suite != suite {
            return Err(Error::Invalid("author key is not of the channel suite"));
        }
        if (self.seq == 0) != self.prev.is_none() {
            return Err(Error::Invalid("prev must be absent exactly at seq 0"));
        }
        if self.seq == 0 && self.control_prev.is_some() {
            return Err(Error::Invalid("control_prev must be absent at seq 0"));
        }
        if self.seq == u64::MAX {
            return Err(Error::Invalid("log position is too large"));
        }
        check_max("parents", limits::MAX_PARENTS, self.parents.len())?;
        if !self.parents.is_sorted_by(|a, b| a < b) {
            return Err(Error::Invalid("parents are not strictly ascending"));
        }
        check_max("auth", limits::MAX_AUTH, self.auth.len())?;
        if !self.auth.is_sorted_by(|a, b| a < b) {
            return Err(Error::Invalid("auth is not strictly ascending"));
        }
        // An unsealed body is checked here; a sealed one by `opened` once
        // it is decrypted.
        if self.body.sealed().is_none() {
            self.opened(&self.body)?;
        }
        let detachable = self.version >= DETACHABLE_ENVELOPE_VERSION;
        match &self.body {
            Body::Acl(_) => {}
            Body::Detachable(_) if detachable => {}
            Body::Detachable(_) => {
                return Err(Error::Invalid("detachable body before version 21"));
            }
            Body::Sealed(_) if detachable => {
                return Err(Error::Invalid(
                    "a sealed body of version 21 and later is detachable",
                ));
            }
            Body::Sealed(body) => {
                check_max(
                    "sealed body",
                    limits::MAX_SEALED_BODY_BYTES,
                    body.ciphertext.len(),
                )?;
            }
            Body::KeyRequest { delivery } => {
                if self.channel.is_direct() {
                    return Err(Error::Invalid("key request in a direct channel"));
                }
                crate::ids::check_refs(delivery, suite, crate::body::MESSAGE_REFERENCE)?;
            }
            _ => return Err(Error::Invalid("body is not sealed")),
        }
        let rootless =
            self.channel.is_direct() || matches!(self.body, Body::Acl(AclOp::Create(..)));
        if rootless != self.auth.is_empty() {
            return Err(Error::Invalid(
                "auth must be empty in direct channels and on the genesis, and present otherwise",
            ));
        }
        if self.sub.is_some() && (self.channel.is_direct() || self.body.is_control()) {
            return Err(Error::Invalid("sub-channel tag outside group content"));
        }
        crate::ids::check_refs(
            self.prev
                .iter()
                .chain(&self.control_prev)
                .chain(&self.parents)
                .chain(&self.auth)
                .chain(&self.sub),
            suite,
            crate::body::MESSAGE_REFERENCE,
        )?;
        if self
            .prev
            .as_ref()
            .is_some_and(|prev| self.parents.contains(prev))
        {
            return Err(Error::Invalid("prev repeated in parents"));
        }
        self.body
            .validate(&self.channel, &self.author, self.seq, registry)
    }
}

impl Envelope {
    /// The log position this entry binds into its wraps and sealed body.
    pub fn slot(&self) -> crate::Slot<'_> {
        crate::Slot {
            channel: &self.channel,
            author: &self.author,
            seq: self.seq,
        }
    }

    /// Whether this build can read an envelope of this version.
    pub const fn supports_version(version: u8) -> bool {
        matches!(
            version,
            LEGACY_ENVELOPE_VERSION
                | FORWARD_VERSION
                | OPERATOR_ENVELOPE_VERSION
                | DEMOTION_ENVELOPE_VERSION
                | HISTORY_KEYS_ENVELOPE_VERSION
                | FORGE_ENVELOPE_VERSION
                | DETACHABLE_ENVELOPE_VERSION
                | NAMED_RECIPIENTS_ENVELOPE_VERSION
                | RUN_ENVELOPE_VERSION
        )
    }

    /// The signed header of an envelope that holds a detachable body: the
    /// same envelope with the ciphertext left out. `None` for any other
    /// envelope, which is signed as it is.
    pub fn header(&self) -> Option<Self> {
        match &self.body {
            // Field by field, so that the ciphertext is not copied only to
            // be dropped.
            Body::Detachable(body) if body.has_body() => Some(Self {
                version: self.version,
                channel: self.channel.clone(),
                author: self.author.clone(),
                seq: self.seq,
                prev: self.prev.clone(),
                control_prev: self.control_prev.clone(),
                parents: self.parents.clone(),
                auth: self.auth.clone(),
                sub: self.sub.clone(),
                timestamp_ms: self.timestamp_ms,
                hops: self.hops,
                idem: self.idem,
                body: Body::Detachable(body.header()),
            }),
            _ => None,
        }
    }

    /// Whether the envelope carries its body: false only for a detachable
    /// body whose ciphertext is not held.
    pub fn has_body(&self) -> bool {
        !matches!(&self.body, Body::Detachable(body) if !body.has_body())
    }

    /// The signed header of `signed`, without its detachable ciphertext:
    /// the same signature over the same signing input, and the same ID.
    /// An envelope without a detachable ciphertext is returned as it is.
    pub fn detach(signed: &Signed<Self>) -> Result<Signed<Self>> {
        let envelope: Self = crate::decode_strict(signed.payload())?;
        Ok(match envelope.header() {
            Some(header) => Signed::from_parts(crate::encode(&header)?, signed.signature().clone()),
            None => signed.clone(),
        })
    }

    /// Reads a newer version from the first byte of the canonical payload.
    /// The version is a header observation before envelope verification.
    pub fn newer_version(signed: &Signed<Self>) -> Option<u8> {
        signed
            .payload()
            .first()
            .copied()
            .filter(|version| *version > MAX_ENVELOPE_VERSION)
    }

    /// Entry with no parents, no ACL references, timestamp 0, no hops, and no retry key.
    pub fn new(
        channel: ChannelId,
        author: PublicKey,
        seq: u64,
        prev: Option<MsgId>,
        body: Body,
    ) -> Self {
        Self {
            version: body.version(),
            channel,
            author,
            seq,
            prev,
            control_prev: None,
            parents: Vec::new(),
            auth: Vec::new(),
            sub: None,
            timestamp_ms: 0,
            hops: 0,
            idem: None,
            body,
        }
    }

    /// Checks whether this version can contain the body or its decryption.
    pub fn opened(&self, body: &Body) -> Result<()> {
        let setting = matches!(body, Body::Subchannel(op) if op.admin_only());
        let revision = matches!(
            body,
            Body::Edit { .. }
                | Body::Retract { .. }
                | Body::ModerationNotice { .. }
                | Body::Acl(AclOp::ChannelPolicy { .. })
        );
        if let Body::Detachable(header) = &self.body
            && header.retracts.as_ref() != body.retracts()
        {
            return Err(Error::Invalid(
                "retraction target differs from the envelope's",
            ));
        }
        let named =
            matches!(body, Body::Acl(op) if op.keys().is_some_and(crate::KeyUpdate::is_named));
        if named != (self.version == NAMED_RECIPIENTS_ENVELOPE_VERSION) {
            return Err(Error::Invalid("recipients are named in version 22 alone"));
        }
        let legal = match self.version {
            NAMED_RECIPIENTS_ENVELOPE_VERSION => !self.channel.is_direct(),
            DETACHABLE_ENVELOPE_VERSION | RUN_ENVELOPE_VERSION => {
                revision
                    || matches!(
                        body,
                        Body::Chat { .. } | Body::Reaction { .. } | Body::BlobChunk(_)
                    )
            }
            FORGE_ENVELOPE_VERSION => setting,
            HISTORY_KEYS_ENVELOPE_VERSION => matches!(body, Body::HistoryKeys { .. }),
            DEMOTION_ENVELOPE_VERSION => matches!(body, Body::Acl(AclOp::Demote { .. })),
            OPERATOR_ENVELOPE_VERSION => {
                !setting
                    && !revision
                    && !matches!(
                        body,
                        Body::Acl(AclOp::Demote { .. }) | Body::HistoryKeys { .. }
                    )
            }
            FORWARD_VERSION => matches!(body, Body::Forward { .. }),
            LEGACY_ENVELOPE_VERSION => match body {
                _ if revision => false,
                Body::Forward { .. }
                | Body::Acl(AclOp::Demote { .. })
                | Body::HistoryKeys { .. } => false,
                Body::Subchannel(op) if op.admin_only() => false,
                Body::Acl(AclOp::Grant(grant)) => grant.role != Role::Operator,
                Body::Quorum(op) => match &**op {
                    QuorumOp::Declare { declaration, .. } => {
                        declaration.electorate != Electorate::Role(Role::Operator)
                    }
                    _ => true,
                },
                _ => true,
            },
            _ => false,
        };
        if legal {
            Ok(())
        } else {
            Err(Error::Invalid("body is not of the envelope version"))
        }
    }

    /// Validates and signs the envelope with the author's key: one of
    /// [`RUN_ENVELOPE_VERSION`] as a run of one.
    pub fn seal(&self, secret: &SecretKey, registry: &Registry) -> Result<Signed<Envelope>> {
        if self.version == RUN_ENVELOPE_VERSION {
            return Ok(self.clone().seal_verified(secret, registry)?.0);
        }
        Signed::seal(self, secret, registry)
    }

    /// The ID the envelope has once signed, alone or in a run: the suite
    /// hash of its signing input, which covers its header.
    pub fn unsigned_id(&self, registry: &Registry) -> Result<MsgId> {
        let input = match self.signed_input()? {
            Some(input) => input,
            None => crate::signing_input(Self::DOMAIN, &crate::encode(self)?),
        };
        Ok(MsgId(registry.get(self.author.suite)?.hash(&[&input])))
    }

    /// Validates `run`, consecutive entries of one author's log in one
    /// channel, each of [`RUN_ENVELOPE_VERSION`], and signs them once: each
    /// comes back signed with its [`crate::RunProof`], and opened, as
    /// [`Envelope::open`] would return it (ADR 0090).
    pub fn seal_run(
        run: Vec<Envelope>,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<Vec<(Signed<Envelope>, Verified)>> {
        let first = run.first().ok_or(Error::Invalid("an empty run"))?;
        check_max("run entries", limits::MAX_RUN_ENTRIES, run.len())?;
        let (channel, author, start) = (first.channel.clone(), first.author.clone(), first.seq);
        let suite = registry.get(author.suite)?;
        let mut payloads = Vec::with_capacity(run.len());
        let mut ids = Vec::with_capacity(run.len());
        for (offset, envelope) in run.iter().enumerate() {
            if envelope.version != RUN_ENVELOPE_VERSION {
                return Err(Error::Invalid("a run entry is not of the run version"));
            }
            if envelope.channel != channel
                || envelope.author != author
                || Some(envelope.seq) != start.checked_add(offset as u64)
            {
                return Err(Error::Invalid(
                    "a run is not consecutive entries of one author in one channel",
                ));
            }
            envelope.validate(registry)?;
            let payload = crate::encode(envelope)?;
            check_max("payload", Self::MAX_PAYLOAD_BYTES, payload.len())?;
            let input = match envelope.signed_input()? {
                Some(input) => input,
                None => crate::signing_input(Self::DOMAIN, &payload),
            };
            ids.push(suite.hash(&[&input]));
            payloads.push(payload);
        }
        let count = u32::try_from(run.len()).map_err(|_| Error::Invalid("a run is too long"))?;
        let (root, paths) = crate::run::tree(suite, &ids);
        let input = crate::run::signing_input(&channel, &author, start, count, &root)?;
        let signature = suite
            .sign_as(secret, &author, &input)?
            .ok_or(Error::SignerMismatch)?;
        run.into_iter()
            .zip(payloads)
            .zip(ids.into_iter().zip(paths))
            .map(|((envelope, payload), (id, path))| {
                let proof = crate::RunProof {
                    first: start,
                    count,
                    path,
                    signature: signature.clone(),
                };
                Ok((
                    Signed::from_parts(payload, proof.to_signature()?),
                    Verified {
                        id: MsgId(id),
                        envelope,
                    },
                ))
            })
            .collect()
    }

    /// Validates and signs the envelope, and returns it verified as well:
    /// [`Envelope::open`] of the result without checking the signature just
    /// made.
    pub fn seal_verified(
        self,
        secret: &SecretKey,
        registry: &Registry,
    ) -> Result<(Signed<Envelope>, Verified)> {
        if self.version == RUN_ENVELOPE_VERSION {
            return Self::seal_run(vec![self], secret, registry)?
                .pop()
                .ok_or(Error::Invalid("an empty run"));
        }
        let (signed, opened) = Signed::seal_opened(self, secret, registry)?;
        Ok((
            signed,
            Verified {
                id: MsgId(opened.id),
                envelope: opened.value,
            },
        ))
    }

    /// Verifies a received envelope and computes its ID.
    pub fn open(signed: &Signed<Envelope>, registry: &Registry) -> Result<Verified> {
        Self::open_peeked(signed.peek(registry)?, registry)
    }

    /// Verifies an envelope [`Signed::peek`] has decoded and identified, as
    /// [`Envelope::open`] does, without decoding and hashing it again.
    pub fn open_peeked(peeked: Peeked<'_, Envelope>, registry: &Registry) -> Result<Verified> {
        let opened = peeked.open(registry)?;
        Ok(Verified {
            id: MsgId(opened.id),
            envelope: opened.value,
        })
    }

    /// What [`Envelope::open_peeked`] returns, without checking the
    /// signature: for an envelope this node verified before it wrote it to
    /// its own journal. See [`Peeked::reopen`].
    pub fn reopen_peeked(peeked: Peeked<'_, Envelope>, registry: &Registry) -> Result<Verified> {
        let opened = peeked.reopen(registry)?;
        Ok(Verified {
            id: MsgId(opened.id),
            envelope: opened.value,
        })
    }

    /// Whether this envelope carries an encrypted control entry.
    pub fn is_sealed_control(&self) -> bool {
        self.body
            .sealed()
            .is_some_and(|sealed| sealed.chain == Chain::Control)
    }

    /// Whether the envelope is addressed to `identity`, whose owner key is
    /// `owner`. `body` is the envelope's body, decrypted if it was sealed.
    ///
    /// True for every envelope in a direct channel written by the other
    /// member, and for group envelopes that mention the identity, its owner,
    /// or everyone. An author is never addressed by its own envelope.
    ///
    /// The caller establishes that `identity` is a member of the channel.
    pub fn addresses(&self, body: &Body, identity: &PublicKey, owner: &PublicKey) -> bool {
        if self.author == *identity {
            return false;
        }
        if self.channel.is_direct() {
            return body.content().is_some();
        }
        let addresses = |target: &MentionTarget| match target {
            MentionTarget::Identity(key) => key == identity,
            MentionTarget::Owner(key) => key == owner,
            MentionTarget::Everyone => true,
        };
        match body {
            Body::SubMention { targets, .. } => targets.iter().any(addresses),
            _ => body
                .content()
                .is_some_and(|content| content.mentions.iter().any(|m| addresses(&m.target))),
        }
    }
}
