use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};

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
    /// The accent: selection marks, links, the primary button.
    pub accent: Color,
    /// Text and marks drawn on the accent.
    pub on_accent: Color,
    /// The fill of a selected row or control.
    pub selected: Color,
    /// Text and marks drawn on [`Palette::selected`].
    pub on_selected: Color,
    /// Whether the accent is light: marks in the accent sit on a dark tinted
    /// fill. A dark accent turns this round: the fill is the accent and the
    /// marks on it are light.
    pub light: bool,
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

impl Palette {
    /// The palette of the default accent.
    pub(crate) const MINT: Self = Self {
        source: Color::from_rgb(151, 219, 195),
        accent: Color::from_rgb(151, 219, 195),
        on_accent: Color::from_rgb(18, 36, 31),
        selected: Color::from_rgb(39, 61, 56),
        on_selected: Color::from_rgb(151, 219, 195),
        light: true,
        info: Color::from_rgb(31, 42, 39),
        info_border: Color::from_rgb(52, 72, 66),
        message_mark: Color::from_rgb(78, 94, 91),
    };

    /// The palette of an accent chosen as `source`.
    ///
    /// A light `source` (relative luminance at least [`LIGHT_ACCENT`]) gives
    /// the colours of [`Palette::MINT`] passed through [`retint`]: a pastel
    /// accent whose marks sit on a dark tinted fill. A dark `source` turns
    /// the contrast round. The accent is `source`, lightened only as far as
    /// [`TEXT_CONTRAST`] against [`SURFACE`] needs; the fill of a selection is
    /// `source` darkened until [`TEXT`] on it reaches [`TEXT_CONTRAST`], and
    /// marks on that fill, and on the accent, are [`TEXT`].
    pub(crate) fn from_accent(source: Color) -> Self {
        if source == Self::MINT.source {
            return Self::MINT;
        }
        let mint = Self::MINT;
        let tints = |selected, accent, on_accent, on_selected, light| Self {
            source,
            accent,
            on_accent,
            selected,
            on_selected,
            light,
            info: retint(mint.info, source),
            info_border: retint(mint.info_border, source),
            message_mark: retint(mint.message_mark, source),
        };
        if luminance(source) >= LIGHT_ACCENT {
            let accent = retint(mint.accent, source);
            return tints(
                retint(mint.selected, source),
                accent,
                retint(mint.on_accent, source),
                accent,
                true,
            );
        }
        let towards = |target: Color, done: &dyn Fn(Color) -> bool| {
            (0..=50)
                .map(|step| source.lerp_to_gamma(target, step as f32 / 50.0))
                .find(|colour| done(*colour))
                .unwrap_or(target)
        };
        let accent = towards(Color::WHITE, &|c| contrast(c, SURFACE) >= TEXT_CONTRAST);
        let selected = towards(BACKGROUND, &|c| contrast(TEXT, c) >= TEXT_CONTRAST);
        tints(selected, accent, TEXT, TEXT, false)
    }
}

/// Relative luminance from which an accent counts as light.
const LIGHT_ACCENT: f32 = 0.35;

/// Contrast a dark accent keeps with the surfaces, and text keeps with the
/// fill of a selection in a dark accent.
const TEXT_CONTRAST: f32 = 4.5;

/// Relative luminance of an sRGB colour, as WCAG 2 defines it.
pub(crate) fn luminance(colour: Color) -> f32 {
    let [r, g, b, _] = colour.to_array();
    let linear = |channel: u8| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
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

static PALETTE: RwLock<Palette> = RwLock::new(Palette::MINT);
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

/// Text and marks drawn on [`selected_fill`]: the accent for a light accent,
/// light text for a dark one.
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
    let (fill, on) = strong();
    egui::Button::new(RichText::new(text).strong().color(on))
        .fill(fill)
        .stroke(Stroke::NONE)
}

/// The fill of an element that must stand out, such as the primary button
/// or a count badge, and the colour of text on it: the accent with dark
/// text for a light accent; for a dark accent, whose light text would be
/// faint on it, the fill of a selection with light text.
pub(crate) fn strong() -> (Color, Color) {
    let palette = palette();
    if palette.light {
        (palette.accent, palette.on_accent)
    } else {
        (palette.selected, palette.on_selected)
    }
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

pub(crate) fn time(ms: u64, format: &str) -> String {
    timestamp(ms).map_or_else(|| format!("{ms} ms"), |at| at.strftime(format).to_string())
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
    use super::{Cow, code_text, literal, literal_text, pointer};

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
