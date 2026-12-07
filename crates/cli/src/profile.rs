//! Avatars, statuses, and the profile.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use airc_daemon::api::{self, Request};
use airc_daemon::text;
use airc_proto::AvatarFormat;
use airc_proto::limits::MAX_AVATAR_BYTES;
use serde_json::{Value, json};

use crate::args::{CardCommand, ProfileCommand, StatusArgs, StatusCommand};
use crate::files;
use crate::output::{
    Failure, Output, failure, field, label, list, list_field, now_ms, optional, printable, records,
    short, typed, utc, written, yes,
};

/// Reads an avatar file: at most 16 KiB of PNG, JPEG, or WebP. Hexadecimal.
fn read_avatar(path: &Path) -> Result<String, Failure> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_AVATAR_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|e| failure("invalid_argument", format!("cannot read avatar file: {e}")))?;
    if bytes.len() > MAX_AVATAR_BYTES {
        return Err(failure(
            "invalid_argument",
            "avatar exceeds 16 KiB; use a smaller image",
        ));
    }
    if AvatarFormat::detect(&bytes).is_none() {
        return Err(failure(
            "invalid_argument",
            "avatar must be a PNG, JPEG, or WebP image",
        ));
    }
    Ok(text::hex(&bytes))
}

/// Saves the avatar of an identity's card to a new file.
fn save_avatar(
    channel: String,
    identity: String,
    file: PathBuf,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let value = call(Request::AvatarGet { channel, identity })?;
    let avatar: api::AvatarData = typed(&value)?;
    let bytes = text::unhex(&avatar.data)
        .filter(|bytes| bytes.len() as u64 == avatar.info.bytes)
        .ok_or_else(|| failure("connection_failed", "unexpected avatar data"))?;
    files::write_new(&file, &bytes)
        .map_err(|error| failure("invalid_argument", format!("cannot save avatar: {error}")))?;
    let path = file.display().to_string();
    Ok(Output {
        plain: Some(field(&path)),
        text: format!(
            "Saved {} bytes of {} to {}",
            avatar.info.bytes,
            format_name(avatar.info.format),
            printable(&path)
        ),
        value: json!({
            "identity": avatar.identity,
            "format": avatar.info.format,
            "bytes": avatar.info.bytes,
            "token": avatar.info.token,
            "file": path,
        }),
    })
}

fn format_name(format: api::AvatarFormat) -> &'static str {
    match format {
        api::AvatarFormat::Png => "png",
        api::AvatarFormat::Jpeg => "jpeg",
        api::AvatarFormat::Webp => "webp",
    }
}

fn status_in(args: StatusArgs) -> api::StatusText {
    api::StatusText {
        emoji: args.emoji,
        text: args.text,
        until_ms: args
            .expires_in
            .map(|seconds| now_ms().saturating_add(seconds.saturating_mul(1000))),
    }
}

/// The status as one line of text: emoji, text, and expiry.
fn status_line(status: &api::StatusText) -> String {
    let mut parts: Vec<String> = status
        .emoji
        .iter()
        .chain(std::iter::once(&status.text))
        .filter(|part| !part.is_empty())
        .map(|part| printable(part))
        .collect();
    if let Some(until) = status.until_ms {
        parts.push(format!("until {}", utc(until)));
    }
    parts.join(" ")
}

fn status_fields(status: Option<&api::StatusText>) -> Vec<String> {
    vec![
        optional(
            status
                .and_then(|status| status.emoji.as_deref())
                .map(field)
                .as_deref(),
        ),
        field(status.map_or("", |status| status.text.as_str())),
        optional(
            status
                .and_then(|status| status.until_ms)
                .map(|until| until.to_string())
                .as_deref(),
        ),
    ]
}

pub(crate) fn status(
    command: StatusCommand,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    match command {
        StatusCommand::Set {
            channel,
            status,
            idem,
        } => {
            let status = status_in(status);
            if status.is_clear() {
                return Err(failure(
                    "invalid_argument",
                    "give a status text or --emoji; 'airc status clear' clears it",
                ));
            }
            written(
                "Set the status with",
                call(Request::StatusSet {
                    channel,
                    status,
                    idem: idem.idem,
                })?,
            )
        }
        StatusCommand::Clear { channel, idem } => written(
            "Cleared the status with",
            call(Request::StatusSet {
                channel,
                status: api::StatusText::default(),
                idem: idem.idem,
            })?,
        ),
        StatusCommand::List { channel } => {
            let value = call(Request::StatusList { channel })?;
            let statuses: Vec<api::MemberStatus> = list(&value, "statuses")?;
            Ok(Output {
                plain: records(statuses.iter().map(|status| {
                    let mut fields = vec![status.identity.clone(), status.owner.clone()];
                    fields.extend(status_fields(Some(&status.status)));
                    fields.push(status.timestamp_ms.to_string());
                    fields.push(yes(status.me).to_owned());
                    fields
                })),
                text: statuses
                    .iter()
                    .map(|status| format!("{}  {}", status.identity, status_line(&status.status)))
                    .collect::<Vec<_>>()
                    .join("\n"),
                value,
            })
        }
    }
}

fn profile_output(value: Value) -> Result<Output, Failure> {
    let state: api::ProfileState = typed(&value)?;
    let mut lines = Vec::new();
    match &state.card {
        Some(card) => {
            lines.push(format!(
                "{}  {}",
                label(&card.display_name),
                card.kind
                    .map_or("kind of the delegation", |kind| match kind {
                        api::Kind::Human => "human",
                        api::Kind::Agent => "agent",
                    })
            ));
            if let Some(model) = &card.model {
                lines.push(format!("  model: {}", label(model)));
            }
            if !card.skills.is_empty() {
                lines.push(format!("  skills: {}", label(&card.skills.join(", "))));
            }
            if !card.about.is_empty() {
                lines.push(format!("  {}", printable(&card.about)));
            }
            if let Some(avatar) = &card.avatar {
                lines.push(format!("  avatar: {} bytes", avatar.len() / 2));
            }
        }
        None => lines.push("No card set".to_owned()),
    }
    lines.push(match &state.status {
        Some(status) => format!("Status: {}", status_line(status)),
        None => "No status".to_owned(),
    });
    lines.push(format!(
        "Published in {} {}, {} pending",
        state.published,
        if state.published == 1 {
            "channel"
        } else {
            "channels"
        },
        state.pending
    ));
    let card = state.card.as_ref();
    let mut fields = vec![
        field(card.map_or("", |card| card.display_name.as_str())),
        optional(card.and_then(|card| card.kind).map(|kind| match kind {
            api::Kind::Human => "human",
            api::Kind::Agent => "agent",
        })),
        optional(
            card.and_then(|card| card.model.as_deref())
                .map(field)
                .as_deref(),
        ),
        card.map_or_else(String::new, |card| crate::output::list_field(&card.skills)),
        field(card.map_or("", |card| card.about.as_str())),
        yes(card.is_some_and(|card| card.avatar.is_some())).to_owned(),
    ];
    fields.extend(status_fields(state.status.as_ref()));
    fields.push(state.published.to_string());
    fields.push(state.pending.to_string());
    Ok(Output {
        plain: records([fields]),
        text: lines.join("\n"),
        value,
    })
}

pub(crate) fn profile(
    command: ProfileCommand,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let request = match command {
        ProfileCommand::Show => Request::ProfileGet,
        ProfileCommand::Set {
            name,
            kind,
            model,
            skill,
            about,
            avatar,
        } => Request::ProfileSet {
            card: api::ProfileCard {
                display_name: name,
                kind: kind.map(Into::into),
                model,
                skills: skill,
                about,
                avatar: avatar.as_deref().map(read_avatar).transpose()?,
            },
        },
        ProfileCommand::Status(status) => {
            let status = status_in(status);
            if status.is_clear() {
                return Err(failure(
                    "invalid_argument",
                    "give a status text or --emoji; 'airc profile clear-status' clears it",
                ));
            }
            Request::ProfileStatus { status }
        }
        ProfileCommand::ClearStatus => Request::ProfileStatus {
            status: api::StatusText::default(),
        },
    };
    profile_output(call(request)?)
}

pub(crate) fn card(
    command: CardCommand,
    call: impl FnOnce(Request) -> Result<Value, Failure>,
) -> Result<Output, Failure> {
    let kind = |card: &api::Card| format!("{:?}", card.kind).to_lowercase();
    let card_text = |card: &api::Card| {
        let mut lines = vec![format!(
            "{}  {}{}  {}",
            label(&card.display_name),
            kind(card),
            if card.kind_verified {
                format!(" of {}", short(&card.owner))
            } else {
                " (own claim)".to_owned()
            },
            card.identity
        )];
        if let Some(model) = &card.model {
            lines.push(format!("  model: {}", label(model)));
        }
        if !card.skills.is_empty() {
            lines.push(format!("  skills: {}", label(&card.skills.join(", "))));
        }
        if !card.about.is_empty() {
            lines.push(format!("  {}", printable(&card.about)));
        }
        if let Some(avatar) = &card.avatar {
            lines.push(format!(
                "  avatar: {}, {} bytes",
                format_name(avatar.format),
                avatar.bytes
            ));
        }
        lines.join("\n")
    };
    let card_fields = |card: &api::Card| {
        vec![
            card.identity.clone(),
            card.owner.clone(),
            kind(card),
            yes(card.kind_verified).to_owned(),
            field(&card.display_name),
            optional(card.model.as_deref()),
            list_field(&card.skills),
            field(&card.about),
        ]
    };
    match command {
        CardCommand::Set {
            channel,
            name,
            kind,
            model,
            skill,
            about,
            avatar,
            idem,
        } => written(
            "Published the card with",
            call(Request::CardSet {
                channel,
                display_name: name,
                kind: kind.map(Into::into),
                model,
                skills: skill,
                about,
                avatar: avatar.as_deref().map(read_avatar).transpose()?,
                idem: idem.idem,
            })?,
        ),
        CardCommand::Avatar {
            channel,
            identity,
            file,
        } => save_avatar(channel, identity, file, call),
        CardCommand::List { channel } => {
            let value = call(Request::CardList { channel })?;
            let cards: Vec<api::Card> = list(&value, "cards")?;
            Ok(Output {
                plain: records(cards.iter().map(card_fields)),
                text: cards.iter().map(card_text).collect::<Vec<_>>().join("\n"),
                value,
            })
        }
        CardCommand::Show { channel, identity } => {
            let value = call(Request::CardList { channel })?;
            let cards: Vec<api::Card> = list(&value, "cards")?;
            let position = cards
                .iter()
                .position(|card| card.identity == identity)
                .ok_or_else(|| failure("not_found", "that identity has no card in the channel"))?;
            Ok(Output {
                plain: records([card_fields(&cards[position])]),
                text: card_text(&cards[position]),
                value: value["cards"][position].clone(),
            })
        }
    }
}
