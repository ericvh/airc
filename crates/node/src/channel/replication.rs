//! Replication summaries, missing entries, and delivery eligibility.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::PublicKey;
use airc_proto::{
    AuthorLog, Body, Chain, Envelope, HistoryAccess, LogWindow, MsgId, Signed, Summary,
    TransportKind,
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
            Body::Sealed(sealed) if sealed.chain == Chain::Content => {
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
        self.held().clone()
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
        self.held().have.iter().any(|log| {
            let Some((first, last)) = theirs.window.positions(&log.author) else {
                return false;
            };
            let reported = theirs
                .have
                .iter()
                .find(|held| held.author == log.author)
                .map_or(&[][..], |held| held.ranges.as_slice());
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

    fn held_logs(&self) -> Summary {
        let mut have: Vec<AuthorLog> = Vec::new();
        for ((author, seq), id) in &self.slots {
            if self.entries[id].signed.is_none()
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
            retain_since_ms: self.retention.since_ms,
            retain_from_ms: self.retention.epoch_ms,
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

    /// Held entries that `theirs` lacks and that one of `readers` may be
    /// given, in arrival order.
    ///
    /// Where the peer's head for an author differs from the entry held at
    /// that position, the author's whole held log is included, so that the
    /// peer finds the lowest position at which the logs diverge.
    pub fn missing_for(
        &mut self,
        theirs: &Summary,
        readers: &BTreeSet<PublicKey>,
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
        let holds = |author: &PublicKey, seq: u64| {
            !disputed.contains_key(author)
                && have.get(author).is_some_and(|log| {
                    log.ranges
                        .iter()
                        .any(|(start, end)| *start <= seq && seq <= *end)
                })
        };
        let wanted = |this: &Self, id: &MsgId| {
            let envelope = &this.entries[id].envelope;
            theirs.window.contains(&envelope.author, envelope.seq)
                && !holds(&envelope.author, envelope.seq)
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
        // The heads, then the log in order, until a batch is full. The log
        // is walked by position, so a full batch ends the walk early.
        let mut missing = Vec::new();
        for position in 0..heads.len() + self.order.len() {
            let id = match position.checked_sub(heads.len()) {
                None => heads[position].clone(),
                Some(index) if heads.contains(&self.order[index]) => continue,
                Some(index) => self.order[index].clone(),
            };
            if !wanted(self, &id) {
                continue;
            }
            let allowed = mailbox != MailboxAccess::None
                || readers.iter().any(|reader| self.sent_to(reader, &id));
            if allowed && let Some(signed) = &self.entries[&id].signed {
                missing.push(signed.clone());
                if missing.len() >= 256 {
                    break;
                }
            }
        }
        missing
    }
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
                Body::KeyRequest { delivery: None },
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
