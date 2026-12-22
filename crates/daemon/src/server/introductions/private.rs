//! Local-only operations. Owner approval never crosses the introduction route.
use super::{Core, RecipientRequest, ResponseStatus, Shared, api, node_error, now, result, text};
use airc_proto::{Signed, decode_strict, encode, introduction::Permission};
use secrecy::SecretString;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

pub(super) fn permission(encoded: Option<&str>) -> Result<Option<Signed<Permission>>, api::Error> {
    encoded
        .map(|s| {
            text::unhex(s)
                .and_then(|b| decode_strict(&b).ok())
                .ok_or_else(|| api::Error::argument("owner permission"))
        })
        .transpose()
}

impl Shared {
    pub(in crate::server) async fn handle_introduction_private(
        self: &Arc<Self>,
        request: api::op::IntroductionPrivate,
    ) -> Result<Value, api::Error> {
        let shared = self.clone();
        tokio::task::spawn_blocking(move || shared.introduction_private(request))
            .await
            .map_err(api::Error::internal)?
    }

    pub(super) fn permit(
        &self,
        core: &Core,
        evidence: &str,
        agent: &str,
        contact: &str,
        trusted: &str,
    ) -> Result<Value, api::Error> {
        let identity = |s: &str| {
            text::parse_identity(s).ok_or_else(|| api::Error::argument("signing identity"))
        };
        let signed = text::unhex(evidence)
            .and_then(|bytes| decode_strict(&bytes).ok())
            .ok_or_else(|| api::Error::argument("signed introduction request"))?;
        let request = RecipientRequest::new(signed, &identity(agent)?, core.node.registry())
            .map_err(node_error)?;
        let permit = core
            .node
            .permit_introduction(
                &self.main,
                &request,
                identity(contact)?,
                &identity(trusted)?,
                now(),
            )
            .map_err(node_error)?;
        result(api::IntroductionValue {
            value: text::hex(&encode(&permit).map_err(api::Error::internal)?),
        })
    }

    pub(super) fn private_identity_action(
        &self,
        core: &mut Core,
        handle: &RecipientRequest,
        root: &str,
        passphrase: SecretString,
        action: api::PrivateIntroduction,
    ) -> Result<Value, api::Error> {
        use crate::introduction::{install_private_handoff, provision_private_identity};
        use api::PrivateIntroduction::*;
        let root = Path::new(root);
        if !root.is_absolute() {
            return Err(api::Error::argument("absolute private root"));
        }
        let failure = |core: &mut Core, error| {
            if matches!(error, crate::introduction::ProvisionError::Journal(_)) {
                self.fail_journal(core);
                return super::journal_failed();
            }
            api::Error::invalid(
                "cannot open private introduction identity. Check the private directory, passphrase and delivery status",
            )
        };
        if matches!(action, Install) {
            let paths = install_private_handoff(
                &mut core.journal,
                &mut core.node,
                &self.main,
                &handle.journal_key(),
                root,
                &passphrase,
                now(),
            )
            .map_err(|e| failure(core, e))?;
            return result(api::IntroductionValue {
                value: paths.dir.display().to_string(),
            });
        }
        let consent = match action {
            Accept {
                trust_introducer,
                permission: proof,
                share_route_hints,
            } => {
                let trusted = text::parse_identity(&trust_introducer)
                    .filter(|k| k == &handle.request().introducer)
                    .ok_or_else(|| api::Error::argument("introducer identity"))?;
                // Before a private identity is reserved for a refused choice.
                super::refuse_agent_route_hints(core, share_route_hints)?;
                Some((trusted, permission(proof.as_deref())?, share_route_hints))
            }
            Prepare => None,
            Install => unreachable!(),
        };
        let participant = provision_private_identity(
            &mut core.journal,
            &mut core.node,
            handle,
            root,
            &passphrase,
            now(),
        )
        .map_err(|e| failure(core, e))?;
        if let Some((trusted, proof, share_route_hints)) = consent {
            let status = self.accept(
                core,
                handle,
                &trusted,
                participant.choice(),
                proof.as_ref(),
                share_route_hints,
            )?;
            if !matches!(status, ResponseStatus::Decision(_)) {
                return Err(api::Error::invalid("introduction no longer available"));
            }
        }
        result(api::IntroductionValue {
            value: text::identity(participant.identity()),
        })
    }
}
