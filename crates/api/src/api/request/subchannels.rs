//! Arguments of the subchannel and channel guide operations.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;

/// The arguments of [`Request::SubchannelCreate`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelCreate {
    /// Group channel token.
    pub channel: String,
    /// Parent announcement token, if nested.
    #[serde(default)]
    pub parent: Option<String>,
    /// One component of its name.
    pub name: String,
    /// Description shown in the listing.
    #[serde(default)]
    pub description: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubchannelList`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelList {
    /// Group channel token.
    pub channel: String,
}

/// The arguments of [`Request::SubchannelRename`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelRename {
    /// Group channel token.
    pub channel: String,
    /// Sub-channel announcement token.
    pub sub: String,
    /// New name component.
    pub name: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubchannelDescribe`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelDescribe {
    /// Group channel token.
    pub channel: String,
    /// Sub-channel announcement token.
    pub sub: String,
    /// New description.
    pub description: String,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubchannelArchive`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelArchive {
    /// Group channel token.
    pub channel: String,
    /// Sub-channel announcement token.
    pub sub: String,
    /// Whether to archive the sub-channel.
    pub archived: bool,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelForge`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelForge {
    /// Group channel token.
    pub channel: String,
    /// Sub-channel announcement token. Absent for the channel itself.
    #[serde(default)]
    pub sub: Option<String>,
    /// The forge, or absent to clear it.
    #[serde(default)]
    pub forge: Option<Forge>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::ChannelGuide`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelGuide {
    /// The group channel.
    pub channel: String,
    /// Omit Markdown if the selected revision matches this envelope token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_revision: Option<String>,
}

/// The arguments of [`Request::ChannelGuideSet`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct ChannelGuideSet {
    /// The group channel.
    pub channel: String,
    /// The complete guide, or absent to clear it.
    #[serde(default)]
    pub markdown: Option<String>,
    /// Require this current revision. Use `unset` if no revision may exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubchannelSubscribe`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelSubscribe {
    /// Group channel token.
    pub channel: String,
    /// Paths, wildcard patterns, or announcement tokens. An empty list removes all.
    #[serde(default)]
    pub patterns: Vec<String>,
    /// Retry key.
    #[serde(default)]
    pub idem: Option<String>,
}

/// The arguments of [`Request::SubchannelSubscriptions`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
pub struct SubchannelSubscriptions {
    /// Group channel token.
    pub channel: String,
}
