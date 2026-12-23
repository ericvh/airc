//! Channel lifecycle, membership, and retention commands.

use airc_api::api::{self, Request};
use airc_api::text;
use serde_json::Value;

use super::{Passphrases, Session};
use crate::args::{ChannelCommand, ChannelGuideCommand, ContactCommand, HistoryCommand};
use crate::output::{
    Failure, Output, label, list, optional, printable, records, short, typed, utc, written, yes,
};

pub(super) fn execute(
    command: ChannelCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    match command {
        ChannelCommand::LifecycleApprove(args) => super::lifecycle::approve(session, input, args),
        ChannelCommand::LifecycleCertify(args) => super::lifecycle::certify(args),
        ChannelCommand::Archive {
            channel,
            accept_partial,
            wait_ms,
            input,
        } => super::lifecycle::archive(session, channel, accept_partial, wait_ms, input),
        ChannelCommand::Delete { channel, input } => {
            super::lifecycle::delete(session, channel, input)
        }
        ChannelCommand::Lifecycle { channel } => super::lifecycle::status(session, channel),
        ChannelCommand::Guide { command } => guide(command, session),
        ChannelCommand::Rotate {
            channel,
            rotation,
            idem,
        } => written(
            "Rotated",
            session.call(Request::ChannelRotate(api::op::ChannelRotate {
                channel,
                rotation,
                idem: idem.idem,
            }))?,
        ),
        ChannelCommand::Forge {
            channel,
            sub,
            github,
            gitlab,
            url,
            clear,
            idem,
        } => {
            let forge = (!clear).then(|| {
                let (provider, repository, default) = match (github, gitlab) {
                    (Some(repository), _) => {
                        (api::ForgeProvider::Github, repository, "https://github.com")
                    }
                    (None, repository) => (
                        api::ForgeProvider::Gitlab,
                        repository.unwrap_or_default(),
                        "https://gitlab.com",
                    ),
                };
                api::Forge {
                    provider,
                    base_url: url.unwrap_or_else(|| default.to_owned()),
                    repository: Some(repository),
                }
            });
            written(
                if clear { "Cleared with" } else { "Set with" },
                session.call(Request::ChannelForge(api::op::ChannelForge {
                    channel,
                    sub,
                    forge,
                    idem: idem.idem,
                }))?,
            )
        }
        ChannelCommand::Policy {
            channel,
            edits,
            operator_retraction,
            idem,
        } => {
            if edits.is_some() || operator_retraction.is_some() {
                return written(
                    "Set with",
                    session.call(Request::ChannelPolicySet(api::op::ChannelPolicySet {
                        channel,
                        edits,
                        operator_retraction,
                        idem: idem.idem,
                    }))?,
                );
            }
            let value = session.call(Request::ChannelPolicy(api::op::ChannelPolicy { channel }))?;
            let policy: api::ChannelPolicy = typed(&value)?;
            let allowed = |on: bool| if on { "allowed" } else { "denied" };
            Ok(Output::single(
                value,
                format!("{}\t{}", yes(policy.edits), yes(policy.operator_retraction)),
                format!(
                    "Edits {}, operator retraction {}",
                    allowed(policy.edits),
                    allowed(policy.operator_retraction)
                ),
            ))
        }
        ChannelCommand::Retention { channel } => retention_output(session.call(
            Request::ChannelRetention(api::op::ChannelRetention { channel }),
        )?),
        ChannelCommand::Retain {
            channel,
            since_ms,
            idem,
            ..
        } => retention_output(session.call(Request::ChannelRetain(api::op::ChannelRetain {
            channel,
            since_ms,
            idem: idem.idem,
        }))?),
        ChannelCommand::Create {
            name,
            observer,
            max_hops,
            sub_ttl,
            max_subs,
            idem,
        } => {
            let value = session.call(Request::ChannelCreate(api::op::ChannelCreate {
                name,
                observers: observer,
                max_hops: Some(max_hops),
                sub_ttl_ms: Some(sub_ttl.saturating_mul(1000)),
                max_subs: Some(max_subs),
                idem: idem.idem,
            }))?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output::single(
                value,
                channel.channel.clone(),
                format!("Created channel {}", channel.channel),
            ))
        }
        ChannelCommand::Join { channel } => {
            let channel = if channel == "-" {
                crate::output::token_from_stdin(text::MAX_STAGED_INVITATION_BYTES)?
            } else if channel.starts_with("invite:v") {
                return Err(crate::output::usage(
                    "use 'airc channel join -' and pipe the compact invitation through stdin",
                ));
            } else {
                channel
            };
            let inviter = text::parse_invite(&channel)
                .and_then(|invite| invite.name)
                .map(|name| {
                    format!(
                        ", invited by {} (in a token of {})",
                        printable(&name.name),
                        short(&text::identity(&name.identity))
                    )
                });
            let value = session.call(Request::ChannelJoin(api::op::ChannelJoin { channel }))?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output::single(
                value,
                channel.channel.clone(),
                format!(
                    "Tracking channel {}{}{}",
                    channel.channel,
                    inviter.unwrap_or_default(),
                    channel
                        .join_stage
                        .map_or_else(String::new, |stage| format!("\n{}", stage.message()))
                ),
            ))
        }
        ChannelCommand::JoinResume { channel } => {
            let value = session.call(Request::ChannelJoinResume(api::op::ChannelJoinResume {
                channel,
            }))?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output::single(
                value,
                channel.channel.clone(),
                format!(
                    "Tracking channel {}{}",
                    channel.channel,
                    channel
                        .join_stage
                        .map_or_else(String::new, |stage| format!("\n{}", stage.message()))
                ),
            ))
        }
        ChannelCommand::JoinStage => {
            let value = session.call(Request::ChannelJoinStage(api::op::ChannelJoinStage {
                token: crate::output::token_from_stdin(text::MAX_STAGED_INVITATION_BYTES)?,
            }))?;
            let approval: api::InvitationApproval = typed(&value)?;
            let notice = format!(
                "Approved admission to {}\n{}",
                approval.channel, approval.approval
            );
            Ok(Output::single(value, approval.approval, notice))
        }
        ChannelCommand::JoinApproved => {
            let value =
                session.call(Request::ChannelJoinApproved(api::op::ChannelJoinApproved {
                    approval: crate::output::token_from_stdin(text::compact::MAX_TOKEN_BYTES)?,
                }))?;
            let join: api::ApprovedJoin = typed(&value)?;
            let notice = join.join_stage.map_or_else(
                || format!("Tracking channel {}", join.channel),
                |stage| format!("Tracking channel {}\n{}", join.channel, stage.message()),
            );
            Ok(Output::single(value, join.channel, notice))
        }
        ChannelCommand::JoinCancel { channel } => {
            let value = session.call(Request::ChannelJoinCancel(api::op::ChannelJoinCancel {
                channel,
            }))?;
            let cancelled: bool = typed(&value["cancelled"])?;
            let notice = if cancelled {
                "Cancelled the pending compact invitation."
            } else {
                "No pending compact invitation."
            };
            Ok(Output::single(
                value,
                yes(cancelled).to_owned(),
                notice.to_owned(),
            ))
        }
        ChannelCommand::Migrate {
            certificate,
            history,
            roster,
            bootstrap,
        } => {
            let value = session.call(Request::ChannelMigrate(api::op::ChannelMigrate {
                certificate: evidence(&certificate)?,
                history: evidence(&history)?,
                roster: evidence(&roster)?,
                bootstrap: bootstrap.as_deref().map(evidence).transpose()?,
            }))?;
            let channel: api::Channel = typed(&value)?;
            let text = match &channel.successor {
                Some(successor) => format!(
                    "Channel {} is closed. New entries go to {successor}",
                    channel.channel
                ),
                None => format!(
                    "Channel {} is closed. Another certified cutover disputes its successor",
                    channel.channel
                ),
            };
            Ok(Output::single(
                value,
                channel.successor.unwrap_or_else(|| "-".to_owned()),
                text,
            ))
        }
        ChannelCommand::History { command } => history(command, session),
        ChannelCommand::Invite {
            channel,
            role,
            history,
            ttl,
            uses,
            no_name,
            compact,
        } => {
            let ttl_ms = ttl.saturating_mul(1000);
            let request = if compact {
                Request::ChannelInviteCompact(api::op::ChannelInviteCompact {
                    channel,
                    role: role.into(),
                    history: history.into(),
                    ttl_ms,
                    uses,
                })
            } else {
                Request::ChannelInvite(api::op::ChannelInvite {
                    channel,
                    role: role.into(),
                    history: history.into(),
                    ttl_ms,
                    uses,
                    name: !no_name,
                })
            };
            let value = session.call(request)?;
            let invite: api::Invite = typed(&value)?;
            Ok(Output {
                plain: None,
                text: invite.invite,
                value,
            })
        }
        ChannelCommand::List => {
            let value = session.call(Request::ChannelList)?;
            let channels: Vec<api::Channel> = list(&value, "channels")?;
            Ok(Output::listing(
                value,
                &channels,
                |c| {
                    vec![
                        c.channel.clone(),
                        api::name(&c.kind),
                        yes(c.member).to_owned(),
                        c.unread.to_string(),
                        c.cursor.to_string(),
                        optional(c.name.as_deref()),
                    ]
                },
                channel_line,
                Some("No channels. Create one with 'airc channel create NAME'."),
            ))
        }
        ChannelCommand::Direct { identity } => {
            let value =
                session.call(Request::ChannelDirect(api::op::ChannelDirect { identity }))?;
            let channel: api::Channel = typed(&value)?;
            Ok(Output::single(
                value,
                channel.channel.clone(),
                format!("Opened {}", channel_line(&channel)),
            ))
        }
        ChannelCommand::Members { channel } => {
            let value =
                session.call(Request::ChannelMembers(api::op::ChannelMembers { channel }))?;
            let members: Vec<api::Member> = list(&value, "members")?;
            let lines: Vec<String> = members
                .iter()
                .map(|m| {
                    let mut line = format!(
                        "{:<6}  {:<4}  {}",
                        api::name(&m.role),
                        api::name(&m.history),
                        m.identity
                    );
                    match &m.kind {
                        Some(kind) => {
                            line.push_str(&format!("  {} of {}", kind.as_str(), short(&m.owner)));
                        }
                        None => line.push_str("  own owner"),
                    }
                    if m.permanent {
                        line.push_str("  permanent");
                    }
                    if let (Some(issuer), Some(end)) = (&m.issuer, m.expires_ms) {
                        line.push_str(&format!("  sub of {} until {}", short(issuer), utc(end)));
                    }
                    if m.me {
                        line.push_str("  (you)");
                    }
                    line
                })
                .collect();
            Ok(Output {
                plain: records(members.iter().map(|m| {
                    vec![
                        m.identity.clone(),
                        m.owner.clone(),
                        optional(m.kind.map(airc_api::api::AssertedKind::as_str)),
                        api::name(&m.role),
                        api::name(&m.history),
                        yes(m.permanent).to_owned(),
                        yes(m.me).to_owned(),
                        optional(m.issuer.as_deref()),
                        m.expires_ms
                            .map_or_else(|| "-".to_owned(), |end| end.to_string()),
                    ]
                })),
                text: lines.join("\n"),
                value,
            })
        }
        ChannelCommand::Grant {
            channel,
            contact,
            role,
            history,
            idem,
        } => written(
            "Granted access with",
            session.call(Request::ChannelGrant(api::op::ChannelGrant {
                channel,
                contact,
                role: role.into(),
                history: history.into(),
                idem: idem.idem,
            }))?,
        ),
        ChannelCommand::Revoke {
            channel,
            identity,
            idem,
        } => written(
            "Removed member with",
            session.call(Request::ChannelRevoke(api::op::ChannelRevoke {
                channel,
                identity,
                idem: idem.idem,
            }))?,
        ),
        ChannelCommand::RevokeAll { .. } => unreachable!("bulk revocation has its own output"),
        ChannelCommand::Demote {
            channel,
            identity,
            role,
            previous,
            idem,
        } => written(
            "Changed member role with",
            session.call(Request::ChannelChangeMemberRole(
                api::op::ChannelChangeMemberRole {
                    channel,
                    identity,
                    role: role.into(),
                    previous: Some(previous.into()),
                    idem: idem.idem,
                },
            ))?,
        ),
        ChannelCommand::RequestKeys { channel } => written(
            "Asked for the keys with",
            session.call(Request::ChannelRequestKeys(api::op::ChannelRequestKeys {
                channel,
            }))?,
        ),
        ChannelCommand::Leave { channel, idem } => written(
            "Left channel with",
            session.call(Request::ChannelLeave(api::op::ChannelLeave {
                channel,
                idem: idem.idem,
            }))?,
        ),
    }
}

fn guide(command: ChannelGuideCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        ChannelGuideCommand::Show {
            channel,
            known_revision,
        } => {
            let value = session.call(Request::ChannelGuide(api::op::ChannelGuide {
                channel,
                known_revision,
            }))?;
            let guide: api::ChannelGuide = typed(&value)?;
            let body = match &guide.markdown {
                Some(markdown) => printable(markdown),
                None => match guide.status {
                    api::ChannelGuideStatus::Pending => "Channel guide pending.".to_owned(),
                    api::ChannelGuideStatus::NoGuide => "No channel guide.".to_owned(),
                    api::ChannelGuideStatus::Available => {
                        "Channel guide revision unchanged.".to_owned()
                    }
                    api::ChannelGuideStatus::Unknown => {
                        "Channel guide status unavailable.".to_owned()
                    }
                },
            };
            let text = match (&guide.revision, &guide.author, &guide.owner) {
                (Some(revision), Some(author), Some(owner)) => {
                    format!("Guide {revision} by {author}\nOwner {owner}\n\n{body}")
                }
                _ => body,
            };
            let plain = records([vec![
                value["status"].as_str().unwrap_or("unknown").to_owned(),
                optional(guide.revision.as_deref()),
                optional(guide.author.as_deref()),
                optional(guide.owner.as_deref()),
                optional(guide.markdown.as_deref()),
            ]]);
            Ok(Output { value, text, plain })
        }
        ChannelGuideCommand::Set {
            channel,
            file,
            expected_revision,
            expected_unset,
            idem,
        } => {
            let bytes = crate::files::read_limited(
                &file,
                airc_api::limits::MAX_CHANNEL_GUIDE_BYTES,
                "channel guide",
            )?;
            let markdown = String::from_utf8(bytes).map_err(|_| {
                crate::output::failure("invalid_argument", "channel guide must be UTF-8")
            })?;
            written(
                "Published with",
                session.call(Request::ChannelGuideSet(api::op::ChannelGuideSet {
                    channel,
                    markdown: Some(markdown),
                    expected_revision: expected_unset
                        .then(|| api::UNSET_CHANNEL_GUIDE_REVISION.to_owned())
                        .or(expected_revision),
                    idem: idem.idem,
                }))?,
            )
        }
        ChannelGuideCommand::Clear {
            channel,
            expected_revision,
            idem,
        } => written(
            "Cleared with",
            session.call(Request::ChannelGuideSet(api::op::ChannelGuideSet {
                channel,
                markdown: None,
                expected_revision,
                idem: idem.idem,
            }))?,
        ),
    }
}

pub(super) fn contact(
    command: ContactCommand,
    session: &Session,
    input: &Passphrases,
) -> Result<Output, Failure> {
    use api::PrivateIntroduction;
    use secrecy::ExposeSecret;
    let token = |request| {
        let value = session.call(request)?;
        let item: api::IntroductionValue = typed(&value)?;
        Ok(Output::single(
            value,
            item.value.clone(),
            printable(&item.value),
        ))
    };
    let private = |request, root: std::path::PathBuf, file: Option<std::path::PathBuf>, action| {
        let pass = input.choose(file.as_ref())?;
        let path = std::path::absolute(root)
            .map_err(|_| crate::output::failure("invalid_argument", "invalid private root"))?;
        let root = path
            .to_str()
            .ok_or_else(|| {
                crate::output::failure("invalid_argument", "private root needs a UTF-8 path")
            })?
            .to_owned();
        token(Request::IntroductionPrivate(api::op::IntroductionPrivate {
            request,
            root,
            passphrase: pass.expose_secret().to_owned(),
            action,
        }))
    };
    let save = |request, message: &str| {
        let value = session.call(request)?;
        Ok(Output::single(value, String::new(), message.to_owned()))
    };
    let value = match command {
        ContactCommand::Introduce { first, second } => {
            let value = session.call(Request::IntroductionStart(api::op::IntroductionStart {
                first,
                second,
            }))?;
            let started: api::IntroductionStarted = typed(&value)?;
            let message = started.existing_until_ms.map_or_else(
                || "Introduction queued. Check contact introductions for progress.".to_owned(),
                |until| {
                    format!(
                        "Already requested, so nothing new was sent. You can ask again after {}, or sooner if the request is declined or withdrawn.",
                        crate::output::utc(until)
                    )
                },
            );
            return Ok(Output::single(value, String::new(), message));
        }
        ContactCommand::Introductions { after } => {
            let value = session.call(Request::IntroductionActivity(
                api::op::IntroductionActivity { after },
            ))?;
            let page: api::IntroductionActivity = typed(&value)?;
            let mut lines = Vec::new();
            for item in page.outgoing {
                lines.push(format!(
                    "{}\t{}\t{}",
                    item.status.as_str(),
                    printable(&item.participants[0]),
                    printable(&item.participants[1])
                ));
            }
            for (request, status) in page.outcomes {
                lines.push(format!("{}\t{}", printable(&request), printable(&status)))
            }
            for item in page.handoffs {
                lines.push(if let Some(contact) = item.contact {
                    let mut line = format!(
                        "received\t{}\t{}",
                        printable(&contact),
                        printable(&item.endpoint.unwrap_or_default())
                    );
                    for hint in &item.route_hints {
                        line.push('\t');
                        line.push_str(&printable(hint));
                    }
                    line
                } else {
                    format!("private\t{}", printable(&item.request))
                });
            }
            if let Some(next) = page.next {
                lines.push(format!("next\t{}", printable(&next)))
            }
            let lines = lines.join("\n");
            return Ok(Output::single(value, lines.clone(), lines));
        }
        ContactCommand::Requests { after } => {
            let value = session.call(Request::IntroductionRequests(
                api::op::IntroductionRequests { after },
            ))?;
            let page: api::IntroductionPage = typed(&value)?;
            let mut output = Output::listing(
                value,
                &page.requests,
                |item| {
                    let mut fields = vec![
                        item.request.clone(),
                        item.introducer.clone(),
                        item.expires_ms.to_string(),
                        item.approved.to_string(),
                    ];
                    fields.extend(item.route_hints.iter().cloned());
                    fields
                },
                |item| {
                    let mut line = format!(
                        "{}  Introducer {}  Expires {}  {}",
                        printable(&item.request),
                        printable(&item.introducer),
                        utc(item.expires_ms),
                        if item.approved {
                            "Approved, can withdraw"
                        } else {
                            "Awaiting decision"
                        }
                    );
                    if !item.route_hints.is_empty() {
                        let hints: Vec<_> = item.route_hints.iter().map(|h| printable(h)).collect();
                        line.push_str(&format!(
                            "  --share-route-hints would share {}",
                            hints.join(", ")
                        ));
                    }
                    line
                },
                Some("No pending introductions on this page."),
            );
            if !page.requests.is_empty() {
                output.text.push_str("\nOnly after both approvals will the other participant receive your signing key, encryption key and endpoint. Choose --private-root for a separate identity. Primary approval cannot replace a reserved private identity. Trust applies only to that request. A dishonest introducer could substitute keys.");
            }
            if page
                .requests
                .iter()
                .any(|item| !item.route_hints.is_empty())
            {
                output.text.push_str("\nWith --share-route-hints the other participant also receives the listed relays, for that request only, and can reach you through them. For a private identity, a relay shared with the primary identity can link the two.");
            }
            if let Some(next) = page.next {
                output
                    .text
                    .push_str(&format!("\nContinue with --after {}", printable(&next)));
                let plain = output.plain.get_or_insert_default();
                if !plain.is_empty() {
                    plain.push('\n');
                }
                plain.push_str(&format!("next\t{}", crate::output::field(&next)));
            }
            return Ok(output);
        }
        ContactCommand::Evidence { request } => {
            return token(Request::IntroductionEvidence(
                api::op::IntroductionEvidence { request },
            ));
        }
        ContactCommand::Permit {
            evidence,
            agent,
            contact,
            trust_introducer,
        } => {
            return token(Request::IntroductionPermit(api::op::IntroductionPermit {
                evidence,
                agent,
                contact,
                trust_introducer,
            }));
        }
        ContactCommand::PreparePrivate {
            request,
            root,
            private_passphrase_file,
        } => {
            return private(
                request,
                root,
                private_passphrase_file,
                PrivateIntroduction::Prepare,
            );
        }
        ContactCommand::InstallPrivate {
            request,
            root,
            private_passphrase_file,
        } => {
            return private(
                request,
                root,
                private_passphrase_file,
                PrivateIntroduction::Install,
            );
        }
        ContactCommand::Accept {
            request,
            permission,
            private_root,
            private_passphrase_file,
            trust_introducer,
            share_route_hints,
        } => {
            if let Some(root) = private_root {
                return private(
                    request,
                    root,
                    private_passphrase_file,
                    PrivateIntroduction::Accept {
                        trust_introducer,
                        permission,
                        share_route_hints,
                    },
                );
            }
            return save(
                Request::IntroductionAccept(api::op::IntroductionAccept {
                    request,
                    permission,
                    trust_introducer,
                    share_route_hints,
                }),
                "Primary contact approved locally for this request.",
            );
        }
        ContactCommand::Decline { request } => {
            return save(
                Request::IntroductionDecline(api::op::IntroductionDecline { request }),
                "Refusal recorded locally.",
            );
        }
        ContactCommand::Dismiss { request } => {
            return save(
                Request::IntroductionDismiss(api::op::IntroductionDismiss { request }),
                "Request closed locally.",
            );
        }
        ContactCommand::BlockIntroducer { request } => {
            return save(
                Request::IntroductionBlock(api::op::IntroductionBlock { request }),
                "Introducer blocked locally.",
            );
        }
        ContactCommand::Introduced => session.call(Request::ContactIntroduced)?,
        ContactCommand::Issue { ttl } => {
            session.call(Request::ContactIssue(api::op::ContactIssue {
                ttl_ms: ttl.saturating_mul(1000),
            }))?
        }
        ContactCommand::Stage => {
            let value = session.call(Request::ContactStage(api::op::ContactStage {
                token: crate::output::token_from_stdin(text::compact::MAX_TOKEN_BYTES)?,
            }))?;
            let reference: String = typed(&value["reference"])?;
            let text = format!("Staged contact {reference}");
            return Ok(Output::single(value, reference, text));
        }
        ContactCommand::Resolve { reference } => session.call(match reference {
            Some(reference) => {
                Request::ContactResolveReference(api::op::ContactResolveReference { reference })
            }
            None => Request::ContactResolve(api::op::ContactResolve {
                token: crate::output::token_from_stdin(text::compact::MAX_TOKEN_BYTES)?,
            }),
        })?,
        ContactCommand::Withdraw { reference } => {
            let value = session.call(Request::ContactWithdraw(api::op::ContactWithdraw {
                reference,
            }))?;
            return Ok(Output::single(
                value,
                String::new(),
                "Contact withdrawn".to_owned(),
            ));
        }
    };
    let contact: String = typed(&value["contact"])?;
    Ok(Output::single(value, contact.clone(), contact))
}

/// The file of part `index` of the multi-part archive whose manifest is
/// at `manifest`: the manifest's path with `.part` and the index appended.
fn part_path(manifest: &std::path::Path, index: usize) -> std::path::PathBuf {
    let mut name = manifest.as_os_str().to_owned();
    name.push(format!(".part{index}"));
    std::path::PathBuf::from(name)
}

fn history(command: HistoryCommand, session: &Session) -> Result<Output, Failure> {
    match command {
        HistoryCommand::Export {
            channel,
            to,
            recipient,
            part_size,
        } => {
            let value = session.call(Request::HistoryExport(api::op::HistoryExport {
                channel,
                recipient,
                part_bytes: part_size,
            }))?;
            let export: api::HistoryExport = typed(&value)?;
            let size = export.archive.len() as u64 / 2;
            crate::files::save_hex(&to, &export.archive, size, "history archive")?;
            let file = to.display().to_string();
            let mut part_files = Vec::new();
            if let (Some(id), Some(count)) = (&export.export, export.parts) {
                for index in 0..count {
                    let value =
                        session.call(Request::HistoryExportPart(api::op::HistoryExportPart {
                            export: id.clone(),
                            index,
                        }))?;
                    let part: api::HistoryArchivePart = typed(&value)?;
                    let path = part_path(&to, index);
                    let size = part.part.len() as u64 / 2;
                    crate::files::save_hex(&path, &part.part, size, "history archive part")?;
                    part_files.push(path.display().to_string());
                }
            }
            let mut text = format!(
                "Wrote the keys of {} epochs of {} to {file}",
                export.epochs, export.channel
            );
            match part_files.as_slice() {
                [] => {}
                [only] => text.push_str(&format!(" and its entries to {only}")),
                [first, .., last] => text.push_str(&format!(
                    " and its entries to {} parts, {first} to {last}",
                    part_files.len()
                )),
            }
            let mut json = serde_json::json!({
                "channel": export.channel,
                "epochs": export.epochs,
                "envelopes": export.envelopes,
                "file": file,
            });
            if !part_files.is_empty() {
                json["parts"] = serde_json::json!(part_files);
            }
            let mut record = vec![
                export.channel.clone(),
                export.epochs.to_string(),
                export.envelopes.to_string(),
                file,
            ];
            // The number of parts: 0 for a single file.
            record.push(part_files.len().to_string());
            Ok(Output {
                plain: records([record]),
                text,
                value: json,
            })
        }
        HistoryCommand::Import { from } => {
            let bytes = crate::files::read_bounded(
                &from,
                airc_api::limits::MAX_HISTORY_ARCHIVE_BYTES,
                "history archive",
                "history archive exceeds 4 MiB",
            )?;
            let mut value = session.call(Request::HistoryImport(api::op::HistoryImport {
                archive: airc_api::text::hex(&bytes),
            }))?;
            let mut imported: api::HistoryImport = typed(&value)?;
            let (mut stored, mut installed) = (imported.stored, imported.installed);
            // Each part the daemon still lacks, from its file beside the
            // manifest when there is one.
            for index in imported.missing_parts.clone() {
                let path = part_path(&from, index);
                if !path.exists() {
                    continue;
                }
                let bytes = crate::files::read_bounded(
                    &path,
                    airc_api::limits::MAX_HISTORY_ARCHIVE_PART_BYTES,
                    "history archive part",
                    "history archive part exceeds 4 MiB",
                )?;
                value = session.call(Request::HistoryImportPart(api::op::HistoryImportPart {
                    part: airc_api::text::hex(&bytes),
                }))?;
                imported = typed(&value)?;
                stored += imported.stored;
                installed += imported.installed;
            }
            value["stored"] = serde_json::json!(stored);
            value["installed"] = serde_json::json!(installed);
            let missing = imported.missing_history.unwrap_or(0);
            let mut text = format!(
                "Installed the keys of {installed} epochs of {} for {}",
                imported.channel, imported.identity
            );
            if imported.unchecked > 0 {
                text.push_str(&format!(
                    "; {} epochs wait for entries to check their keys",
                    imported.unchecked
                ));
            }
            if missing > 0 {
                text.push_str(&format!("; {missing} history epochs still missing"));
            }
            if !imported.missing_parts.is_empty() {
                let files: Vec<String> = imported
                    .missing_parts
                    .iter()
                    .map(|index| part_path(&from, *index).display().to_string())
                    .collect();
                text.push_str(&format!(
                    "; {} parts still missing: {}",
                    files.len(),
                    files.join(", ")
                ));
            }
            let mut record = vec![
                imported.channel.clone(),
                installed.to_string(),
                imported.unchecked.to_string(),
                missing.to_string(),
            ];
            // The number of parts still missing: 0 for a single file.
            record.push(imported.missing_parts.len().to_string());
            Ok(Output {
                plain: records([record]),
                text,
                value,
            })
        }
    }
}

fn retention_output(value: Value) -> Result<Output, Failure> {
    let policy: api::Retention = typed(&value)?;
    let since = policy
        .since_ms
        .map_or_else(|| "all".to_owned(), |since| since.to_string());
    let epoch = policy.epoch_ms.map(|epoch| epoch.to_string());
    let description = match (policy.since_ms, policy.epoch_ms) {
        (None, _) => "Retaining all available history".to_owned(),
        (Some(since), Some(epoch)) => {
            format!("Requested cutoff {since} ms, retaining epochs from {epoch} ms")
        }
        (Some(since), None) => format!("Requested cutoff {since} ms, awaiting epoch history"),
    };
    Ok(Output {
        plain: records([vec![since, optional(epoch.as_deref())]]),
        text: description,
        value,
    })
}

/// The hexadecimal encoding of an evidence file, read up to the largest
/// evidence a cutover carries.
fn evidence(path: &std::path::Path) -> Result<String, Failure> {
    let bytes = crate::files::read_bounded(
        path,
        airc_api::limits::MAX_MIGRATION_TRANSFER_BYTES,
        "evidence file",
        "evidence file exceeds 40 MiB",
    )?;
    Ok(airc_api::text::hex(&bytes))
}

fn channel_line(channel: &api::Channel) -> String {
    let name = match (&channel.name, channel.kind) {
        (Some(name), _) => label(name),
        (None, api::ChannelKind::Direct) => "(direct)".to_owned(),
        (None, _) => "(not synced)".to_owned(),
    };
    let member = if channel.member { "" } else { "  not a member" };
    let mut state = String::new();
    if channel.archive_proof.is_some() {
        state.push_str("  archived");
    }
    if let Some(successor) = &channel.successor {
        state.push_str(&format!("  succeeded by {successor}"));
    }
    if channel.succession_disputed {
        state.push_str("  closed by disputed cutovers");
    }
    if let Some(predecessor) = &channel.predecessor {
        state.push_str(&format!("  succeeds {predecessor}"));
    }
    if let Some(missing) = channel.missing_history {
        state.push_str(&format!("  {missing} history epochs to deliver"));
    }
    let mut line = format!(
        "{name}  {} unread{member}  {}{state}",
        channel.unread, channel.channel
    );
    if let Some(stage) = channel.join_stage {
        line.push_str("  ");
        line.push_str(stage.message());
    }
    line
}

pub(super) fn revoke_all(
    identity: String,
    apply: bool,
    session: &Session,
    mode: crate::output::Mode,
) -> Result<crate::output::CommandOutput, Failure> {
    use crate::output::{CommandOutput, finish};
    let preview = session.call(Request::ChannelRevokePlan(api::op::ChannelRevokePlan {
        identity: identity.clone(),
    }))?;
    let plan: api::MembershipRevocationPlan = typed(&preview)?;
    if !apply {
        return Ok(CommandOutput::Buffered(Output::listing(
            preview,
            &plan.targets,
            |item| {
                vec![
                    item.channel.clone(),
                    item.admission.clone(),
                    yes(item.permanent).to_owned(),
                ]
            },
            |item| {
                format!(
                    "{}  {}  {}",
                    item.channel,
                    label(item.name.as_deref().unwrap_or("")),
                    if item.permanent {
                        "Permanent seat"
                    } else {
                        "Would revoke"
                    }
                )
            },
            Some("No memberships in channels where you hold the creator seat."),
        )));
    }
    let value = session.call(Request::ChannelRevokeBatch(api::op::ChannelRevokeBatch {
        identity,
        targets: plan.targets,
    }))?;
    let applied: api::MembershipRevocations = typed(&value)?;
    let failed = applied.results.iter().any(|item| item.reason.is_some());
    let output = Output::listing(
        value,
        &applied.results,
        |item| {
            vec![
                item.channel.clone(),
                optional(item.id.as_deref()),
                optional(item.reason.as_deref()),
            ]
        },
        |item| {
            format!(
                "{}  {}",
                item.channel,
                label(item.reason.as_deref().or(item.id.as_deref()).unwrap_or(""))
            )
        },
        Some("No memberships to revoke."),
    );
    let status = finish(mode, Ok(CommandOutput::Buffered(output)));
    Ok(CommandOutput::Streamed(if failed {
        std::process::ExitCode::FAILURE
    } else {
        status
    }))
}
