//! Pass the evidence of certified cutovers between endpoints that share the
//! source channel.
//!
//! An endpoint offers the cutovers it holds for a source each time it syncs
//! that source with a peer. A peer that lacks one reads its evidence page
//! by page and applies it once the whole evidence verifies against its own
//! pinned policy and replica. The evidence authenticates itself, so a page
//! from any member is as good as one from another.
//!
//! Evidence whose successor suite this build lacks is authenticated as far
//! as the source allows and recorded as an unsupported successor instead of
//! applied. Further offers of that cutover are counted and not pulled again.

use std::collections::{BTreeMap, BTreeSet};

use airc_crypto::KeyFingerprint;
use airc_net::PeerId;
use airc_proto::migration::{
    MigrationBootstrap, MigrationCertificate, MigrationExchange, MigrationHistory, MigrationId,
};
use airc_proto::{ChannelId, decode_strict, encode, limits};

use super::Node;
use super::exchange::{PULL_TIMEOUT_MS, RateWindow};
use super::succession::CutoverEvidence;
use super::sync::peer_signers;

/// Evidence transfers in flight at once, across every peer.
const MAX_PULLS: usize = 2;
/// Pages one peer is answered in each window.
const PAGES_PER_WINDOW: u8 = 8;

struct Pull {
    source: ChannelId,
    total: Option<u32>,
    bytes: Vec<u8>,
    last_progress_ms: u64,
}

#[derive(Default)]
pub(super) struct EvidencePulls {
    pulls: BTreeMap<(PeerId, MigrationId), Pull>,
    /// Pages sent to each peer in its current window.
    answered: BTreeMap<PeerId, RateWindow>,
}

impl EvidencePulls {
    pub(super) fn discard_source(&mut self, source: &ChannelId) {
        self.pulls.retain(|_, pull| &pull.source != source);
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        self.pulls
            .retain(|_, pull| now_ms.saturating_sub(pull.last_progress_ms) < PULL_TIMEOUT_MS);
        self.answered.retain(|_, window| !window.ended(now_ms));
    }

    fn pulling(&self, cutover: &MigrationId) -> bool {
        self.pulls.keys().any(|(_, held)| held == cutover)
    }

    /// Counts one page to `peer`; false once its window is used up.
    fn may_answer(&mut self, peer: &PeerId, now_ms: u64) -> bool {
        self.answered
            .entry(peer.clone())
            .or_default()
            .allow(now_ms, PAGES_PER_WINDOW)
    }
}

impl Node {
    /// Offers the cutovers held for `source` to a peer that shares it.
    pub(super) fn offer_cutovers(
        &mut self,
        to: &PeerId,
        source: &ChannelId,
        required_proof: Option<KeyFingerprint>,
    ) {
        let mut cutovers = self.cutovers.ids(source);
        if cutovers.is_empty() {
            return;
        }
        cutovers.truncate(limits::MAX_OFFERED_CUTOVERS);
        let offer = MigrationExchange::Offer {
            source: source.clone(),
            cutovers,
        };
        if let Ok(bytes) = offer.to_bytes() {
            self.send_bytes_with_proof(to, bytes, required_proof);
        }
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
                if self.require_not_deleted(&source).is_err() {
                    return;
                }
                for cutover in cutovers {
                    if self.versions.refresh_successor(from, &cutover, now_ms)
                        || self.cutovers.knows(&source, &cutover)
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
                    .served_evidence(&source, &cutover)
                    .and_then(|evidence| encode(&evidence).ok())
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
        if self.require_not_deleted(&source).is_err() {
            self.cutover_pulls.pulls.remove(&key);
            return;
        }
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
        let _ = self.learn_cutover(from, &source, &cutover, &pull.bytes, now_ms);
    }

    /// Verifies received evidence and applies it, journaling as it does.
    /// Evidence of a successor whose suite this build lacks is recorded as
    /// an unsupported successor once its certificate and boundary verify.
    fn learn_cutover(
        &mut self,
        from: &PeerId,
        source: &ChannelId,
        cutover: &MigrationId,
        bytes: &[u8],
        now_ms: u64,
    ) -> crate::Result<()> {
        let evidence: CutoverEvidence = decode_strict(bytes)?;
        let certificate = MigrationCertificate::from_bytes(&evidence.certificate)?;
        let proposal = certificate.proposal();
        if proposal.source != *source || proposal.id(&self.registry)? != *cutover {
            return Err(airc_proto::Error::Invalid("evidence of another cutover").into());
        }
        let bootstrap = evidence
            .bootstrap
            .as_deref()
            .map(MigrationBootstrap::from_bytes)
            .transpose()?;
        if self.registry.get(proposal.successor.suite()).is_err() {
            let history = MigrationHistory::from_bytes(&evidence.history, &self.registry)?;
            self.authenticate_cutover_source(&certificate, &history, bootstrap.as_ref())?;
            self.versions
                .note_successor(from, source, cutover, &proposal.successor, now_ms);
            return Ok(());
        }
        let (certificate, history, roster) = evidence.decode(&self.registry)?;
        let records = self.apply_migration(&certificate, &history, &roster, bootstrap.as_ref())?;
        for record in records {
            self.restore(record.clone())?;
            self.stored.push(record);
        }
        Ok(())
    }

    /// Whether the endpoint holds a live binding of an identity that
    /// shares `source` with this node, or of a successor seat this node
    /// serves the source to.
    fn shares_source(&mut self, from: &PeerId, source: &ChannelId, now_ms: u64) -> bool {
        let identities: BTreeSet<_> = peer_signers(&self.peers, from, now_ms).cloned().collect();
        !identities.is_empty()
            && (self
                .channels
                .get_mut(source)
                .is_some_and(|replica| replica.shared_with(&identities))
                || self.seat_access(source, &identities).is_some())
    }

    fn emit_migration(&mut self, to: &PeerId, frame: &MigrationExchange) {
        if let Ok(bytes) = frame.to_bytes() {
            self.send_bytes(to, bytes);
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
