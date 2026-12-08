//! Local file I/O for the attachment commands.

use airc_daemon::api::{self, Request};
use airc_daemon::text;
use airc_proto::limits::MAX_BLOB_BYTES;
use serde_json::{Value, json};

use crate::args::{AttachArgs, DownloadArgs};
use crate::files;
use crate::output::{Failure, Output, field, printable, typed, written};

pub(crate) fn attach(
    args: AttachArgs,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let bytes = files::read_bounded(
        &args.file,
        MAX_BLOB_BYTES,
        "attachment file",
        "attachment exceeds 4 MiB",
    )?;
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
    files::save_hex(
        &args.file,
        &result.data,
        result.attachment.size,
        "attachment",
    )?;
    let path = args.file.display().to_string();
    Ok(Output {
        text: format!("Saved attachment to {}", printable(&path)),
        plain: Some(field(&path)),
        value: json!({ "attachment": result.attachment, "path": path }),
    })
}
