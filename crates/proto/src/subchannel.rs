//! Control entries for named subdivisions of a group channel.

use airc_crypto::SuiteId;
use serde::{Deserialize, Serialize};

use crate::encoding::check_max;
use crate::{Error, MsgId, Result, limits};

/// One field of a sub-channel that an administrator can change.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SubChange {
    /// Replace the name component.
    Rename(String),
    /// Replace the description.
    Describe(String),
    /// Archive or reopen the sub-channel.
    Archive(bool),
    /// Set or clear the forge whose references the sub-channel links.
    /// Without one, the parent's applies, then the channel's.
    /// Admins only. Envelope version 20 and later.
    Forge(Option<ForgeLink>),
}

/// One field of the channel itself that an administrator can change.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChannelChange {
    /// Set or clear the forge whose references the main stream and its
    /// sub-channels link.
    Forge(Option<ForgeLink>),
    /// Publish the whole channel guide, or clear it with `None`.
    Guide(Option<String>),
}

/// A forge hosting service.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ForgeProvider {
    /// GitHub, or GitHub Enterprise Server.
    Github,
    /// GitLab.
    Gitlab,
}

/// The forge that a conversation's issue, change request and commit
/// references point to. Readers build each link locally from these fields.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ForgeLink {
    /// The service, which fixes the shape of each link.
    pub provider: ForgeProvider,
    /// Web address under which repositories are found, such as
    /// `https://github.com`.
    pub base_url: String,
    /// Default repository, `owner/name` (on GitLab with any nested groups),
    /// for references that name none.
    pub repository: Option<String>,
}

impl ForgeLink {
    /// Checks the address and repository without resolving either.
    pub fn validate(&self) -> Result<()> {
        check_max(
            "forge address",
            limits::MAX_FORGE_URL_BYTES,
            self.base_url.len(),
        )?;
        let rest = self
            .base_url
            .strip_prefix("https://")
            .or_else(|| self.base_url.strip_prefix("http://"))
            .ok_or(Error::Invalid("forge address is not HTTP or HTTPS"))?;
        let host = rest.split('/').next().unwrap_or_default();
        if host.is_empty()
            || !self
                .base_url
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'?' | b'#' | b'@' | b'\\'))
        {
            return Err(Error::Invalid("forge address is not a plain base address"));
        }
        if let Some(repository) = &self.repository {
            check_max(
                "forge repository",
                limits::MAX_FORGE_URL_BYTES,
                repository.len(),
            )?;
            if !valid_repository(self.provider, repository) {
                return Err(Error::Invalid("invalid forge repository"));
            }
        }
        Ok(())
    }
}

/// Whether `name` is a repository path of the provider: two components on
/// GitHub, two or more on GitLab, each of ASCII letters, digits, `-`, `_`
/// and `.`, and none `.` or `..`.
pub fn valid_repository(provider: ForgeProvider, name: &str) -> bool {
    let mut count = 0;
    for part in name.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || !part
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.'))
        {
            return false;
        }
        count += 1;
    }
    count >= 2 && (provider == ForgeProvider::Gitlab || count == 2)
}

/// An encrypted control entry announcing a sub-channel or editing its state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SubOp {
    /// Creates a sub-channel whose identity is the envelope ID.
    Create {
        /// Parent sub-channel, or no parent for a top-level name.
        parent: Option<MsgId>,
        /// One name component.
        name: String,
        /// Description shown in the listing.
        description: String,
    },
    /// Changes one field relative to a prior revision of that field.
    Edit {
        /// Sub-channel being edited.
        sub: MsgId,
        /// Its announcement or an earlier edit to this field.
        previous: MsgId,
        /// The change to apply.
        change: SubChange,
    },
    /// Changes one field of the channel relative to a prior revision of
    /// that field. Admins only. Envelope version 20 and later.
    Channel {
        /// An earlier change to this field, or none for the first.
        previous: Option<MsgId>,
        /// The change to apply.
        change: ChannelChange,
    },
}

/// Checks one component of a sub-channel name: one character or more,
/// each a lower-case ASCII letter, a digit, `-`, or `_`, and at most
/// [`limits::MAX_NAME_BYTES`].
pub fn validate_sub_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(Error::Invalid("invalid sub-channel name"));
    }
    check_max("sub-channel name", limits::MAX_NAME_BYTES, name.len())
}

impl SubOp {
    /// Whether only an administrator may write this entry.
    pub fn admin_only(&self) -> bool {
        matches!(
            self,
            Self::Channel { .. }
                | Self::Edit {
                    change: SubChange::Forge(_),
                    ..
                }
        )
    }

    pub(crate) fn validate(&self, suite: SuiteId) -> Result<()> {
        let references = match self {
            Self::Create {
                parent,
                name,
                description,
            } => {
                validate_sub_name(name)?;
                check_max(
                    "sub-channel description",
                    limits::MAX_ABOUT_BYTES,
                    description.len(),
                )?;
                [parent.as_ref(), None]
            }
            Self::Edit {
                sub,
                previous,
                change,
            } => {
                match change {
                    SubChange::Rename(name) => validate_sub_name(name)?,
                    SubChange::Describe(description) => check_max(
                        "sub-channel description",
                        limits::MAX_ABOUT_BYTES,
                        description.len(),
                    )?,
                    SubChange::Archive(_) => {}
                    SubChange::Forge(forge) => forge.iter().try_for_each(ForgeLink::validate)?,
                }
                [Some(sub), Some(previous)]
            }
            Self::Channel { previous, change } => {
                match change {
                    ChannelChange::Forge(forge) => {
                        forge.iter().try_for_each(ForgeLink::validate)?;
                    }
                    ChannelChange::Guide(text) => check_max(
                        "channel guide",
                        limits::MAX_CHANNEL_GUIDE_BYTES,
                        text.as_ref().map_or(0, String::len),
                    )?,
                }
                [previous.as_ref(), None]
            }
        };
        crate::ids::check_refs(
            references.into_iter().flatten(),
            suite,
            "sub-channel reference uses another suite",
        )
    }
}
