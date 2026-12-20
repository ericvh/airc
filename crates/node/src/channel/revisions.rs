//! Edits and retractions of chat messages: the effective revision of a
//! message, the authority of a retraction, and the bodies a retraction
//! discards.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use airc_crypto::{PublicKey, Registry};
use airc_proto::{
    AclOp, Body, Chain, Delegation, Envelope, IdemKey, Mention, MsgId, Reason, Role, Signed,
    Visibility, check_edit, decode_strict,
};

use super::{Channel, IdMap, Reader};
use crate::acl::{Policy, Resolution};

/// Who retracted an entry, relative to its author.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RetractionKind {
    /// The author, an issuer of its delegation, or the successor of its
    /// seat.
    SelfRetraction,
    /// An admin, or an operator when the channel policy permits.
    Moderation,
}

/// A retraction that holds for an entry.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Retraction {
    /// The retraction entry.
    pub id: MsgId,
    /// The retracting identity.
    pub by: PublicKey,
    /// Self retraction or moderation retraction.
    pub kind: RetractionKind,
    /// Whether a placeholder is shown. Always shown for a self retraction.
    pub visibility: Visibility,
    /// The public reason, if the moderator gave one. `None` when the reader
    /// cannot open the retraction.
    pub reason: Option<Reason>,
}

/// The effective revision of an edited message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edited {
    /// The edit in force: the valid edit with the highest log position.
    pub edit: MsgId,
    /// The author's clock when it wrote the edit.
    pub timestamp_ms: u64,
    /// Number of valid edits the reader can open.
    pub revisions: usize,
}

/// How edits and a retraction changed an entry, as one reader sees it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Revision {
    /// The effective revision, when the message was edited.
    pub edited: Option<Edited>,
    /// The retraction, when the entry was retracted.
    pub retraction: Option<Retraction>,
}

/// One revision of a message: the original or an edit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RevisionText {
    /// The original message or the edit.
    pub id: MsgId,
    /// The author's clock when it wrote this revision.
    pub timestamp_ms: u64,
    /// The text of this revision.
    pub text: String,
    /// The addressees of this revision.
    pub mentions: Vec<Mention>,
}

/// Content entries that refer to others, by what they refer to, among the
/// bodies a local identity can open.
#[derive(Default)]
pub(super) struct Refs {
    /// Edits by the message they name.
    edits: IdMap<BTreeSet<MsgId>>,
    /// Reactions by the message they name.
    reactions: IdMap<BTreeSet<MsgId>>,
    /// Attachment pieces by their author and the retry key of the message
    /// they belong to.
    chunks: BTreeMap<(PublicKey, IdemKey), BTreeSet<MsgId>>,
    /// Forwards of a message of this channel, by that message.
    forwards: IdMap<BTreeSet<MsgId>>,
}

/// What a replica derives about retractions from its entries. Rebuilt from
/// the entries after a restart.
#[derive(Default)]
pub(super) struct State {
    /// Retractions held, by the entry each names.
    retractions: IdMap<BTreeSet<MsgId>>,
    /// Content entries a local identity opened that refer to others. `None`
    /// until first needed after a restart or after keys arrived.
    refs: Option<Refs>,
    /// Which held retractions to check again, after keys or ACL operations
    /// arrived.
    recheck: Recheck,
    /// Headers held without the body this replica discarded or refused
    /// under a retraction that holds, by the retracted entry: the header
    /// itself, or the message an edit, reaction, or attachment piece
    /// belongs to. A summary reports these as held. After a restart, the
    /// first copy refused fills it again.
    withheld: BTreeMap<MsgId, Withheld>,
}

/// Which held retractions [`Channel::recheck_retractions`] checks.
#[derive(Default)]
enum Recheck {
    /// None: nothing they depend on changed.
    #[default]
    None,
    /// Every one.
    All,
    /// Those whose validity the ACL operations stored since this
    /// membership was current can change. Whether a retraction holds
    /// depends on the membership through its validity alone: its authority
    /// follows the memberships it and its target cite, which later
    /// operations leave as they are.
    Membership {
        before: Arc<Resolution>,
        /// The operations stored since.
        stored: BTreeSet<MsgId>,
    },
}

impl State {
    /// Whether a retraction of `id` is held, whether or not it holds.
    pub(super) fn holds_retraction_of(&self, id: &MsgId) -> bool {
        self.retractions.contains_key(id)
    }

    /// Asks for the held retractions to be checked again at the next
    /// [`Channel::recheck_retractions`].
    pub(super) fn mark_recheck(&mut self) {
        self.recheck = Recheck::All;
    }

    /// Asks for the held retractions whose validity ACL operations stored
    /// since `before` was the current membership, `stored` the latest, can
    /// change to be checked
    /// again at the next [`Channel::recheck_retractions`]. Nothing else
    /// they depend on may change before then: whatever else changes marks
    /// all of them.
    pub(super) fn mark_membership_recheck(&mut self, before: Arc<Resolution>, stored: &MsgId) {
        match &mut self.recheck {
            Recheck::None => {
                self.recheck = Recheck::Membership {
                    before,
                    stored: BTreeSet::from([stored.clone()]),
                };
            }
            Recheck::Membership { stored: all, .. } => {
                all.insert(stored.clone());
            }
            Recheck::All => {}
        }
    }

    /// Whether this replica withholds the body of held entry `id`.
    pub(super) fn is_withheld(&self, id: &MsgId) -> bool {
        self.withheld.contains_key(id)
    }

    /// Whether the index of references is built and no edit in it names
    /// `id`: the message has no effective revision to look up.
    fn unedited(&self, id: &MsgId) -> bool {
        self.refs
            .as_ref()
            .is_some_and(|refs| !refs.edits.contains_key(id))
    }
}

/// Why this replica holds a header without its body.
pub(super) struct Withheld {
    /// The retracted entry: the header itself, or the message it belongs to.
    target: MsgId,
    /// Whether it was judged without the key that opens it, by its header
    /// alone. Once the key arrives, the body is judged again.
    keyless: bool,
}

impl Channel {
    /// Records a stored entry in the index of retractions. Returns whether
    /// it is a retraction.
    ///
    /// A retraction that arrives changes what holds for its own target
    /// only: whether another retraction holds depends on the membership,
    /// the keys, and that retraction's target, none of which a new
    /// retraction changes. The caller enforces the new retraction on its
    /// target instead of checking every held retraction again, which made
    /// storing R retractions cost O(R²).
    pub(super) fn index_revision(&mut self, id: &MsgId, envelope: &Envelope) -> bool {
        let Some(target) = envelope.body.retracts() else {
            return false;
        };
        self.revisions
            .retractions
            .entry(target.clone())
            .or_default()
            .insert(id.clone());
        true
    }

    /// Forgets the references found so far, and checks the retractions
    /// held again: keys that arrived can open more entries.
    pub(super) fn forget_refs(&mut self) {
        self.revisions.refs = None;
        self.revisions.mark_recheck();
    }

    /// Builds the index of references from every held content entry a
    /// local identity can open, if it is not built.
    fn ensure_refs(&mut self, registry: &Registry) {
        if self.revisions.refs.is_some() {
            return;
        }
        let candidates: Vec<MsgId> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.holds_body()
                    && entry
                        .envelope
                        .body
                        .sealed()
                        .is_some_and(|sealed| sealed.chain == Chain::Content)
            })
            .map(|(id, _)| id.clone())
            .collect();
        self.revisions.refs = Some(Refs::default());
        for id in candidates {
            if let Some(body) = self.peek_body(&id, registry) {
                self.index_refs(&id, &body);
            }
        }
    }

    /// Adds an opened body to the index of references, if the index is
    /// built. Returns whether it added an edit or a forward, which can
    /// change what readers see of another entry.
    fn index_refs(&mut self, id: &MsgId, body: &Body) -> bool {
        let channel = self.id.clone();
        let author = self
            .entries
            .get(id)
            .map(|entry| entry.envelope.author.clone());
        let Some(refs) = &mut self.revisions.refs else {
            return false;
        };
        match body {
            Body::Edit { target, .. } => refs
                .edits
                .entry(target.clone())
                .or_default()
                .insert(id.clone()),
            Body::Reaction { target, .. } => {
                refs.reactions
                    .entry(target.clone())
                    .or_default()
                    .insert(id.clone());
                false
            }
            Body::BlobChunk(chunk) => {
                if let Some(author) = author {
                    refs.chunks
                        .entry((author, chunk.upload))
                        .or_default()
                        .insert(id.clone());
                }
                false
            }
            Body::Forward {
                channel: source,
                message,
                ..
            } if *source == channel => refs
                .forwards
                .entry(message.clone())
                .or_default()
                .insert(id.clone()),
            _ => false,
        }
    }

    /// Records a body just opened as entry `id`: indexes it, and discards
    /// it when it refers to a retracted message. Returns whether it was
    /// discarded.
    pub(super) fn note_body(&mut self, id: &MsgId, body: &Body, registry: &Registry) -> bool {
        if self.index_refs(id, body) {
            self.revision_changed();
        }
        self.discard_if_retracted(id, body, registry)
    }

    /// After a content entry is stored: opens it with any local key, so
    /// that the index of references stays complete and an edit, reaction,
    /// or attachment piece of a retracted message is discarded at once.
    pub(super) fn note_stored(&mut self, id: &MsgId, registry: &Registry) {
        if self.revisions.refs.is_none() && self.revisions.retractions.is_empty() {
            return;
        }
        let content = self.entries.get(id).is_some_and(|entry| {
            entry.holds_body()
                && entry
                    .envelope
                    .body
                    .sealed()
                    .is_some_and(|sealed| sealed.chain == Chain::Content)
        });
        if !content {
            return;
        }
        if let Some(body) = self.peek_body(id, registry)
            && !self.note_body(id, &body, registry)
            && self.valid_decrypted(&self.entries[id].envelope, &body, registry)
        {
            // Kept for the views, which would otherwise decrypt it again.
            self.keep_opened(id, &body);
        }
    }

    /// Checks the held retractions again, once keys or ACL operations
    /// arrived: every one, or after ACL operations alone those whose
    /// validity they can change. A body withheld under a retraction that
    /// no longer holds is wanted again, and the summary says so.
    pub(super) fn recheck_retractions(&mut self, registry: &Registry) {
        let targets = match std::mem::take(&mut self.revisions.recheck) {
            Recheck::None => return,
            Recheck::All => None,
            Recheck::Membership { before, stored } => {
                let targets = self.membership_recheck_targets(&before, &stored);
                if targets.is_empty() {
                    return;
                }
                Some(targets)
            }
        };
        let withheld: Vec<(MsgId, MsgId, bool)> = self
            .revisions
            .withheld
            .iter()
            .filter(|(_, why)| targets.as_ref().is_none_or(|t| t.contains(&why.target)))
            .map(|(id, why)| (id.clone(), why.target.clone(), why.keyless))
            .collect();
        for (id, target, keyless) in withheld {
            let keyed = keyless
                && self
                    .entries
                    .get(&id)
                    .is_some_and(|entry| self.holds_key_for(&entry.envelope));
            if keyed || !self.is_retracted(&target, registry) {
                self.revisions.withheld.remove(&id);
            }
        }
        // In ID order: enforcing one retraction can discard the body of
        // another target, an edit of the first, which changes what holds
        // for it.
        let targets: Vec<MsgId> = match targets {
            Some(targets) => targets.into_iter().collect(),
            None => {
                let mut all: Vec<MsgId> = self.revisions.retractions.keys().cloned().collect();
                all.sort_unstable();
                all
            }
        };
        for target in targets {
            self.enforce_retraction(&target, registry);
        }
        self.summary_changed();
    }

    /// The targets of held retractions whose validity can differ from what
    /// it was under `before`, the membership current before the ACL
    /// operations `stored` were. A retraction counts under the
    /// membership it cites, which stays as it was, and under the current
    /// one through the operations that admitted its author and set its
    /// role, and its author's removals and demotions.
    fn membership_recheck_targets(
        &mut self,
        before: &Resolution,
        stored: &BTreeSet<MsgId>,
    ) -> BTreeSet<MsgId> {
        if self.is_direct() {
            return BTreeSet::new();
        }
        let (operations, identities) = self.acl.current().standing_changes(before);
        // An operation stored since is none that a held retraction's
        // membership rests on: an entry cites only operations held before
        // it, and so does the membership it cites, and no retraction was
        // stored since.
        let operations: BTreeSet<MsgId> = operations.difference(stored).cloned().collect();
        let mut targets = BTreeSet::new();
        if operations.is_empty() && identities.is_empty() {
            return targets;
        }
        let held: Vec<(MsgId, MsgId)> = self
            .revisions
            .retractions
            .iter()
            .flat_map(|(target, ids)| ids.iter().map(move |id| (target.clone(), id.clone())))
            .collect();
        for (target, id) in held {
            if targets.contains(&target) {
                continue;
            }
            let Some((author, auth)) = self.author_and_auth(&id) else {
                continue;
            };
            let affected = identities.contains(&author)
                || self
                    .acl
                    .state_at(&auth)
                    .members
                    .get(&author)
                    .is_some_and(|member| {
                        operations.contains(&member.admitted_by)
                            || operations.contains(&member.role_by)
                    });
            if affected {
                targets.insert(target);
            }
        }
        targets
    }

    /// Whether a local identity holds the key of the epoch and chain that
    /// seal `envelope`.
    fn holds_key_for(&self, envelope: &Envelope) -> bool {
        envelope.body.sealed().is_some_and(|sealed| {
            self.keyring
                .keys()
                .any(|reader| self.sealing_keys(reader, sealed).is_some())
        })
    }

    /// The body of `envelope`, a held or arriving entry with its
    /// ciphertext, decrypted with the key of any local identity and valid
    /// for its version. For a replica without the key, `None`.
    fn open_with_any_key(&self, envelope: &Envelope, registry: &Registry) -> Option<Body> {
        let sealed = envelope.body.sealed()?;
        if sealed.ciphertext.is_empty() {
            return None;
        }
        self.keyring
            .keys()
            .find_map(|reader| self.open_sealed(reader, envelope, registry))
    }

    /// The body of a held sealed entry, decrypted with the key of any local
    /// identity, without caching it. For a replica without keys, `None`.
    fn peek_body(&self, id: &MsgId, registry: &Registry) -> Option<Body> {
        if let Some(body) = self.opened.get(id) {
            return Some(body.clone());
        }
        if !self.entries.get(id)?.holds_body() {
            return None;
        }
        self.open_with_any_key(&*self.full_envelope(id)?, registry)
    }

    /// Whether a retraction that its author has authority for applies to
    /// `envelope`, a held or arriving copy of its target. A replica that
    /// opens the body applies it to a chat message only. One that cannot
    /// applies it to a detachable body of envelope version 21 and keeps a
    /// body of an earlier version. A header without its body counts as
    /// retracted; so does an earlier envelope whose body this replica
    /// discarded, as opposed to one retention pruned.
    fn applies_to(&self, envelope: &Envelope, signed: bool, registry: &Registry) -> bool {
        let detachable = matches!(envelope.body, Body::Detachable(_));
        let held = envelope
            .body
            .sealed()
            .is_some_and(|sealed| !sealed.ciphertext.is_empty());
        if held && signed {
            return match self.open_with_any_key(envelope, registry) {
                Some(body) => matches!(body, Body::Chat { .. }),
                None => detachable,
            };
        }
        if detachable {
            return true;
        }
        !signed && self.retains_at(envelope, self.retention.epoch_ms)
    }

    /// Whether a copy of held entry `id` that carries its body must be
    /// refused: a retraction of the entry holds for that body, or the body
    /// is an edit, reaction, or attachment piece of a retracted message. A
    /// refused body is withheld: the summary reports its header as held,
    /// so that peers stop sending it.
    pub(super) fn refuses_body(
        &mut self,
        id: &MsgId,
        envelope: &Envelope,
        registry: &Registry,
    ) -> bool {
        let target = if self.authorized_retraction(id, registry).is_some()
            && self.applies_to(envelope, true, registry)
        {
            Some(id.clone())
        } else {
            self.open_with_any_key(envelope, registry)
                .and_then(|body| self.retracted_dependency(id, &body, registry))
        };
        let Some(target) = target else {
            return false;
        };
        let keyless = !self.holds_key_for(envelope);
        self.withhold(id, target, keyless);
        true
    }

    /// Records that this replica does not want the body of held entry
    /// `id`, under the retraction of `target`.
    fn withhold(&mut self, id: &MsgId, target: MsgId, keyless: bool) {
        let why = Withheld { target, keyless };
        if self.revisions.withheld.insert(id.clone(), why).is_none() {
            self.summary_changed();
        }
    }

    /// Readers' derived views no longer agree with the revisions held.
    pub(super) fn revision_changed(&mut self) {
        self.invalidate_addressing();
        for view in self.views.values_mut() {
            view.feed = None;
            view.social.clear();
        }
        self.subchannel_cache.clear();
    }

    /// The channel policy under the membership `auth` cites: the default
    /// in a direct channel.
    fn policy_at(&mut self, auth: &[MsgId]) -> Policy {
        if self.is_direct() {
            return Policy::default();
        }
        self.acl.state_at(auth).policy
    }

    /// The current channel policy. A direct channel has none: both members
    /// edit and retract their own messages.
    pub fn policy(&mut self) -> Option<Policy> {
        (!self.is_direct()).then(|| self.acl.current().policy)
    }

    /// The valid edits of a chat message that `reader` can open, ascending
    /// by log position, with their bodies. Empty for a retracted message.
    ///
    /// An edit is valid when it is valid for the message (see
    /// [`check_edit`]), counts under the membership, and the policy its cited
    /// membership states permits edits.
    fn valid_edits(
        &mut self,
        reader: &PublicKey,
        target: &MsgId,
        original_body: &Body,
        registry: &Registry,
    ) -> Vec<(u64, MsgId, Body)> {
        if !matches!(original_body, Body::Chat { .. }) {
            return Vec::new();
        }
        self.ensure_refs(registry);
        let candidates: Vec<MsgId> = self
            .revisions
            .refs
            .as_ref()
            .and_then(|refs| refs.edits.get(target))
            .map_or_default(|edits| edits.iter().cloned().collect());
        if candidates.is_empty() || !self.entries.contains_key(target) {
            return Vec::new();
        }
        let mut edits = Vec::new();
        for id in candidates {
            let Some(body) = self.raw_body(reader, &id, registry) else {
                continue;
            };
            // Borrows both envelopes: cloning the message, ciphertext
            // included, cost more than the check.
            let (Some(original), Some(edit)) = (self.entries.get(target), self.entries.get(&id))
            else {
                continue;
            };
            let envelope = &edit.envelope;
            if check_edit(target, &original.envelope, original_body, envelope, &body).is_err() {
                continue;
            }
            let envelope = Arc::clone(envelope);
            if self.is_valid(&id) && self.policy_at(&envelope.auth).edits {
                edits.push((envelope.seq, id, body));
            }
        }
        edits.sort_by_key(|(seq, _, _)| *seq);
        edits
    }

    /// `body`, a message `reader` read as entry `id`, with the text and
    /// mentions of its effective revision, and that revision when the
    /// message was edited. The valid edits are found once for both.
    pub(super) fn revised(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        body: Body,
        registry: &Registry,
    ) -> (Body, Option<Edited>) {
        if !matches!(body, Body::Chat { .. }) || self.revisions.unedited(id) {
            return (body, None);
        }
        let mut edits = self.valid_edits(reader, id, &body, registry);
        let revisions = edits.len();
        let Some((_, edit, last)) = edits.pop() else {
            return (body, None);
        };
        let edited = Edited {
            timestamp_ms: self.entries[&edit].envelope.timestamp_ms,
            edit,
            revisions,
        };
        let body = match (body, last) {
            (
                Body::Chat {
                    mut content,
                    reply_to,
                },
                Body::Edit { text, mentions, .. },
            ) => {
                content.text = text;
                content.mentions = mentions;
                Body::Chat { content, reply_to }
            }
            (body, _) => body,
        };
        (body, Some(edited))
    }

    /// Every revision of a chat message `reader` can read, the original
    /// first, then each valid edit by log position.
    pub(crate) fn revisions(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<Vec<RevisionText>> {
        let body = self.raw_body(reader, id, registry)?;
        let Body::Chat { content, .. } = &body else {
            return None;
        };
        let original = &self.entries[id].envelope;
        let mut out = vec![RevisionText {
            id: id.clone(),
            timestamp_ms: original.timestamp_ms,
            text: content.text.clone(),
            mentions: content.mentions.clone(),
        }];
        for (_, edit, body) in self.valid_edits(reader, id, &body, registry) {
            if let Body::Edit { text, mentions, .. } = body {
                out.push(RevisionText {
                    timestamp_ms: self.entries[&edit].envelope.timestamp_ms,
                    id: edit,
                    text,
                    mentions,
                });
            }
        }
        Some(out)
    }

    /// How edits and a retraction changed entry `id` for `reader`.
    pub(crate) fn revision(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Revision {
        if let Some(retraction) = self.retraction(reader, id, registry) {
            return Revision {
                edited: None,
                retraction: Some(retraction),
            };
        }
        if self.revisions.unedited(id) {
            return Revision::default();
        }
        let edited = self
            .raw_body(reader, id, registry)
            .and_then(|body| self.revised(reader, id, body, registry).1);
        Revision {
            edited,
            retraction: None,
        }
    }

    /// The retraction that holds for `target`, with the reason `reader` can
    /// read from it. A moderation retraction `reader` cannot open counts as
    /// hidden: its visibility is unknown, and hidden shows less.
    pub(crate) fn retraction(
        &mut self,
        reader: &PublicKey,
        target: &MsgId,
        registry: &Registry,
    ) -> Option<Retraction> {
        let (id, kind) = self.retracted_by(target, registry)?;
        if !self.archive_allows(&id) {
            return None;
        }
        let by = self.entries[&id].envelope.author.clone();
        let (visibility, reason) = match self.body_for(reader, &id, registry) {
            Some(Body::Retract {
                visibility, reason, ..
            }) => (visibility, reason),
            _ => (Visibility::Hidden, None),
        };
        let visibility = match kind {
            RetractionKind::SelfRetraction => Visibility::Shown,
            RetractionKind::Moderation => visibility,
        };
        Some(Retraction {
            id,
            by,
            kind,
            visibility,
            reason: reason.filter(|_| kind == RetractionKind::Moderation),
        })
    }

    /// The retraction that holds for `target`: of the valid retractions
    /// whose author has authority over it, the one with the lowest ID, when
    /// it applies to the target as held here.
    pub(crate) fn retracted_by(
        &mut self,
        target: &MsgId,
        registry: &Registry,
    ) -> Option<(MsgId, RetractionKind)> {
        let found = self.authorized_retraction(target, registry)?;
        let signed = self.entries.get(target)?.is_signed();
        // A body whose row cannot be read is judged by its header: a
        // retraction of a detachable body applies to it.
        let envelope = match self.full_envelope(target) {
            Some(envelope) => envelope,
            None => std::borrow::Cow::Borrowed(&*self.entries.get(target)?.envelope),
        };
        self.applies_to(&envelope, signed, registry)
            .then_some(found)
    }

    /// Of the valid retractions of `target` whose author has authority over
    /// it, the one with the lowest ID.
    fn authorized_retraction(
        &mut self,
        target: &MsgId,
        registry: &Registry,
    ) -> Option<(MsgId, RetractionKind)> {
        let candidates: Vec<MsgId> = self
            .revisions
            .retractions
            .get(target)?
            .iter()
            .cloned()
            .collect();
        candidates.into_iter().find_map(|id| {
            if !self.valid_before_archive(&id) {
                return None;
            }
            let (author, auth) = self.author_and_auth(&id)?;
            let kind = self.retraction_authority(&author, &auth, target, registry)?;
            Some((id, kind))
        })
    }

    /// Whether `retraction`, an entry of `author`, is a valid retraction
    /// of `target` whose author has authority over it, while a retraction
    /// holds for `target`: any such retraction, not only the one with the
    /// lowest ID.
    pub(crate) fn retraction_holds(
        &mut self,
        target: &MsgId,
        retraction: &MsgId,
        author: &PublicKey,
        registry: &Registry,
    ) -> bool {
        if !self
            .revisions
            .retractions
            .get(target)
            .is_some_and(|held| held.contains(retraction))
            || !self.is_valid(retraction)
            || !self.is_retracted(target, registry)
        {
            return false;
        }
        let Some((held, auth)) = self.author_and_auth(retraction) else {
            return false;
        };
        held == *author
            && self
                .retraction_authority(author, &auth, target, registry)
                .is_some()
    }

    /// The author of held entry `id` and the ACL operations it cites,
    /// without the rest of its envelope.
    fn author_and_auth(&self, id: &MsgId) -> Option<(PublicKey, Vec<MsgId>)> {
        let envelope = &self.entries.get(id)?.envelope;
        Some((envelope.author.clone(), envelope.auth.clone()))
    }

    /// Whether `target` has a retraction that holds.
    pub(crate) fn is_retracted(&mut self, target: &MsgId, registry: &Registry) -> bool {
        self.retracted_by(target, registry).is_some()
    }

    /// The authority `retractor`, writing under the membership `auth`
    /// cites, has to retract `target`, if any. See `docs/protocol.md`,
    /// "Retractions".
    pub(crate) fn retraction_authority(
        &mut self,
        retractor: &PublicKey,
        auth: &[MsgId],
        target: &MsgId,
        registry: &Registry,
    ) -> Option<RetractionKind> {
        // Only content entries are retracted; control entries carry the
        // channel's state. The chain is visible to replicas without keys.
        if self.entries.get(target)?.envelope.body.sealed()?.chain != Chain::Content {
            return None;
        }
        let (written_by, written_under) = self.author_and_auth(target)?;
        if *retractor == written_by {
            return Some(RetractionKind::SelfRetraction);
        }
        if self.is_direct() {
            return None;
        }
        let written = self.acl.state_at(&written_under);
        let author = written.members.get(&written_by)?.clone();
        // An issuer of the author's delegation, directly or earlier in its
        // chain, or the issuer of a sub-identity.
        if author.issued_by(retractor)
            || author.owner == *retractor
            || self
                .delegation_issuers(&author.admitted_by, registry)
                .contains(retractor)
        {
            return Some(RetractionKind::SelfRetraction);
        }
        // The successor of the author's seat, through signed rotations that
        // the membership the retraction cites holds.
        let acting = self.acl.state_at(auth);
        let mut seat = written_by.clone();
        let mut steps = 0;
        while let Some(next) = acting.successors.get(&seat) {
            if next == retractor {
                return Some(RetractionKind::SelfRetraction);
            }
            seat = next.clone();
            steps += 1;
            if steps > acting.successors.len() {
                break;
            }
        }
        let role = acting.members.get(retractor)?.role;
        let policy = acting.policy;
        // A helper is judged by its issuer.
        let subject = author.issuer.clone().unwrap_or(written_by);
        let held = |state: &crate::acl::Resolution| {
            state
                .members
                .get(&subject)
                .map(|member| (member.role, member.permanent))
        };
        let roles: Vec<(Role, bool)> = [held(&written), held(&acting)]
            .into_iter()
            .flatten()
            .chain(
                author
                    .issuer
                    .is_none()
                    .then_some((author.role, author.permanent)),
            )
            .collect();
        let protected = roles
            .iter()
            .any(|(role, permanent)| *permanent || *role == Role::Admin);
        let elevated = roles.iter().any(|(role, _)| *role >= Role::Operator);
        match role {
            Role::Admin if !protected => Some(RetractionKind::Moderation),
            Role::Operator if policy.operator_retraction && !protected && !elevated => {
                Some(RetractionKind::Moderation)
            }
            _ => None,
        }
    }

    /// The issuers of the delegation chain presented by the operation that
    /// admitted a member.
    fn delegation_issuers(&self, admission: &MsgId, registry: &Registry) -> BTreeSet<PublicKey> {
        let Some(entry) = self.entries.get(admission) else {
            return BTreeSet::new();
        };
        let chain: Vec<Signed<Delegation>> = match &entry.envelope.body {
            Body::Acl(AclOp::Grant(grant)) => grant.chain.clone(),
            Body::Acl(AclOp::Create(genesis, _)) => genesis.creator_chain.clone(),
            Body::Acl(AclOp::Rotate { consent, .. }) => consent
                .open(registry)
                .map_or_else(|_| Vec::new(), |opened| opened.value.replacement_chain),
            _ => Vec::new(),
        };
        chain
            .iter()
            .filter_map(|link| decode_strict::<Delegation>(link.payload()).ok())
            .map(|delegation| delegation.issuer)
            .collect()
    }

    /// Discards what a retraction of `target` removes, if one holds: the
    /// target's body, and the edits, attachment pieces, and reactions that
    /// refer to it and that a local identity can open.
    pub(super) fn enforce_retraction(&mut self, target: &MsgId, registry: &Registry) {
        if !self.is_retracted(target, registry) {
            return;
        }
        let Some(original) = self.entries.get(target).map(|entry| entry.envelope.clone()) else {
            return;
        };
        self.ensure_refs(registry);
        let dependents: Vec<MsgId> = self.revisions.refs.as_ref().map_or_default(|refs| {
            let chunks = original
                .idem
                .and_then(|upload| refs.chunks.get(&(original.author.clone(), upload)));
            refs.edits
                .get(target)
                .into_iter()
                .chain(refs.reactions.get(target))
                .chain(chunks)
                .flatten()
                .filter(|id| *id != target)
                .cloned()
                .collect()
        });
        for id in dependents {
            self.discard_body(&id);
            self.withhold(&id, target.clone(), false);
        }
        // A replica that cannot open the target withholds a body it never
        // held; one that can accepts a body that turns out not to be a
        // chat message, so it withholds only a body it discarded.
        let held = self
            .entries
            .get(target)
            .is_some_and(|entry| entry.holds_body());
        let keyless = !self.holds_key_for(&original);
        if held || keyless {
            self.discard_body(target);
            self.withhold(target, target.clone(), keyless);
        }
        // Whether the target counts as unread changes whether or not a
        // body was discarded here.
        self.forget_counted();
    }

    /// Whether entry `id` with body `body` is an edit, a reaction, or an
    /// attachment piece of `target`, whose envelope is `original`.
    fn depends_on(&self, id: &MsgId, body: &Body, target: &MsgId, original: &Envelope) -> bool {
        match body {
            Body::Edit { target: named, .. } | Body::Reaction { target: named, .. } => {
                named == target
            }
            Body::BlobChunk(chunk) => self.entries.get(id).is_some_and(|entry| {
                entry.envelope.author == original.author && original.idem == Some(chunk.upload)
            }),
            _ => false,
        }
    }

    /// Whether `body`, just opened as entry `id`, refers to a retracted
    /// message; if so, its body is discarded and withheld.
    pub(super) fn discard_if_retracted(
        &mut self,
        id: &MsgId,
        body: &Body,
        registry: &Registry,
    ) -> bool {
        let Some(target) = self.retracted_dependency(id, body, registry) else {
            return false;
        };
        self.discard_body(id);
        self.withhold(id, target, false);
        true
    }

    /// The retracted message that `body`, opened as entry `id`, is an edit,
    /// a reaction, or an attachment piece of, if any.
    fn retracted_dependency(
        &mut self,
        id: &MsgId,
        body: &Body,
        registry: &Registry,
    ) -> Option<MsgId> {
        let target = match body {
            Body::Edit { target, .. } | Body::Reaction { target, .. } => Some(target.clone()),
            Body::BlobChunk(chunk) => self
                .entries
                .get(id)
                .and_then(|entry| {
                    self.idem_index
                        .get(&(entry.envelope.author.clone(), chunk.upload))
                        .map(|arrival| &self.order[*arrival as usize])
                })
                .cloned(),
            _ => None,
        };
        let target = target.filter(|target| target != id)?;
        if !self.is_retracted(&target, registry) {
            return None;
        }
        let original = self.entries.get(&target)?.envelope.clone();
        self.depends_on(id, body, &target, &original)
            .then_some(target)
    }

    /// Discards the body of a held entry and keeps its ID and position. An
    /// envelope of version 21 keeps its signed header, which still verifies
    /// and forms fork proofs. An earlier one is kept as retention keeps a
    /// pruned entry. The store deletes the bytes at the next checkpoint.
    pub(super) fn discard_body(&mut self, id: &MsgId) {
        if !self.entries.get(id).is_some_and(super::Entry::holds_body) {
            return;
        }
        let detachable =
            self.entries[id].envelope.version >= airc_proto::DETACHABLE_ENVELOPE_VERSION;
        let signed = if detachable {
            match self.signed_or_unreadable(id) {
                Ok(signed) => signed,
                // The signed header is kept: the next recheck tries again.
                Err(crate::RowUnreadable) => {
                    self.revisions.mark_recheck();
                    return;
                }
            }
        } else {
            None
        };
        let detached = signed.and_then(|signed| Envelope::detach(&signed).ok());
        let entry = self.entries.get_mut(id).expect("held");
        entry.held = detached.map_or(super::Held::Unsigned, super::Held::Memory);
        entry.shed = None;
        if let Some(sealed) = Arc::make_mut(&mut entry.envelope).body.sealed_mut() {
            sealed.ciphertext = Vec::new();
        }
        self.opened.remove(id);
        self.unsaved.insert(id.clone());
        self.summary_changed();
        self.pruned = true;
        self.revision_changed();
    }

    /// The placeholder a reader sees for a retracted entry it could read,
    /// as the entry's body without content: shown for a self retraction
    /// and a shown moderation retraction, and for a hidden one only while
    /// a held reply or forward refers to the entry. Comes with the
    /// retraction.
    pub(super) fn placeholder(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<(Body, Retraction)> {
        if !self.could_read(reader.identity, id) {
            return None;
        }
        let retraction = self.retraction(reader.identity, id, registry)?;
        if retraction.visibility == Visibility::Hidden
            && !self.referenced(reader, sub, id, registry)
        {
            return None;
        }
        Some((self.entries[id].envelope.body.clone(), retraction))
    }

    /// Whether `reader` holds the key of a content entry held here, so
    /// that it read or could have read the entry.
    pub(super) fn could_read(&self, reader: &PublicKey, id: &MsgId) -> bool {
        let Some(sealed) = self
            .entries
            .get(id)
            .and_then(|entry| entry.envelope.body.sealed())
        else {
            return false;
        };
        sealed.chain == Chain::Content && self.sealing_keys(reader, sealed).is_some()
    }

    /// Whether a readable reply in the stream, or a forward in this
    /// channel, refers to `id`.
    fn referenced(
        &mut self,
        reader: &Reader<'_>,
        sub: Option<&MsgId>,
        id: &MsgId,
        registry: &Registry,
    ) -> bool {
        if !self.reply_positions(reader, sub, id, registry).is_empty() {
            return true;
        }
        self.ensure_refs(registry);
        let forwards: Vec<MsgId> = self
            .revisions
            .refs
            .as_ref()
            .and_then(|refs| refs.forwards.get(id))
            .map_or_default(|forwards| forwards.iter().cloned().collect());
        forwards.iter().any(|forward| self.is_valid(forward))
    }

    /// The envelope and the body, without edits, of an entry `reader` can
    /// read.
    pub(crate) fn raw_entry(
        &mut self,
        reader: &PublicKey,
        id: &MsgId,
        registry: &Registry,
    ) -> Option<(Arc<Envelope>, Body)> {
        if !self.is_valid(id) {
            return None;
        }
        let body = self.raw_body(reader, id, registry)?;
        Some((self.entries[id].envelope.clone(), body))
    }

    /// Who is told of a moderation retraction of `target`: its author, or
    /// the issuer of a sub-identity author.
    pub(crate) fn notice_recipient(&mut self, target: &MsgId) -> Option<PublicKey> {
        let envelope = Arc::clone(&self.entries.get(target)?.envelope);
        if self.is_direct() {
            return Some(envelope.author.clone());
        }
        let issuer = self
            .acl
            .state_at(&envelope.auth)
            .members
            .get(&envelope.author)
            .and_then(|member| member.issuer.clone());
        Some(issuer.unwrap_or_else(|| envelope.author.clone()))
    }

    /// Whether a held entry was retracted and a reader that holds its key
    /// keeps its position: it read the entry or could have.
    pub(super) fn keeps_retracted(&self, reader: &PublicKey, id: &MsgId) -> bool {
        self.revisions.retractions.contains_key(id) && self.could_read(reader, id)
    }
}
