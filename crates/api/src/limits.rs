//! The protocol limits a client checks before it sends a request.

pub use airc_proto::limits::MAX_CHANNEL_GUIDE_BYTES;
pub use airc_proto::limits::{
    MAX_AVATAR_BYTES, MAX_BLOB_BYTES, MAX_HISTORY_ARCHIVE_BYTES, MAX_HISTORY_ARCHIVE_PART_BYTES,
    MAX_LABEL_BYTES, MAX_MIGRATION_TRANSFER_BYTES,
};
