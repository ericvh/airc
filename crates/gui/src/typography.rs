//! Fonts, sizes, and spacing of text. Kept in `gui.yaml`.
//!
//! Every size and distance that depends on the body text is derived here
//! from the few values a user sets.

use std::sync::Arc;

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Id, TextFormat, Ui};
use serde::{Deserialize, Serialize};

/// The typeface of proportional text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Face {
    /// Lato 2, bundled with the client.
    #[default]
    Lato,
    /// Ubuntu Light, egui's own.
    Ubuntu,
}

/// How text is set.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Typography {
    /// The typeface of proportional text.
    pub font: Face,
    /// Size of message text in points, 10 to 28.
    pub size: f32,
    /// Distance between baselines as a multiple of the size, 1 to 2.
    pub line_height: f32,
    /// Longest line of message text in characters of average width, 40
    /// to 200. A narrower window wraps sooner.
    pub measure: u16,
    /// Space between paragraphs of one message as a multiple of the line
    /// height, 0 to 2.
    pub paragraph_gap: f32,
    /// Space between consecutive messages of one author in points, 0 to
    /// 32.
    pub message_gap: f32,
    /// Space above the first message of an author in points, 0 to 48.
    pub group_gap: f32,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            font: Face::default(),
            size: 15.0,
            line_height: 1.45,
            measure: 90,
            paragraph_gap: 0.5,
            message_gap: 8.0,
            group_gap: 14.0,
        }
    }
}

/// Sizes of other text as multiples of the body size.
mod scale {
    pub(super) const AUTHOR: f32 = 1.0;
    pub(super) const TIME: f32 = 0.8;
    pub(super) const LABEL: f32 = 0.77;
    pub(super) const EVENT: f32 = 0.93;
    pub(super) const CODE: f32 = 0.9;
    pub(super) const LINK_TARGET: f32 = 0.85;
    pub(super) const HEADINGS: [f32; 3] = [1.4, 1.2, 1.07];
    /// Text of controls and panels.
    pub(super) const INTERFACE: f32 = 0.93;
    pub(super) const BUTTON: f32 = 0.87;
    pub(super) const SMALL: f32 = 0.8;
    pub(super) const TITLE: f32 = 1.4;
    /// Height of the author line as a multiple of the author size.
    pub(super) const AUTHOR_LINE: f32 = 1.4;
    /// Share of the gap between messages that lies below the text.
    pub(super) const GAP_BELOW: f32 = 0.6;
}

/// Text whose average advance stands for a character of the measure:
/// English prose with its spaces.
const SAMPLE: &str =
    "the quick brown fox jumps over the lazy dog while agents review release notes";

const LATO: &[u8] = include_bytes!("../assets/fonts/Lato-Regular.ttf");
const LATO_BOLD: &[u8] = include_bytes!("../assets/fonts/Lato-Bold.ttf");

/// The family of bold proportional text.
pub(crate) fn bold_family() -> FontFamily {
    FontFamily::Name("message-bold".into())
}

/// Size at which the monospaced face matches proportional text of `size`,
/// to the half point.
pub(crate) fn monospaced(size: f32) -> f32 {
    (size * scale::CODE * 2.0).round() / 2.0
}

impl Typography {
    fn id() -> Id {
        Id::unique("typography")
    }

    /// Makes this the typography that later frames follow.
    pub(crate) fn store(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Self::id(), Arc::new(self.clamped())));
    }

    /// The typography frames follow.
    pub(crate) fn get(ctx: &Context) -> Self {
        ctx.data(|data| data.get_temp::<Arc<Self>>(Self::id()))
            .map_or_else(Self::default, |typography| *typography)
    }

    /// These values within their ranges. A value that is no number takes
    /// its default.
    pub fn clamped(self) -> Self {
        let default = Self::default();
        let within = |value: f32, default: f32, least: f32, most: f32| {
            if value.is_finite() {
                value.clamp(least, most)
            } else {
                default
            }
        };
        Self {
            font: self.font,
            size: within(self.size, default.size, 10.0, 28.0),
            line_height: within(self.line_height, default.line_height, 1.0, 2.0),
            measure: self.measure.clamp(40, 200),
            paragraph_gap: within(self.paragraph_gap, default.paragraph_gap, 0.0, 2.0),
            message_gap: within(self.message_gap, default.message_gap, 0.0, 32.0),
            group_gap: within(self.group_gap, default.group_gap, 0.0, 48.0),
        }
    }

    /// The fonts of the chosen face. The bundled face is followed by
    /// egui's fonts, which supply the symbols and emoji it lacks.
    pub(crate) fn fonts(&self) -> FontDefinitions {
        let mut fonts = FontDefinitions::default();
        let mut bold = fonts.families[&FontFamily::Proportional].clone();
        match self.font {
            Face::Lato => {
                for (name, bytes) in [("lato", LATO), ("lato-bold", LATO_BOLD)] {
                    fonts
                        .font_data
                        .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
                }
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "lato".to_owned());
                bold.insert(0, "lato-bold".to_owned());
            }
            Face::Ubuntu => {}
        }
        fonts.families.insert(bold_family(), bold);
        // egui centres each face in the line by its own ascent and descent,
        // which leaves the monospaced face above the baseline of the text
        // around it. The shift is the difference between the two centres,
        // as a fraction of the monospaced size.
        let shift = match self.font {
            Face::Lato => 0.084,
            Face::Ubuntu => 0.051,
        };
        if let Some(mono) = fonts.font_data.get_mut("Hack") {
            Arc::make_mut(mono).tweak.y_offset_factor = shift;
        }
        fonts
    }

    /// Distance between the baselines of message text, in points.
    pub(crate) fn leading(&self) -> f32 {
        (self.size * self.line_height).round()
    }

    /// Message text.
    pub(crate) fn body(&self, color: Color32) -> TextFormat {
        self.set(FontId::proportional(self.size), color)
    }

    /// Bold message text.
    pub(crate) fn strong(&self, color: Color32) -> TextFormat {
        self.set(FontId::new(self.size, bold_family()), color)
    }

    /// A heading of message text. Levels past the third are set as the
    /// third.
    pub(crate) fn heading(&self, level: usize, color: Color32) -> TextFormat {
        let ratio = scale::HEADINGS[level.clamp(1, scale::HEADINGS.len()) - 1];
        let size = (self.size * ratio).round();
        TextFormat {
            line_height: Some((size * self.line_height).round()),
            ..TextFormat::simple(FontId::new(size, bold_family()), color)
        }
    }

    /// Code within message text. It keeps the line height of the text
    /// around it.
    pub(crate) fn code(&self, color: Color32) -> TextFormat {
        self.set(FontId::monospace(self.code_size()), color)
    }

    /// The text of a membership change or another event.
    pub(crate) fn event(&self, color: Color32) -> TextFormat {
        self.set(
            FontId::proportional((self.size * scale::EVENT).round()),
            color,
        )
    }

    /// The row between two paragraphs.
    pub(crate) fn paragraph_break(&self) -> TextFormat {
        TextFormat {
            line_height: Some((self.leading() * self.paragraph_gap).round().max(1.0)),
            ..TextFormat::simple(FontId::proportional(1.0), Color32::TRANSPARENT)
        }
    }

    fn set(&self, font: FontId, color: Color32) -> TextFormat {
        TextFormat {
            line_height: Some(self.leading()),
            ..TextFormat::simple(font, color)
        }
    }

    /// Size of code and rules.
    pub(crate) fn code_size(&self) -> f32 {
        monospaced(self.size)
    }

    /// Size of an author's name.
    pub(crate) fn author_size(&self) -> f32 {
        (self.size * scale::AUTHOR).round()
    }

    /// Size of a time of day.
    pub(crate) fn time_size(&self) -> f32 {
        (self.size * scale::TIME).round()
    }

    /// Size of the label that names the kind of an entry.
    pub(crate) fn label_size(&self) -> f32 {
        (self.size * scale::LABEL * 2.0).round() / 2.0
    }

    /// Size of the address after a link's text.
    pub(crate) fn link_target_size(&self) -> f32 {
        (self.size * scale::LINK_TARGET).round()
    }

    /// Distance from the top of the author line to the top of the body.
    pub(crate) fn author_line(&self) -> f32 {
        (self.author_size() * scale::AUTHOR_LINE).round()
    }

    /// Space below the text of a message.
    pub(crate) fn below(&self) -> f32 {
        (self.message_gap * scale::GAP_BELOW).round()
    }

    /// Space above the text of a message that continues a group.
    pub(crate) fn above(&self) -> f32 {
        self.message_gap - self.below()
    }

    /// Space above the author line of a message that starts a group.
    pub(crate) fn above_group(&self) -> f32 {
        (self.group_gap - self.below()).max(0.0)
    }

    /// Sizes of the text of controls and panels: body, button, small, and
    /// title.
    pub(crate) fn interface(&self) -> [f32; 4] {
        [scale::INTERFACE, scale::BUTTON, scale::SMALL, scale::TITLE]
            .map(|ratio| (self.size * ratio).round())
    }

    /// Width of a column of message text in a space `available` points
    /// wide: the measure, or the space if that is narrower.
    pub(crate) fn column(&self, ui: &Ui, available: f32) -> f32 {
        available.min((f32::from(self.measure) * self.advance(ui)).ceil())
    }

    /// Average advance of the characters of [`SAMPLE`]. The layout of each
    /// row asks for it, and each glyph width resolves the font anew, so it
    /// is kept in the context for the face, size, and scale it was
    /// measured at.
    fn advance(&self, ui: &Ui) -> f32 {
        let ctx = ui.ctx();
        let id = Id::unique((
            "typography advance",
            self.font,
            self.size.to_bits(),
            ctx.pixels_per_point().to_bits(),
        ));
        if let Some(advance) = ctx.data(|data| data.get_temp::<f32>(id)) {
            return advance;
        }
        let font = FontId::proportional(self.size);
        let width: f32 = ui.fonts_mut(|fonts| {
            SAMPLE
                .chars()
                .map(|letter| fonts.glyph_width(&font, letter))
                .sum()
        });
        let advance = width / SAMPLE.chars().count() as f32;
        ctx.data_mut(|data| data.insert_temp(id, advance));
        advance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_ui<T>(typography: Typography, run: impl FnOnce(&Ui) -> T) -> T {
        let ctx = Context::default();
        ctx.set_pixels_per_point(2.0);
        typography.store(&ctx);
        crate::theme::install(&ctx);
        let mut out = None;
        let mut run = Some(run);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(run) = run.take() {
                out = Some(run(ui));
            }
        });
        output.textures_delta.clear();
        out.unwrap()
    }

    #[test]
    fn code_stands_on_the_baseline_of_the_text_around_it() {
        for font in [Face::Lato, Face::Ubuntu] {
            for size in [13.0, 15.0, 16.0, 18.0, 22.0] {
                let typography = Typography {
                    font,
                    size,
                    ..Typography::default()
                };
                let (text, code) = with_ui(typography, |ui| {
                    let mut job = egui::text::LayoutJob::default();
                    job.append("x", 0.0, typography.body(Color32::WHITE));
                    job.append("x", 0.0, typography.code(Color32::WHITE));
                    let galley = ui.painter().layout_job(job);
                    let glyphs = &galley.rows[0].glyphs;
                    let bottom = |glyph: &egui::epaint::text::Glyph| {
                        glyph.pos.y + glyph.uv_rect.offset.y + glyph.uv_rect.size.y
                    };
                    (bottom(&glyphs[0]), bottom(&glyphs[1]))
                });
                assert!(
                    (text - code).abs() <= 0.5,
                    "{font:?} at {size}: text ends at {text}, code at {code}"
                );
            }
        }
    }

    #[test]
    fn a_column_holds_the_measure_or_the_space() {
        let typography = Typography::default();
        let (wide, narrow, lines) = with_ui(typography, |ui| {
            let wide = typography.column(ui, 4000.0);
            let text = SAMPLE.repeat(8);
            let job = crate::markdown::layout(&text, wide, &typography);
            let galley = ui.painter().layout_job(job);
            let lines: Vec<usize> = galley.rows.iter().map(|row| row.glyphs.len()).collect();
            (wide, typography.column(ui, 200.0), lines)
        });
        assert_eq!(narrow, 200.0);
        assert!(wide < 4000.0);
        // Every full line holds about the measure.
        let full = &lines[..lines.len() - 1];
        assert!(full.len() >= 5, "{lines:?}");
        for count in full {
            assert!((80..=100).contains(count), "{lines:?}");
        }
    }

    #[test]
    fn the_measure_and_the_size_change_the_column() {
        let column =
            |typography: Typography| with_ui(typography, |ui| typography.column(ui, 4000.0));
        let default = column(Typography::default());
        let short = column(Typography {
            measure: 60,
            ..Typography::default()
        });
        let large = column(Typography {
            size: 20.0,
            ..Typography::default()
        });
        assert!((short / default - 60.0 / 90.0).abs() < 0.01);
        assert!(large > default * 1.25);
    }

    #[test]
    fn lines_and_paragraphs_follow_the_spacing() {
        let typography = Typography::default();
        let height = |text: &'static str| {
            with_ui(typography, move |ui| {
                let job = crate::markdown::layout(text, 600.0, &typography);
                ui.painter().layout_job(job).size().y
            })
        };
        let one = height("one");
        let leading = typography.leading();
        assert!((one - leading).abs() <= 1.0, "{one}");
        assert!((height("one\ntwo") - 2.0 * leading).abs() <= 1.0);
        let gap = height("one\n\ntwo") - 2.0 * leading;
        let expected = (leading * typography.paragraph_gap).round();
        assert!((gap - expected).abs() <= 1.0, "{gap} for {expected}");
    }

    #[test]
    fn values_outside_their_ranges_are_brought_in() {
        let wild = Typography {
            size: 400.0,
            line_height: f32::NAN,
            measure: 3,
            paragraph_gap: -1.0,
            message_gap: f32::INFINITY,
            group_gap: 1e9,
            font: Face::Ubuntu,
        }
        .clamped();
        assert_eq!(wild.size, 28.0);
        assert_eq!(wild.line_height, 1.45);
        assert_eq!(wild.measure, 40);
        assert_eq!(wild.paragraph_gap, 0.0);
        assert_eq!(wild.message_gap, 8.0);
        assert_eq!(wild.group_gap, 48.0);
        assert_eq!(Typography::default().clamped(), Typography::default());
    }
}
