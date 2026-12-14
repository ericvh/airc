//! Inspect the actual raster of a 19 pt glyph, including opacity and joins.
use super::*;
use crate::icons::inspector::PIXELS_PER_POINT;
use image::imageops::{FilterType, replace, resize};

pub(super) use crate::widgets::compose::SendState as State;

const STATES: [(State, &str); 3] = [
    (State::Empty, "Empty draft"),
    (State::Ready, "Ready"),
    (State::Hover, "Hover / focus"),
];

pub(super) fn button(
    p: &Painter,
    pal: Palette,
    v: Version,
    at: Pos2,
    state: State,
    disabled_alpha: f32,
) {
    let mut painter = p.clone();
    let green = C::from_rgb(22, 106, 72);
    let (bg, ink, fold) = match (v, state) {
        // Match the previous button, including the disabled Ui's painter opacity.
        (Version::Previous, State::Empty) => {
            painter.multiply_opacity(disabled_alpha);
            (SURFACE, MUTED, pal.surface())
        }
        (Version::Previous, State::Ready) => (green, TEXT, pal.surface()),
        (Version::Previous, State::Hover) => (green.gamma_multiply(1.24), TEXT, pal.surface()),
        (Version::Refined, State::Empty) => (HOVER, PLACEHOLDER, BORDER),
        (Version::Refined, State::Ready | State::Hover) => {
            let fill = if state == State::Ready {
                pal.surface()
            } else {
                pal.surface().lerp_to_gamma(BACKGROUND, 0.17)
            };
            (fill, C::WHITE, fill.lerp_to_gamma(C::WHITE, 0.4))
        }
        (Version::Simple, _) => return state.paint(p, pal, at, Icon::Send),
    };
    plate(&painter, at, 42., 27., 6., bg);
    v.paint(
        &painter,
        Icon::Send,
        at,
        19.,
        Duotone {
            primary: ink,
            secondary: fold,
            background: bg,
        },
    );
}

fn matrix(pal: Palette) -> RgbaImage {
    render(vec2(WIDTH, 252.), None, |ui| {
        let p = ui.painter();
        plate(p, pos2(500., 126.), WIDTH, 252., 0., BACKGROUND);
        for (j, (state, title)) in STATES.into_iter().enumerate() {
            let y = 76. + 64. * j as f32;
            plate(p, pos2(500., y), 952., 60., 6., SURFACE);
            label(p, pos2(48., y), Align2::LEFT_CENTER, title, 15., TEXT);
            for (i, v) in VERSIONS.into_iter().enumerate() {
                let x = 308. + 255. * i as f32;
                if j == 0 {
                    v.heading(p, pos2(x - 40., 20.), pal);
                }
                button(p, pal, v, pos2(x, y), state, ui.visuals().disabled_alpha());
            }
        }
    })
}

fn detail(pal: Palette, main: &RgbaImage) -> RgbaImage {
    let mut panel = render(vec2(WIDTH, 592.), None, |ui| {
        let p = ui.painter();
        plate(p, pos2(500., 296.), WIDTH, 592., 0., BACKGROUND);
        for (i, v) in VERSIONS.into_iter().enumerate() {
            v.heading(p, pos2(268. + 255. * i as f32, 19.), pal);
        }
        for (j, (_, title)) in STATES.iter().enumerate() {
            let y = 135. + 180. * j as f32;
            plate(p, pos2(500., y), 952., 174., 6., SURFACE);
            label(p, pos2(48., y), Align2::LEFT_CENTER, title, 15., TEXT);
        }
    });
    let px = |n: f32| (n * PIXELS_PER_POINT) as u32;
    for j in 0..3 {
        for i in 0..3 {
            let x = 308. + 255. * i as f32;
            let y = 76. + 64. * j as f32;
            let crop = image::imageops::crop_imm(main, px(x - 26.), px(y - 19.), px(52.), px(38.));
            let detail = resize(&*crop, px(208.), px(152.), FilterType::Nearest);
            replace(
                &mut panel,
                &detail,
                px(x - 104.).into(),
                px(59. + 180. * j as f32).into(),
            );
        }
    }
    panel
}

pub(super) fn sheet(study: &Study, pal: Palette, name: &str, file: &str) {
    let main = matrix(pal);
    let detail = detail(pal, &main);
    let glyph = comparison(study, pal, &[(Icon::Send, "Send", "Glyph only", SURFACE)]);
    study.write(
        file,
        pal,
        name,
        &main,
        &[
            (
                "Button detail",
                "Actual pixels enlarged 4×    /    19 pt glyph in a 42 × 27 pt target",
                &detail,
            ),
            (
                "Silhouette",
                "Same ink and background    /    No button styling",
                &glyph,
            ),
        ],
    );
}
