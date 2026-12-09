//! Replication summaries, missing entries, and delivery eligibility.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{
    AuthorLog, Chain, Envelope, HistoryAccess, LogWindow, MsgId, Signed, Summary, TransportKind,
};

use super::{Channel, is_acl};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MailboxAccess {
    None,
    Active,
    Revoked,
}

impl Channel {
    /// Whether this transport endpoint is authorized to store the channel.
    pub fn allows_mailbox(&mut self, transport: TransportKind, endpoint: &[u8]) -> bool {
        self.mailbox_access(transport, endpoint) == MailboxAccess::Active
    }

    /// Former mailbox endpoints can still obtain the ACL, including revocations.
    pub fn mailbox_access(&mut self, transport: TransportKind, endpoint: &[u8]) -> MailboxAccess {
        let state = self.acl.current();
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
                identities
                    .into_iter()
                    .any(|identity| current.members.contains_key(identity))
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
        let Some(member) = current.members.get(identity) else {
            // A removed identity still receives ACL operations, so that it
            // learns of its removal.
            return is_acl(&entry.envelope) && current.cutoffs.contains_key(identity);
        };
        match &entry.envelope.body {
            body if let Some(sealed) = body.sealed()
                && sealed.chain == Chain::Content =>
            {
                member.history == HistoryAccess::Full
                    || self
                        .epochs
                        .get(&sealed.epoch)
                        .is_some_and(|recipients| member.reads_epoch(identity, recipients))
            }
            _ => true,
        }
    }

    /// Log positions held, excluding positions at or after a fork.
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

    /// Whether this replica holds, inside the page `theirs` covers, a
    /// position that `theirs` does not report: the only case in which
    /// [`Channel::missing_for`] can find anything without a disputed head.
    /// Exact for well-formed summaries; ranges out of order only make it
    /// answer true.
    fn holds_more_than(&self, theirs: &Summary) -> bool {
        // The first log `theirs` reports for each author.
        let mut logs: BTreeMap<&PublicKey, &[(u64, u64)]> = BTreeMap::new();
        for log in &theirs.have {
            logs.entry(&log.author).or_insert(&log.ranges);
        }
        self.held().have.iter().any(|log| {
            let Some((first, last)) = theirs.window.positions(&log.author) else {
                return false;
            };
            let reported = logs.get(&log.author).copied().unwrap_or_default();
            log.ranges.iter().any(|&(start, end)| {
                let (start, end) = (start.max(first), end.min(last));
                start <= end && !covers(reported, start, end)
            })
        })
    }

    /// Forgets the cached summary after a change of what it describes.
    pub(super) fn summary_changed(&mut self) {
        self.summary.take();
    }

    /// Updates the cached summary in place for an entry newly stored at
    /// `author`'s `seq`, or forgets it when the author has a fork.
    pub(super) fn summary_stored(&mut self, author: &PublicKey, seq: u64, id: &MsgId) {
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

    /// The IDs held at the positions inside `theirs`'s page that it does
    /// not report, or at every position of a `disputed` author, or `None`
    /// when there are more than `limit` or a reported log is not ascending.
    fn lacking(
        &self,
        theirs: &Summary,
        have: &BTreeMap<&PublicKey, &AuthorLog>,
        disputed: &BTreeMap<&PublicKey, MsgId>,
        limit: usize,
    ) -> Option<BTreeSet<MsgId>> {
        let mut ids = BTreeSet::new();
        for log in &self.held().have {
            let Some((first, last)) = theirs.window.positions(&log.author) else {
                continue;
            };
            let reported = match have.get(&log.author) {
                Some(theirs) if !disputed.contains_key(&log.author) => theirs.ranges.as_slice(),
                _ => &[],
            };
            if !reported.is_sorted_by(|(_, end), (start, _)| end < start) {
                return None;
            }
            for &(start, end) in &log.ranges {
                let (start, end) = (start.max(first), end.min(last));
                for (from, to) in gaps(reported, start, end) {
                    let positions = (log.author.clone(), from)..=(log.author.clone(), to);
                    for id in self.slots.range(positions).map(|(_, id)| id) {
                        ids.insert(id.clone());
                        if ids.len() > limit {
                            return None;
                        }
                    }
                }
            }
        }
        Some(ids)
    }

    fn held_logs(&self) -> Summary {
        let mut have: Vec<AuthorLog> = Vec::new();
        for ((author, seq), id) in &self.slots {
            let entry = &self.entries[id];
            // A header held without its body is reported once its body is
            // not wanted: while a retraction that holds removed it.
            if entry.signed.is_none()
                || (!entry.envelope.has_body() && !self.withheld.contains_key(id))
                || self.forks.get(author).is_some_and(|f| *seq >= f.seq)
            {
                continue;
            }
            match have.last_mut() {
                Some(log) if log.author == *author => {
                    match log.ranges.last_mut() {
                        Some((_, end)) if *end + 1 == *seq => *end = *seq,
                        _ => log.ranges.push((*seq, *seq)),
                    }
                    log.head = id.clone();
                }
                _ => have.push(AuthorLog {
                    author: author.clone(),
                    ranges: vec![(*seq, *seq)],
                    head: id.clone(),
                }),
            }
        }
        Summary {
            channel: self.id.clone(),
            have,
            forks: self
                .forks
                .iter()
                .map(|(author, fork)| (author.clone(), fork.seq))
                .collect(),
            // Retention changes apart from the log: summary() adds it.
            retain_since_ms: None,
            retain_from_ms: None,
            subscribed: BTreeSet::new(),
            window: LogWindow::default(),
            main: true,
        }
    }

    /// Partitions the known log into bounded sets of truthful held ranges.
    pub fn summary_windows(&self, page_ranges: usize) -> Vec<Summary> {
        let mut whole = self.summary();
        let advertised_forks = std::mem::take(&mut whole.forks)
            .into_iter()
            .take(64)
            .collect();
        let mut windows = Vec::new();
        let mut have = Vec::new();
        let mut start = None;
        let mut last = None;
        let mut room = page_ranges;
        for author in whole.have {
            let mut ranges = author.ranges.as_slice();
            while !ranges.is_empty() {
                if room == 0 {
                    windows.push(Summary {
                        window: LogWindow {
                            after: start,
                            through: last.clone(),
                        },
                        have: std::mem::take(&mut have),
                        ..self.empty_summary()
                    });
                    start = last;
                    room = page_ranges;
                }
                let split = room.min(ranges.len());
                let (page, remaining) = ranges.split_at(split);
                let end = page.last().expect("nonempty page").1;
                let head = self.slots[&(author.author.clone(), end)].clone();
                have.push(AuthorLog {
                    author: author.author.clone(),
                    ranges: page.to_vec(),
                    head,
                });
                last = Some((author.author.clone(), end));
                room -= split;
                ranges = remaining;
            }
        }
        windows.push(Summary {
            window: LogWindow {
                after: start,
                through: None,
            },
            have,
            ..self.empty_summary()
        });
        for page in &mut windows {
            page.retain_since_ms = self.retention.since_ms;
            page.retain_from_ms = self.retention.epoch_ms;
        }
        windows[0].forks = advertised_forks;
        windows
    }

    /// Summary of a peer that holds nothing.
    pub fn empty_summary(&self) -> Summary {
        Summary {
            channel: self.id.clone(),
            have: Vec::new(),
            forks: BTreeMap::new(),
            retain_since_ms: None,
            retain_from_ms: None,
            subscribed: BTreeSet::new(),
            window: LogWindow::default(),
            main: true,
        }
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
    /// given, in arrival order.
    ///
    /// Where the peer's head for an author differs from the entry held at
    /// that position, the author's whole held log is included, so that the
    /// peer finds the lowest position at which the logs diverge.
    pub fn missing_for(
        &mut self,
        theirs: &Summary,
        readers: &BTreeSet<PublicKey>,
        seat: Option<&BTreeSet<MsgId>>,
        mailbox: MailboxAccess,
    ) -> Vec<Signed<Envelope>> {
        let floor = self
            .retention_floor(theirs.retain_since_ms)
            .max(theirs.retain_from_ms);
        let have: BTreeMap<&PublicKey, &AuthorLog> =
            theirs.have.iter().map(|log| (&log.author, log)).collect();
        // Offer witnesses first even if the common prefix would fill the batch.
        let disputed: BTreeMap<&PublicKey, MsgId> = have
            .iter()
            .filter_map(|(&author, log)| {
                let (_, end) = log.ranges.last()?;
                let held = self.slots.get(&(author.clone(), *end))?;
                (*held != log.head).then(|| (author, held.clone()))
            })
            .collect();
        if disputed.is_empty() && !self.holds_more_than(theirs) {
            return Vec::new();
        }
        let heads: Vec<MsgId> = disputed
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let reported: BTreeMap<&PublicKey, Cow<'_, [(u64, u64)]>> = have
            .iter()
            .filter(|(author, _)| !disputed.contains_key(*author))
            .map(|(&author, log)| (author, normalized(&log.ranges)))
            .collect();
        let holds = |author: &PublicKey, seq: u64| {
            reported
                .get(author)
                .is_some_and(|ranges| contains_position(ranges, seq))
        };
        let wanted = |this: &Self, id: &MsgId| {
            let envelope = &this.entries[id].envelope;
            theirs.window.contains(&envelope.author, envelope.seq)
                && !holds(&envelope.author, envelope.seq)
                // Held past a cutover's boundary, and not passed on.
                && !this.outside_boundary(&envelope.author, envelope.seq)
                && this.retains_at(envelope, floor)
                && match mailbox {
                    MailboxAccess::Active => true,
                    MailboxAccess::Revoked => is_acl(envelope),
                    MailboxAccess::None => envelope
                        .sub
                        .as_ref()
                        .map_or(theirs.main, |sub| theirs.subscribed.contains(sub)),
                }
                && !this
                    .forks
                    .get(&envelope.author)
                    .is_some_and(|f| envelope.seq >= f.seq)
        };
        // The heads, then the log in arrival order, until a batch is full.
        // When the lacking positions fit in a batch, as they do between
        // peers that keep up, they are found from the end of the log;
        // otherwise the log is walked from its start, and a full batch ends
        // the walk early.
        let recent = self
            .lacking(theirs, &have, &disputed, BATCH)
            .map(|lacking| {
                let mut found: Vec<MsgId> = Vec::with_capacity(lacking.len());
                for id in self.order.iter().rev() {
                    if found.len() == lacking.len() {
                        break;
                    }
                    if lacking.contains(id) {
                        found.push(id.clone());
                    }
                }
                found.reverse();
                found
            });
        let log_len = recent.as_ref().map_or(self.order.len(), Vec::len);
        let mut missing = Vec::new();
        for position in 0..heads.len() + log_len {
            let id = match position.checked_sub(heads.len()) {
                None => heads[position].clone(),
                Some(index) => {
                    let id = recent
                        .as_ref()
                        .map_or(&self.order[index], |ids| &ids[index]);
                    if heads.contains(id) {
                        continue;
                    }
                    id.clone()
                }
            };
            if !wanted(self, &id) {
                continue;
            }
            let allowed = mailbox != MailboxAccess::None
                || readers.iter().any(|reader| self.sent_to(reader, &id))
                || seat.is_some_and(|content| self.sent_to_seat(content, &id));
            if allowed && let Some(signed) = &self.entries[&id].signed {
                missing.push(signed.clone());
                if missing.len() >= BATCH {
                    break;
                }
            }
        }
        missing
    }
}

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

/// Most entries [`Channel::missing_for`] returns at once.
const BATCH: usize = 256;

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
    use super::super::Entry;
    use super::*;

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
        use airc_crypto::{Digest, Registry, SeededEntropy, suites::Classic};
        use airc_proto::ChannelId;

        let registry = Registry::default();
        let suite = registry.get(Classic::ID).unwrap();
        let keys: Vec<_> = [b"one", b"two"]
            .iter()
            .map(|seed| suite.sig_keygen(&mut SeededEntropy::new(*seed)).unwrap())
            .collect();
        let digest = |n: u64| MsgId(Digest::new(Classic::ID, n.to_le_bytes().to_vec()));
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
                airc_proto::Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            let signed = envelope.seal(secret, &registry).unwrap();
            replica.slots.insert((author.clone(), seq), id.clone());
            replica.entries.insert(
                id.clone(),
                Entry {
                    signed: Some(signed),
                    envelope,
                    arrived_ms: None,
                },
            );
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
    use airc_crypto::{Digest, Registry, SeededEntropy, suites::Classic};
    use airc_proto::ChannelId;

    #[test]
    fn sparse_sync_windows_cover_gaps_and_keep_the_correct_heads() {
        let registry = Registry::default();
        let (secret, author) = registry
            .get(Classic::ID)
            .unwrap()
            .sig_keygen(&mut SeededEntropy::new(b"summary"))
            .unwrap();
        let digest = |n: u64| MsgId(Digest::new(Classic::ID, n.to_le_bytes().to_vec()));
        let channel = ChannelId::Group(digest(0).0);
        let mut replica = Channel::group(channel.clone());
        for seq in (0..1_500).step_by(2) {
            let id = digest(seq);
            let mut envelope = Envelope::new(
                channel.clone(),
                author.clone(),
                seq,
                seq.checked_sub(1).map(digest),
                airc_proto::Body::KeyRequest { delivery: None },
            );
            envelope.auth.push(digest(0));
            let signed = envelope.seal(&secret, &registry).unwrap();
            replica.slots.insert((author.clone(), seq), id.clone());
            replica.entries.insert(
                id,
                Entry {
                    signed: Some(signed),
                    envelope,
                    arrived_ms: None,
                },
            );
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
}
