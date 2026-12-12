//! Static application layouts. Keep sample data, selection and geometry fixed across variants.
use super::*;
use crate::widgets::compose;

pub(super) fn rail(pal: Palette) -> RgbaImage {
    render(vec2(WIDTH, 678.), None, |ui| {
        let p = ui.painter();
        plate(p, pos2(500., 339.), WIDTH, 678., 0., BACKGROUND);
        for (i, v) in VERSIONS.into_iter().enumerate() {
            let x = 24. + 320. * i as f32;
            let center = |y| pos2(x + 32., y);
            v.heading(p, pos2(x + 15., 20.), pal);
            toolbar(p, v, pal, x);
            plate(p, center(371.), 64., 586., 0., RAIL);
            plate(p, pos2(x + 184., 371.), 240., 586., 0., SIDEBAR);
            p.line_segment(
                [pos2(x + 64., 78.), pos2(x + 64., 664.)],
                Stroke::new(1., BORDER),
            );
            crate::widgets::brand(
                ui,
                Rect::from_center_size(center(105.), vec2(34., 34.)),
                pal,
            );
            for (j, (icon, title)) in RAIL_ITEMS.into_iter().enumerate() {
                let at = center(157. + 57. * j as f32 + if j >= 5 { 47. } else { 0. });
                let (ink, bg, col) = if j == 0 {
                    plate(p, at, 33., 30., 8., pal.selected);
                    (TEXT, pal.selected, pal.accent)
                } else {
                    (MUTED, RAIL, MUTED)
                };
                v.paint(p, icon, at, 21., Duotone::of(pal, ink, bg));
                label(
                    p,
                    at + vec2(0., 23.),
                    Align2::CENTER_CENTER,
                    title,
                    10.5,
                    col,
                );
            }
            plate(p, center(638.), 30., 30., 7., pal.selected);
            label(
                p,
                center(638.),
                Align2::CENTER_CENTER,
                "AJ",
                13.,
                pal.accent,
            );
            sidebar(p, v, pal, x + 64.);
        }
    })
}

// A compact title bar puts the persistent Notices bell beside the rail sample.
fn toolbar(p: &Painter, v: Version, pal: Palette, x: f32) {
    let bg = crate::theme::TOOLBAR;
    plate(p, pos2(x + 152., 60.), 304., 36., 0., bg);
    let field = Rect::from_center_size(pos2(x + 135., 60.), vec2(246., 25.));
    p.rect_stroke(field, 6., Stroke::new(1., BORDER), StrokeKind::Inside);
    v.paint(
        p,
        Icon::Search,
        pos2(x + 29., 60.),
        16.,
        Duotone::of(pal, MUTED, bg),
    );
    label(
        p,
        pos2(x + 44., 60.),
        Align2::LEFT_CENTER,
        "Search messages…",
        13.,
        PLACEHOLDER,
    );
    Icon::Bell.paint_duotone(p, pos2(x + 281., 60.), 17., Duotone::of(pal, TEXT, bg));
}

fn sidebar(p: &Painter, v: Version, pal: Palette, x: f32) {
    let left =
        |dx, y, s: &str, size, ink| label(p, pos2(x + dx, y), Align2::LEFT_CENTER, s, size, ink);
    let field = |y| Rect::from_center_size(pos2(x + 120., y), vec2(216., 36.));
    left(12., 104., "Workspace", 17., TEXT);
    p.rect(
        field(144.),
        8.,
        BACKGROUND,
        Stroke::new(1., BORDER),
        StrokeKind::Inside,
    );
    v.paint(
        p,
        Icon::Search,
        pos2(x + 29., 144.),
        16.,
        Duotone::of(pal, MUTED, BACKGROUND),
    );
    left(45., 144., "Find a conversation…", 13., PLACEHOLDER);
    let heading = |y, title: &str| {
        Icon::Disclosure(true).paint_duotone(
            p,
            pos2(x + 25., y),
            12.,
            Duotone::of(pal, MUTED, SIDEBAR),
        );
        left(38., y, title, 14., MUTED);
    };
    heading(193., "Channels");
    for (j, title) in ["design", "engineering", "releases"]
        .into_iter()
        .enumerate()
    {
        let y = 223. + 30. * j as f32;
        Icon::Channel.paint_duotone(p, pos2(x + 28., y), 15., Duotone::of(pal, MUTED, SIDEBAR));
        left(44., y, title, 13., MUTED);
    }
    heading(319., "Direct messages");
    for (j, title) in ["Assistant", "Alex", "Sam"].into_iter().enumerate() {
        let y = 349. + 30. * j as f32;
        let (ink, bg) = if j == 0 {
            plate(p, pos2(x + 120., y), 216., 27., 6., pal.selected);
            (TEXT, pal.selected)
        } else {
            (MUTED, SIDEBAR)
        };
        let tones = Duotone::of(pal, ink, bg);
        v.paint(p, Icon::Direct, pos2(x + 28., y), 15., tones);
        left(44., y, title, 13., ink);
        if j == 0 {
            Icon::EyeOff.paint_duotone(p, pos2(x + 212., y), 15., tones);
        }
    }
}

pub(super) fn composer(pal: Palette, writing: bool) -> RgbaImage {
    render(vec2(WIDTH, 504.), None, |ui| {
        let p = ui.painter();
        plate(p, pos2(500., 252.), WIDTH, 504., 0., BACKGROUND);
        for (i, v) in VERSIONS.into_iter().enumerate() {
            let top = 168. * i as f32;
            v.heading(p, pos2(43., top + 16.), pal);
            let area = Rect::from_min_size(pos2(26., top + 38.), vec2(948., 112.));
            p.rect(
                area,
                8.,
                SURFACE,
                Stroke::new(1., BORDER),
                StrokeKind::Inside,
            );
            let mut at = area.min + vec2(16.5, 21.);
            for (kind, _) in compose::TOOLS {
                if compose::starts_group(kind) {
                    match v {
                        Version::Previous => (),
                        Version::Refined => at.x += 8.,
                        Version::Simple => {
                            at.x += compose::GROUP_GAP;
                            compose::divider(p, at);
                        }
                    }
                }
                let hovered = writing && kind == FormatIcon::Bold;
                let bg = if hovered { HOVER } else { SURFACE };
                if hovered {
                    plate(p, at, 25., 24., 6., bg);
                }
                if v == Version::Simple {
                    compose::paint_tool(p, pal, kind, at, hovered);
                } else {
                    let ink = if v == Version::Refined && hovered {
                        pal.accent
                    } else {
                        TEXT
                    };
                    v.paint(
                        p,
                        Icon::Formatting(kind),
                        at,
                        17.,
                        Duotone::of(pal, ink, bg),
                    );
                }
                at.x += 28.;
            }
            let (text, col) = if writing {
                ("The updated icons are ready for review.", TEXT)
            } else {
                ("Message #design", PLACEHOLDER)
            };
            label(
                p,
                area.min + vec2(19., 50.),
                Align2::LEFT_CENTER,
                text,
                15.,
                col,
            );
            let attach = area.left_bottom() + vec2(18., -22.);
            v.paint(
                p,
                Icon::Attach,
                attach,
                17.,
                Duotone::of(pal, TEXT, SURFACE),
            );
            if writing {
                label(
                    p,
                    attach + vec2(22., 0.),
                    Align2::LEFT_CENTER,
                    "Shift + Enter for a new line",
                    12.,
                    MUTED,
                );
            }
            let state = if writing {
                send::State::Ready
            } else {
                send::State::Empty
            };
            send::button(
                p,
                pal,
                v,
                area.right_bottom() - vec2(32., 22.),
                state,
                ui.visuals().disabled_alpha(),
            );
        }
    })
}
