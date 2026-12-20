//! Browser administration over the trusted local connection.
use airc_api::{
    api::{Request, op},
    text,
};
use airc_web::Token;
use serde_json::Value;

use super::Session;
use crate::args::WebCommand;
use crate::output::Mode;
use crate::output::{Failure, Output, failure, list, utc};

pub(super) fn execute(
    command: WebCommand,
    session: &Session,
    mode: Mode,
) -> Result<Output, Failure> {
    let invalid = || failure("connection_failed", "invalid browser registration response");
    match command {
        WebCommand::Issue {
            identity,
            origin,
            ttl,
            replace,
        } => {
            if mode != Mode::Json {
                eprintln!(
                    "This login includes all chat readable by this helper since admission. All its clients share one author identity. Use a dedicated helper for separate attribution."
                );
            }
            if mode == Mode::Quiet {
                return Err(failure(
                    "invalid_argument",
                    "issuing a private token requires output",
                ));
            }
            let mut token = Token::generate([0; 16])
                .map_err(|_| failure("internal", "login key generation failed"))?;
            let public_key = token
                .public()
                .map_err(|_| failure("internal", "login verification key unavailable"))?;
            let mut value = session.call(Request::WebIssue(op::WebIssue {
                identity,
                origin: origin.clone(),
                public_key,
                ttl_ms: ttl.map(|s| s.saturating_mul(1000)),
                replace,
            }))?;
            let id = value["id"].as_str().ok_or_else(invalid)?.to_owned();
            token.id = text::parse_idem(&id).ok_or_else(invalid)?.0;
            let expiry = utc(value["expires_ms"].as_u64().ok_or_else(invalid)?);
            let private = token.export();
            value["token"] = Value::String(private.to_string());
            Ok(Output::single(
                value,
                private.to_string(),
                format!(
                    "Login {id} for {origin} until {expiry}\nDeliver privately and verify the address bar before pasting.\n{}",
                    private.as_str()
                ),
            ))
        }
        WebCommand::Revoke { id } => Ok(Output::single(
            session.call(Request::WebRevoke(op::WebRevoke { id }))?,
            "ok".into(),
            "Login revoked".into(),
        )),
        WebCommand::Withdraw { channel } => Ok(Output::single(
            session.call(Request::WebWithdraw(op::WebWithdraw { channel }))?,
            "ok".into(),
            "Guest offer withdrawn".into(),
        )),
        WebCommand::Offer {
            channel,
            origin,
            ttl,
            allow_anonymous: _,
        } => {
            if matches!(mode, Mode::Text | Mode::Plain) {
                eprintln!(
                    "Anyone who reaches this offer can read new group chat. Keep offers disabled on groups used for reviewed public sessions."
                );
            }
            let value = session.call(Request::WebOffer(op::WebOffer {
                channel,
                origin,
                ttl_ms: ttl.saturating_mul(1000),
            }))?;
            let id = value["id"].as_str().ok_or_else(invalid)?.to_owned();
            Ok(Output::single(
                value,
                id.clone(),
                format!("Guest offer {id} enabled"),
            ))
        }
        WebCommand::List => {
            let value = session.call(Request::WebList)?;
            let entries: Vec<Value> = list(&value, "entries")?;
            let row = |e: &Value| {
                ["kind", "id", "channel", "origin"]
                    .map(|k| e[k].as_str().unwrap_or_default().to_owned())
            };
            Ok(Output::listing(
                value,
                &entries,
                |e| row(e).to_vec(),
                |e| row(e).join("  "),
                Some("No browser logins or guest offers."),
            ))
        }
    }
}
