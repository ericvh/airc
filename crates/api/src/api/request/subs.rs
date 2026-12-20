//! Arguments of the sub-identity operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::SubCreate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubCreate {
    /// The channel.
    pub channel: String,
    /// `reader` or `writer`; at most the issuer's role. `writer` when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// `human` or `agent`, for an issuer that is not an agent. An
    /// agent's sub-identity is an agent. `agent` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Lifetime in milliseconds, at most the channel's limit. The
    /// limit when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
    /// Sub-channel paths, wildcard patterns, or announcement tokens the
    /// sub-identity is subscribed to.
    #[serde(default)]
    pub subscribe: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubRenew`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubRenew {
    /// The channel.
    pub channel: String,
    /// The sub-identity.
    pub identity: String,
    /// Lifetime from now in milliseconds, at most the channel's limit.
    /// The limit when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubBind`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubBind {
    /// The local sub-identity to bind.
    pub identity: String,
}
