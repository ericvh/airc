use std::borrow::Cow;

use egui::{Color32 as Color, Context, FontId, Frame, Margin, RichText, Stroke, TextStyle, vec2};

pub(crate) const BACKGROUND: Color = Color::from_rgb(21, 21, 24);
pub(crate) const RAIL: Color = Color::from_rgb(23, 23, 27);
pub(crate) const SIDEBAR: Color = Color::from_rgb(28, 28, 32);
pub(crate) const TOOLBAR: Color = Color::from_rgb(34, 34, 39);
/// The strip of actions over a message: a warm grey, and its outline.
pub(crate) const ACTIONS: Color = Color::from_rgb(41, 39, 37);
pub(crate) const ACTIONS_BORDER: Color = Color::from_rgb(66, 62, 58);
/// An informational banner: the toolbar grey with a tint of the accent, and
/// its outline.
pub(crate) const INFO: Color = Color::from_rgb(31, 42, 39);
pub(crate) const INFO_BORDER: Color = Color::from_rgb(52, 72, 66);
pub(crate) const SURFACE: Color = Color::from_rgb(37, 37, 43);
pub(crate) const HOVER: Color = Color::from_rgb(47, 47, 54);
pub(crate) const MESSAGE_HOVER: Color = Color::from_rgb(26, 26, 30);
pub(crate) const MESSAGE_TARGET: Color = Color::from_rgb(31, 31, 36);
pub(crate) const MESSAGE_MARK: Color = Color::from_rgb(78, 94, 91);
pub(crate) const BORDER: Color = Color::from_rgb(58, 58, 66);
pub(crate) const TEXT: Color = Color::from_rgb(237, 237, 241);
pub(crate) const MUTED: Color = Color::from_rgb(174, 174, 185);
/// Text that stands in for content, such as the hint of an empty field.
pub(crate) const PLACEHOLDER: Color = Color::from_rgb(122, 122, 134);
pub(crate) const ACCENT: Color = Color::from_rgb(151, 219, 195);
pub(crate) const ON_ACCENT: Color = Color::from_rgb(18, 36, 31);
pub(crate) const SELECTED: Color = Color::from_rgb(39, 61, 56);
/// The line above the first message not read yet.
pub(crate) const NEW: Color = Color::from_rgb(201, 117, 86);
pub(crate) const WARNING: Color = Color::from_rgb(240, 192, 134);
pub(crate) const ERROR: Color = Color::from_rgb(245, 157, 166);

pub(crate) const SYNTAX: &[(&str, Color)] = &[
    ("comment", MUTED),
    ("string", ACCENT),
    ("keyword, storage", Color::from_rgb(215, 182, 245)),
    ("constant, invalid", WARNING),
    ("entity.name, support", Color::from_rgb(153, 203, 250)),
    ("variable.parameter, markup.deleted", ERROR),
    ("markup.inserted", ACCENT),
];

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
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = WARNING;
    // Buttons and other clickable controls show the pointing hand.
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.error_fg_color = ERROR;
    for (widget, background, border) in [
        (&mut visuals.widgets.inactive, SURFACE, BORDER),
        (&mut visuals.widgets.hovered, HOVER, MUTED),
        (&mut visuals.widgets.active, SELECTED, ACCENT),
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
    egui::Button::new(RichText::new(text).strong().color(ON_ACCENT))
        .fill(ACCENT)
        .stroke(Stroke::NONE)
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
