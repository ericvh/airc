//! Arguments of the mailbox and membership revocation operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::MailboxSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MailboxSet {
    /// Group channel token.
    pub channel: String,
    /// Mailbox address token. Only its endpoint identity is used.
    pub addr: String,
    /// Whether the endpoint may receive the channel.
    pub enabled: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::MailboxRegister`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MailboxRegister {
    /// Group channel token.
    pub channel: String,
    /// Mailbox address token.
    pub addr: String,
    /// Verified mailbox peer authentication key; absent to withdraw.
    #[serde(default)]
    pub key: Option<String>,
}

/// The arguments of [`Request::MailboxRetry`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct MailboxRetry {
    /// Group channel token.
    pub channel: String,
    /// Mailbox address token. Only its endpoint identity is used.
    pub addr: String,
}

/// The arguments of [`Request::PushRegister`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct PushRegister {
    /// Push handle from the push gateway of this device's application;
    /// absent to withdraw. The daemon keeps it until it stops, so the
    /// application gives it again after each start.
    #[serde(default)]
    pub handle: Option<String>,
}

/// The arguments of [`Request::ChannelRevokePlan`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRevokePlan {
    /// Identity whose admissions to list.
    pub identity: String,
}

/// The arguments of [`Request::ChannelRevokeBatch`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelRevokeBatch {
    /// Identity to remove.
    pub identity: String,
    /// Admissions from the preview.
    pub targets: Vec<MembershipRevocationTarget>,
}
