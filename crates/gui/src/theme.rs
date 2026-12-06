use egui::{Color32 as Color, Context, FontId, Frame, Margin, RichText, Stroke, TextStyle, vec2};

pub(crate) const BACKGROUND: Color = Color::from_rgb(21, 21, 24);
pub(crate) const RAIL: Color = Color::from_rgb(23, 23, 27);
pub(crate) const SIDEBAR: Color = Color::from_rgb(28, 28, 32);
pub(crate) const TOOLBAR: Color = Color::from_rgb(34, 34, 39);
pub(crate) const SURFACE: Color = Color::from_rgb(37, 37, 43);
pub(crate) const HOVER: Color = Color::from_rgb(47, 47, 54);
pub(crate) const MESSAGE_HOVER: Color = Color::from_rgb(26, 26, 30);
pub(crate) const MESSAGE_TARGET: Color = Color::from_rgb(31, 31, 36);
pub(crate) const MESSAGE_MARK: Color = Color::from_rgb(78, 94, 91);
pub(crate) const BORDER: Color = Color::from_rgb(58, 58, 66);
pub(crate) const TEXT: Color = Color::from_rgb(237, 237, 241);
pub(crate) const MUTED: Color = Color::from_rgb(174, 174, 185);
pub(crate) const ACCENT: Color = Color::from_rgb(151, 219, 195);
pub(crate) const ON_ACCENT: Color = Color::from_rgb(18, 36, 31);
pub(crate) const SELECTED: Color = Color::from_rgb(39, 61, 56);
pub(crate) const WARNING: Color = Color::from_rgb(240, 192, 134);
pub(crate) const ERROR: Color = Color::from_rgb(245, 157, 166);

pub(crate) fn bold_family() -> egui::FontFamily {
    egui::FontFamily::Name("message-bold".into())
}

fn install_message_font(ctx: &Context) {
    let path = if cfg!(target_os = "macos") {
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf"
    } else if cfg!(target_os = "windows") {
        "C:/Windows/Fonts/arialbd.ttf"
    } else {
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
    };
    static BOLD: std::sync::OnceLock<Option<std::sync::Arc<egui::FontData>>> =
        std::sync::OnceLock::new();
    let bold = BOLD.get_or_init(|| {
        std::fs::read(path)
            .ok()
            .map(|bytes| std::sync::Arc::new(egui::FontData::from_owned(bytes)))
    });
    let mut fonts = egui::FontDefinitions::default();
    let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
    if let Some(bold) = bold {
        fonts
            .font_data
            .insert("native-bold".to_owned(), bold.clone());
        family.insert(0, "native-bold".to_owned());
    }
    fonts.families.insert(bold_family(), family);
    ctx.set_fonts(fonts);
}

pub(crate) fn install(ctx: &Context) {
    install_message_font(ctx);
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.global_style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(MUTED);
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.window_corner_radius = 12.into();
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.text_edit_bg_color = Some(BACKGROUND);
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = WARNING;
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
        .insert(TextStyle::Heading, FontId::proportional(21.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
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

pub(crate) fn role(role: airc_daemon::api::Role) -> &'static str {
    use airc_daemon::api::Role;
    match role {
        Role::Admin => "Admin",
        Role::Writer => "Writer",
        Role::Reader => "Reader",
    }
}

/// Keeps peer text inert, including bidirectional controls and line separators.
pub(crate) fn literal(text: &str, multiline: bool) -> String {
    if text
        .bytes()
        .all(|byte| (b' '..=b'~').contains(&byte) || (multiline && byte == b'\n'))
    {
        return text.to_owned();
    }
    let mut output = String::with_capacity(text.len());
    output.extend(text.chars().map(|c| match c {
        '\n' if multiline => '\n',
        '\n' | '\t' => ' ',
        '\u{00ad}'
        | '\u{061c}'
        | '\u{200b}'
        | '\u{200e}'
        | '\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{feff}' => '\u{fffd}',
        c if c.is_control() => '\u{fffd}',
        c => c,
    }));
    output
}

pub(crate) fn short(key: &str) -> &str {
    let end = match key.split_once(':') {
        Some(("msg" | "ch", _)) => key.find(':').unwrap_or(0) + 13,
        _ => 13,
    };
    key.get(..end).unwrap_or(key)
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

#[cfg(test)]
mod tests {
    use super::literal;

    #[test]
    fn literals_keep_normal_text_and_escape_directional_controls() {
        assert_eq!(literal("plain ASCII\ntext", true), "plain ASCII\ntext");
        assert_eq!(literal("first\nsecond\tword", false), "first second word");
        assert_eq!(
            literal("any \u{202e} text \u{1b}", true),
            "any \u{fffd} text \u{fffd}"
        );
        assert_eq!(literal("👩\u{200d}💻", true), "👩\u{200d}💻");
    }
}
