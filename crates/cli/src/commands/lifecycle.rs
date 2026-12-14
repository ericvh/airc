//! Archive and deletion commands through the shared lifecycle API.

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

use airc_api::{api, text};
use airc_crypto::Registry;
use airc_proto::lifecycle::{
    ArchiveBoundary, LifecycleAction, LifecycleApproval, LifecycleDraft, LifecycleSeatTransfer,
    LifecycleStatement,
};
use airc_proto::limits::MAX_LIFECYCLE_PROOF_BYTES;
use airc_proto::owner::OwnerRecord;
use airc_proto::{Signed, limits};
use serde_json::{Value, json};

use super::{Passphrases, Session};
use crate::args::{
    LifecycleActionArg, LifecycleApproveArgs, LifecycleCertifyArgs, LifecycleDraftFiles,
    LifecycleFiles,
};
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
    let value = session.call(api::Request::ChannelArchivePreview(
        api::op::ChannelArchivePreview {
            channel,
            accept_partial,
            wait_ms: wait_ms.unwrap_or_default(),
        },
    ))?;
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
    let value = session.call(api::Request::ChannelDeletePrepare(
        api::op::ChannelDeletePrepare { channel },
    ))?;
    let draft: api::LifecycleStatement = typed(&value)?;
    let description = format!(
        "Deletion statement for {} ({})\nApproval required from the creating owner and every permanent observer.",
        label(&draft.name),
        draft.channel,
    );
    draft_output(value, draft.channel, description, files.out.as_deref())
}

pub(super) fn status(session: &Session, channel: String) -> Result<Output, Failure> {
    let value = session.call(api::Request::ChannelLifecycleStatus(
        api::op::ChannelLifecycleStatus { channel },
    ))?;
    let status: api::ChannelLifecycle = typed(&value)?;
    let description = status_text(&status);
    Ok(Output::single(value, status.channel, description))
}

fn status_text(status: &api::ChannelLifecycle) -> String {
    let mut description = format!("Channel {} is {}", status.channel, api::name(&status.state));
    if status.purge != api::LifecyclePurge::None {
        description.push_str(&format!("\nLocal purge is {}", api::name(&status.purge)));
    }
    for (peers, heading) in [
        (
            &status.proof_peers,
            "Peers reporting the selected proof in the last minute (application and erasure unverified)",
        ),
        (
            &status.archive_claim_peers,
            "Peers with signed claims of applying this archive in the last minute",
        ),
        (
            &status.deletion_claim_peers,
            "Peers with signed claims of applying this deletion in the last minute (erasure unverified)",
        ),
    ] {
        if peers.is_empty() {
            continue;
        }
        description.push('\n');
        description.push_str(heading);
        for peer in peers {
            description.push_str("\n  ");
            description.push_str(&label(peer));
        }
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
    let is_deletion =
        airc_api::client::lifecycle_proof_action(&exact, &received)? == LifecycleAction::Delete;
    if deleting != is_deletion {
        return Err(usage(
            "the proof action must match the archive or delete command",
        ));
    }
    let mut connection = session.connect()?;
    let channel_id = if let Some(channel_id) = text::parse_channel(&channel) {
        channel_id
    } else {
        let located: api::ChannelLifecycle = typed(&connection.call(
            &api::Request::ChannelLifecycleStatus(api::op::ChannelLifecycleStatus { channel }),
        )?)?;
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

#[derive(serde::Deserialize)]
struct DraftFile {
    channel: String,
    genesis: Option<String>,
    statement: Option<String>,
    boundary: Option<String>,
    proposal: Option<api::LifecycleStatement>,
}

fn invalid(error: airc_proto::Error) -> Failure {
    failure("invalid_argument", error.to_string())
}

fn draft_file(files: &LifecycleDraftFiles, registry: &Registry) -> Result<LifecycleDraft, Failure> {
    let bytes = read_limited(
        &files.draft,
        airc_api::local::MAX_RESPONSE_LINE,
        "lifecycle draft",
    )?;
    let draft: DraftFile = serde_json::from_slice(&bytes)
        .map_err(|error| failure("invalid_argument", format!("lifecycle draft: {error}")))?;
    let (genesis, statement) = if draft.boundary.is_some() {
        let proposal = draft
            .proposal
            .ok_or_else(|| usage("prepare the archive statement before signing the preview"))?;
        if proposal.channel != draft.channel {
            return Err(usage("the preview and statement must name the same group"));
        }
        (proposal.genesis, proposal.statement)
    } else {
        let genesis = draft
            .genesis
            .ok_or_else(|| usage("the deletion draft must include the group genesis"))?;
        let statement = draft
            .statement
            .ok_or_else(|| usage("the deletion draft must include a statement"))?;
        (genesis, statement)
    };
    let hex = |value: &str, max_bytes: usize, label: &str| {
        if value.len() > 2 * max_bytes {
            return Err(usage(format!(
                "the draft's {label} exceeds the protocol size limit"
            )));
        }
        text::unhex(value).ok_or_else(|| usage(format!("the draft's {label} must be hexadecimal")))
    };
    let statement = LifecycleStatement::from_bytes(
        &hex(
            &statement,
            limits::MAX_LIFECYCLE_STATEMENT_BYTES,
            "statement",
        )?,
        registry,
    )
    .map_err(invalid)?;
    if text::parse_channel(&draft.channel).as_ref() != Some(statement.channel()) {
        return Err(usage("the draft and statement must name the same group"));
    }
    let genesis = airc_proto::decode_strict(&hex(&genesis, limits::MAX_ENVELOPE_BYTES, "genesis")?)
        .map_err(invalid)?;
    let boundary = draft
        .boundary
        .as_deref()
        .map(|value| {
            ArchiveBoundary::from_bytes(
                &hex(
                    value,
                    limits::MAX_ARCHIVE_BOUNDARY_BYTES,
                    "archive boundary",
                )?,
                statement.action(),
                registry,
            )
            .map_err(invalid)
        })
        .transpose()?;
    if files.seat_transfers.len() > limits::MAX_LIFECYCLE_SEAT_TRANSFERS
        || files.owner_records.len() > limits::MAX_OWNER_TRANSFER_RECORDS
    {
        return Err(usage("too many lifecycle authority records"));
    }
    let transfers = files
        .seat_transfers
        .iter()
        .map(|path| {
            let bytes = read_limited(
                path,
                limits::MAX_LIFECYCLE_TRANSFER_BYTES,
                "lifecycle seat transfer",
            )?;
            LifecycleSeatTransfer::from_bytes(&bytes, registry).map_err(invalid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut history_bytes = 0;
    let owners = files
        .owner_records
        .iter()
        .map(|path| {
            let limit = (limits::MAX_OWNER_TRANSFER_BYTES - history_bytes)
                .min(limits::MAX_OWNER_RECORD_BYTES);
            let bytes = read_limited(path, limit, "owner record")?;
            history_bytes += bytes.len();
            OwnerRecord::from_bytes(&bytes).map_err(invalid)
        })
        .collect::<Result<Vec<_>, _>>()?;
    LifecycleDraft::new(statement, genesis, boundary, transfers, owners, registry).map_err(invalid)
}

fn read_approvals(paths: &[PathBuf]) -> Result<Vec<Signed<LifecycleApproval>>, Failure> {
    if paths.len() > 1 + limits::MAX_OBSERVERS {
        return Err(usage("too many lifecycle approvals"));
    }
    paths
        .iter()
        .map(|path| {
            let bytes = read_limited(
                path,
                limits::MAX_LIFECYCLE_APPROVAL_FILE_BYTES,
                "lifecycle approval",
            )?;
            LifecycleApproval::from_file(&bytes).map_err(invalid)
        })
        .collect()
}

pub(super) fn approve(
    session: &Session,
    input: &Passphrases,
    args: LifecycleApproveArgs,
) -> Result<Output, Failure> {
    if session.acting.is_some() {
        return Err(usage(
            "offline lifecycle approval uses the state directory's primary identity",
        ));
    }
    let registry = Registry::default();
    let draft = draft_file(&args.draft, &registry)?;
    if text::parse_channel(&args.confirm).as_ref() != Some(draft.statement().channel()) {
        return Err(usage(
            "--confirm must name the exact ch:… group in the draft",
        ));
    }
    if matches!(args.action, LifecycleActionArg::Delete)
        != matches!(draft.statement().action(), LifecycleAction::Delete)
    {
        return Err(usage("the selected action must match the draft"));
    }
    let observer = args
        .observer
        .as_deref()
        .map(|identity| {
            text::parse_identity(identity)
                .ok_or_else(|| usage("--observer must name the original observer identity"))
        })
        .transpose()?;
    let mut approvals = read_approvals(&args.approvals)?;
    let passphrase = input.unlock(&session.paths)?;
    let approval = airc_daemon::state::approve_lifecycle(
        &session.paths,
        passphrase.as_ref(),
        &draft,
        observer.as_ref(),
        registry.clone(),
    )?;
    if args.complete {
        approvals.push(approval);
        return write_proof(draft, approvals, &args.to, &registry);
    }
    let channel = text::channel(draft.statement().channel());
    let file = save_new(
        &args.to,
        &LifecycleApproval::to_file(&approval).map_err(invalid)?,
        "lifecycle approval",
    )?;
    Ok(Output::single(
        json!({"channel": channel, "file": file}),
        file.clone(),
        format!(
            "Approved lifecycle statement for {} ({channel})\nWrote {}",
            label(&draft.evidence().genesis.name),
            label(&file)
        ),
    ))
}

pub(super) fn certify(args: LifecycleCertifyArgs) -> Result<Output, Failure> {
    let registry = Registry::default();
    let draft = draft_file(&args.draft, &registry)?;
    write_proof(draft, read_approvals(&args.approvals)?, &args.to, &registry)
}

fn write_proof(
    draft: LifecycleDraft,
    approvals: Vec<Signed<LifecycleApproval>>,
    to: &Path,
    registry: &Registry,
) -> Result<Output, Failure> {
    let channel = text::channel(draft.statement().channel());
    let name = draft.evidence().genesis.name.clone();
    let proof = draft.certify(approvals, registry).map_err(invalid)?;
    let bytes = proof.to_bytes(registry).map_err(invalid)?;
    let file = save_new(to, &bytes, "signed lifecycle proof")?;
    Ok(Output::single(
        json!({"channel": channel, "file": file}),
        file.clone(),
        format!(
            "Certified lifecycle proof for {} ({channel})\nWrote {}",
            label(&name),
            label(&file)
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_proof_report_never_appears_as_a_signed_deletion_claim() {
        let mut value = json!({
            "channel": "group", "state": "deleted", "purge": "complete",
            "proof": "ab", "proof_peers": ["aa"]
        });
        let legacy: api::ChannelLifecycle = serde_json::from_value(value.clone()).unwrap();
        assert!(legacy.archive_claim_peers.is_empty());
        assert!(legacy.deletion_claim_peers.is_empty());
        assert_eq!(serde_json::to_value(&legacy).unwrap(), value);
        let receipt = "Channel group is deleted\nLocal purge is complete\nPeers reporting the selected proof in the last minute (application and erasure unverified)\n  aa";
        assert_eq!(status_text(&legacy), receipt);

        value["deletion_claim_peers"] = json!(["bb"]);
        let current = serde_json::from_value(value).unwrap();
        assert_eq!(
            status_text(&current),
            format!(
                "{receipt}\nPeers with signed claims of applying this deletion in the last minute (erasure unverified)\n  bb"
            )
        );
    }
}
