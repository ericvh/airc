//! Local file I/O for the attachment commands.

use std::fs::File;
use std::io::Read;

use airc_daemon::api::{self, Request};
use airc_daemon::text;
use airc_proto::limits::MAX_BLOB_BYTES;
use serde_json::{Value, json};

use crate::args::{AttachArgs, DownloadArgs};
use crate::files;
use crate::output::{Failure, Output, failure, field, printable, typed, written};

pub(crate) fn attach(
    args: AttachArgs,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let mut bytes = Vec::new();
    File::open(&args.file)
        .and_then(|file| file.take(MAX_BLOB_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| {
            failure(
                "invalid_argument",
                format!("cannot read attachment file: {e}"),
            )
        })?;
    if bytes.len() > MAX_BLOB_BYTES {
        return Err(failure("invalid_argument", "attachment exceeds 4 MiB"));
    }
    let name = args
        .file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    written(
        "Attached",
        call(Request::MessageAttach {
            channel: args.channel,
            sub: args.sub,
            text: args.text,
            reply_to: args.reply_to,
            data: text::hex(&bytes),
            media_type: args.media_type,
            name,
            idem: args.idem.idem,
        })?,
    )
}

pub(crate) fn download(
    args: DownloadArgs,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let value = call(Request::AttachmentGet {
        channel: args.channel,
        message: args.message,
        blob: args.blob,
        wait_ms: Some(args.wait.saturating_mul(1000)),
    })?;
    let result: api::AttachmentData = typed(&value)?;
    let bytes = text::unhex(&result.data)
        .filter(|bytes| bytes.len() as u64 == result.attachment.size)
        .ok_or_else(|| failure("connection_failed", "unexpected attachment data"))?;
    files::write_new(&args.file, &bytes).map_err(|error| {
        failure(
            "invalid_argument",
            format!("cannot save attachment: {error}"),
        )
    })?;
    let path = args.file.display().to_string();
    Ok(Output {
        text: format!("Saved attachment to {}", printable(&path)),
        plain: Some(field(&path)),
        value: json!({ "attachment": result.attachment, "path": path }),
    })
}
