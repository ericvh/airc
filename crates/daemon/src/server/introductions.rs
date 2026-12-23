//! Local consent only. Signed decisions and private identity material never
//! leave the daemon through the request controls.
mod delivery;
mod private;
use airc_node::introduction::{
    Closure, ContactChoice, IntroductionRecord, RecipientRequest, Response, ResponseStatus,
};
pub(super) use delivery::State;
use private::permission;
use serde_json::{Value, json};

use std::time::Duration;

use airc_crypto::PublicKey;
use tokio::time::Instant;

use super::waiting::{self, Wait};
use super::{Core, Shared, api, journal_failed, node_error, now, result, text};
use crate::introduction::ROUTE_HINT_WAIT_MS;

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
                        use api::IntroductionStatus as S;
                        let status = if self.delivered(core, &saved) {
                            S::Delivered
                        } else if let Some(reason) = saved.closed {
                            match reason {
                                Closure::Declined => S::Declined,
                                Closure::Withdrawn => S::Withdrawn,
                                Closure::Expired => S::Expired,
                                Closure::DeliveryExpired => S::DeliveryExpired,
                            }
                        } else if saved.committed {
                            S::Exchanging
                        } else if saved.requests[1].is_some() {
                            S::WaitingForSecond
                        } else {
                            S::WaitingForFirst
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
            let route_hints = if approved {
                Vec::new()
            } else {
                self.route_hints(core, handle.request().route_hints)
            };
            requests.push(api::IntroductionRequest {
                approved,
                request: text::hex(&handle.journal_key()),
                introducer: text::identity(&handle.request().introducer),
                expires_ms: handle.request().expires_ms,
                route_hints,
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

    /// Whether the pair can be introduced: two distinct current contacts.
    fn introducible(&self, core: &mut Core, first: &PublicKey, second: &PublicKey) -> bool {
        first != second
            && core.node.introduction_peer(&self.main, first)
            && core.node.introduction_peer(&self.main, second)
    }

    /// Waits, without holding the daemon state, until the request version
    /// for the pair is known: until both recipients' capabilities decide
    /// it, or [`ROUTE_HINT_WAIT_MS`] passes (ADR 0094).
    async fn await_route_hints(
        &self,
        first: &PublicKey,
        second: &PublicKey,
    ) -> Result<(), api::Error> {
        let since = now();
        let deadline = Instant::now() + Duration::from_millis(ROUTE_HINT_WAIT_MS);
        let seen = self
            .introduction_core()?
            .introductions
            .routes_seen
            .subscribe();
        waiting::until(seen, || {
            let mut core = self.introduction_core()?;
            let at = now();
            let until = (Instant::now() < deadline && self.introducible(&mut core, first, second))
                .then(|| {
                    core.introductions
                        .routes
                        .route_hint_wait([first, second], since, at)
                })
                .flatten();
            Ok(match until {
                Some(until) => {
                    Wait::Until(deadline.min(Instant::now() + Duration::from_millis(until - at)))
                }
                None => Wait::Ready(()),
            })
        })
        .await
    }

    fn start_introduction(
        &self,
        core: &mut Core,
        first: &PublicKey,
        second: &PublicKey,
    ) -> Result<Value, api::Error> {
        use airc_node::introduction::{Action, Introduction};
        if !self.introducible(core, first, second) {
            return Err(api::Error::invalid("choose two distinct current contacts"));
        }
        let at = now();
        // The same actor-private pair marker suppresses suggestions and
        // makes a retry independent of the number of other journal rows.
        let key = core
            .node
            .suggestion_key(&self.main, first, second)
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
                    return result(api::IntroductionStarted {
                        existing_until_ms: Some(saved.expires_ms),
                    });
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
        // Version 2 only when both recipients can open a contact with
        // route hints; an earlier build would drop the request. The
        // version stays fixed for the exchange.
        let route_hints = core
            .introductions
            .routes
            .allow_route_hints([first, second], at);
        let action = Action::Start {
            first,
            second,
            expires_ms: at.saturating_add(delivery::DAY),
            route_hints,
        };
        let saved = core
            .journal
            .coordinate_introduction(&mut core.node, &handle, action, at);
        self.introduction_result(core, saved)?;
        result(api::IntroductionStarted::default())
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

    /// Locks the daemon state for an introduction operation.
    fn introduction_core(&self) -> Result<std::sync::MutexGuard<'_, Core>, api::Error> {
        let core = self.core();
        if core.journal_failed {
            return Err(journal_failed());
        }
        Ok(core)
    }

    pub(super) fn handle_introduction_requests(
        &self,
        api::op::IntroductionRequests { after }: api::op::IntroductionRequests,
    ) -> Result<Value, api::Error> {
        let mut core = self.introduction_core()?;
        self.pending_introductions(&mut core, after, false)
    }

    pub(super) fn handle_introduction_activity(
        &self,
        api::op::IntroductionActivity { after }: api::op::IntroductionActivity,
    ) -> Result<Value, api::Error> {
        let mut core = self.introduction_core()?;
        self.pending_introductions(&mut core, after, true)
    }

    pub(super) fn handle_introduction_suppress(
        &self,
        api::op::IntroductionSuppress { first, second }: api::op::IntroductionSuppress,
    ) -> Result<Value, api::Error> {
        let mut core = self.introduction_core()?;
        let first = super::identity_arg(&first, "first participant")?;
        let second = super::identity_arg(&second, "second participant")?;
        self.suppress_pair(&mut core, &first, &second)
    }

    pub(super) async fn handle_introduction_start(
        &self,
        api::op::IntroductionStart { first, second }: api::op::IntroductionStart,
    ) -> Result<Value, api::Error> {
        let parse = |s: &str| {
            text::parse_identity(s).ok_or_else(|| api::Error::argument("participant identity"))
        };
        let (first, second) = (parse(&first)?, parse(&second)?);
        self.await_route_hints(&first, &second).await?;
        let mut core = self.introduction_core()?;
        self.start_introduction(&mut core, &first, &second)
    }

    pub(super) fn handle_introduction_permit(
        &self,
        api::op::IntroductionPermit {
            evidence,
            agent,
            contact,
            trust_introducer,
        }: api::op::IntroductionPermit,
    ) -> Result<Value, api::Error> {
        let core = self.introduction_core()?;
        self.permit(&core, &evidence, &agent, &contact, &trust_introducer)
    }

    pub(super) fn handle_introduction_evidence(
        &self,
        api::op::IntroductionEvidence { request }: api::op::IntroductionEvidence,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            if !matches!(
                self.respond(core, handle, Response::Receive)?,
                ResponseStatus::Waiting
            ) {
                return Err(missing_introduction());
            }
            result(api::IntroductionValue {
                value: text::hex(
                    &airc_proto::encode(handle.evidence()).map_err(api::Error::internal)?,
                ),
            })
        })
    }

    /// Answers `introduction_private` while holding the daemon state.
    fn introduction_private(
        &self,
        api::op::IntroductionPrivate {
            request,
            root,
            passphrase,
            action,
        }: api::op::IntroductionPrivate,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            self.private_identity_action(core, handle, &root, passphrase.into(), action)
        })
    }

    pub(super) fn handle_introduction_accept(
        &self,
        api::op::IntroductionAccept {
            request,
            trust_introducer,
            permission: proof,
            share_route_hints,
        }: api::op::IntroductionAccept,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            let permission = permission(proof.as_deref())?;
            let trusted = text::parse_identity(&trust_introducer)
                .ok_or_else(|| api::Error::argument("introducer identity"))?;
            answered(matches!(
                self.accept(
                    core,
                    handle,
                    &trusted,
                    ContactChoice::Primary,
                    permission.as_ref(),
                    share_route_hints,
                )?,
                ResponseStatus::Decision(_)
            ))
        })
    }

    pub(super) fn handle_introduction_decline(
        &self,
        api::op::IntroductionDecline { request }: api::op::IntroductionDecline,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            answered(matches!(
                self.respond(core, handle, Response::Decline)?,
                ResponseStatus::Decision(_)
                    | ResponseStatus::Withdrawing(_)
                    | ResponseStatus::RefusalPending
                    | ResponseStatus::Acknowledged(_)
            ))
        })
    }

    pub(super) fn handle_introduction_dismiss(
        &self,
        api::op::IntroductionDismiss { request }: api::op::IntroductionDismiss,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            answered(matches!(
                self.respond(core, handle, Response::Dismiss)?,
                ResponseStatus::Closed
            ))
        })
    }

    pub(super) fn handle_introduction_block(
        &self,
        api::op::IntroductionBlock { request }: api::op::IntroductionBlock,
    ) -> Result<Value, api::Error> {
        self.introduction_request(&request, |core, handle| {
            let Core { node, journal, .. } = &mut *core;
            let saved = journal.block_introducer(node, handle);
            self.introduction_result(core, saved)?;
            answered(true)
        })
    }

    /// The route hints this identity would share under a request that
    /// `allowed` them: this daemon's [configured relays](crate::introduction::shared_route_hints),
    /// or none for an agent, whose owner's permission does not cover them
    /// (ADR 0094).
    fn route_hints(&self, core: &Core, allowed: bool) -> Vec<String> {
        if allowed && !agent(core) {
            crate::introduction::shared_route_hints(&self.relays)
        } else {
            Vec::new()
        }
    }

    /// Accepts an introduction request with the chosen contact. With
    /// `share_route_hints`, the participant's consent for this exchange,
    /// the contact carries this daemon's [route hints](Self::route_hints)
    /// when the request allows them (ADR 0094); none on the public relays
    /// or without relays. An agent cannot consent: its owner's permission
    /// does not cover route hints.
    pub(super) fn accept(
        &self,
        core: &mut Core,
        handle: &RecipientRequest,
        trusted: &airc_crypto::PublicKey,
        contact: ContactChoice<'_>,
        permission: Option<&airc_proto::Signed<airc_proto::introduction::Permission>>,
        share_route_hints: bool,
    ) -> Result<ResponseStatus, api::Error> {
        refuse_agent_route_hints(core, share_route_hints)?;
        let route_hints = if share_route_hints {
            self.route_hints(core, handle.request().route_hints)
        } else {
            Vec::new()
        };
        self.respond(
            core,
            handle,
            Response::Accept {
                trusted_introducer: trusted,
                contact,
                permission,
                route_hints: &route_hints,
            },
        )
    }

    /// Recovers the introduction request `reference` names and applies
    /// `respond` to it.
    fn introduction_request(
        &self,
        reference: &str,
        respond: impl FnOnce(&mut Core, &RecipientRequest) -> Result<Value, api::Error>,
    ) -> Result<Value, api::Error> {
        let mut core = self.introduction_core()?;
        let selector: [u8; 48] = (reference.len() == 96)
            .then(|| text::unhex(reference))
            .flatten()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| api::Error::argument("introduction request"))?;
        let row = self
            .introduction_row(&mut core, &selector)?
            .ok_or_else(missing_introduction)?;
        let handle = core
            .node
            .recover_introduction_request(&self.main, &selector, &row)
            .map_err(|_| missing_introduction())?;
        respond(&mut core, &handle)
    }
}

/// Whether the identity is an agent.
fn agent(core: &Core) -> bool {
    core.identity.kind == Some(airc_proto::ParticipantKind::Agent)
}

/// Refuses an agent's consent to share route hints: its owner's
/// permission does not cover them (ADR 0094).
fn refuse_agent_route_hints(core: &Core, share_route_hints: bool) -> Result<(), api::Error> {
    if share_route_hints && agent(core) {
        return Err(api::Error::invalid(
            "an agent cannot share route hints: its owner's permission does not cover them",
        ));
    }
    Ok(())
}

/// The error for an introduction request this daemon does not hold.
fn missing_introduction() -> api::Error {
    api::Error::new(api::code::NOT_FOUND, "no such introduction request")
}

/// The answer to a response to an introduction request: whether it took
/// effect.
fn answered(done: bool) -> Result<Value, api::Error> {
    if !done {
        return Err(api::Error::invalid(
            "introduction request is no longer available",
        ));
    }
    Ok(json!({}))
}
