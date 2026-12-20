//! Avatars, statuses, and the profile.

use std::path::{Path, PathBuf};

use airc_api::api::{self, Request};
use airc_api::limits::MAX_AVATAR_BYTES;
use airc_api::text;
use airc_proto::AvatarFormat;
use serde_json::{Value, json};

use super::Session;
use crate::args::{
    CardArgs, CardCommand, ParticipantCommand, ProfileCommand, StatusArgs, StatusCommand,
};
use crate::files;
use crate::output::{
    Failure, Output, failure, field, label, list, list_field, now_ms, optional, optional_num,
    printable, records, short, typed, utc, written, yes,
};

/// Reads an avatar file: at most 16 KiB of PNG, JPEG, or WebP. Hexadecimal.
fn read_avatar(path: &Path) -> Result<String, Failure> {
    let bytes = files::read_bounded(
        path,
        MAX_AVATAR_BYTES,
        "avatar file",
        "avatar exceeds 16 KiB; use a smaller image",
    )?;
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
    session: &Session,
) -> Result<Output, Failure> {
    let value = session.call(Request::AvatarGet(api::op::AvatarGet { channel, identity }))?;
    let avatar: api::AvatarData = typed(&value)?;
    files::save_hex(&file, &avatar.data, avatar.info.bytes, "avatar")?;
    let path = file.display().to_string();
    Ok(Output {
        plain: Some(field(&path)),
        text: format!(
            "Saved {} bytes of {} to {}",
            avatar.info.bytes,
            api::name(&avatar.info.format),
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

/// The lines of a card that follow its first: model, skills, and
/// description, each when present.
fn card_details(lines: &mut Vec<String>, model: Option<&str>, skills: &[String], about: &str) {
    if let Some(model) = model {
        lines.push(format!("  model: {}", label(model)));
    }
    if !skills.is_empty() {
        lines.push(format!("  skills: {}", label(&skills.join(", "))));
    }
    if !about.is_empty() {
        lines.push(format!("  {}", printable(about)));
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
        optional_num(status.and_then(|status| status.until_ms)),
    ]
}

pub(super) fn status(command: StatusCommand, session: &Session) -> Result<Output, Failure> {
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
                session.call(Request::StatusSet(api::op::StatusSet {
                    channel,
                    status,
                    idem: idem.idem,
                }))?,
            )
        }
        StatusCommand::Clear { channel, idem } => written(
            "Cleared the status with",
            session.call(Request::StatusSet(api::op::StatusSet {
                channel,
                status: api::StatusText::default(),
                idem: idem.idem,
            }))?,
        ),
        StatusCommand::List { channel } => {
            let value = session.call(Request::StatusList(api::op::StatusList { channel }))?;
            let statuses: Vec<api::MemberStatus> = list(&value, "statuses")?;
            Ok(Output::listing(
                value,
                &statuses,
                |status| {
                    let mut fields = vec![status.identity.clone(), status.owner.clone()];
                    fields.extend(status_fields(Some(&status.status)));
                    fields.push(status.timestamp_ms.to_string());
                    fields.push(yes(status.me).to_owned());
                    fields
                },
                |status| format!("{}  {}", status.identity, status_line(&status.status)),
                None,
            ))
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
                card.kind.map_or_else(
                    || "kind of the delegation".to_owned(),
                    |kind| api::name(&kind)
                )
            ));
            card_details(&mut lines, card.model.as_deref(), &card.skills, &card.about);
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
        optional(
            card.and_then(|card| card.kind)
                .map(|kind| api::name(&kind))
                .as_deref(),
        ),
        optional(
            card.and_then(|card| card.model.as_deref())
                .map(field)
                .as_deref(),
        ),
        card.map_or_else(String::new, |card| list_field(&card.skills)),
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

pub(super) fn profile(command: ProfileCommand, session: &Session) -> Result<Output, Failure> {
    let request = match command {
        ProfileCommand::Show => Request::ProfileGet,
        ProfileCommand::Set(card) => Request::ProfileSet(api::op::ProfileSet {
            card: profile_card(card)?,
        }),
        ProfileCommand::Status(status) => {
            let status = status_in(status);
            if status.is_clear() {
                return Err(failure(
                    "invalid_argument",
                    "give a status text or --emoji; 'airc profile clear-status' clears it",
                ));
            }
            Request::ProfileStatus(api::op::ProfileStatus { status })
        }
        ProfileCommand::ClearStatus => Request::ProfileStatus(api::op::ProfileStatus {
            status: api::StatusText::default(),
        }),
    };
    profile_output(session.call(request)?)
}

pub(super) fn card(command: CardCommand, session: &Session) -> Result<Output, Failure> {
    let kind = |card: &api::Card| api::name(&card.kind);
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
        card_details(&mut lines, card.model.as_deref(), &card.skills, &card.about);
        if let Some(avatar) = &card.avatar {
            lines.push(format!(
                "  avatar: {}, {} bytes",
                api::name(&avatar.format),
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
            card,
            idem,
        } => {
            let api::ProfileCard {
                display_name,
                kind,
                model,
                skills,
                about,
                avatar,
            } = profile_card(card)?;
            written(
                "Published the card with",
                session.call(Request::CardSet(api::op::CardSet {
                    channel,
                    display_name,
                    kind,
                    model,
                    skills,
                    about,
                    avatar,
                    idem: idem.idem,
                }))?,
            )
        }
        CardCommand::Avatar {
            channel,
            identity,
            file,
        } => save_avatar(channel, identity, file, session),
        CardCommand::List { channel } => {
            let value = session.call(Request::CardList(api::op::CardList { channel }))?;
            let cards: Vec<api::Card> = list(&value, "cards")?;
            Ok(Output::listing(value, &cards, card_fields, card_text, None))
        }
        CardCommand::Show { channel, identity } => {
            let value = session.call(Request::CardGet(api::op::CardGet { channel, identity }))?;
            let card: api::Card = typed(&value)?;
            Ok(Output {
                plain: records([card_fields(&card)]),
                text: card_text(&card),
                value,
            })
        }
    }
}

pub(super) fn participant(
    command: ParticipantCommand,
    session: &Session,
) -> Result<Output, Failure> {
    let ParticipantCommand::Show { identity } = command;
    let value = session.call(Request::ParticipantGet(api::op::ParticipantGet {
        identity,
    }))?;
    let participant: api::Participant = typed(&value)?;
    Ok(Output {
        plain: records([participant_fields(&participant)]),
        text: participant_text(&participant),
        value,
    })
}

/// A named identity: its name, if any, and its key.
fn participant_link(link: &api::ParticipantLink) -> String {
    match &link.name {
        Some(name) => format!("{}  {}", label(name), link.identity),
        None => link.identity.clone(),
    }
}

fn participant_text(participant: &api::Participant) -> String {
    let you = if participant.me { "  (you)" } else { "" };
    let mut lines = vec![match &participant.card {
        Some(card) => format!(
            "{}  {}  {}{you}",
            label(&card.display_name),
            api::name(&card.kind),
            participant.identity
        ),
        None => format!("{}{you}", participant.identity),
    }];
    if participant.channels.is_empty() && participant.direct.is_none() {
        lines.push("  No shared channel holds anything about this identity".to_owned());
        return lines.join("\n");
    }
    if let Some(card) = &participant.card {
        card_details(&mut lines, card.model.as_deref(), &card.skills, &card.about);
    }
    if participant.owner.identity != participant.identity {
        let kind = participant
            .kind
            .map_or("member", airc_api::api::AssertedKind::as_str);
        lines.push(format!(
            "  {kind} of {}",
            participant_link(&participant.owner)
        ));
    }
    if let Some(issuer) = &participant.issuer {
        let until = participant
            .expires_ms
            .map_or_default(|ms| format!(" until {}", utc(ms)));
        lines.push(format!("  sub of {}{until}", participant_link(issuer)));
    }
    if let Some(status) = &participant.status {
        lines.push(format!("  status: {}", status_line(status)));
    }
    if let Some(direct) = &participant.direct {
        lines.push(format!("  direct: {direct}"));
    }
    for shared in &participant.channels {
        let name = shared
            .name
            .as_deref()
            .map_or_else(|| "(not synced)".to_owned(), label);
        let place = shared.member.map_or_else(
            || "former member".to_owned(),
            |member| {
                let permanent = if member.permanent { ", permanent" } else { "" };
                format!(
                    "{}, {} history{permanent}",
                    api::name(&member.role),
                    api::name(&member.history)
                )
            },
        );
        lines.push(format!("  in {name}  {place}  {}", shared.channel));
    }
    for sub in &participant.subs {
        let name = sub
            .name
            .as_deref()
            .map_or_else(String::new, |name| format!("{}  ", label(name)));
        let until = sub
            .expires_ms
            .map_or_default(|ms| format!(" until {}", utc(ms)));
        lines.push(format!(
            "  issued {name}{} in {}{until}",
            sub.identity, sub.channel
        ));
    }
    lines.join("\n")
}

fn participant_fields(participant: &api::Participant) -> Vec<String> {
    let card = participant.card.as_ref();
    let mut fields = vec![
        participant.identity.clone(),
        participant.owner.identity.clone(),
        optional(participant.kind.map(airc_api::api::AssertedKind::as_str)),
        field(card.map_or("", |card| card.display_name.as_str())),
    ];
    fields.extend(status_fields(participant.status.as_ref()));
    fields.extend([
        optional(
            participant
                .issuer
                .as_ref()
                .map(|issuer| issuer.identity.as_str()),
        ),
        optional_num(participant.expires_ms),
        optional(participant.direct.as_deref()),
        list_field(
            &participant
                .channels
                .iter()
                .map(|shared| shared.channel.clone())
                .collect::<Vec<_>>(),
        ),
        list_field(
            &participant
                .subs
                .iter()
                .map(|sub| sub.identity.clone())
                .collect::<Vec<_>>(),
        ),
        yes(participant.me).to_owned(),
    ]);
    fields
}

/// The card `card` states, its avatar read from its file.
fn profile_card(card: CardArgs) -> Result<api::ProfileCard, Failure> {
    Ok(api::ProfileCard {
        display_name: card.name,
        kind: card.kind.map(Into::into),
        model: card.model,
        skills: card.skill,
        about: card.about,
        avatar: card.avatar.as_deref().map(read_avatar).transpose()?,
    })
}
