//! Pictures and statuses of participants, shared by every view of a frame.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::imaging;
use crate::theme::{BACKGROUND, MUTED, TEXT, literal};
use airc_api::api::StatusText;
use airc_proto::limits::MAX_AVATAR_BYTES;
use egui::{
    Align2, Color32, Context, CornerRadius, FontId, Id, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, vec2,
};

/// Side of the square avatar that is published, in pixels.
const AVATAR_SIDE: u32 = 128;
/// Largest side of a received avatar that is decoded.
const MAX_RECEIVED_SIDE: u32 = 1024;

/// Pictures and statuses by identity, for the channel in view and for the
/// local identity.
#[derive(Clone, Default)]
pub(crate) struct People {
    pub group: Option<String>,
    pub channels: HashMap<String, String>,
    pub paths: HashMap<String, String>,
    /// Only canonical subscription paths resolve by name. A losing
    /// announcement can still have a display name in `paths`.
    pub subchannels: HashMap<String, String>,
    pub roles: HashMap<String, &'static str>,
    pub faces: HashMap<String, TextureHandle>,
    pub statuses: HashMap<String, StatusText>,
    /// What a glance shows of each participant beyond picture and status.
    pub glances: HashMap<String, crate::participant::Glance>,
    /// Display names of cards read from group channels, by identity.
    pub names: HashMap<String, String>,
    /// The identity the workspace acts as.
    pub me: Option<String>,
}

impl People {
    pub fn subchannel(&self, channel: &str, token: &str) -> Option<crate::daemon::Stream> {
        if self.group.as_deref() != Some(channel) {
            return None;
        }
        let id = if token.starts_with("msg:") && self.paths.contains_key(token) {
            token
        } else {
            self.subchannels
                .get(token.strip_prefix('#').unwrap_or(token))?
        };
        Some(crate::daemon::Stream {
            channel: channel.into(),
            sub: Some(id.into()),
        })
    }

    pub fn location(&self, channel: &str, sub: Option<&str>) -> String {
        let label = match sub {
            Some(sub) => self
                .paths
                .get(sub)
                .filter(|_| self.group.as_deref() == Some(channel))
                .map_or_else(|| crate::theme::short(sub), String::as_str),
            None => self
                .channels
                .get(channel)
                .map_or_else(|| crate::theme::short(channel), String::as_str),
        };
        format!("#{}", literal(label, false))
    }

    fn id() -> Id {
        Id::unique("people")
    }

    /// Makes `people` what later frames paint.
    pub fn store(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(self)));
    }

    pub fn get(ctx: &Context) -> Arc<Self> {
        ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))
            .unwrap_or_default()
    }
}

/// The name shown for the identity of a pasted token, escaped: the
/// display name of a card read in a channel, which is preferred, else the
/// token's signed name marked unverified. None without either.
pub(crate) fn token_name(card: Option<&str>, token: Option<&str>) -> Option<String> {
    match (card, token) {
        (Some(card), _) => Some(literal(card, false)),
        (None, Some(token)) => Some(unverified(token, "from the token")),
        (None, None) => None,
    }
}

/// `name`, escaped, marked as an unverified claim from `source`.
pub(crate) fn unverified(name: &str, source: &str) -> String {
    format!("{} · {source}, unverified", literal(name, false))
}

/// The identity of a pasted token as a caption shows it, escaped: its
/// [`token_name`], from the cards of `ctx` and the token's signed name
/// `signed`, beside its short key; the short key alone without a name.
pub(crate) fn token_caption(ctx: &Context, identity: &str, signed: Option<&str>) -> String {
    let key = crate::theme::short(identity);
    token_name(
        People::get(ctx).names.get(identity).map(String::as_str),
        signed,
    )
    .map_or_else(|| key.to_owned(), |name| format!("{name} · {key}"))
}

/// Reads an image file, crops it to a centred square, and encodes it within
/// the protocol's avatar limit: PNG when it fits, else JPEG.
pub(crate) fn prepare(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = path
        .metadata()
        .map_err(|error| format!("Could not read the image: {error}"))?;
    if !metadata.is_file() || metadata.len() > 32 * 1024 * 1024 {
        return Err("Choose an image file up to 32 MiB.".into());
    }
    let bytes =
        std::fs::read(path).map_err(|error| format!("Could not read the image: {error}"))?;
    let image = imaging::decode_full(&bytes)
        .ok_or("Choose a PNG, JPEG, GIF, WebP, BMP, ICO, or TIFF image.")?;
    imaging::encode(&imaging::square(image, AVATAR_SIDE), MAX_AVATAR_BYTES)
}

/// Decodes an avatar into a texture. Bytes from other participants are
/// untrusted: dimensions are bounded before decoding.
pub(crate) fn texture(ctx: &Context, bytes: &[u8]) -> Option<TextureHandle> {
    if bytes.len() > MAX_AVATAR_BYTES {
        return None;
    }
    let image = imaging::decode_bounded(bytes, MAX_RECEIVED_SIDE)?;
    let image = imaging::preview_pixels(image, (AVATAR_SIDE, AVATAR_SIDE));
    Some(ctx.load_texture("avatar", image, TextureOptions::LINEAR))
}

/// A muted color derived from an identity, the same on every device.
pub(crate) fn tint(identity: &str) -> Color32 {
    let hash = identity
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    let hue = (hash % 360) as f32 / 360.0;
    let color: Color32 = egui::ecolor::Hsva::new(hue, 0.42, 0.52, 1.0).into();
    color
}

/// Up to two initials of a display name, or the first character of the
/// key when there is no name.
pub(crate) fn initials(name: Option<&str>, identity: &str) -> String {
    let from_name: String = name
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|word| word.chars().find(|ch| ch.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if !from_name.is_empty() {
        return from_name;
    }
    identity
        .rsplit(':')
        .next()
        .and_then(|key| key.chars().next())
        .map_or_else(|| "?".to_owned(), |ch| ch.to_uppercase().collect())
}

/// Paints the avatar of `identity` in `rect`: its picture, else its
/// initials on its color.
pub(crate) fn avatar(ui: &Ui, rect: Rect, identity: &str, name: Option<&str>) {
    let people = People::get(ui.ctx());
    paint(ui, rect, people.faces.get(identity), identity, name);
}

/// Paints a picture, or initials on the identity's color.
pub(crate) fn paint(
    ui: &Ui,
    rect: Rect,
    face: Option<&TextureHandle>,
    identity: &str,
    name: Option<&str>,
) {
    let radius = CornerRadius::same((rect.width() * 0.22).round() as u8);
    if let Some(texture) = face {
        egui::Image::new(texture)
            .corner_radius(radius)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, radius, tint(identity));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initials(name, identity),
            FontId::new(rect.height() * 0.42, crate::theme::bold_family()),
            TEXT,
        );
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, Color32::from_white_alpha(18)),
        StrokeKind::Inside,
    );
}

/// The status of `identity`, if it has one.
pub(crate) fn status(ctx: &Context, identity: &str) -> Option<StatusText> {
    People::get(ctx).statuses.get(identity).cloned()
}

/// The status as one line: emoji and text.
pub(crate) fn status_line(status: &StatusText) -> String {
    let text = crate::theme::literal(&status.text, false);
    match &status.emoji {
        Some(emoji) if text.is_empty() => emoji.clone(),
        Some(emoji) => format!("{emoji} {text}"),
        None => text,
    }
}

/// Paints `emoji` at the lower-right corner of the avatar in `avatar`, on a
/// disc of the background color. Its size follows the avatar's.
pub(crate) fn status_badge(ui: &Ui, avatar: Rect, emoji: &str) {
    let side = (avatar.width() * 0.38).clamp(12.0, 19.0).round();
    let center = avatar.right_bottom() - vec2(side * 0.18, side * 0.18);
    ui.painter().circle_filled(center, side * 0.62, BACKGROUND);
    crate::emoji::paint(
        ui,
        Rect::from_center_size(center, vec2(side, side)),
        emoji,
        TEXT,
    );
}

/// Where [`byline`] placed its parts.
pub(crate) struct Byline {
    /// The square left for the avatar; empty without one.
    pub avatar: Rect,
    /// The title as painted.
    pub title: Rect,
}

/// Gap between an avatar and the text beside it.
const BYLINE_GAP: f32 = 10.0;
/// Gap between the title and the detail line.
const BYLINE_LEADING: f32 = 2.0;

/// Lays out an avatar of side `avatar` (0 for none) beside a title and one
/// detail line, each cut to one line, and centres both vertically in
/// `rect`. Paints the text and returns where the avatar and title go; the
/// caller paints the avatar, so it chooses the picture and the badge.
pub(crate) fn byline(
    ui: &Ui,
    rect: Rect,
    avatar: f32,
    title: &str,
    title_font: FontId,
    detail: &str,
) -> Byline {
    let face = Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - avatar / 2.0),
        vec2(avatar, avatar),
    );
    let left = rect.left()
        + if avatar > 0.0 {
            avatar + BYLINE_GAP
        } else {
            0.0
        };
    let width = rect.right() - left;
    let title = crate::theme::single_line(ui, title, title_font, TEXT, width);
    let detail = crate::theme::single_line(ui, detail, FontId::proportional(12.0), MUTED, width);
    let height = title.size().y + BYLINE_LEADING + detail.size().y;
    let top = rect.center().y - height / 2.0;
    let title_rect = Rect::from_min_size(egui::pos2(left, top), title.size());
    let detail_at = egui::pos2(left, title_rect.bottom() + BYLINE_LEADING);
    ui.painter().galley(title_rect.min, title, TEXT);
    ui.painter().galley(detail_at, detail, MUTED);
    Byline {
        avatar: face,
        title: title_rect,
    }
}

/// Width taken by a status emoji painted after a name.
pub(crate) const EMOJI_SIDE: f32 = 15.0;

/// Paints a status emoji with its top-left corner at `at`, and shows the
/// status on hover.
pub(crate) fn inline_status(ui: &Ui, at: Pos2, id: Id, status: &StatusText) -> f32 {
    let Some(emoji) = &status.emoji else {
        return 0.0;
    };
    let rect = Rect::from_min_size(at, vec2(EMOJI_SIDE, EMOJI_SIDE));
    crate::emoji::paint(ui, rect, emoji, TEXT);
    let line = status_line(status);
    ui.interact(rect, id, egui::Sense::hover())
        .on_hover_text(line);
    EMOJI_SIDE + 6.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;

    #[test]
    fn a_card_name_is_preferred_to_a_token_name_which_is_unverified() {
        assert_eq!(
            token_name(None, Some("Ada\u{202e}")).unwrap(),
            "Ada\u{fffd} · from the token, unverified"
        );
        assert_eq!(token_name(Some("Ada L."), Some("Ada")).unwrap(), "Ada L.");
        assert_eq!(token_name(None, None), None);
    }

    #[test]
    fn initials_come_from_the_name_else_the_key() {
        assert_eq!(initials(Some("Ada Lovelace"), "0001:ab"), "AL");
        assert_eq!(initials(Some("  bob  "), "0001:ab"), "B");
        assert_eq!(initials(Some("Eve von Neumann"), "0001:ab"), "EV");
        assert_eq!(initials(None, "0001:cd12"), "C");
        assert_eq!(initials(Some("🙂"), "0001:ef"), "E");
    }

    #[test]
    fn a_large_picture_becomes_a_small_square_within_the_limit() {
        let mut image = image::RgbImage::new(900, 600);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgb([
                (x * 7 % 251) as u8,
                (y * 13 % 241) as u8,
                ((x ^ y) % 239) as u8,
            ]);
        }
        let encoded = imaging::encode(
            &imaging::square(DynamicImage::ImageRgb8(image), AVATAR_SIDE),
            MAX_AVATAR_BYTES,
        )
        .unwrap();
        assert!(encoded.len() <= MAX_AVATAR_BYTES, "{}", encoded.len());
        assert!(airc_proto::AvatarFormat::detect(&encoded).is_some());
        let decoded = image::load_from_memory(&encoded).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (128, 128));
    }

    #[test]
    fn tints_are_stable_and_differ_between_identities() {
        assert_eq!(tint("0001:aa"), tint("0001:aa"));
        assert_ne!(tint("0001:aa"), tint("0001:ab"));
    }
}
