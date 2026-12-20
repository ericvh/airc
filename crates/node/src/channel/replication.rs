//! Replication summaries, missing entries, and delivery eligibility.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::{KeyFingerprint, PublicKey};
use airc_proto::{
    AuthorLog, BARE_WIRE_VERSION, BareLog, Chain, Envelope, HistoryAccess, LogWindow, MsgId,
    Signed, Summary, TransportKind,
};

use super::{Channel, is_acl};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MailboxAccess {
    None,
    Active,
    Sponsored(KeyFingerprint),
    Revoked,
}

impl MailboxAccess {
    pub(crate) fn is_active(self) -> bool {
        matches!(self, Self::Active | Self::Sponsored(_))
    }

    pub(crate) fn required_proof(self) -> Option<KeyFingerprint> {
        match self {
            Self::Sponsored(proof) => Some(proof),
            Self::None | Self::Active | Self::Revoked => None,
        }
    }
}

impl Channel {
    /// Former mailbox endpoints can still obtain the ACL, including revocations.
    pub fn mailbox_access(&mut self, transport: TransportKind, endpoint: &[u8]) -> MailboxAccess {
        let state = self.acl.current();
        if self.archive.as_ref().is_some_and(|archive| {
            !archive
                .access
                .mailboxes
                .get(&transport)
                .is_some_and(|peers| peers.contains(endpoint))
        }) {
            return MailboxAccess::None;
        }
        if state
            .mailboxes
            .get(&transport)
            .is_some_and(|allowed| allowed.contains(endpoint))
        {
            MailboxAccess::Active
        } else if state
            .known_mailboxes
            .get(&transport)
            .is_some_and(|known| known.contains(endpoint))
        {
            MailboxAccess::Revoked
        } else {
            MailboxAccess::None
        }
    }

    /// Whether any of `identities` is a member.
    pub fn shared_with<'a>(&mut self, identities: impl IntoIterator<Item = &'a PublicKey>) -> bool {
        match &self.direct {
            Some((a, b)) => identities
                .into_iter()
                .any(|identity| identity == a || identity == b),
            None => {
                let current = self.acl.current();
                identities.into_iter().any(|identity| {
                    current.members.contains_key(identity) && self.permits_archive_member(identity)
                })
            }
        }
    }

    /// Whether `identity` is sent the entry: whether it holds, or is being
    /// given, the key that opens it.
    ///
    /// This avoids transferring ciphertext a peer cannot open. It is not
    /// access control; the keys are.
    pub fn sent_to(&mut self, identity: &PublicKey, id: &MsgId) -> bool {
        if let Some(party) = self.direct_party(identity) {
            return party;
        }
        let current = self.acl.current();
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        self.archive.as_ref().is_none_or(|archive| {
            can_send_to(&archive.access, identity, &entry.envelope, &self.epochs)
        }) && can_send_to(&current, identity, &entry.envelope, &self.epochs)
    }

    /// Log positions held, excluding positions at or after a fork.
    #[cfg(test)]
    pub fn summary(&self) -> Summary {
        Summary {
            retain_since_ms: self.retention.since_ms,
            retain_from_ms: self.retention.epoch_ms,
            ..self.held().clone()
        }
    }

    fn held(&self) -> &Summary {
        self.summary.get_or_init(|| self.held_logs())
    }

    /// The ranges this replica holds, by author: those its summary reports
    /// as held, and with `own_bare` also its bare ones.
    fn held_ranges(&self, own_bare: bool) -> impl Iterator<Item = (&PublicKey, &[(u64, u64)])> {
        let held = self.held();
        let have = held
            .have
            .iter()
            .map(|log| (&log.author, log.ranges.as_slice()));
        let bare = held
            .bare
            .iter()
            .filter(move |_| own_bare)
            .map(|log| (&log.author, log.ranges.as_slice()));
        have.chain(bare)
    }

    /// What `theirs` reports, prepared for [`Channel::missing_for`]. With
    /// `own_bare`, this replica's own bare positions count as held.
    fn peer_logs<'a>(&self, theirs: &'a Summary, own_bare: bool) -> PeerLogs<'a> {
        let have: BTreeMap<&PublicKey, &AuthorLog> =
            theirs.have.iter().map(|log| (&log.author, log)).collect();
        let mut disputed: BTreeMap<&PublicKey, MsgId> = have
            .iter()
            .filter_map(|(&author, log)| {
                let (_, end) = log.ranges.last()?;
                let held = self.slots().get(&(author.clone(), *end))?;
                (*held != log.head).then(|| (author, held.clone()))
            })
            .collect();
        // A bare range's head that differs from the entry held at its
        // position is a fork as well: neither peer would send the other a
        // header there otherwise.
        for log in &theirs.bare {
            if disputed.contains_key(&log.author) {
                continue;
            }
            let differing = log
                .ranges
                .iter()
                .zip(&log.heads)
                .find_map(|(&(_, end), head)| {
                    let held = self.slots().get(&(log.author.clone(), end))?;
                    (held != head && self.entries[held].is_signed()).then(|| held.clone())
                });
            if let Some(held) = differing {
                disputed.insert(&log.author, held);
            }
        }
        let bare = theirs
            .bare
            .iter()
            .filter(|log| !disputed.contains_key(&log.author))
            .map(|log| (&log.author, normalized(&log.ranges)))
            .collect();
        let reported = have
            .iter()
            .filter(|(author, _)| !disputed.contains_key(*author))
            .map(|(&author, log)| (author, normalized(&log.ranges)))
            .collect();
        PeerLogs {
            theirs,
            disputed,
            reported,
            bare,
            own_bare,
        }
    }

    /// Whether this replica holds, inside the page `peer` covers, a
    /// position that `peer` does not report as held, and that is not one
    /// of its bare positions unless this replica holds its body: the only
    /// case in which [`Channel::missing_for`] can find anything without a
    /// disputed head.
    fn holds_more_than(&self, peer: &PeerLogs<'_>) -> bool {
        let theirs = peer.theirs;
        self.held_ranges(peer.own_bare).any(|(author, ranges)| {
            let Some((first, last)) = theirs.window.positions(author) else {
                return false;
            };
            let reported = peer.reported_by(author);
            let bare = peer.bare_of(author);
            ranges.iter().any(|&(start, end)| {
                let (start, end) = (start.max(first), end.min(last));
                if start > end || covers(reported, start, end) {
                    return false;
                }
                if bare.is_empty() {
                    return true;
                }
                gaps(reported, start, end).into_iter().any(|(from, to)| {
                    !covers(bare, from, to) || self.holds_body_in(author, from, to)
                })
            })
        })
    }

    /// Whether this replica holds the body of an entry of `author` at a
    /// position from `from` to `to`.
    fn holds_body_in(&self, author: &PublicKey, from: u64, to: u64) -> bool {
        self.slots()
            .range((author.clone(), from)..=(author.clone(), to))
            .any(|(_, id)| self.entries[id].holds_body())
    }

    /// Whether the held entry `id` is a header without the body this
    /// replica still wants: no retraction that holds removed the body.
    fn is_bare(&self, id: &MsgId) -> bool {
        !self.entries[id].has_body() && !self.revisions.is_withheld(id)
    }

    /// Forgets the cached summary after a change of what it describes.
    pub(super) fn summary_changed(&mut self) {
        self.summary.take();
    }

    /// Updates the cached summary in place for an entry newly stored at
    /// `author`'s `seq`, or forgets it when the author has a fork.
    pub(super) fn summary_stored(&mut self, author: &PublicKey, seq: u64, id: &MsgId) {
        if self.is_archived() {
            self.summary_changed();
            return;
        }
        let forked = self.forks.contains_key(author);
        let updated = !forked
            && self.summary.get_mut().is_some_and(|summary| {
                match summary.have.binary_search_by(|log| log.author.cmp(author)) {
                    Ok(index) => {
                        let log = &mut summary.have[index];
                        let newest = log.ranges.last().is_some_and(|&(_, end)| end < seq);
                        if !insert_position(&mut log.ranges, seq) {
                            return false;
                        }
                        if newest {
                            log.head = id.clone();
                        }
                    }
                    Err(index) => summary.have.insert(
                        index,
                        AuthorLog {
                            author: author.clone(),
                            ranges: vec![(seq, seq)],
                            head: id.clone(),
                        },
                    ),
                }
                true
            });
        if !updated {
            self.summary_changed();
        }
    }

    /// Arrival indices of entries inside `peer`'s page that it does not
    /// report as held, or at every position of a disputed author, or `None`
    /// when the batch is too large or an arrival index is unavailable.
    /// A bare position of `peer` counts only where this replica holds the
    /// body.
    fn lacking(&self, peer: &PeerLogs<'_>, limit: usize) -> Option<Vec<usize>> {
        let mut arrivals = Vec::new();
        for (author, ranges) in self.held_ranges(peer.own_bare) {
            let Some((first, last)) = peer.theirs.window.positions(author) else {
                continue;
            };
            let reported = peer.reported_by(author);
            let bare = peer.bare_of(author);
            for &(start, end) in ranges {
                let (start, end) = (start.max(first), end.min(last));
                for (from, to) in gaps(reported, start, end) {
                    let positions = (author.clone(), from)..=(author.clone(), to);
                    for ((_, seq), id) in self.slots().range(positions) {
                        let entry = &self.entries[id];
                        if contains_position(bare, *seq) && !entry.holds_body() {
                            continue;
                        }
                        if arrivals.len() == limit || self.order.get(entry.arrival) != Some(id) {
                            return None;
                        }
                        arrivals.push(entry.arrival);
                    }
                }
            }
        }
        // The held ranges are disjoint and grouped by author. A gap near
        // the start of a long log costs only the positions in this batch.
        arrivals.sort_unstable();
        Some(arrivals)
    }

    fn held_logs(&self) -> Summary {
        let mut have: Vec<AuthorLog> = Vec::new();
        let mut bare: Vec<BareLog> = Vec::new();
        for ((author, seq), id) in self.slots().iter() {
            let entry = &self.entries[id];
            if !entry.is_signed()
                || (self.is_archived()
                    && (!self.in_archive(id, &entry.envelope)
                        || self.outside_boundary(author, *seq)
                        || (self.archive_voids(id)
                            && !matches!(entry.envelope.body, airc_proto::Body::Detachable(_)))))
                || (!self.is_archived() && self.forks.get(author).is_some_and(|f| *seq >= f.seq))
            {
                continue;
            }
            // A header held without its body is reported as held once its
            // body is not wanted: while a retraction that holds removed it.
            // Until then it is bare.
            if !self.is_bare(id) {
                let log = last_log(&mut have, author, || AuthorLog {
                    author: author.clone(),
                    ranges: Vec::new(),
                    head: id.clone(),
                });
                append_position(&mut log.ranges, *seq);
                log.head = id.clone();
            } else {
                let log = last_log(&mut bare, author, || BareLog {
                    author: author.clone(),
                    ranges: Vec::new(),
                    heads: Vec::new(),
                });
                append_position(&mut log.ranges, *seq);
                log.heads.truncate(log.ranges.len() - 1);
                log.heads.push(id.clone());
            }
        }
        Summary {
            have,
            forks: self
                .forks
                .iter()
                .filter(|_| !self.is_archived())
                .map(|(author, fork)| (author.clone(), fork.seq))
                .collect(),
            bare,
            // Retention changes apart from the log: summary() adds it.
            ..self.empty_summary()
        }
    }

    /// Partitions the known log into pages of at most `page_ranges` held
    /// and bare ranges together.
    pub fn summary_windows(&self, page_ranges: usize) -> Vec<Summary> {
        // Borrowed: the pages copy what they report.
        let whole = self.held();
        let advertised_forks = whole
            .forks
            .iter()
            .take(MAX_ADVERTISED_FORKS)
            .map(|(author, seq)| (author.clone(), *seq))
            .collect();
        // Every range in log order, and whether it is bare.
        let mut ranges: Vec<(&PublicKey, (u64, u64), bool)> = whole
            .have
            .iter()
            .flat_map(|log| {
                log.ranges
                    .iter()
                    .map(move |range| (&log.author, *range, false))
            })
            .chain(whole.bare.iter().flat_map(|log| {
                log.ranges
                    .iter()
                    .map(move |range| (&log.author, *range, true))
            }))
            .collect();
        if !whole.bare.is_empty() {
            ranges.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        }
        let head = |author: &PublicKey, end: u64| self.slots()[&(author.clone(), end)].clone();
        // Closes `page` as `window`. A held log's head is set when the log
        // starts; one that gained ranges since is set again here.
        let close = |page: &mut Summary, window: LogWindow| {
            for log in &mut page.have {
                if let [_, .., (_, end)] = log.ranges[..] {
                    log.head = head(&log.author, end);
                }
            }
            page.window = window;
        };
        let blank = Summary {
            retain_since_ms: self.retention.since_ms,
            retain_from_ms: self.retention.epoch_ms,
            ..self.empty_summary()
        };
        let mut windows = Vec::new();
        let mut page = blank.clone();
        let mut start: Option<(PublicKey, u64)> = None;
        let mut last: Option<(&PublicKey, u64)> = None;
        for (index, (author, (first, end), bare)) in ranges.into_iter().enumerate() {
            if index > 0 && index % page_ranges == 0 {
                let through = last.map(|(author, end)| (author.clone(), end));
                let window = LogWindow {
                    after: start,
                    through: through.clone(),
                };
                close(&mut page, window);
                windows.push(std::mem::replace(&mut page, blank.clone()));
                start = through;
            }
            let ranges = if bare {
                let new = || BareLog {
                    author: author.clone(),
                    ranges: Vec::new(),
                    heads: Vec::new(),
                };
                let log = last_log(&mut page.bare, author, new);
                log.heads.push(head(author, end));
                &mut log.ranges
            } else {
                let new = || AuthorLog {
                    author: author.clone(),
                    ranges: Vec::new(),
                    head: head(author, end),
                };
                &mut last_log(&mut page.have, author, new).ranges
            };
            ranges.push((first, end));
            last = Some((author, end));
        }
        let window = LogWindow {
            after: start,
            through: None,
        };
        close(&mut page, window);
        windows.push(page);
        windows[0].forks = advertised_forks;
        windows
    }

    /// Summary of a peer that holds nothing.
    pub fn empty_summary(&self) -> Summary {
        Summary::empty(self.id.clone())
    }

    /// Whether a successor seat entitled to this closed source's history is
    /// sent the entry: an entry inside the cutover's boundary that is no
    /// content entry, or a content entry of an epoch in `content`, the
    /// epochs the seat's owner may read.
    ///
    /// As with [`Channel::sent_to`], this avoids transferring ciphertext
    /// the seat cannot open. Read access is key possession.
    pub(crate) fn sent_to_seat(&self, content: &BTreeSet<MsgId>, id: &MsgId) -> bool {
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        let envelope = &entry.envelope;
        self.is_closed()
            && !self.outside_boundary(&envelope.author, envelope.seq)
            && self.in_archive(id, envelope)
            && match &envelope.body {
                body if let Some(sealed) = body.sealed()
                    && sealed.chain == Chain::Content =>
                {
                    content.contains(&sealed.epoch)
                }
                _ => true,
            }
    }

    /// Held entries that `theirs` lacks and that one of `readers`, or a
    /// successor seat with access to the `seat` content epochs, may be
    /// given, in the order [`Channel::offer_lacking`] describes. `sync` is
    /// the version the peer sent `theirs` in.
    ///
    /// Where the peer's head for an author, or the head of one of its bare
    /// ranges, differs from the entry held at that position, the author's
    /// whole held log is included, so that the peer finds the lowest
    /// position at which the logs diverge. At a
    /// position `theirs` reports bare, only an entry with its body is sent.
    ///
    /// `pacing` decides which entries other than fork witnesses are sent
    /// (ADR 0086). Witnesses are returned apart, are never passed over and
    /// are not recorded as in transit, so that fork evidence does not wait.
    pub fn missing_for(
        &mut self,
        theirs: &Summary,
        sync: u8,
        readers: &BTreeSet<PublicKey>,
        seat: Option<&BTreeSet<MsgId>>,
        mailbox: MailboxAccess,
        mut pacing: Pacing<'_>,
    ) -> Response {
        let floor = self
            .retention_floor(theirs.retain_since_ms)
            .max(theirs.retain_from_ms);
        // A peer on sync 10 reports its bare positions, so this replica's
        // own bare headers can go to a peer that holds nothing there. A
        // peer on sync 9 reports none and would be sent them again in each
        // round.
        let peer = self.peer_logs(theirs, sync >= BARE_WIRE_VERSION);
        if peer.disputed.is_empty() && !self.holds_more_than(&peer) {
            return Response::default();
        }
        let wanted = |this: &Self, id: &MsgId| {
            let entry = &this.entries[id];
            let envelope = &entry.envelope;
            theirs.window.contains(&envelope.author, envelope.seq)
                && !peer.reports(&envelope.author, envelope.seq)
                // A peer holding the header wants only the body.
                && ((entry.holds_body() && !this.archive_voids(id))
                    || !at(&peer.bare, &envelope.author, envelope.seq))
                // Held past a cutover's boundary, and not passed on.
                && !this.outside_boundary(&envelope.author, envelope.seq)
                && this.retains_at(envelope, floor)
                && (this.is_archived() || !this
                    .forks
                    .get(&envelope.author)
                    .is_some_and(|f| envelope.seq >= f.seq))
        };
        let mut response = Response::default();
        // Adds `id` when it is wanted and allowed; true once a batch is full.
        let take = |this: &mut Self, id: &MsgId| {
            let witness = peer.disputed.values().any(|head| head == id);
            if !witness {
                match &pacing {
                    Pacing::WitnessesOnly => return true,
                    Pacing::InTransit(sent) if sent.contains(id) => return false,
                    _ => {}
                }
            }
            if !wanted(this, id) {
                return false;
            }
            let ordinary = |this: &mut Self| {
                this.entries[id]
                    .envelope
                    .sub
                    .as_ref()
                    .map_or(theirs.main, |sub| theirs.subscribed.contains(sub))
                    && (readers.iter().any(|reader| this.sent_to(reader, id))
                        || seat.is_some_and(|content| this.sent_to_seat(content, id)))
            };
            let proof = match mailbox {
                MailboxAccess::Active => Some(None),
                MailboxAccess::Revoked => is_acl(&this.entries[id].envelope).then_some(None),
                MailboxAccess::Sponsored(proof) => Some((!ordinary(this)).then_some(proof)),
                MailboxAccess::None => ordinary(this).then_some(None),
            };
            if let Some(proof) = proof
                && let Some(signed) = this.archive_transfer(id)
            {
                if witness {
                    response.witnesses.push((signed, proof));
                } else {
                    response.entries.push((signed, proof));
                    if let Pacing::InTransit(sent) = &mut pacing {
                        sent.insert(id.clone());
                    }
                }
            }
            response.len() >= BATCH
        };
        self.offer_lacking(&peer, take);
        response
    }

    /// Passes `take` the held heads of `peer`'s disputed authors, then the
    /// entries it lacks, until `take` reports a full batch. Witnesses of a
    /// fork go first even if the common prefix would fill the batch.
    ///
    /// When the lacking entries fit one batch they follow arrival order.
    /// Otherwise membership and key operations come next, since content
    /// that cites them waits until they arrive, then at most
    /// [`RECENT_SHARE`] of the newest entries, and then the log from its
    /// start, so that a short connection can read the recent conversation
    /// and repeated ones still advance older history (ADR 0084).
    fn offer_lacking(
        &mut self,
        peer: &PeerLogs<'_>,
        mut take: impl FnMut(&mut Self, &MsgId) -> bool,
    ) {
        let heads: Vec<MsgId> = peer
            .disputed
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        for id in &heads {
            if take(self, id) {
                return;
            }
        }
        if let Some(lacking) = self.lacking(peer, BATCH) {
            for index in lacking {
                let id = self.order[index].clone();
                if !heads.contains(&id) && take(self, &id) {
                    return;
                }
            }
            return;
        }
        // An entry held with its body that the peer does not report.
        let offered = |this: &Self, index: usize| {
            let id = &this.order[index];
            let entry = &this.entries[id];
            entry.holds_body()
                && !peer.reports(&entry.envelope.author, entry.envelope.seq)
                && !heads.contains(id)
        };
        let mut early = BTreeSet::new();
        for index in 0..self.order.len() {
            if offered(self, index) && is_acl(&self.entries[&self.order[index]].envelope) {
                early.insert(index);
                let id = self.order[index].clone();
                if take(self, &id) {
                    return;
                }
            }
        }
        let mut recent = 0;
        for index in (0..self.order.len()).rev() {
            if recent == RECENT_SHARE {
                break;
            }
            if early.contains(&index) || !offered(self, index) {
                continue;
            }
            early.insert(index);
            recent += 1;
            let id = self.order[index].clone();
            if take(self, &id) {
                return;
            }
        }
        // Then the log is walked from its start twice: first for entries
        // held with their body, then for headers held alone, which a peer
        // may hold already. A peer that does not count this replica's bare
        // headers as held is not offered them, as in `lacking`. A full
        // batch ends the walk early. The first pass notes where the headers
        // are, so the second visits only those. An entry the peer reports
        // as held is passed over without `take`.
        let mut headers = Vec::new();
        for index in 0..self.order.len() {
            if !self.entries[&self.order[index]].holds_body() {
                headers.push(index);
                continue;
            }
            if early.contains(&index) || !offered(self, index) {
                continue;
            }
            let id = self.order[index].clone();
            if take(self, &id) {
                return;
            }
        }
        for index in headers {
            let id = &self.order[index];
            if heads.contains(id) || (!peer.own_bare && self.is_bare(id)) {
                continue;
            }
            let id = id.clone();
            if take(self, &id) {
                return;
            }
        }
    }
}

/// Whether the reader's held membership permits this envelope.
fn can_send_to(
    state: &crate::acl::Resolution,
    identity: &PublicKey,
    envelope: &Envelope,
    epochs: &BTreeMap<MsgId, BTreeSet<PublicKey>>,
) -> bool {
    let Some(member) = state.members.get(identity) else {
        // A removed member still needs the ACL operation that removed it.
        return is_acl(envelope) && state.cutoffs.contains_key(identity);
    };
    match &envelope.body {
        body if let Some(sealed) = body.sealed()
            && sealed.chain == Chain::Content =>
        {
            member.history == HistoryAccess::Full
                || epochs
                    .get(&sealed.epoch)
                    .is_some_and(|recipients| member.reads_epoch(identity, recipients))
        }
        _ => true,
    }
}

/// Positions of each author as ascending, disjoint ranges.
type Positions<'a> = BTreeMap<&'a PublicKey, Cow<'a, [(u64, u64)]>>;

/// Whether `ranges` hold `author`'s position `seq`.
fn at(ranges: &Positions<'_>, author: &PublicKey, seq: u64) -> bool {
    ranges
        .get(author)
        .is_some_and(|ranges| contains_position(ranges, seq))
}

/// What a peer's summary reports, prepared once per
/// [`Channel::missing_for`].
struct PeerLogs<'a> {
    theirs: &'a Summary,
    /// Authors whose head, or the head of one of whose bare ranges,
    /// `theirs` reports differently from the entry held at that position,
    /// with the held entry.
    disputed: BTreeMap<&'a PublicKey, MsgId>,
    /// The positions `theirs` reports as held, of every author not
    /// disputed.
    reported: Positions<'a>,
    /// The bare positions of every author not disputed.
    bare: Positions<'a>,
    /// Whether this replica's own bare positions count as held.
    own_bare: bool,
}

impl PeerLogs<'_> {
    /// Disjoint held ranges, empty for a disputed author.
    fn reported_by(&self, author: &PublicKey) -> &[(u64, u64)] {
        self.reported
            .get(author)
            .map_or(&[], |ranges| ranges.as_ref())
    }

    /// Whether the peer reports `author`'s position `seq` as held, and
    /// does not dispute the author's log: such an entry is never sent.
    fn reports(&self, author: &PublicKey, seq: u64) -> bool {
        at(&self.reported, author, seq)
    }

    /// The bare positions of `author`.
    fn bare_of(&self, author: &PublicKey) -> &[(u64, u64)] {
        self.bare
            .get(author)
            .map_or(&[][..], |ranges| ranges.as_ref())
    }
}

/// A summary's record of one author's positions.
trait PositionLog {
    fn author(&self) -> &PublicKey;
}

impl PositionLog for AuthorLog {
    fn author(&self) -> &PublicKey {
        &self.author
    }
}

impl PositionLog for BareLog {
    fn author(&self) -> &PublicKey {
        &self.author
    }
}

/// The last of `logs` when it is `author`'s, else `new()` pushed after it.
fn last_log<'a, L: PositionLog>(
    logs: &'a mut Vec<L>,
    author: &PublicKey,
    new: impl FnOnce() -> L,
) -> &'a mut L {
    if logs.last().is_none_or(|log| log.author() != author) {
        logs.push(new());
    }
    logs.last_mut().expect("a log of the author")
}

/// Most forks the first page of a summary advertises.
const MAX_ADVERTISED_FORKS: usize = 64;

/// The positions `ranges` names, as ascending, disjoint ranges: borrowed
/// when they already are. A peer's summary may list ranges in any order,
/// overlapping, or with a start past the end, which names no position.
fn normalized(ranges: &[(u64, u64)]) -> Cow<'_, [(u64, u64)]> {
    if ranges.iter().all(|(start, end)| start <= end)
        && ranges.windows(2).all(|pair| pair[0].1 < pair[1].0)
    {
        return Cow::Borrowed(ranges);
    }
    let mut sorted: Vec<(u64, u64)> = ranges
        .iter()
        .copied()
        .filter(|(start, end)| start <= end)
        .collect();
    sorted.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(sorted.len());
    for (start, end) in sorted {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Cow::Owned(merged)
}

/// Whether ascending, disjoint `ranges` contain `position`.
fn contains_position(ranges: &[(u64, u64)], position: u64) -> bool {
    let index = ranges.partition_point(|&(_, end)| end < position);
    ranges
        .get(index)
        .is_some_and(|&(start, _)| start <= position)
}

/// Adds `position`, past every position of ascending `ranges`, to them.
fn append_position(ranges: &mut Vec<(u64, u64)>, position: u64) {
    match ranges.last_mut() {
        Some((_, end)) if end.checked_add(1) == Some(position) => *end = position,
        _ => ranges.push((position, position)),
    }
}

/// Adds `position` to ascending, disjoint, non-adjacent `ranges`, merging
/// it with its neighbours. False, with `ranges` unchanged, when they already
/// cover it.
fn insert_position(ranges: &mut Vec<(u64, u64)>, position: u64) -> bool {
    let index = ranges.partition_point(|&(_, end)| end < position);
    if ranges
        .get(index)
        .is_some_and(|&(start, _)| start <= position)
    {
        return false;
    }
    let joins_left = index > 0 && ranges[index - 1].1.checked_add(1) == Some(position);
    let joins_right = ranges
        .get(index)
        .is_some_and(|&(start, _)| position.checked_add(1) == Some(start));
    match (joins_left, joins_right) {
        (true, true) => {
            ranges[index - 1].1 = ranges[index].1;
            ranges.remove(index);
        }
        (true, false) => ranges[index - 1].1 = position,
        (false, true) => ranges[index].0 = position,
        (false, false) => ranges.insert(index, (position, position)),
    }
    true
}

/// Most entries one sync response carries for a page of a peer's summary.
pub const MAX_SYNC_RESPONSE: usize = 256;
const BATCH: usize = MAX_SYNC_RESPONSE;

/// Which entries a sync response may carry besides fork witnesses
/// (ADR 0086).
pub enum Pacing<'a> {
    /// Every lacking entry, as in a first answer to a peer.
    Unpaced,
    /// Lacking entries not named in the set; those sent are added to it.
    InTransit(&'a mut BTreeSet<MsgId>),
    /// Fork witnesses only, while earlier responses to the peer still wait.
    WitnessesOnly,
}

/// The envelopes of one sync response, each with the proof a mailbox
/// recipient needs.
#[derive(Default)]
pub struct Response {
    /// Held heads of authors whose head the peer reports differently.
    pub witnesses: Vec<(Signed<Envelope>, Option<KeyFingerprint>)>,
    /// Other entries the peer lacks, in the order of ADR 0084.
    pub entries: Vec<(Signed<Envelope>, Option<KeyFingerprint>)>,
}

impl Response {
    /// Envelopes in the response.
    pub fn len(&self) -> usize {
        self.witnesses.len() + self.entries.len()
    }
}

/// Most entries a response takes from the newest end of the log when more
/// than a response is missing.
const RECENT_SHARE: usize = BATCH / 2;

/// The positions from `start` to `end` that ascending, disjoint `ranges` do
/// not cover, as inclusive ranges in order.
fn gaps(ranges: &[(u64, u64)], start: u64, end: u64) -> Vec<(u64, u64)> {
    let mut gaps = Vec::new();
    let mut next = start;
    for &(first, last) in ranges {
        if next > end {
            return gaps;
        }
        if last < next {
            continue;
        }
        if first > end {
            break;
        }
        if first > next {
            gaps.push((next, first - 1));
        }
        match last.checked_add(1) {
            Some(after) => next = after,
            None => return gaps,
        }
    }
    if next <= end {
        gaps.push((next, end));
    }
    gaps
}

/// Whether ascending `ranges` cover every position from `start` to `end`.
fn covers(ranges: &[(u64, u64)], start: u64, end: u64) -> bool {
    let mut next = start;
    for &(first, last) in ranges {
        if first > next {
            return false;
        }
        if last >= next {
            match last.checked_add(1) {
                Some(after) => next = after,
                None => return true,
            }
        }
        if next > end {
            return true;
        }
    }
    next > end
}

#[cfg(test)]
mod tests {
    use airc_crypto::{Digest, Registry, SecretKey, SeededEntropy, suites::Classic};
    use airc_proto::{Body, ChannelId};

    use super::super::Entry;
    use super::*;

    /// The ID numbered `n`, of the classic suite.
    fn digest(n: u64) -> MsgId {
        MsgId(Digest::new(Classic::ID, n.to_le_bytes().to_vec()))
    }

    /// The classic signing key pair from `seed`.
    fn signer(registry: &Registry, seed: &[u8]) -> (SecretKey, PublicKey) {
        registry
            .get(Classic::ID)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(seed))
            .unwrap()
    }

    /// Signs `envelope` with `secret` and holds it as `id` at its author's
    /// position.
    fn hold(
        replica: &mut Channel,
        registry: &Registry,
        secret: &SecretKey,
        id: MsgId,
        envelope: Envelope,
    ) {
        let signed = envelope.seal(secret, registry).unwrap();
        replica.order.push(id.clone());
        replica.slot_index.insert(
            (envelope.author.clone(), envelope.seq),
            crate::channel::arrival_index(replica.order.len() - 1),
        );
        replica.entries.insert(
            id,
            Entry {
                arrival: replica.order.len() - 1,
                held: crate::channel::Held::Memory(signed),
                envelope: envelope.into(),
                arrived_ms: None,
                shed: None,
            },
        );
    }

    #[test]
    fn sparse_batches_follow_arrival_order_across_checkpoint_restore() {
        let registry = Registry::default();
        let keys = [signer(&registry, b"left"), signer(&registry, b"right")];
        let channel = ChannelId::Group(digest(99).0);
        let mut replica = Channel::group(channel.clone());
        for n in [1_usize, 0, 2, 3, 5, 4, 7, 6] {
            let (secret, author) = &keys[n % 2];
            let seq = (n / 2) as u64;
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                n.checked_sub(2).map(|prev| digest(prev as u64)),
                Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(99));
            hold(&mut replica, &registry, secret, digest(n as u64), envelope);
        }
        let mut restored: Channel =
            airc_proto::decode_strict(&airc_proto::encode(&replica).unwrap()).unwrap();
        let rows = replica.rows(true).unwrap();
        let authors: std::collections::HashMap<_, airc_crypto::PublicKey> = rows
            .iter()
            .filter_map(|(key, value)| {
                let (_, author) = super::super::author_row_of(key)?;
                Some((author, airc_proto::decode_strict(value).unwrap()))
            })
            .collect();
        for (key, value) in rows {
            if super::super::author_row_of(&key).is_some() {
                continue;
            }
            let (id, entry, arrival) = super::super::decode_row(
                &key,
                &value,
                &|author| authors.get(author).cloned(),
                &|_| None,
            )
            .unwrap();
            assert!(
                restored
                    .place_restored(arrival.unwrap(), id, entry)
                    .unwrap()
            );
        }
        restored.check_placed().unwrap();
        restored.finish_restore();

        // Every subset of the two authors' positions, including disjoint gaps.
        for mask in 0..256 {
            let mut theirs = replica.empty_summary();
            let expected: Vec<_> = (0..8).filter(|index| mask & (1 << index) == 0).collect();
            for ((author, seq), id) in replica.slots().iter() {
                let index = replica.order.iter().position(|entry| entry == id).unwrap();
                if mask & (1 << index) == 0 {
                    continue;
                }
                let log = last_log(&mut theirs.have, author, || AuthorLog {
                    author: author.clone(),
                    ranges: Vec::new(),
                    head: id.clone(),
                });
                append_position(&mut log.ranges, *seq);
                log.head = id.clone();
            }
            for state in [&replica, &restored] {
                let peer = state.peer_logs(&theirs, true);
                assert_eq!(state.lacking(&peer, BATCH).unwrap(), expected);
            }
            // An inverted range names no positions, even when it overlaps
            // a gap. No entry may be offered twice.
            for log in &mut theirs.have {
                log.ranges.insert(0, (3, 0));
            }
            let peer = restored.peer_logs(&theirs, true);
            assert_eq!(restored.lacking(&peer, BATCH).unwrap(), expected);
        }
    }

    #[test]
    #[ignore = "release benchmark of a peer repeatedly missing one position"]
    fn profile_sparse_sync() {
        let registry = Registry::default();
        let (secret, author) = signer(&registry, b"sparse sync");
        let channel = ChannelId::Group(digest(0).0);
        let mut replica = Channel::group(channel.clone());
        const COUNT: u64 = 4096;
        for seq in 0..COUNT {
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                seq.checked_sub(1).map(digest),
                Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            hold(&mut replica, &registry, &secret, digest(seq), envelope);
        }
        for gap in [1, COUNT - 2] {
            let mut theirs = replica.summary();
            theirs.have[0].ranges = vec![(0, gap - 1), (gap + 1, COUNT - 1)];
            let expected = replica.signed(&digest(gap)).unwrap();
            let readers = BTreeSet::new();
            for _ in 0..3 {
                let start = std::time::Instant::now();
                for _ in 0..1000 {
                    let batch = replica.missing_for(
                        &theirs,
                        BARE_WIRE_VERSION,
                        &readers,
                        None,
                        MailboxAccess::Active,
                        Pacing::Unpaced,
                    );
                    assert_eq!(batch.len(), 1);
                    assert_eq!(batch.entries[0].0.payload(), expected.payload());
                }
                eprintln!("gap {gap}, time per sync {:?}", start.elapsed() / 1000);
            }
        }
    }

    #[test]
    fn an_inserted_position_merges_with_its_neighbours() {
        let mut ranges = vec![(2, 3), (6, 6), (9, 9)];
        for (position, inserted, after) in [
            (0, true, vec![(0, 0), (2, 3), (6, 6), (9, 9)]),
            (1, true, vec![(0, 3), (6, 6), (9, 9)]),
            (3, false, vec![(0, 3), (6, 6), (9, 9)]),
            (5, true, vec![(0, 3), (5, 6), (9, 9)]),
            (4, true, vec![(0, 6), (9, 9)]),
            (8, true, vec![(0, 6), (8, 9)]),
            (11, true, vec![(0, 6), (8, 9), (11, 11)]),
            (
                u64::MAX,
                true,
                vec![(0, 6), (8, 9), (11, 11), (u64::MAX, u64::MAX)],
            ),
        ] {
            assert_eq!(insert_position(&mut ranges, position), inserted);
            assert_eq!(ranges, after, "after {position}");
        }
    }

    #[test]
    fn gaps_are_the_uncovered_positions_in_order() {
        assert_eq!(gaps(&[], 3, 7), vec![(3, 7)]);
        assert_eq!(gaps(&[(0, 4), (6, 9)], 2, 8), vec![(5, 5)]);
        assert_eq!(gaps(&[(4, 5)], 0, 9), vec![(0, 3), (6, 9)]);
        assert_eq!(gaps(&[(0, 9)], 2, 8), vec![]);
        assert_eq!(gaps(&[(10, 12)], 0, 5), vec![(0, 5)]);
        assert_eq!(gaps(&[(0, u64::MAX)], 7, u64::MAX), vec![]);
        assert_eq!(gaps(&[(0, 1)], 3, u64::MAX), vec![(3, u64::MAX)]);
    }

    #[test]
    fn a_stored_entry_updates_the_summary_as_a_rebuild_would() {
        let registry = Registry::default();
        let keys = [signer(&registry, b"one"), signer(&registry, b"two")];
        let channel = ChannelId::Group(digest(0).0);
        let mut replica = Channel::group(channel.clone());
        // In order, after a gap, a new author first and second, into a gap,
        // after the head, closing a gap, below every held position.
        let steps = [
            (1, 0),
            (1, 1),
            (1, 4),
            (0, 2),
            (0, 3),
            (1, 2),
            (1, 5),
            (1, 3),
            (0, 0),
        ];
        for (step, &(who, seq)) in steps.iter().enumerate() {
            let (secret, author) = &keys[who];
            let id = digest(100 + step as u64);
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                seq.checked_sub(1).map(digest),
                Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            hold(&mut replica, &registry, secret, id.clone(), envelope);
            replica.summary_stored(author, seq, &id);
            let kept = replica.summary();
            replica.summary_changed();
            // The comparison leaves a rebuilt summary for the next step.
            assert_eq!(kept, replica.summary(), "after step {step}");
        }
    }

    #[test]
    fn normalized_ranges_contain_the_positions_the_reported_ones_do() {
        let cases: [&[(u64, u64)]; 7] = [
            &[],
            &[(0, 4), (6, 9)],
            &[(6, 9), (0, 4)],
            &[(0, 5), (3, 9), (2, 2)],
            &[(5, 3), (7, 7)],
            &[(8, 9), (4, 8), (0, 0), (0, 1)],
            &[(u64::MAX, u64::MAX), (0, u64::MAX - 1)],
        ];
        for ranges in cases {
            let normal = normalized(ranges);
            assert!(normal.windows(2).all(|pair| pair[0].1 < pair[1].0));
            for position in (0..12).chain([u64::MAX - 1, u64::MAX]) {
                let reported = ranges
                    .iter()
                    .any(|&(start, end)| start <= position && position <= end);
                assert_eq!(
                    contains_position(&normal, position),
                    reported,
                    "{position} in {ranges:?}"
                );
            }
        }
        assert!(matches!(normalized(&[(0, 4), (6, 9)]), Cow::Borrowed(_)));
    }

    proptest::proptest! {
        #[test]
        fn normalized_ranges_hold_any_reported_position(
            ranges in proptest::collection::vec((0u64..40, 0u64..40), 0..12),
            position in 0u64..42,
        ) {
            let reported = ranges
                .iter()
                .any(|&(start, end)| start <= position && position <= end);
            proptest::prop_assert_eq!(contains_position(&normalized(&ranges), position), reported);
        }
    }

    #[test]
    fn covered_positions_need_every_gap_filled() {
        assert!(covers(&[(0, 4), (5, 9)], 2, 8));
        assert!(!covers(&[(0, 4), (6, 9)], 2, 8));
        assert!(!covers(&[], 0, 0));
        assert!(covers(&[(0, u64::MAX)], 7, u64::MAX));
        // Out of order, a range is not seen: the answer errs towards sending.
        assert!(!covers(&[(5, 9), (0, 4)], 0, 9));
    }

    #[test]
    fn sparse_sync_windows_cover_gaps_and_keep_the_correct_heads() {
        let registry = Registry::default();
        let (secret, author) = signer(&registry, b"summary");
        let channel = ChannelId::Group(digest(0).0);
        let mut replica = Channel::group(channel.clone());
        for seq in (0..1_500).step_by(2) {
            let id = digest(seq);
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                seq.checked_sub(1).map(digest),
                Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            hold(&mut replica, &registry, &secret, id, envelope);
        }
        let pages = replica.summary_windows(128);
        assert!(pages.len() > 4);
        assert!(pages.first().unwrap().window.after.is_none());
        assert!(pages.last().unwrap().window.through.is_none());
        for seq in 0..=1_500 {
            let page: Vec<_> = pages
                .iter()
                .filter(|p| p.window.contains(&author, seq))
                .collect();
            assert_eq!(page.len(), 1);
            let held = page[0]
                .have
                .iter()
                .flat_map(|log| &log.ranges)
                .any(|(first, last)| (*first..=*last).contains(&seq));
            assert_eq!(held, seq < 1_500 && seq % 2 == 0);
        }
        for page in pages {
            assert!(page.have[0].ranges.len() <= 128);
            assert_eq!(
                page.have[0].head,
                digest(page.have[0].ranges.last().unwrap().1)
            );
            assert!(airc_proto::encode(&page).unwrap().len() < 128 * 1024);
        }
    }

    #[test]
    fn sync_windows_page_bare_positions_with_the_held_ones() {
        use airc_proto::{Detachable, Sealed};

        let registry = Registry::default();
        let keys = [signer(&registry, b"first"), signer(&registry, b"other")];
        let channel = ChannelId::Group(digest(u64::MAX).0);
        let mut replica = Channel::group(channel.clone());
        // Positions alternate between runs held with a body and runs of
        // headers alone.
        let bare = |seq: u64| seq % 5 >= 3;
        for (who, (secret, author)) in keys.iter().enumerate() {
            for seq in 0..600 {
                let id = digest(who as u64 * 1_000 + seq);
                let body = if bare(seq) {
                    Body::Detachable(Detachable {
                        sealed: Sealed {
                            chain: Chain::Content,
                            epoch: digest(u64::MAX),
                            ciphertext: Vec::new(),
                        },
                        commitment: Digest::new(Classic::ID, vec![0; 32]),
                        retracts: None,
                    })
                } else {
                    Body::KeyRequest { delivery: None }
                };
                let prev = seq
                    .checked_sub(1)
                    .map(|seq| digest(who as u64 * 1_000 + seq));
                let mut envelope = Envelope::new(channel.clone(), author.clone(), seq, prev, body);
                envelope.auth.push(digest(u64::MAX));
                if bare(seq) {
                    envelope.version = airc_proto::DETACHABLE_ENVELOPE_VERSION;
                }
                hold(&mut replica, &registry, secret, id, envelope);
            }
        }
        let pages = replica.summary_windows(100);
        assert!(pages.len() > 4);
        for page in &pages {
            let ranges: usize = page.have.iter().map(|log| log.ranges.len()).sum::<usize>()
                + page.bare.iter().map(|log| log.ranges.len()).sum::<usize>();
            assert!(ranges <= 100);
            for log in &page.have {
                let end = log.ranges.last().unwrap().1;
                assert_eq!(log.head, replica.slots()[&(log.author.clone(), end)]);
            }
        }
        for (_, author) in &keys {
            for seq in 0..=600 {
                let page: Vec<_> = pages
                    .iter()
                    .filter(|p| p.window.contains(author, seq))
                    .collect();
                assert_eq!(page.len(), 1);
                let held = page[0]
                    .have
                    .iter()
                    .any(|log| log.author == *author && contains_position(&log.ranges, seq));
                let headers = page[0]
                    .bare
                    .iter()
                    .any(|log| log.author == *author && contains_position(&log.ranges, seq));
                assert_eq!(
                    (held, headers),
                    (seq < 600 && !bare(seq), seq < 600 && bare(seq))
                );
            }
        }
    }
}
