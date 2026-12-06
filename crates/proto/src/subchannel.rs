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
}

/// Checks one component of a sub-channel name.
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
                }
                [Some(sub), Some(previous)]
            }
        };
        if references
            .into_iter()
            .flatten()
            .any(|id| id.0.suite != suite)
        {
            return Err(Error::Invalid("sub-channel reference uses another suite"));
        }
        Ok(())
    }
}
