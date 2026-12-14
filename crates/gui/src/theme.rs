use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock};

use egui::{
    Color32 as Color, Context, FontId, Frame, Margin, RichText, Stroke, TextStyle,
    ecolor::HsvaGamma, vec2,
};

pub(crate) const BACKGROUND: Color = Color::from_rgb(21, 21, 24);
pub(crate) const RAIL: Color = Color::from_rgb(23, 23, 27);
pub(crate) const SIDEBAR: Color = Color::from_rgb(28, 28, 32);
pub(crate) const TOOLBAR: Color = Color::from_rgb(34, 34, 39);
/// The strip of actions over a message: a warm grey, and its outline.
pub(crate) const ACTIONS: Color = Color::from_rgb(41, 39, 37);
pub(crate) const ACTIONS_BORDER: Color = Color::from_rgb(66, 62, 58);
pub(crate) const SURFACE: Color = Color::from_rgb(37, 37, 43);
pub(crate) const HOVER: Color = Color::from_rgb(47, 47, 54);
pub(crate) const MESSAGE_HOVER: Color = Color::from_rgb(26, 26, 30);
pub(crate) const MESSAGE_TARGET: Color = Color::from_rgb(31, 31, 36);
pub(crate) const BORDER: Color = Color::from_rgb(58, 58, 66);
pub(crate) const TEXT: Color = Color::from_rgb(237, 237, 241);
/// Running text in messages, a little dimmer than the author and headings.
pub(crate) const PROSE: Color = Color::from_rgb(222, 222, 229);
/// A faint wash that also shows on task cards and highlighted rows.
pub(crate) const INLINE_CODE: Color = Color::from_rgba_premultiplied(12, 12, 12, 12);
pub(crate) const MUTED: Color = Color::from_rgb(174, 174, 185);
/// Text that stands in for content, such as the hint of an empty field.
pub(crate) const PLACEHOLDER: Color = Color::from_rgb(122, 122, 134);
/// The line above the first message not read yet.
pub(crate) const NEW: Color = Color::from_rgb(201, 117, 86);
pub(crate) const WARNING: Color = Color::from_rgb(240, 192, 134);
pub(crate) const ERROR: Color = Color::from_rgb(245, 157, 166);

/// Colours of code by TextMate scope. Strings and insertions take the
/// accent.
pub(crate) fn syntax() -> [(&'static str, Color); 7] {
    [
        ("comment", MUTED),
        ("string", accent()),
        ("keyword, storage", Color::from_rgb(215, 182, 245)),
        ("constant, invalid", WARNING),
        ("entity.name, support", Color::from_rgb(153, 203, 250)),
        ("variable.parameter, markup.deleted", ERROR),
        ("markup.inserted", accent()),
    ]
}

/// The colours that follow the accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    /// The colour the palette derives from.
    pub source: Color,
    /// The accent, at [`Tone::Mark`]: selection marks, links, count badges.
    pub accent: Color,
    /// Shared by every control and two-tone icon in this palette.
    surface: Color,
    /// Text and marks drawn on the accent.
    pub on_accent: Color,
    /// The fill of a selected row, at [`Tone::Wash`].
    pub selected: Color,
    /// Marks drawn on [`Palette::selected`]: the accent.
    pub on_selected: Color,
    /// An informational banner.
    pub info: Color,
    /// The outline of an informational banner.
    pub info_border: Color,
    /// The mark beside a saved message.
    pub message_mark: Color,
}

/// How much more saturated than the mint accent a derived accent may be: a
/// vivid choice becomes a pastel that stays legible on the dark surfaces.
const SATURATION_GAIN: f32 = 1.6;

impl Default for Palette {
    fn default() -> Self {
        Self::from_accent(Self::default_source())
    }
}

impl Palette {
    pub(crate) fn default_source() -> Color {
        let [r, g, b] = crate::preferences::Accent::default()
            .colour()
            .expect("the default accent has a fixed colour");
        Color::from_rgb(r, g, b)
    }

    /// The original mint palette, also the basis for retinting.
    pub(crate) const MINT: Self = Self {
        source: Color::from_rgb(151, 219, 195),
        accent: Color::from_rgb(151, 219, 195),
        surface: Color::from_rgb(85, 125, 111),
        on_accent: Color::from_rgb(18, 36, 31),
        selected: Color::from_rgb(39, 61, 56),
        on_selected: Color::from_rgb(151, 219, 195),
        info: Color::from_rgb(31, 42, 39),
        info_border: Color::from_rgb(52, 72, 66),
        message_mark: Color::from_rgb(78, 94, 91),
    };

    /// The palette of an accent chosen as `source`: its accent and the fill
    /// of a selection are `source` at [`Tone::Mark`] and [`Tone::Wash`], so
    /// they are as bright in every accent. The faint tints of banners and
    /// of dark text on the accent are those of [`Palette::MINT`] passed
    /// through [`retint`]. Mint keeps the colours of earlier versions,
    /// which lie within 2.5 units of CIE lightness of its tones.
    pub(crate) fn from_accent(source: Color) -> Self {
        if source == Self::MINT.source {
            return Self::MINT;
        }
        let mint = Self::MINT;
        let mark = Tone::Mark.of(source);
        Self {
            source,
            accent: mark,
            surface: Tone::Surface.of(source),
            on_accent: retint(mint.on_accent, source),
            selected: Tone::Wash.of(source),
            on_selected: mark,
            info: retint(mint.info, source),
            info_border: retint(mint.info_border, source),
            message_mark: retint(mint.message_mark, source),
        }
    }

    /// The accent at `tone`.
    #[cfg(test)]
    pub(crate) fn tone(self, tone: Tone) -> Color {
        tone.of(self.source)
    }

    /// The fill of a control that is on or chosen: [`Tone::Surface`].
    pub(crate) fn surface(self) -> Color {
        self.surface
    }
}

/// Contrast [`Tone::Wash`] keeps with [`SURFACE`], the lightest panel it
/// lies on: enough to see a selected row, little enough to stay a
/// background, and [`TEXT`] on it keeps more than 9:1.
const WASH_CONTRAST: f32 = 1.4;
/// Share of the chosen colour's saturation [`Tone::Wash`] keeps. At the
/// luminance of a background a fully saturated colour reads as a deep navy,
/// plum, or brown; half of it reads as a tint of the panel, as mint's does.
const WASH_CHROMA: f32 = 0.5;
/// Contrast white keeps with [`Tone::Surface`]. WCAG asks 4.5 of text; the
/// margin covers rounding to eight bits.
const SURFACE_CONTRAST: f32 = 4.6;
/// Contrast [`Tone::Mark`] keeps with [`Tone::Wash`], the lightest fill
/// text in the accent is read on: WCAG's enhanced level for text.
const MARK_CONTRAST: f32 = 7.0;

/// A shade of the accent, named for what it is used for. Each is the
/// chosen colour's chromaticity at one relative luminance, the same for
/// every accent, set by the contrast its use needs. Equal luminance is
/// equal CIE lightness: fills of one tone look equally bright beside each
/// other and whichever accent is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// The background of a selected row or pill. [`WASH_CONTRAST`] above
    /// [`SURFACE`]; [`TEXT`] on it keeps more than 9:1.
    Wash,
    /// The fill of a control that is on or chosen (a switch, the chosen
    /// segment, the primary button) and the fill of an outlined glyph. The
    /// lightest tone white keeps [`SURFACE_CONTRAST`] on; it keeps 3:1
    /// with every panel, as WCAG asks of a control.
    Surface,
    /// Text and marks in the accent, and the fill of what must stand out
    /// with dark text on it, such as a count badge. [`MARK_CONTRAST`] above
    /// [`Tone::Wash`], so also above every panel.
    Mark,
}

impl Tone {
    /// The tones from darkest to lightest.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 3] = [Self::Wash, Self::Surface, Self::Mark];

    /// The relative luminance of the tone.
    pub(crate) fn luminance(self) -> f32 {
        // The luminance that keeps `ratio` with a darker `under`.
        let above = |ratio: f32, under: f32| ratio * (under + 0.05) - 0.05;
        match self {
            Self::Wash => above(WASH_CONTRAST, luminance(SURFACE)),
            Self::Surface => 1.05 / SURFACE_CONTRAST - 0.05,
            Self::Mark => above(MARK_CONTRAST, Self::Wash.luminance()),
        }
    }

    /// `source` at this tone. Its linear channels are scaled by one factor,
    /// which scales the luminance and keeps the chromaticity. A tone the
    /// most saturated form of `source` cannot reach is reached by mixing
    /// that form with white. A black `source` gives a grey.
    pub(crate) fn of(self, source: Color) -> Color {
        let target = self.luminance();
        let [r, g, b, _] = source.to_array();
        let channels = [r, g, b].map(linear);
        let peak = channels.into_iter().fold(0.0, f32::max);
        if peak <= f32::EPSILON {
            return Color::from_gray(encode(target));
        }
        let light = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let full = channels.map(|channel| channel / peak);
        let reach = light(full);
        let channels = if target <= reach {
            full.map(|channel| channel * target / reach)
        } else {
            let white = (target - reach) / (1.0 - reach);
            full.map(|channel| channel + (1.0 - channel) * white)
        };
        // Towards the grey of the same luminance: the luminance, and so
        // every contrast set by it, stays; only the saturation falls.
        let channels = if self == Self::Wash {
            channels.map(|channel| target + (channel - target) * WASH_CHROMA)
        } else {
            channels
        };
        let [r, g, b] = channels.map(encode);
        Color::from_rgb(r, g, b)
    }
}

/// A channel of sRGB as linear light, from 0 to 1.
fn linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light from 0 to 1 as a channel of sRGB.
fn encode(light: f32) -> u8 {
    let c = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Relative luminance of an sRGB colour, as WCAG 2 defines it.
pub(crate) fn luminance(colour: Color) -> f32 {
    let [r, g, b, _] = colour.to_array();
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// WCAG 2 contrast ratio between two colours, from 1 to 21.
pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// A colour of the mint family moved to the accent `source`: it takes the
/// hue of `source` and keeps its own brightness and alpha; its saturation is
/// scaled by how saturated `source` is next to the mint accent, up to
/// [`SATURATION_GAIN`]. A grey `source` gives greys.
pub(crate) fn retint(mint: Color, source: Color) -> Color {
    let source = HsvaGamma::from(source);
    let gain = (source.s / HsvaGamma::from(Palette::MINT.source).s).min(SATURATION_GAIN);
    let [r, g, b, a] = mint.to_srgba_unmultiplied();
    let colour = HsvaGamma::from(Color::from_rgb(r, g, b));
    let [r, g, b, _] = Color::from(HsvaGamma {
        h: source.h,
        s: (colour.s * gain).min(1.0),
        v: colour.v,
        a: 1.0,
    })
    .to_array();
    Color::from_rgba_unmultiplied(r, g, b, a)
}

static PALETTE: LazyLock<RwLock<Palette>> = LazyLock::new(RwLock::default);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The palette in use.
pub(crate) fn palette() -> Palette {
    *PALETTE.read().unwrap_or_else(PoisonError::into_inner)
}

/// Uses `palette` from now on. Returns whether it differs from the palette
/// in use; when it does, [`generation`] advances.
pub(crate) fn set_palette(palette: Palette) -> bool {
    let mut current = PALETTE.write().unwrap_or_else(PoisonError::into_inner);
    if *current == palette {
        return false;
    }
    *current = palette;
    GENERATION.fetch_add(1, Ordering::Relaxed);
    true
}

/// A number that changes whenever the palette does: layouts that hold
/// colours of the palette are kept for one generation.
pub(crate) fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The accent.
pub(crate) fn accent() -> Color {
    palette().accent
}

/// The fill of a selected row or control.
pub(crate) fn selected_fill() -> Color {
    palette().selected
}

/// Marks drawn on [`selected_fill`]: the accent.
pub(crate) fn on_selected() -> Color {
    palette().on_selected
}

/// An informational banner: the toolbar grey with a tint of the accent.
pub(crate) fn info_fill() -> Color {
    palette().info
}

/// The outline of an informational banner.
pub(crate) fn info_border() -> Color {
    palette().info_border
}

/// The mark beside a saved message.
pub(crate) fn message_mark() -> Color {
    palette().message_mark
}

pub(crate) use crate::typography::bold_family;

/// Sets the fonts, colors, and spacing of `ctx`, following the typography
/// stored in it.
pub(crate) fn install(ctx: &Context) {
    let typography = crate::typography::Typography::get(ctx);
    ctx.set_fonts(typography.fonts());
    let [body, button, small, title] = typography.interface();
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.global_style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(PLACEHOLDER);
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = 12.into();
    // egui's default shadows are too faint to see against BACKGROUND.
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 2,
        color: Color::from_black_alpha(160),
    };
    visuals.window_shadow = egui::Shadow {
        offset: [0, 12],
        blur: 28,
        spread: 4,
        color: Color::from_black_alpha(170),
    };
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.text_edit_bg_color = Some(BACKGROUND);
    visuals.selection.bg_fill = selected_fill();
    visuals.selection.stroke = Stroke::new(1.0_f32, accent());
    visuals.hyperlink_color = accent();
    visuals.warn_fg_color = WARNING;
    // Buttons and other clickable controls show the pointing hand.
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.error_fg_color = ERROR;
    for (widget, background, border) in [
        (&mut visuals.widgets.inactive, SURFACE, BORDER),
        (&mut visuals.widgets.hovered, HOVER, MUTED),
        (&mut visuals.widgets.active, selected_fill(), on_selected()),
        (&mut visuals.widgets.open, HOVER, BORDER),
    ] {
        widget.bg_fill = background;
        widget.weak_bg_fill = background;
        widget.bg_stroke = Stroke::new(1.0_f32, border);
        widget.fg_stroke.color = TEXT;
        widget.corner_radius = 6.into();
    }
    style.visuals = visuals;
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(title));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(body));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(small));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(button));
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::monospace(crate::typography::monospaced(body)),
    );
    style.spacing.item_spacing = vec2(8.0, 7.0);
    style.spacing.interact_size.y = 27.0;
    style.spacing.button_padding = vec2(9.0, 4.0);
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    ctx.set_global_style(style);
}

pub(crate) fn panel(color: Color, horizontal: i8, vertical: i8) -> Frame {
    Frame::new()
        .fill(color)
        .inner_margin(Margin::symmetric(horizontal, vertical))
}

pub(crate) fn caption(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(MUTED)
}

pub(crate) fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).strong().color(Color::WHITE))
        .fill(accent_surface())
        .stroke(Stroke::NONE)
}

/// The fill of a control that is on or chosen: [`Palette::surface`] of the
/// palette in use. What sits on it is white.
pub(crate) fn accent_surface() -> Color {
    palette().surface()
}

/// The fill of an element that must stand out, such as a count badge, and
/// the colour of text on it: the accent, [`Tone::Mark`], with dark text.
pub(crate) fn strong() -> (Color, Color) {
    let palette = palette();
    (palette.accent, palette.on_accent)
}

/// A button of an action that stops or removes something: the tint and
/// outline of a selected control, in the colour of errors.
pub(crate) fn danger(ui: &mut egui::Ui, text: &str) -> egui::Response {
    tinted(
        ui,
        text,
        ERROR,
        [
            ((64, 36, 41), (150, 92, 100)),
            ((88, 46, 53), (205, 128, 138)),
            ((106, 54, 62), (245, 157, 166)),
        ],
    )
}

type Rgb = (u8, u8, u8);

/// A button with a fill and an outline for each of its states: at rest,
/// under the pointer, and pressed.
fn tinted(ui: &mut egui::Ui, text: &str, label: Color, states: [(Rgb, Rgb); 3]) -> egui::Response {
    ui.scope(|ui| {
        // A fill given to the button itself would not change under the
        // pointer, so the states are set where the button reads them.
        let widgets = &mut ui.visuals_mut().widgets;
        let [rest, hovered, pressed] = states;
        for (state, (fill, outline)) in [
            (&mut widgets.inactive, rest),
            (&mut widgets.hovered, hovered),
            (&mut widgets.active, pressed),
        ] {
            state.weak_bg_fill = Color::from_rgb(fill.0, fill.1, fill.2);
            let outline = Color::from_rgb(outline.0, outline.1, outline.2);
            state.bg_stroke = Stroke::new(1.0_f32, outline);
            state.expansion = 0.0;
        }
        ui.button(RichText::new(text).color(label))
    })
    .inner
}

pub(crate) fn role(role: airc_api::api::Role) -> &'static str {
    use airc_api::api::Role;
    match role {
        Role::Admin => "Admin",
        Role::Operator => "Operator",
        Role::Writer => "Writer",
        Role::Reader => "Reader",
    }
}

/// Keeps peer text inert, including bidirectional controls and line separators.
pub(crate) fn literal(text: &str, multiline: bool) -> String {
    escape(text, multiline, false).into_owned()
}

/// [`literal`], borrowing `text` when it needs no change.
pub(crate) fn literal_text(text: &str, multiline: bool) -> Cow<'_, str> {
    escape(text, multiline, false)
}

/// Keeps tabs and line breaks in code copied to the clipboard.
pub(crate) fn code_text(text: &str) -> String {
    escape(text, true, true).into_owned()
}

fn escape(text: &str, multiline: bool, tabs: bool) -> Cow<'_, str> {
    // Between a space and a tilde, or an allowed control.
    let printable = |byte: u8| {
        (byte.wrapping_sub(b' ') < 95) | (multiline & (byte == b'\n')) | (tabs & (byte == b'\t'))
    };
    // Whole blocks are tested without an early exit or a short-circuit,
    // which the compiler turns into vector compares.
    let (blocks, rest) = text.as_bytes().as_chunks::<16>();
    let plain = blocks
        .iter()
        .all(|block| block.iter().fold(true, |all, &byte| all & printable(byte)))
        && rest.iter().all(|&byte| printable(byte));
    if plain {
        return Cow::Borrowed(text);
    }
    // Runs of characters that stay are copied whole.
    let mut output = String::with_capacity(text.len());
    let mut kept = 0;
    for (at, c) in text.char_indices() {
        let replacement = match c {
            c if c.is_ascii() && printable(c as u8) => continue,
            '\n' | '\t' => ' ',
            c if airc_api::text::acts(c) => '\u{fffd}',
            _ => continue,
        };
        output.push_str(&text[kept..at]);
        output.push(replacement);
        kept = at + c.len_utf8();
    }
    output.push_str(&text[kept..]);
    Cow::Owned(output)
}

pub(crate) use airc_api::text::short;

/// A key or token with its middle left out, for a pane wide enough for more
/// than [`short`]: its first 16 and last 8 bytes.
pub(crate) fn abbreviate(value: &str) -> String {
    if value.len() > 26
        && let (Some(start), Some(end)) = (value.get(..16), value.get(value.len() - 8..))
    {
        format!("{start}…{end}")
    } else {
        value.to_owned()
    }
}

/// `show` of the first `chars` characters of `text`, with an ellipsis when
/// that cuts `text`.
pub(crate) fn cut_chars(text: &str, chars: usize, show: impl FnOnce(&str) -> String) -> String {
    let end = text
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(at, _)| at);
    ellipsis(text, end, show)
}

/// `show` of the longest prefix of `text` within `bytes` bytes, with an
/// ellipsis when that cuts `text`.
pub(crate) fn cut_bytes(text: &str, bytes: usize, show: impl FnOnce(&str) -> String) -> String {
    ellipsis(text, text.floor_char_boundary(bytes.min(text.len())), show)
}

fn ellipsis(text: &str, end: usize, show: impl FnOnce(&str) -> String) -> String {
    let mut shown = show(&text[..end]);
    if end < text.len() {
        shown.push('…');
    }
    shown
}

/// A participant's escaped name, else the short form of its key.
pub(crate) fn display_name(name: Option<&str>, key: &str) -> String {
    name.map_or_else(|| short(key).to_owned(), |name| literal(name, false))
}

/// A channel's escaped name after `# `, else the short form of its key.
pub(crate) fn channel_label(name: Option<&str>, key: &str) -> String {
    name.map_or_else(
        || short(key).to_owned(),
        |name| format!("# {}", literal(name, false)),
    )
}

pub(crate) fn timestamp(ms: u64) -> Option<jiff::Timestamp> {
    jiff::Timestamp::from_millisecond(i64::try_from(ms).ok()?).ok()
}

/// `text` laid out on one line of at most `width` points, cut with an
/// ellipsis. Keys and tokens in it are set in the monospace font.
pub(crate) fn single_line(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = crate::identifiers::styled(text, font, color);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// Shows the pointing hand over every enabled area that takes clicks only
/// and that chose no cursor of its own. Called once the frame is laid out.
/// `interact_cursor` covers egui's own buttons; the areas this client
/// draws itself are covered here.
pub(crate) fn pointer(ctx: &egui::Context) {
    if ctx.output(|output| output.cursor_icon) != egui::CursorIcon::Default {
        return;
    }
    let hovered: Vec<egui::Id> =
        ctx.interaction_snapshot(|snapshot| snapshot.hovered.iter().copied().collect());
    let clickable = hovered.into_iter().any(|id| {
        ctx.read_response(id).is_some_and(|response| {
            // An area that also takes drags is a surface, such as the
            // body of a modal window and the dimmed area behind it,
            // and not a control.
            response.enabled() && response.sense.senses_click() && !response.sense.senses_drag()
        })
    });
    if clickable {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

#[cfg(test)]
mod tests {
    use super::{Cow, abbreviate, code_text, literal, literal_text, pointer};

    #[test]
    fn an_abbreviation_keeps_the_prefix_and_suffix() {
        assert_eq!(
            abbreviate("0001:8df7bd84a30b767c724b786afc6cb807178cf4c3bce18729348dec563c53e9c4"),
            "0001:8df7bd84a30…3c53e9c4"
        );
        assert_eq!(abbreviate("msg:1234"), "msg:1234");
    }

    #[test]
    fn the_pointing_hand_shows_over_clickable_areas_without_a_cursor_of_their_own() {
        let cursor = |sense: egui::Sense, own: Option<egui::CursorIcon>| {
            let ctx = egui::Context::default();
            let at = egui::pos2(20.0, 20.0);
            let mut shown = egui::CursorIcon::Default;
            // The first frame places the area; a later one finds the
            // pointer over it.
            for _ in 0..3 {
                let input = egui::RawInput {
                    events: vec![egui::Event::PointerMoved(at)],
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(40.0, 40.0));
                    let response = ui.interact(rect, egui::Id::unique("area"), sense);
                    if let Some(own) = own {
                        response.on_hover_cursor(own);
                    }
                    pointer(ui.ctx());
                });
                output.textures_delta.clear();
                shown = output.platform_output.cursor_icon;
            }
            shown
        };
        assert_eq!(
            cursor(egui::Sense::click(), None),
            egui::CursorIcon::PointingHand
        );
        assert_eq!(
            cursor(egui::Sense::hover(), None),
            egui::CursorIcon::Default
        );
        assert_eq!(
            cursor(egui::Sense::click_and_drag(), None),
            egui::CursorIcon::Default
        );
        assert_eq!(
            cursor(egui::Sense::click(), Some(egui::CursorIcon::Text)),
            egui::CursorIcon::Text
        );
    }

    #[test]
    fn literals_keep_normal_text_and_escape_directional_controls() {
        assert_eq!(literal("plain ASCII\ntext", true), "plain ASCII\ntext");
        assert_eq!(literal("first\nsecond\tword", false), "first second word");
        assert_eq!(
            literal("any \u{202e} text \u{1b}", true),
            "any \u{fffd} text \u{fffd}"
        );
        assert_eq!(literal("👩\u{200d}💻", true), "👩\u{200d}💻");
        assert_eq!(
            literal("é\u{2028}ü\tx\n\u{7f}", false),
            "é\u{fffd}ü x \u{fffd}"
        );
        assert_eq!(code_text("a\tb\n\u{202e}ç"), "a\tb\n\u{fffd}ç");
        let long = "plain text of more than sixteen bytes";
        assert!(matches!(literal_text(long, false), Cow::Borrowed(text) if text == long));
    }
}
