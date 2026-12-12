//! Archive and deletion commands through the shared lifecycle API.

use std::io::{IsTerminal, Read};
use std::path::Path;

use airc_api::{api, text};
use airc_crypto::Registry;
use airc_proto::lifecycle::{LifecycleAction, LifecycleProof};
use airc_proto::limits::MAX_LIFECYCLE_PROOF_BYTES;
use serde_json::{Value, json};

use super::Session;
use crate::args::LifecycleFiles;
use crate::files::{read_limited, save_new};
use crate::output::{Failure, Output, failure, label, typed, usage};

pub(super) fn archive(
    session: &Session,
    channel: String,
    accept_partial: bool,
    wait_ms: Option<u64>,
    files: LifecycleFiles,
) -> Result<Output, Failure> {
    if let Some(proof) = files.proof {
        return apply(session, channel, &proof, files.confirm.as_deref(), false);
    }
    let value = session.call(api::Request::ChannelArchivePreview {
        channel,
        accept_partial,
        wait_ms: wait_ms.unwrap_or_default(),
    })?;
    let preview: api::ChannelArchivePreview = typed(&value)?;
    let heading = if preview.partial {
        "Partial archive preview"
    } else {
        "Archive preview"
    };
    let mut description = format!(
        "{heading} for {} ({})\n{} author logs, {} gaps, {} held entries outside the boundary",
        label(&preview.name),
        preview.channel,
        preview.heads.len(),
        preview.gaps.len(),
        preview.excluded_entries,
    );
    if preview.proposal.is_none() {
        description.push_str("\nUse --accept-partial to prepare a statement for this cut.");
    }
    draft_output(value, preview.channel, description, files.out.as_deref())
}

pub(super) fn delete(
    session: &Session,
    channel: String,
    files: LifecycleFiles,
) -> Result<Output, Failure> {
    if let Some(proof) = files.proof {
        return apply(session, channel, &proof, files.confirm.as_deref(), true);
    }
    let value = session.call(api::Request::ChannelDeletePrepare { channel })?;
    let draft: api::LifecycleStatement = typed(&value)?;
    let description = format!(
        "Deletion statement for {} ({})\nApproval required from the creating owner and every permanent observer.",
        label(&draft.name),
        draft.channel,
    );
    draft_output(value, draft.channel, description, files.out.as_deref())
}

pub(super) fn status(session: &Session, channel: String) -> Result<Output, Failure> {
    let value = session.call(api::Request::ChannelLifecycleStatus { channel })?;
    let status: api::ChannelLifecycle = typed(&value)?;
    let description = status_text(&status);
    Ok(Output::single(value, status.channel, description))
}

fn status_text(status: &api::ChannelLifecycle) -> String {
    let mut description = format!("Channel {} is {}", status.channel, api::name(&status.state));
    if status.purge != api::LifecyclePurge::None {
        description.push_str(&format!("\nLocal purge is {}", api::name(&status.purge)));
    }
    if status.awaiting_history.is_some() {
        description.push_str("\nAn archive proof is awaiting history.");
    }
    description
}

fn draft_output(
    mut value: Value,
    channel: String,
    mut description: String,
    out: Option<&Path>,
) -> Result<Output, Failure> {
    if let Some(path) = out {
        let draft = serde_json::to_vec_pretty(&value)
            .map_err(|_| failure("internal", "cannot encode the lifecycle draft"))?;
        let file = save_new(path, &draft, "lifecycle draft")?;
        value["file"] = json!(file);
        description.push_str(&format!("\nWrote {}", label(&file)));
    }
    Ok(Output::single(value, channel, description))
}

fn apply(
    session: &Session,
    channel: String,
    path: &Path,
    confirm: Option<&str>,
    deleting: bool,
) -> Result<Output, Failure> {
    let exact = confirm
        .and_then(text::parse_channel)
        .ok_or_else(|| usage("--confirm must give the exact ch:… token of this group"))?;
    let received = read_proof(path)?;
    let proof = LifecycleProof::from_bytes(&received, &exact, &Registry::default())
        .map_err(|error| failure("invalid_argument", error.to_string()))?;
    let is_deletion = proof.statement().action() == &LifecycleAction::Delete;
    if deleting != is_deletion {
        return Err(usage(
            "the proof action must match the archive or delete command",
        ));
    }
    let mut connection = session.connect()?;
    let channel_id = if let Some(channel_id) = text::parse_channel(&channel) {
        channel_id
    } else {
        let located: api::ChannelLifecycle =
            typed(&connection.call(&api::Request::ChannelLifecycleStatus { channel })?)?;
        text::parse_channel(&located.channel).ok_or_else(|| {
            failure(
                "connection_failed",
                "unexpected channel token from the daemon",
            )
        })?
    };
    if exact != channel_id {
        return Err(usage(
            "the channel argument and --confirm must name the same group",
        ));
    }
    let value = connection.submit_lifecycle_proof(exact, &received)?;
    let reply: api::LifecycleSubmission = typed(&value)?;
    let status = reply.status.ok_or_else(|| {
        failure(
            "connection_failed",
            "the daemon did not report lifecycle status",
        )
    })?;
    let mut description = status_text(&status);
    if reply.disposition == Some(api::LifecycleDisposition::Superseded) {
        description.push_str("\nThe submitted proof was superseded by the local decision.");
    }
    Ok(Output::single(value, status.channel, description))
}

fn read_proof(path: &Path) -> Result<Vec<u8>, Failure> {
    if path.as_os_str() != "-" {
        return read_limited(path, MAX_LIFECYCLE_PROOF_BYTES, "lifecycle proof");
    }
    if std::io::stdin().is_terminal() {
        return Err(usage(
            "pipe the binary lifecycle proof into --proof - or supply a file",
        ));
    }
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take((MAX_LIFECYCLE_PROOF_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            failure(
                "invalid_argument",
                format!("cannot read lifecycle proof: {error}"),
            )
        })?;
    if bytes.len() > MAX_LIFECYCLE_PROOF_BYTES {
        return Err(failure(
            "invalid_argument",
            "the lifecycle proof exceeds the protocol size limit",
        ));
    }
    Ok(bytes)
}
