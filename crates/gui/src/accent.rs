//! Follows the accent preference: picks the colour the palette derives
//! from, and restyles the interface when the palette changes.

use egui::{Color32, Context, Id};

use crate::preferences::Preferences;
use crate::theme::{self, Palette};

/// What is known of the system's accent: the colour last read and the last
/// observed focus state. It is read again when the window gains focus,
/// since the setting changes in another application.
#[derive(Clone, Copy, Default)]
struct SystemAccent {
    colour: Option<Color32>,
    focused: Option<bool>,
}

/// Applies the accent of the stored preferences. Call once per frame: it
/// restyles only when the palette changes.
pub(crate) fn follow(ctx: &Context) {
    let accent = Preferences::get(ctx).accent;
    let source = match accent.colour() {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => system(ctx, platform_accent).unwrap_or_else(Palette::default_source),
    };
    let mut palette = theme::palette();
    if source != palette.source {
        palette = Palette::from_accent(source);
        if theme::set_palette(palette) {
            theme::install(ctx);
            ctx.request_repaint();
        }
    }
    // At launch the palette may already match, while the controls still
    // use the library's own colours.
    let controls = controls(palette);
    if logicraft_ui::accent() != controls {
        logicraft_ui::set_accent(controls);
        ctx.request_repaint();
    }
}

/// The accent of the controls `logicraft-ui` draws: marks in the colour
/// that sits on a selection over the selection fill, so the library's
/// selected segments and tabs match the rest of the interface. Mint keeps
/// the library's own tint and fill. The title of a selected segment is
/// [`readable`] on the fill.
pub(crate) fn controls(palette: Palette) -> logicraft_ui::Accent {
    let (tint, fill) = if palette == Palette::MINT {
        let mint = logicraft_ui::Accent::MINT;
        (mint.tint, mint.fill)
    } else {
        (palette.on_selected, palette.selected)
    };
    logicraft_ui::Accent {
        tint,
        fill,
        text: readable(fill),
    }
}

/// White or black, whichever has the higher contrast with `fill`.
pub(crate) fn readable(fill: Color32) -> Color32 {
    if theme::contrast(Color32::WHITE, fill) >= theme::contrast(Color32::BLACK, fill) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// The system's accent, read when first asked and whenever the window gains
/// focus. `None` where the platform has none to offer.
fn system(ctx: &Context, sample: impl FnOnce() -> Option<Color32>) -> Option<Color32> {
    let id = Id::unique("system-accent");
    let focused = ctx.input(|input| input.viewport().focused);
    let known = ctx.data(|data| data.get_temp::<SystemAccent>(id));
    if let Some(known) = known
        && known.focused == focused
    {
        return known.colour;
    }
    let colour = match known {
        Some(known) if focused != Some(true) => known.colour,
        _ => sample(),
    };
    ctx.data_mut(|data| data.insert_temp(id, SystemAccent { colour, focused }));
    colour
}

/// The accent colour macOS is set to, in sRGB.
#[cfg(all(target_os = "macos", feature = "native"))]
fn platform_accent() -> Option<Color32> {
    use objc2_app_kit::{NSColor, NSColorSpace};

    let colour =
        NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(Color32::from_rgb(
        channel(colour.redComponent()),
        channel(colour.greenComponent()),
        channel(colour.blueComponent()),
    ))
}

/// Other platforms offer no accent here; the system choice follows the default.
#[cfg(not(all(target_os = "macos", feature = "native")))]
fn platform_accent() -> Option<Color32> {
    None
}

/// Whether this platform reads a system accent, so a picker can offer it.
pub(crate) const SYSTEM_AVAILABLE: bool = cfg!(all(target_os = "macos", feature = "native"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_accent_is_sampled_again_when_focus_returns() {
        let ctx = Context::default();
        let frame = |focused, sample: Option<Color32>, expected| {
            let mut input = egui::RawInput::default();
            input.viewports.get_mut(&input.viewport_id).unwrap().focused = Some(focused);
            let mut frame = ctx.run_ui(input, |ui| {
                assert_eq!(
                    system(ui.ctx(), || Some(sample.expect("unexpected sample"))),
                    Some(expected)
                );
            });
            frame.textures_delta.clear();
        };
        frame(true, Some(Color32::RED), Color32::RED);
        frame(true, None, Color32::RED);
        frame(false, None, Color32::RED);
        frame(true, Some(Color32::BLUE), Color32::BLUE);
    }
    use crate::preferences::Accent;

    #[test]
    fn named_and_custom_accents_read_back_as_written() {
        for accent in Accent::swatches().chain([Accent::System, Accent::Custom([1, 162, 255])]) {
            let text = accent.to_string();
            assert_eq!(text.parse::<Accent>(), Ok(accent), "{text}");
        }
        assert_eq!(Accent::Custom([1, 162, 255]).to_string(), "#01a2ff");
        for bad in ["", "teal", "#12345", "#1234567", "#gg0000", "01a2ff"] {
            assert!(bad.parse::<Accent>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn mint_keeps_the_palette_of_earlier_versions_and_grey_gives_greys() {
        assert_eq!(Palette::from_accent(Palette::MINT.accent), Palette::MINT);
        let grey = Palette::from_accent(Color32::from_rgb(128, 128, 128));
        for colour in [grey.accent, grey.selected, grey.info] {
            let [r, g, b, _] = colour.to_array();
            assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1, "{colour:?}");
        }
    }

    #[test]
    fn every_accent_keeps_text_readable_on_its_fills() {
        use crate::theme::{SURFACE, contrast};
        let custom = [
            [0, 0, 128],
            [128, 0, 64],
            [200, 200, 0],
            [240, 240, 240],
            [60, 60, 60],
        ];
        let sources = Accent::swatches().filter_map(Accent::colour).chain(custom);
        for [r, g, b] in sources {
            let palette = Palette::from_accent(Color32::from_rgb(r, g, b));
            let at_least = |ratio: f32, what: &str| {
                assert!(ratio >= 4.5, "{what} of #{r:02x}{g:02x}{b:02x}: {ratio:.2}");
            };
            at_least(
                contrast(palette.on_selected, palette.selected),
                "marks on a selection",
            );
            at_least(contrast(palette.accent, SURFACE), "the accent on a surface");
            at_least(
                contrast(palette.on_accent, palette.accent),
                "text on a strong fill",
            );
        }
    }

    #[test]
    fn every_accent_has_its_tones_at_the_same_luminance() {
        use crate::theme::Tone;
        let sources = Accent::swatches().filter_map(Accent::colour).chain([
            [0, 0, 0],
            [255, 255, 255],
            [1, 2, 255],
            [200, 200, 0],
        ]);
        for [r, g, b] in sources {
            let source = Color32::from_rgb(r, g, b);
            for tone in Tone::ALL {
                let light = theme::luminance(tone.of(source));
                assert!(
                    (light - tone.luminance()).abs() < 0.012,
                    "{tone:?} of #{r:02x}{g:02x}{b:02x}: {light}"
                );
            }
            // Mint keeps its earlier colours; another test holds them
            // close to its tones.
            let palette = Palette::from_accent(source);
            assert_eq!(palette.surface(), palette.tone(Tone::Surface));
            if palette != Palette::MINT {
                assert_eq!(palette.accent, palette.tone(Tone::Mark));
                assert_eq!(palette.selected, palette.tone(Tone::Wash));
            }
        }
    }

    #[test]
    fn mint_keeps_its_earlier_colours_close_to_its_tones() {
        use crate::theme::Tone;
        let lightness = |colour: Color32| 116.0 * theme::luminance(colour).cbrt() - 16.0;
        let mint = Palette::MINT;
        assert_eq!(mint.surface(), mint.tone(Tone::Surface));
        for (kept, tone) in [(mint.accent, Tone::Mark), (mint.selected, Tone::Wash)] {
            let apart = (lightness(kept) - lightness(tone.of(mint.source))).abs();
            assert!(apart < 2.5, "{tone:?}: {apart}");
        }
    }

    #[test]
    fn a_selected_title_is_white_or_black_by_contrast_with_its_fill() {
        assert_eq!(readable(Palette::MINT.selected), Color32::WHITE);
        assert_eq!(readable(Palette::MINT.accent), Color32::BLACK);
        for accent in Accent::swatches() {
            let [r, g, b] = accent.colour().unwrap();
            let controls = controls(Palette::from_accent(Color32::from_rgb(r, g, b)));
            assert!(
                theme::contrast(controls.text, controls.fill) >= 4.5,
                "{accent}"
            );
        }
    }

    #[test]
    fn the_accent_surface_has_one_luminance_in_every_accent() {
        let surfaces: Vec<Color32> = Accent::swatches()
            .map(|accent| accent.colour().unwrap())
            .chain([[0, 0, 0], [255, 255, 255], [1, 2, 255]])
            .map(|[r, g, b]| Palette::from_accent(Color32::from_rgb(r, g, b)).surface())
            .collect();
        let lights = surfaces.iter().map(|&surface| theme::luminance(surface));
        let (low, high) = lights.fold((f32::MAX, f32::MIN), |(low, high), light| {
            (low.min(light), high.max(light))
        });
        assert!(high - low < 0.01, "{low} to {high}");
        for surface in surfaces {
            // White on it reads as text, and it reads as a control on each
            // surface it sits on.
            assert!(
                theme::contrast(Color32::WHITE, surface) >= 4.5,
                "{surface:?}"
            );
            for under in [theme::SIDEBAR, theme::SURFACE, theme::TOOLBAR, theme::RAIL] {
                assert!(
                    theme::contrast(surface, under) >= 3.0,
                    "{surface:?} on {under:?}"
                );
            }
        }
    }
}
