//! Local consent only. Signed decisions and private identity material never
//! leave the daemon through the request controls.
mod delivery;
mod private;
use airc_node::introduction::{
    ContactChoice, IntroductionRecord, RecipientRequest, Response, ResponseStatus,
};
pub(super) use delivery::State;
use private::permission;
use serde_json::{Value, json};

use super::{Core, Request, Shared, api, journal_failed, node_error, now, result, text};

const DISMISSED: &[u8] = b"just mention v1";

impl Shared {
    fn introduction_result<T>(
        &self,
        core: &mut Core,
        saved: Result<airc_node::Result<T>, airc_state::Error>,
    ) -> Result<T, api::Error> {
        saved
            .map_err(|_| {
                self.fail_journal(core);
                journal_failed()
            })?
            .map_err(node_error)
    }

    fn respond(
        &self,
        core: &mut Core,
        handle: &RecipientRequest,
        action: Response<'_>,
    ) -> Result<ResponseStatus, api::Error> {
        let saved = core
            .journal
            .respond_to_introduction(&mut core.node, handle, action, now());
        self.introduction_result(core, saved)
    }

    fn pending_introductions(
        &self,
        core: &mut Core,
        after: Option<String>,
        activity: bool,
    ) -> Result<Value, api::Error> {
        let after = after
            .map(|cursor| {
                let invalid = || api::Error::argument("introduction cursor");
                if cursor.len() > 512 {
                    return Err(invalid());
                }
                let bytes = text::unhex(&cursor).ok_or_else(invalid)?;
                core.node
                    .open_introduction_cursor(&self.main, &bytes)
                    .map_err(|_| invalid())
            })
            .transpose()?;
        let reader = core
            .node
            .introduction_reader(&self.main)
            .map_err(node_error)?;
        let page = core.journal.introduction_page(&reader, after.as_ref());
        let page = self.introduction_result(core, page)?;
        let mut requests = Vec::new();
        let mut history = api::IntroductionActivity::default();
        if activity
            && after.is_none()
            && let Some([first, second]) = core.suggestion.clone()
            && core.node.suggest_introduction(&self.main, &first, &second)
            && let Ok(key) = core.node.suggestion_key(&self.main, &first, &second)
            && matches!(core.journal.private(&key), Ok(None))
        {
            history.suggestion = Some([text::identity(&first), text::identity(&second)]);
        }
        for record in page.records {
            let handle = match record {
                IntroductionRecord::Recipient(handle) => handle,
                IntroductionRecord::Coordinator(saved) => {
                    if activity {
                        let status = if self.delivered(core, &saved) {
                            "Delivered".into()
                        } else if let Some(reason) = saved.closed {
                            format!("{reason:?}")
                        } else if saved.committed {
                            "Exchanging".into()
                        } else if saved.requests[1].is_some() {
                            "Waiting for second participant".into()
                        } else {
                            "Waiting for first participant".into()
                        };
                        history.outgoing.push(api::OutgoingIntroduction {
                            participants: saved.recipients.each_ref().map(text::identity),
                            expires_ms: saved.expires_ms,
                            status,
                        });
                    }
                    continue;
                }
            };
            if activity && let Some(handoff) = self.handoff(core, &handle)? {
                history.handoffs.push(handoff);
                continue;
            }
            let approved = match self.respond(core, &handle, Response::Receive)? {
                ResponseStatus::Accepted { released: true, .. } if activity => {
                    history.outcomes.push((
                        text::hex(&handle.journal_key()),
                        "Awaiting contact".to_owned(),
                    ));
                    continue;
                }
                ResponseStatus::RefusalPending if activity => {
                    history.outcomes.push((
                        text::hex(&handle.journal_key()),
                        "Awaiting refusal receipt".to_owned(),
                    ));
                    continue;
                }
                ResponseStatus::Acknowledged(result) if activity => {
                    history.outcomes.push((
                        text::hex(&handle.journal_key()),
                        format!("Refusal confirmed ({result:?})"),
                    ));
                    continue;
                }
                ResponseStatus::Waiting => false,
                ResponseStatus::Accepted {
                    released: false, ..
                } => true,
                _ => continue,
            };
            requests.push(api::IntroductionRequest {
                approved,
                request: text::hex(&handle.journal_key()),
                introducer: text::identity(&handle.request().introducer),
                expires_ms: handle.request().expires_ms,
            });
        }
        let next = page
            .next
            .map(|key| {
                core.node
                    .introduction_cursor(&self.main, &key)
                    .map(|bytes| text::hex(&bytes))
                    .map_err(node_error)
            })
            .transpose()?;
        if activity {
            history.next = next;
            history.requests = requests;
            return result(history);
        }
        result(api::IntroductionPage { requests, next })
    }

    fn start_introduction(
        &self,
        core: &mut Core,
        first: &str,
        second: &str,
    ) -> Result<Value, api::Error> {
        use airc_node::introduction::{Action, Introduction};
        let parse = |s: &str| {
            text::parse_identity(s).ok_or_else(|| api::Error::argument("participant identity"))
        };
        let (first, second) = (parse(first)?, parse(second)?);
        if first == second
            || !core.node.introduction_peer(&self.main, &first)
            || !core.node.introduction_peer(&self.main, &second)
        {
            return Err(api::Error::invalid("choose two distinct current contacts"));
        }
        let at = now();
        // The same actor-private pair marker suppresses suggestions and
        // makes a retry independent of the number of other journal rows.
        let key = core
            .node
            .suggestion_key(&self.main, &first, &second)
            .map_err(node_error)?;
        if let Some(row) = self.introduction_row(core, &key)?
            && row != DISMISSED
        {
            let selector: [u8; 48] = core
                .node
                .open_introduction_delivery(&self.main, &key, &row)
                .map_err(node_error)?
                .try_into()
                .map_err(|_| api::Error::internal("invalid introduction index"))?;
            if let Some(bytes) = self.introduction_row(core, &selector)? {
                let reader = core
                    .node
                    .introduction_reader(&self.main)
                    .map_err(node_error)?;
                let Some(IntroductionRecord::Coordinator(saved)) =
                    reader.identify(&selector, &bytes).map_err(node_error)?
                else {
                    return Err(api::Error::internal("unreadable introduction"));
                };
                if saved.closed.is_none() && saved.expires_ms > at {
                    return Ok(json!({}));
                }
            }
        }
        let handle = Introduction {
            introducer: self.main.clone(),
            exchange: super::idem(None)?,
        };
        // Publish the index first. An interruption before the coordinator
        // commit leaves no sendable request. A new explicit start can retry.
        let index = core
            .node
            .seal_introduction_delivery(&self.main, &key, &handle.journal_key())
            .map_err(node_error)?;
        self.write_introduction_row(core, &key, &index)?;
        let action = Action::Start {
            first: &first,
            second: &second,
            expires_ms: at.saturating_add(delivery::DAY),
        };
        let saved = core
            .journal
            .coordinate_introduction(&mut core.node, &handle, action, at);
        self.introduction_result(core, saved)?;
        Ok(json!({}))
    }

    fn introduction_row(
        &self,
        core: &mut Core,
        key: &[u8; 48],
    ) -> Result<Option<Vec<u8>>, api::Error> {
        core.journal.private(key).map_err(|_| {
            self.fail_journal(core);
            journal_failed()
        })
    }

    fn write_introduction_row(
        &self,
        core: &mut Core,
        key: &[u8; 48],
        row: &[u8],
    ) -> Result<(), api::Error> {
        core.journal
            .append_with_private(&[], [airc_store::Change::Put(key, row)])
            .map_err(|_| {
                self.fail_journal(core);
                journal_failed()
            })
    }

    fn suppress_pair(
        &self,
        core: &mut Core,
        first: &airc_crypto::PublicKey,
        second: &airc_crypto::PublicKey,
    ) -> Result<Value, api::Error> {
        let key = core
            .node
            .suggestion_key(&self.main, first, second)
            .map_err(node_error)?;
        if self.introduction_row(core, &key)?.is_none() {
            self.write_introduction_row(core, &key, DISMISSED)?;
        }
        Ok(json!({}))
    }

    pub(super) fn handle_introduction(&self, operation: Request) -> Result<Value, api::Error> {
        let mut core = self.core();
        if core.journal_failed {
            return Err(journal_failed());
        }
        let reference = match operation {
            Request::IntroductionRequests { after } => {
                return self.pending_introductions(&mut core, after, false);
            }
            Request::IntroductionActivity { after } => {
                return self.pending_introductions(&mut core, after, true);
            }
            Request::IntroductionSuppress { first, second } => {
                let first = super::identity_arg(&first, "first participant")?;
                let second = super::identity_arg(&second, "second participant")?;
                return self.suppress_pair(&mut core, &first, &second);
            }
            Request::IntroductionStart { first, second } => {
                return self.start_introduction(&mut core, &first, &second);
            }
            Request::IntroductionPermit {
                evidence,
                agent,
                contact,
                trust_introducer,
            } => return self.permit(&core, &evidence, &agent, &contact, &trust_introducer),
            Request::IntroductionEvidence { ref request }
            | Request::IntroductionPrivate { ref request, .. }
            | Request::IntroductionAccept { ref request, .. }
            | Request::IntroductionDecline { ref request }
            | Request::IntroductionDismiss { ref request }
            | Request::IntroductionBlock { ref request } => request,
            _ => unreachable!(),
        };
        let selector: [u8; 48] = (reference.len() == 96)
            .then(|| text::unhex(reference))
            .flatten()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| api::Error::argument("introduction request"))?;
        let missing = || api::Error::new("not_found", "no such introduction request");
        let row = self
            .introduction_row(&mut core, &selector)?
            .ok_or_else(missing)?;
        let handle = core
            .node
            .recover_introduction_request(&self.main, &selector, &row)
            .map_err(|_| missing())?;
        let done = match operation {
            Request::IntroductionEvidence { .. } => {
                if !matches!(
                    self.respond(&mut core, &handle, Response::Receive)?,
                    ResponseStatus::Waiting
                ) {
                    return Err(missing());
                }
                return result(api::IntroductionValue {
                    value: text::hex(
                        &airc_proto::encode(handle.evidence()).map_err(api::Error::internal)?,
                    ),
                });
            }
            Request::IntroductionPrivate {
                root,
                passphrase,
                action,
                ..
            } => {
                return self.private_identity_action(
                    &mut core,
                    &handle,
                    &root,
                    passphrase.into(),
                    action,
                );
            }
            Request::IntroductionAccept {
                trust_introducer,
                permission: proof,
                ..
            } => {
                let permission = permission(proof.as_deref())?;
                let trusted = text::parse_identity(&trust_introducer)
                    .ok_or_else(|| api::Error::argument("introducer identity"))?;
                matches!(
                    self.respond(
                        &mut core,
                        &handle,
                        Response::Accept {
                            trusted_introducer: &trusted,
                            contact: ContactChoice::Primary,
                            permission: permission.as_ref()
                        }
                    )?,
                    ResponseStatus::Decision(_)
                )
            }
            Request::IntroductionDecline { .. } => matches!(
                self.respond(&mut core, &handle, Response::Decline)?,
                ResponseStatus::Decision(_)
                    | ResponseStatus::Withdrawing(_)
                    | ResponseStatus::RefusalPending
                    | ResponseStatus::Acknowledged(_)
            ),
            Request::IntroductionDismiss { .. } => matches!(
                self.respond(&mut core, &handle, Response::Dismiss)?,
                ResponseStatus::Closed
            ),
            Request::IntroductionBlock { .. } => {
                let Core { node, journal, .. } = &mut *core;
                let saved = journal.block_introducer(node, &handle);
                self.introduction_result(&mut core, saved)?;
                true
            }
            _ => unreachable!(),
        };
        if !done {
            return Err(api::Error::invalid(
                "introduction request is no longer available",
            ));
        }
        Ok(json!({}))
    }
}
