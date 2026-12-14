//! The previous rounded glyphs beside the current outlined duotone painters.

use super::study::grid;
use super::{Duotone, Icon, inspector::render, rounded::checklist, settings::Glyph};
use crate::markdown::CheckState;
use crate::theme::{BACKGROUND, MUTED, Palette, RAIL, SIDEBAR, SURFACE, TEXT, TOOLBAR};
use crate::visual_study::{Study, WIDTH, label};
use egui::{Align2, Color32 as C, Painter, Pos2, Rect, pos2, vec2};
use image::RgbaImage;

fn plate(p: &Painter, x: f32, y: f32, w: f32, h: f32, r: f32, col: C) {
    p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, h)), r, col);
}
fn context(p: &Painter, pal: Palette, b: bool, y: f32) {
    let ink = if b { pal.accent } else { MUTED };
    let tag = if b { "B" } else { "A" };
    plate(
        p,
        34.,
        y - 11.,
        22.,
        22.,
        5.,
        if b { pal.selected } else { SURFACE },
    );
    label(p, pos2(45., y), Align2::CENTER_CENTER, tag, 12., ink);
    let show = |icon: Icon, x: f32, size: f32, col: C, bg: C| {
        let c = pos2(x, y);
        if b {
            icon.paint_duotone(p, c, size, Duotone::of(pal, col, bg));
        } else {
            icon.paint_rounded(p, c, size, col);
        }
    };
    show(Icon::Bookmark, 88., 13., pal.accent, BACKGROUND);
    label(
        p,
        pos2(101., y),
        Align2::LEFT_CENTER,
        "Saved for later",
        12.,
        pal.accent,
    );
    plate(p, 210., y - 16., 133., 32., 6., SIDEBAR);
    show(Icon::Lock, 226., 15., MUTED, SIDEBAR);
    label(p, pos2(241., y), Align2::LEFT_CENTER, "archive", 14., MUTED);
    plate(p, 355., y - 16., 173., 32., 6., TOOLBAR);
    show(Icon::Gear, 373., 16., MUTED, TOOLBAR);
    label(
        p,
        pos2(389., y),
        Align2::LEFT_CENTER,
        "Channel settings…",
        14.,
        TEXT,
    );
    plate(p, 540., y - 16., 169., 32., 6., TOOLBAR);
    for (n, i) in [Icon::Folder, Icon::Calendar, Icon::Forward, Icon::Trash]
        .into_iter()
        .enumerate()
    {
        show(i, 569. + 37. * n as f32, 17., TEXT, TOOLBAR);
    }
    plate(p, 721., y - 19., 245., 38., 8., RAIL);
    for (n, icon) in [
        Icon::Home,
        Icon::Direct,
        Icon::Unread,
        Icon::Activity,
        Icon::Bookmark,
        Icon::Compose,
    ]
    .into_iter()
    .enumerate()
    {
        let x = 746. + n as f32 * 39.;
        let (fg, bg) = match n {
            0 => (TEXT, pal.selected),
            1 => (TEXT, SURFACE),
            _ => (MUTED, RAIL),
        };
        if n < 2 {
            plate(p, x - 16.5, y - 15., 33., 30., 8., bg);
        }
        let rail = Sample::Rail(icon);
        if b {
            rail.current(p, pos2(x, y), 21., Duotone::of(pal, fg, bg));
        } else {
            rail.previous(p, pos2(x, y), 21., pal, fg, bg);
        }
    }
}
fn examples(pal: Palette) -> RgbaImage {
    render(vec2(WIDTH, 132.), None, |ui| {
        let p = ui.painter();
        plate(p, 0., 0., WIDTH, 132., 0., BACKGROUND);
        for (x, s) in [
            (79., "Inline   13 pt"),
            (211., "Sidebar   15 pt"),
            (356., "Menu   16 pt"),
            (541., "Toolbar   17 pt"),
            (723., "Rail   21 pt"),
        ] {
            label(p, pos2(x, 14.), Align2::LEFT_CENTER, s, 12., MUTED);
        }
        context(p, pal, false, 49.);
        context(p, pal, true, 96.);
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Sample {
    Outline(Icon),
    Rail(Icon),
    Settings(Glyph),
    Checklist(Option<CheckState>),
}

impl Sample {
    fn surface(self) -> (&'static str, C, C) {
        match self {
            Self::Rail(_) => ("Rail duotone", MUTED, RAIL),
            Self::Outline(_) => ("Outline", TEXT, SIDEBAR),
            Self::Settings(_) => ("Navigation", MUTED, SIDEBAR),
            Self::Checklist(None) => ("Plain item", TEXT, BACKGROUND),
            Self::Checklist(Some(_)) => ("Checklist", MUTED, BACKGROUND),
        }
    }

    fn current(self, p: &Painter, c: Pos2, size: f32, tones: Duotone) {
        match self {
            Self::Rail(i) | Self::Outline(i) => i.paint_duotone(p, c, size, tones),
            Self::Settings(g) => g.paint(p, c, size, tones),
            Self::Checklist(state) => {
                super::outlined::Outlined::new(p, c, size, tones).checklist(state)
            }
        }
    }

    fn previous(self, p: &Painter, c: Pos2, size: f32, pal: Palette, ink: C, bg: C) {
        let tones = Duotone {
            primary: pal.surface(),
            secondary: ink,
            background: bg,
        };
        match self {
            Self::Rail(i) => i.paint_filled(p, c, size, tones),
            Self::Outline(i) => i.paint_rounded(p, c, size, ink),
            Self::Settings(g) => g.paint_filled(p, c, size, tones),
            Self::Checklist(Some(CheckState::Active)) => checklist::active(p, c, size, pal.accent),
            Self::Checklist(state) => checklist::paint(p, c, size, state),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Overview,
    Messages,
    People,
    Access,
    Tools,
    Controls,
    Formatting,
    Settings,
}

const PAGES: [(Page, &str, &str); 8] = [
    (
        Page::Overview,
        "airc-icons",
        "Overview    /    Rail glyphs and frequently used actions",
    ),
    (
        Page::Messages,
        "airc-icons-messages",
        "Messages    /    Reading, writing and sharing",
    ),
    (
        Page::People,
        "airc-icons-people",
        "People and channels    /    Membership, feeds and notifications",
    ),
    (
        Page::Access,
        "airc-icons-access",
        "Access and time    /    Privacy, history and archives",
    ),
    (
        Page::Tools,
        "airc-icons-tools",
        "Tools and forge    /    Search, navigation and source changes",
    ),
    (
        Page::Controls,
        "airc-icons-controls",
        "Controls    /    Actions, arrows and disclosure states",
    ),
    (
        Page::Formatting,
        "airc-icons-formatting",
        "Formatting    /    Composer tools and checklist marks",
    ),
    (
        Page::Settings,
        "airc-icons-settings",
        "Settings and channels    /    Every navigation destination",
    ),
];

fn page(icon: Icon) -> Page {
    use Icon::*;
    match icon {
        Lock | Gear | Calendar | Folder | Trash | Forward => Page::Overview,
        Direct | Bookmark | BookmarkRemove | Compose | Pencil | Smile | Reply | React | Copy
        | Attach | NewTask | Send | Picture | Unread => Page::Messages,
        Home | Join | Leave | Person | PersonAdd | PersonRemove | Channel | Branch | Feed
        | Activity | Bell | BellOff => Page::People,
        Eye | EyeOff | Hourglass | Unlock | ShieldCheck | Key | Clock | History | Archive
        | RestoreArchive => Page::Access,
        Brand | Info | Help | Search | FindInList | Issue | ChangeRequest | Commit | Terminal
        | Refresh | Details | Diff => Page::Tools,
        Plus | More | MoreVertical | Close | Expand | Check | ChevronRight | ArrowDown
        | Disclosure(_) => Page::Controls,
        Formatting(_) => Page::Formatting,
    }
}

type Entry = (Sample, &'static str);

/// Keep the same glyph and payload coverage as the inspectors. The rail
/// has a second, filled baseline for eight of the ordinary outline icons.
fn inventory() -> Vec<(Page, Entry)> {
    let mut entries = Vec::new();
    for (icon, name) in Icon::sheet() {
        if icon.duotone_body().is_some() {
            entries.push((Page::Overview, (Sample::Rail(icon), name)));
        }
        entries.push((page(icon), (Sample::Outline(icon), name)));
    }
    entries.sort_by_key(|(_, (sample, _))| !matches!(sample, Sample::Rail(_)));
    for (state, name) in [
        (Some(CheckState::Open), "Open"),
        (Some(CheckState::Active), "In progress"),
        (Some(CheckState::Done), "Done"),
        (None, "Bullet"),
    ] {
        entries.push((Page::Formatting, (Sample::Checklist(state), name)));
    }
    for (glyph, name) in Glyph::SHEET {
        entries.push((Page::Settings, (Sample::Settings(glyph), name)));
    }
    entries
}

fn settings(pal: Palette, entries: &[Entry]) -> RgbaImage {
    let height = 154. * entries.len().div_ceil(4) as f32;
    render(vec2(WIDTH, height), None, |ui| {
        let p = ui.painter();
        plate(p, 0., 0., WIDTH, height, 0., BACKGROUND);
        for (row, chunk) in entries.chunks(4).enumerate() {
            let top = row as f32 * 154.;
            plate(p, 24., top + 8., 952., 136., 8., SIDEBAR);
            for (k, &(sample, title)) in chunk.iter().enumerate() {
                let x = 106. + 222. * k as f32;
                label(
                    p,
                    pos2(x, top + 29.),
                    Align2::LEFT_CENTER,
                    title,
                    13.,
                    MUTED,
                );
                for (j, tag) in ["A", "B"].into_iter().enumerate() {
                    let y = top + 68. + j as f32 * 48.;
                    if k == 0 {
                        label(
                            p,
                            pos2(49., y),
                            Align2::CENTER_CENTER,
                            tag,
                            14.,
                            if j == 0 { MUTED } else { pal.accent },
                        );
                    }
                    for (l, (ink, bg)) in [
                        (MUTED, SIDEBAR),
                        (TEXT, crate::theme::HOVER),
                        (TEXT, pal.selected),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let q = pos2(x + 16. + l as f32 * 57., y);
                        plate(p, q.x - 17., y - 15., 34., 30., 6., bg);
                        if j == 0 {
                            sample.previous(p, q, 17., pal, ink, bg);
                        } else {
                            sample.current(p, q, 17., Duotone::of(pal, ink, bg));
                        }
                    }
                }
            }
        }
    })
}

/// Show the same sequence at toolbar and inline sizes for a spacing check.
fn controls(pal: Palette, entries: &[Entry]) -> RgbaImage {
    render(vec2(WIDTH, 126.), None, |ui| {
        let p = ui.painter();
        plate(p, 0., 0., WIDTH, 126., 0., BACKGROUND);
        for (row, tag) in ["A", "B"].into_iter().enumerate() {
            let y = 36. + row as f32 * 52.;
            label(
                p,
                pos2(46., y),
                Align2::CENTER_CENTER,
                tag,
                14.,
                if row == 0 { MUTED } else { pal.accent },
            );
            for (x, size, step, ink, bg) in [
                (80., 17., 28., TEXT, TOOLBAR),
                (532., 13., 27., MUTED, BACKGROUND),
            ] {
                plate(p, x, y - 18., 423., 36., 6., bg);
                let start = x + 211.5 - step * (entries.len() - 1) as f32 / 2.;
                for (k, &(sample, _)) in entries.iter().enumerate() {
                    let c = pos2(start + k as f32 * step, y);
                    let (ink, bg) = if let Sample::Checklist(_) = sample {
                        let (_, ink, bg) = sample.surface();
                        plate(p, c.x - 12., y - 13., 24., 26., 3., bg);
                        (ink, bg)
                    } else {
                        (ink, bg)
                    };
                    if row == 0 {
                        sample.previous(p, c, size, pal, ink, bg);
                    } else {
                        sample.current(p, c, size, Duotone::of(pal, ink, bg));
                    }
                }
            }
        }
    })
}

#[test]
#[ignore = "writes a board for visual study"]
fn outlined_comparison() {
    let all = inventory();
    for (page, stem, description) in PAGES {
        let entries: Vec<_> = all
            .iter()
            .filter_map(|&(group, e)| (page == group).then_some(e))
            .collect();
        let study = Study {
            number: 1,
            title: "Outlined duotone",
            description,
            keys: &["Previous", "Default"],
            note: "24-unit grid    /    Angular corners, flat ends and selective fills. Compare A and B at the same size.",
        };
        let rows: Vec<_> = entries
            .iter()
            .map(|&(sample, title)| {
                let (family, _, bg) = sample.surface();
                (sample, title, family, bg)
            })
            .collect();
        study.both(stem, |pal, name, file| {
            let main = grid(
                &study,
                pal,
                ("Glyph", "Previous family"),
                &rows,
                |p, sample, k, c, size| {
                    let (_, ink, bg) = sample.surface();
                    if k == 1 {
                        sample.current(p, c, size, Duotone::of(pal, ink, bg));
                    } else {
                        sample.previous(p, c, size, pal, ink, bg);
                    }
                },
            );
            match page {
                Page::Overview => {
                    let selection = Glyph::SHEET
                        .into_iter()
                        .filter(|(g, _)| {
                            matches!(
                                g,
                                Glyph::Messages
                                    | Glyph::Notifications
                                    | Glyph::Privacy
                                    | Glyph::Policy
                            )
                        })
                        .map(|(g, name)| (Sample::Settings(g), name))
                        .collect::<Vec<_>>();
                    study.write(
                        file,
                        pal,
                        name,
                        &main,
                        &[
                            (
                                "In context",
                                "Rail   /   Home selected, Direct hovered, others idle",
                                &examples(pal),
                            ),
                            (
                                "Settings   /   17 pt",
                                "Each group   /   idle, hovered, selected",
                                &settings(pal, &selection),
                            ),
                        ],
                    );
                }
                Page::Settings => study.write(
                    file,
                    pal,
                    name,
                    &main,
                    &[(
                        "Navigation   /   17 pt",
                        "Each group   /   idle, hovered, selected",
                        &settings(pal, &entries),
                    )],
                ),
                _ => study.write(
                    file,
                    pal,
                    name,
                    &main,
                    &[(
                        "Side by side",
                        "Toolbar   /   17 pt on the left     ·     Inline   /   13 pt on the right",
                        &controls(pal, &entries),
                    )],
                ),
            }
        });
    }
}

#[test]
fn default_glyphs_fit_at_every_size() {
    let entries = inventory();
    for (page, _, _) in PAGES {
        assert!(
            entries.iter().any(|(group, _)| *group == page),
            "{page:?} is empty"
        );
    }
    for (page, (sample, name)) in entries {
        assert_eq!(
            PAGES.iter().filter(|(group, _, _)| *group == page).count(),
            1,
            "{name}"
        );
        for (_, size, _) in super::study::COLUMNS {
            super::inspector::assert_fits(name, size, |p, c| {
                sample.current(p, c, size, Duotone::of(Palette::MINT, TEXT, RAIL));
            });
        }
    }
}
