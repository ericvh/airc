//! What a device asks of a mailbox while it is away: a push for channels it
//! names, through the push handle it got from its push gateway.

use serde::{Deserialize, Serialize};

use crate::encoding::family;
use crate::{ChannelId, Error, Result, limits};

family! {
    FRAMES: b"\0AIRC\x0c", 1, limits::MAX_PUSH_FRAME_BYTES, "push registration frame";
}

/// A device's current push registration at one mailbox. It replaces the
/// device's earlier one there. The connection authenticates the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRegistration {
    /// Handle that the push gateway accepts for this device, or none to
    /// withdraw the registration. Opaque to the mailbox.
    pub handle: Option<String>,
    /// Group channels to push for.
    pub channels: Vec<ChannelId>,
}

impl PushRegistration {
    /// Whether the datagram uses the push registration frame family.
    pub fn recognizes(bytes: &[u8]) -> bool {
        FRAMES.recognizes(bytes)
    }

    /// Whether `handle` has the form of a push handle: printable ASCII
    /// without spaces, within the size limit.
    pub fn valid_handle(handle: &str) -> bool {
        !handle.is_empty()
            && handle.len() <= limits::MAX_PUSH_HANDLE_BYTES
            && handle.bytes().all(|byte| byte.is_ascii_graphic())
    }

    /// Encodes the registration as a bounded control datagram.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        FRAMES.encode(self)
    }

    /// Decodes the frame. The receiver checks the sender's membership.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let frame: Self = FRAMES.decode(bytes)?;
        frame.validate()?;
        Ok(frame)
    }

    fn validate(&self) -> Result<()> {
        if self
            .handle
            .as_ref()
            .is_some_and(|handle| !Self::valid_handle(handle))
            || self.channels.len() > limits::MAX_PUSH_CHANNELS
            || self.channels.iter().any(ChannelId::is_direct)
        {
            return Err(Error::Invalid("invalid push registration"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(handle: Option<&str>) -> PushRegistration {
        PushRegistration {
            handle: handle.map(str::to_owned),
            channels: Vec::new(),
        }
    }

    #[test]
    fn a_registration_and_a_withdrawal_keep_their_encoding() {
        let bytes = frame(Some("h1")).to_bytes().unwrap();
        assert_eq!(bytes, b"\0AIRC\x0c\x01\x01\x02h1\x00");
        assert_eq!(
            PushRegistration::from_bytes(&bytes).unwrap(),
            frame(Some("h1"))
        );
        let withdrawal = frame(None).to_bytes().unwrap();
        assert_eq!(withdrawal, b"\0AIRC\x0c\x01\x00\x00");
        assert!(PushRegistration::recognizes(&withdrawal));
    }

    #[test]
    fn a_handle_that_could_change_a_request_is_refused() {
        let long = "h".repeat(limits::MAX_PUSH_HANDLE_BYTES + 1);
        for handle in ["", "a b", "a\r\nb", "é", &long] {
            assert!(frame(Some(handle)).to_bytes().is_err(), "{handle:?}");
        }
        assert!(PushRegistration::from_bytes(b"\0AIRC\x0c\x01\x01\x03a\nb\x00").is_err());
        assert!(PushRegistration::from_bytes(b"\0AIRC\x0c\x02\x00\x00").is_err());
    }
}
