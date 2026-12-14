//! Local archive previews, deletion statements, and signed proof submission.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use airc_crypto::{Digest, KeyFingerprint};
use airc_node::{ArchivePreview, ArchiveRange};
use airc_proto::lifecycle::{LifecycleAction, LifecycleProofRef, LifecycleStatement};
use airc_proto::limits::{LIFECYCLE_PAGE_BYTES, MAX_LIFECYCLE_PROOF_BYTES};
use airc_proto::{ChannelId, Genesis, encode};
use airc_runtime::LifecycleReceiptOutcome;
use serde_json::Value;

use super::{Core, Shared, api, channel, journal_failed, node_error, now, result, text, waiting};

const UPLOAD_IDLE: Duration = Duration::from_mins(1);
const MAX_UPLOADS: usize = 2;
const RECENT_SUBMISSIONS: usize = 16;

#[derive(Default)]
pub(super) struct Uploads {
    active: BTreeMap<LifecycleProofRef, Upload>,
    completed: VecDeque<Completion>,
}

#[derive(PartialEq, Eq)]
struct FinalPart {
    offset: usize,
    fingerprint: KeyFingerprint,
}

struct Completion {
    proof: LifecycleProofRef,
    total: u32,
    last_part: FinalPart,
    completed: Instant,
}

struct Upload {
    total: usize,
    bytes: Vec<u8>,
    updated: Instant,
}

enum Progress {
    Receiving(u32),
    Complete(Vec<u8>),
}

impl Uploads {
    pub(super) fn expire(&mut self, now: Instant) {
        self.active
            .retain(|_, upload| now.duration_since(upload.updated) < UPLOAD_IDLE);
        self.completed
            .retain(|upload| now.duration_since(upload.completed) < UPLOAD_IDLE);
    }

    fn finished(&self, proof: &LifecycleProofRef, total: u32, last_part: &FinalPart) -> bool {
        self.completed.iter().any(|upload| {
            &upload.proof == proof && upload.total == total && &upload.last_part == last_part
        })
    }

    fn remember(&mut self, proof: LifecycleProofRef, total: u32, last_part: FinalPart) {
        if self.completed.len() == RECENT_SUBMISSIONS {
            self.completed.pop_front();
        }
        self.completed.push_back(Completion {
            proof,
            total,
            last_part,
            completed: Instant::now(),
        });
    }

    fn accept(
        &mut self,
        proof: &LifecycleProofRef,
        total: usize,
        offset: usize,
        part: Vec<u8>,
    ) -> Result<Progress, api::Error> {
        let now = Instant::now();
        if !self.active.contains_key(proof) {
            if offset != 0 {
                return Err(api::Error::argument(
                    "proof upload must start at offset zero",
                ));
            }
            if part.len() == total {
                return Ok(Progress::Complete(part));
            }
            if self.active.len() == MAX_UPLOADS {
                return Err(api::Error::retryable(
                    "lifecycle_upload_limit",
                    "too many lifecycle proofs are being uploaded",
                ));
            }
            self.active.insert(
                proof.clone(),
                Upload {
                    total,
                    bytes: Vec::new(),
                    updated: now,
                },
            );
        }
        let upload = self.active.get_mut(proof).expect("upload exists");
        if upload.total != total {
            return Err(api::Error::argument("proof size changed during upload"));
        }
        let Some(available) = upload.bytes.len().checked_sub(offset) else {
            return Err(api::Error::argument(
                "proof part starts after the next offset",
            ));
        };
        let overlap = available.min(part.len());
        if upload.bytes[offset..offset + overlap] != part[..overlap] {
            return Err(api::Error::argument(
                "proof part does not match the held bytes",
            ));
        }
        if overlap < part.len() {
            upload.bytes.extend_from_slice(&part[overlap..]);
            upload.updated = now;
        }
        if upload.bytes.len() == total {
            return Ok(Progress::Complete(
                self.active.remove(proof).expect("upload exists").bytes,
            ));
        }
        Ok(Progress::Receiving(
            upload.bytes.len().try_into().expect("bounded proof size"),
        ))
    }
}

impl Shared {
    pub(super) async fn handle_channel_archive_preview(
        self: &Arc<Self>,
        api::op::ChannelArchivePreview {
            channel: token,
            accept_partial,
            wait_ms,
        }: api::op::ChannelArchivePreview,
    ) -> Result<Value, api::Error> {
        result(
            self.preview_archive(&channel(&token)?, accept_partial, wait_ms)
                .await?,
        )
    }

    pub(super) async fn handle_channel_delete_prepare(
        self: &Arc<Self>,
        api::op::ChannelDeletePrepare { channel: token }: api::op::ChannelDeletePrepare,
    ) -> Result<Value, api::Error> {
        let id = channel(&token)?;
        let core = self.core();
        let statement = LifecycleStatement::delete(id.clone(), core.node.registry())
            .map_err(|error| node_error(error.into()))?;
        let genesis = core.node.lifecycle_genesis(&id).map_err(node_error)?;
        result(proposal(&core, &genesis, &statement)?)
    }

    pub(super) async fn handle_channel_lifecycle_status(
        self: &Arc<Self>,
        api::op::ChannelLifecycleStatus { channel: token }: api::op::ChannelLifecycleStatus,
    ) -> Result<Value, api::Error> {
        result(lifecycle_out(&self.core(), &channel(&token)?)?)
    }

    pub(super) async fn handle_channel_lifecycle_submit(
        self: &Arc<Self>,
        api::op::ChannelLifecycleSubmit {
            channel: token,
            digest,
            total_bytes,
            offset,
            part,
        }: api::op::ChannelLifecycleSubmit,
    ) -> Result<Value, api::Error> {
        result(self.submit_lifecycle(channel(&token)?, &digest, total_bytes, offset, &part)?)
    }

    async fn preview_archive(
        self: &Arc<Self>,
        id: &ChannelId,
        accept_partial: bool,
        wait_ms: u64,
    ) -> Result<api::ChannelArchivePreview, api::Error> {
        let deadline = waiting::deadline(wait_ms);
        {
            let mut core = self.core();
            let preview = core.node.preview_archive(id).map_err(node_error)?;
            if !preview.is_partial() {
                return preview_out(&core, id, &preview, accept_partial);
            }
            for peer in self.peers(&core) {
                let _ = self.request_sync(&mut core, &peer, now());
            }
            if wait_ms == 0 {
                return preview_out(&core, id, &preview, accept_partial);
            }
        }
        if !self.flush() {
            return Err(journal_failed());
        }
        tokio::time::sleep_until(deadline).await;
        let mut core = self.core();
        let preview = core.node.preview_archive(id).map_err(node_error)?;
        preview_out(&core, id, &preview, accept_partial)
    }

    fn submit_lifecycle(
        &self,
        id: ChannelId,
        digest: &str,
        total: u32,
        offset: u32,
        part: &str,
    ) -> Result<api::LifecycleSubmission, api::Error> {
        let total_bytes = total as usize;
        let offset = offset as usize;
        if total_bytes == 0
            || total_bytes > MAX_LIFECYCLE_PROOF_BYTES
            || offset >= total_bytes
            || part.is_empty()
            || part.len() > 2 * LIFECYCLE_PAGE_BYTES
            || part.len() / 2 > total_bytes - offset
        {
            return Err(api::Error::argument("proof part bounds"));
        }
        if digest.len() != 2 * id.digest().bytes.len() {
            return Err(api::Error::argument("proof digest"));
        }
        let digest = text::unhex(digest).ok_or_else(|| api::Error::argument("proof digest"))?;
        let part = text::unhex(part).ok_or_else(|| api::Error::argument("proof part"))?;
        let reference = LifecycleProofRef {
            digest: Digest::from_slice(id.suite(), &digest),
            channel: id.clone(),
        };
        let mut core = self.core();
        if core.journal_failed {
            return Err(journal_failed());
        }
        let status = core.node.lifecycle_status(&id).map_err(node_error)?;
        let held = if status
            .selected
            .is_some_and(|(_, known)| known == &reference)
        {
            core.node.lifecycle_proof(&id)
        } else if status.pending_archive == Some(&reference) {
            core.node.pending_lifecycle_archive(&id)
        } else {
            None
        };
        if let Some(held) = held {
            if held.len() != total_bytes || held.get(offset..offset + part.len()) != Some(&part) {
                return Err(api::Error::argument(
                    "proof part does not match the recorded proof",
                ));
            }
            core.lifecycle_uploads.active.remove(&reference);
            return submission_out(&core, &reference, total);
        }
        core.lifecycle_uploads.expire(Instant::now());
        let last_part = (offset + part.len() == total_bytes).then(|| FinalPart {
            offset,
            fingerprint: KeyFingerprint::of("airc/local-lifecycle-final-part/v1", &[&part]),
        });
        if last_part
            .as_ref()
            .is_some_and(|part| core.lifecycle_uploads.finished(&reference, total, part))
        {
            return submission_out(&core, &reference, total);
        }
        let bytes = match core
            .lifecycle_uploads
            .accept(&reference, total_bytes, offset, part)?
        {
            Progress::Receiving(received) => {
                return Ok(api::LifecycleSubmission {
                    received,
                    status: None,
                    disposition: None,
                });
            }
            Progress::Complete(bytes) => bytes,
        };
        if LifecycleProofRef::new(id.clone(), &bytes, core.node.registry())
            .map_err(|error| node_error(error.into()))?
            != reference
        {
            return Err(api::Error::argument(
                "proof digest does not match the uploaded bytes",
            ));
        }
        let Core { node, journal, .. } = &mut *core;
        let outcome = journal
            .record_lifecycle_receipt(node, &id, &bytes)
            .map_err(|error| {
                tracing::error!(%error, "local lifecycle receipt journal write failed");
                self.fail_journal(&mut core);
                journal_failed()
            })?;
        match outcome {
            LifecycleReceiptOutcome::Refused(error) => Err(node_error(error)),
            LifecycleReceiptOutcome::Authorized | LifecycleReceiptOutcome::AwaitingHistory => {
                self.touch();
                let answer = submission_out(&core, &reference, total)?;
                core.lifecycle_uploads.remember(
                    reference,
                    total,
                    last_part.expect("complete upload"),
                );
                Ok(answer)
            }
        }
    }
}

fn submission_out(
    core: &Core,
    proof: &LifecycleProofRef,
    total: u32,
) -> Result<api::LifecycleSubmission, api::Error> {
    let decision = core
        .node
        .lifecycle_status(&proof.channel)
        .map_err(node_error)?;
    let disposition = if decision
        .selected
        .is_some_and(|(_, selected)| selected == proof)
    {
        api::LifecycleDisposition::Selected
    } else if decision.pending_archive == Some(proof) {
        api::LifecycleDisposition::AwaitingHistory
    } else {
        api::LifecycleDisposition::Superseded
    };
    Ok(api::LifecycleSubmission {
        received: total,
        status: Some(lifecycle_out(core, &proof.channel)?),
        disposition: Some(disposition),
    })
}

impl Core {
    /// Both the journal and the managed state must have completed cleanup.
    pub(super) fn deletion_reclaimed(&self, channel: &ChannelId) -> bool {
        !self.node.has_retired_history()
            && !self.journal.history_purge_pending()
            && self.reclaimed_history.contains(channel)
    }
}

fn lifecycle_out(core: &Core, channel: &ChannelId) -> Result<api::ChannelLifecycle, api::Error> {
    let status = core.node.lifecycle_status(channel).map_err(node_error)?;
    let state = match status.selected.map(|(action, _)| action) {
        None => api::ChannelLifecycleState::Open,
        Some(LifecycleAction::Delete) => api::ChannelLifecycleState::Deleted,
        Some(
            LifecycleAction::Archive { .. } | LifecycleAction::ArchiveWithStructuralRanges { .. },
        ) => api::ChannelLifecycleState::Archived,
    };
    let purge = if state != api::ChannelLifecycleState::Deleted {
        api::LifecyclePurge::None
    } else if core.deletion_reclaimed(channel) {
        api::LifecyclePurge::Complete
    } else {
        api::LifecyclePurge::Pending
    };
    let at = now();
    Ok(api::ChannelLifecycle {
        channel: text::channel(channel),
        state,
        purge,
        proof: status
            .selected
            .map(|(_, proof)| text::hex(&proof.digest.bytes)),
        proof_peers: status.selected.map_or_else(Vec::new, |(_, proof)| {
            core.node
                .lifecycle_proof_peers(proof, at)
                .map(text::peer)
                .collect()
        }),
        archive_claim_peers: status.selected.map_or_else(Vec::new, |(_, proof)| {
            core.node
                .archive_claim_peers(proof, at)
                .map(text::peer)
                .collect()
        }),
        deletion_claim_peers: status.selected.map_or_else(Vec::new, |(_, proof)| {
            core.node
                .deletion_claim_peers(proof, at)
                .map(text::peer)
                .collect()
        }),
        awaiting_history: status
            .pending_archive
            .map(|proof| text::hex(&proof.digest.bytes)),
    })
}

fn proposal(
    core: &Core,
    genesis: &Genesis,
    statement: &LifecycleStatement,
) -> Result<api::LifecycleStatement, api::Error> {
    let file = |bytes: airc_proto::Result<Vec<u8>>| {
        bytes
            .map(|bytes| text::hex(&bytes))
            .map_err(api::Error::internal)
    };
    Ok(api::LifecycleStatement {
        channel: text::channel(statement.channel()),
        name: genesis.name.clone(),
        genesis: file(encode(genesis))?,
        statement: file(statement.to_bytes(core.node.registry()))?,
    })
}

fn preview_out(
    core: &Core,
    id: &ChannelId,
    preview: &ArchivePreview,
    accept_partial: bool,
) -> Result<api::ChannelArchivePreview, api::Error> {
    let range = |range: &ArchiveRange| api::ArchiveRange {
        author: text::identity(&range.author),
        first: range.first,
        last: range.last,
    };
    let genesis = core.node.lifecycle_genesis(id).map_err(node_error)?;
    Ok(api::ChannelArchivePreview {
        channel: text::channel(id),
        name: genesis.name.clone(),
        boundary: text::hex(
            &preview
                .boundary()
                .to_bytes()
                .map_err(api::Error::internal)?,
        ),
        heads: preview
            .boundary()
            .history()
            .heads()
            .iter()
            .map(|head| api::ArchiveHead {
                author: text::identity(&head.author),
                position: head.seq,
                message: text::message(&head.id),
            })
            .collect(),
        gaps: preview.gaps().iter().map(range).collect(),
        missing_dependencies: preview
            .missing_dependencies()
            .iter()
            .map(text::message)
            .collect(),
        excluded: preview.excluded().iter().map(range).collect(),
        excluded_entries: preview.excluded_entries(),
        partial: preview.is_partial(),
        proposal: preview
            .statement(accept_partial)
            .ok()
            .map(|statement| proposal(core, &genesis, statement))
            .transpose()?,
    })
}
