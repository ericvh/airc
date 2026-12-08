//! Pass the evidence of certified cutovers between endpoints that share the
//! source channel.
//!
//! An endpoint offers the cutovers it holds for a source each time it syncs
//! that source with a peer. A peer that lacks one reads its evidence page
//! by page and applies it once the whole evidence verifies against its own
//! pinned policy and replica. The evidence authenticates itself, so a page
//! from any member is as good as one from another.

use std::collections::BTreeMap;

use airc_net::{Datagram, PeerId};
use airc_proto::migration::{MigrationBootstrap, MigrationExchange, MigrationId};
use airc_proto::{ChannelId, decode_strict, encode, limits};

use super::Node;
use super::succession::CutoverEvidence;
use super::sync::live_signers;

/// A pull with no new page for this long is dropped.
const PULL_TIMEOUT_MS: u64 = 60_000;
/// Evidence transfers in flight at once, across every peer.
const MAX_PULLS: usize = 2;
/// Pages one peer is answered in each window.
const PAGES_PER_WINDOW: u8 = 8;
const WINDOW_MS: u64 = 1_000;

struct Pull {
    source: ChannelId,
    total: Option<u32>,
    bytes: Vec<u8>,
    last_progress_ms: u64,
}

#[derive(Default)]
pub(super) struct EvidencePulls {
    pulls: BTreeMap<(PeerId, MigrationId), Pull>,
    /// Pages sent to each peer in its current window, and the window start.
    answered: BTreeMap<PeerId, (u64, u8)>,
}

impl EvidencePulls {
    pub(super) fn expire(&mut self, now_ms: u64) {
        self.pulls
            .retain(|_, pull| now_ms.saturating_sub(pull.last_progress_ms) < PULL_TIMEOUT_MS);
        self.answered
            .retain(|_, (start, _)| now_ms.saturating_sub(*start) < WINDOW_MS);
    }

    fn pulling(&self, cutover: &MigrationId) -> bool {
        self.pulls.keys().any(|(_, held)| held == cutover)
    }

    /// Counts one page to `peer`; false once its window is used up.
    fn may_answer(&mut self, peer: &PeerId, now_ms: u64) -> bool {
        let (start, sent) = self.answered.entry(peer.clone()).or_insert((now_ms, 0));
        if now_ms.saturating_sub(*start) >= WINDOW_MS {
            *start = now_ms;
            *sent = 0;
        }
        if *sent >= PAGES_PER_WINDOW {
            return false;
        }
        *sent += 1;
        true
    }
}

impl Node {
    /// Offers the cutovers held for `source` to a peer that shares it.
    pub(super) fn offer_cutovers(&mut self, to: &PeerId, source: &ChannelId) {
        let mut cutovers = self.cutovers.ids(source);
        if cutovers.is_empty() {
            return;
        }
        cutovers.truncate(limits::MAX_OFFERED_CUTOVERS);
        self.emit_migration(
            to,
            &MigrationExchange::Offer {
                source: source.clone(),
                cutovers,
            },
        );
    }

    /// Handles a migration exchange frame from an endpoint bound to an
    /// identity that shares the frame's source channel.
    pub(super) fn on_migration_exchange(
        &mut self,
        from: &PeerId,
        frame: MigrationExchange,
        now_ms: u64,
    ) {
        if self.mailbox || !self.shares_source(from, frame.source(), now_ms) {
            return;
        }
        match frame {
            MigrationExchange::Offer { source, cutovers } => {
                for cutover in cutovers {
                    if self.cutovers.knows(&source, &cutover)
                        || self.cutover_pulls.pulling(&cutover)
                        || self.cutover_pulls.pulls.len() >= MAX_PULLS
                    {
                        continue;
                    }
                    self.cutover_pulls.pulls.insert(
                        (from.clone(), cutover.clone()),
                        Pull {
                            source: source.clone(),
                            total: None,
                            bytes: Vec::new(),
                            last_progress_ms: now_ms,
                        },
                    );
                    self.emit_migration(
                        from,
                        &MigrationExchange::Read {
                            source: source.clone(),
                            cutover,
                            offset: 0,
                        },
                    );
                }
            }
            MigrationExchange::Read {
                source,
                cutover,
                offset,
            } => {
                if !self.cutover_pulls.may_answer(from, now_ms) {
                    return;
                }
                let page = self
                    .cutovers
                    .evidence(&source, &cutover)
                    .and_then(|evidence| encode(evidence).ok())
                    .and_then(|bytes| page(&bytes, offset))
                    .unwrap_or((0, Vec::new()));
                self.emit_migration(
                    from,
                    &MigrationExchange::Page {
                        source,
                        cutover,
                        offset,
                        total: page.0,
                        bytes: page.1,
                    },
                );
            }
            MigrationExchange::Page {
                source,
                cutover,
                offset,
                total,
                bytes,
            } => self.on_cutover_page(from, source, cutover, offset, total, bytes, now_ms),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_cutover_page(
        &mut self,
        from: &PeerId,
        source: ChannelId,
        cutover: MigrationId,
        offset: u32,
        total: u32,
        bytes: Vec<u8>,
        now_ms: u64,
    ) {
        let key = (from.clone(), cutover.clone());
        let Some(pull) = self.cutover_pulls.pulls.get_mut(&key) else {
            return;
        };
        if pull.source != source
            || bytes.is_empty()
            || offset as usize != pull.bytes.len()
            || pull.total.is_some_and(|known| known != total)
        {
            self.cutover_pulls.pulls.remove(&key);
            return;
        }
        pull.total = Some(total);
        pull.bytes.extend(bytes);
        pull.last_progress_ms = now_ms;
        if pull.bytes.len() < total as usize {
            let offset = u32::try_from(pull.bytes.len()).expect("bounded by the total");
            self.emit_migration(
                from,
                &MigrationExchange::Read {
                    source,
                    cutover,
                    offset,
                },
            );
            return;
        }
        let Some(pull) = self.cutover_pulls.pulls.remove(&key) else {
            return;
        };
        // Evidence that does not verify is dropped; another peer can offer it.
        let _ = self.learn_cutover(&source, &cutover, &pull.bytes);
    }

    /// Verifies received evidence and applies it, journaling as it does.
    fn learn_cutover(
        &mut self,
        source: &ChannelId,
        cutover: &MigrationId,
        bytes: &[u8],
    ) -> crate::Result<()> {
        let evidence: CutoverEvidence = decode_strict(bytes)?;
        let (certificate, history, roster) = evidence.decode(&self.registry)?;
        let proposal = certificate.proposal();
        if proposal.source != *source || proposal.id(&self.registry)? != *cutover {
            return Err(airc_proto::Error::Invalid("evidence of another cutover").into());
        }
        let bootstrap = evidence
            .bootstrap
            .as_deref()
            .map(MigrationBootstrap::from_bytes)
            .transpose()?;
        let records = self.apply_migration(&certificate, &history, &roster, bootstrap.as_ref())?;
        for record in records {
            self.restore(record.clone())?;
            self.stored.push(record);
        }
        Ok(())
    }

    /// Whether the endpoint holds a live binding of an identity that
    /// shares `source` with this node.
    fn shares_source(&mut self, from: &PeerId, source: &ChannelId, now_ms: u64) -> bool {
        let identities: Vec<_> = self
            .peers
            .get(from)
            .into_iter()
            .flat_map(|bindings| live_signers(bindings, now_ms))
            .cloned()
            .collect();
        !identities.is_empty()
            && self
                .channels
                .get_mut(source)
                .is_some_and(|replica| replica.shared_with(&identities))
    }

    fn emit_migration(&mut self, to: &PeerId, frame: &MigrationExchange) {
        if let Ok(bytes) = frame.to_bytes() {
            self.outbox.push(Datagram {
                from: self.peer.clone(),
                to: to.clone(),
                bytes,
            });
        }
    }
}

/// The page of `bytes` that starts at `offset`, with the total length.
fn page(bytes: &[u8], offset: u32) -> Option<(u32, Vec<u8>)> {
    let total = u32::try_from(bytes.len()).ok()?;
    let start = offset as usize;
    if start >= bytes.len() {
        return None;
    }
    let end = (start + limits::MIGRATION_PAGE_BYTES).min(bytes.len());
    Some((total, bytes[start..end].to_vec()))
}
