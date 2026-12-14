//! Glyph inspector: renders every [`Icon`] to a PNG contact sheet with the
//! same painter and tessellator the application uses.
//!
//! ```sh
//! cargo test -p airc-gui --lib glyph_inspector -- --ignored --nocapture
//! ```
//!
//! `AIRC_GLYPHS` names the output file (default `airc-glyphs.png` in the
//! temporary directory). `AIRC_GLYPHS_FILTER` keeps only glyphs whose name
//! contains the given text.
//!
//! The sheet has two parts. The glyph grid shows each glyph at 72 points
//! over its 24-unit design grid, then at an inline (13), toolbar (17), and
//! rail (21) size. The context part lays glyphs out with the application's
//! theme, fonts, and widgets: the rail, sidebar rows, a header toolbar,
//! message actions with one control hovered, the composer, a menu, and a
//! caption line.

use egui::{
    Align, Align2, Color32, Context, FontId, Id, Layout, Painter, Pos2, RawInput, Rect, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
    epaint::{ClippedShape, ImageData, Primitive, TextureId},
    pos2, vec2,
};

use super::Icon;
use crate::theme::{
    ACTIONS, ACTIONS_BORDER, BACKGROUND, BORDER, MUTED, RAIL, SIDEBAR, SURFACE, TEXT, TOOLBAR,
    accent, selected_fill,
};
use crate::widgets::{ConversationHeader, compose};

pub(crate) const PIXELS_PER_POINT: f32 = 2.0;
const CELL: Vec2 = vec2(132.0, 150.0);
const COLUMNS: usize = 6;
const LARGE: f32 = 72.0;
/// Height of the context part of the sheet.
const CONTEXT: f32 = 440.0;
/// The message action that the simulated pointer rests on.
const HOVERED_ACTION: usize = 1;

/// The two-tone glyphs: those of the rail's destinations
/// ([`Icon::paint_duotone`]) and those of the settings navigation. Each cell
/// shows the glyph at 48 points, then idle, hovered, and chosen at the size
/// its place paints it, first for lavender and then for pink. The outline,
/// fill and selection pill use the application palette.
///
/// ```sh
/// cargo test -p airc-gui --lib duotone_inspector -- --ignored --nocapture
/// ```
///
/// `AIRC_DUOTONE` names the output file (default `airc-duotone.png` in the
/// temporary directory). The sheet paints from each accent's palette and
/// leaves the palette in use alone.
#[test]
#[ignore = "writes a PNG for visual inspection"]
fn duotone_inspector() {
    use super::Duotone;
    use super::settings::Glyph;
    use crate::preferences::Accent;
    use crate::theme::{HOVER, Palette, SIDEBAR, SURFACE};

    /// A glyph of either family, and the backgrounds and size of its place.
    #[derive(Clone, Copy)]
    enum Duo {
        Rail(Icon),
        Settings(Glyph),
    }
    impl Duo {
        fn paint(self, painter: &Painter, center: Pos2, size: f32, tones: Duotone) {
            match self {
                Self::Rail(icon) => icon.paint_duotone(painter, center, size, tones),
                Self::Settings(glyph) => glyph.paint(painter, center, size, tones),
            }
        }
        /// The idle and hovered backgrounds, and the size, of its place.
        fn place(self) -> (Color32, Color32, f32) {
            match self {
                Self::Rail(_) => (RAIL, SURFACE, 21.0),
                Self::Settings(_) => (SIDEBAR, HOVER, 17.0),
            }
        }
    }

    let glyphs: Vec<(Duo, &str)> = Icon::sheet()
        .into_iter()
        .filter(|(icon, _)| icon.duotone_body().is_some())
        .map(|(icon, name)| (Duo::Rail(icon), name))
        .chain(Glyph::SHEET.map(|(glyph, name)| (Duo::Settings(glyph), name)))
        .collect();
    let palettes = [Accent::default(), Accent::Pink].map(|accent| {
        let [r, g, b] = accent.colour().expect("a named accent has a colour");
        Palette::from_accent(Color32::from_rgb(r, g, b))
    });
    let cell = vec2(150.0, 190.0);
    let columns = 6;
    let rows = glyphs.len().div_ceil(columns);
    let size = vec2(cell.x * columns as f32, cell.y * rows as f32);
    let sheet = render(size, None, |ui| {
        let painter = ui.painter();
        painter.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, BACKGROUND);
        for (index, &(duo, name)) in glyphs.iter().enumerate() {
            let min = pos2(
                (index % columns) as f32 * cell.x,
                (index / columns) as f32 * cell.y,
            );
            let inner = Rect::from_min_size(min, cell).shrink(6.0);
            let (idle, hover, glyph_size) = duo.place();
            painter.rect_filled(inner, 6.0, idle);
            let large = pos2(inner.center().x, inner.top() + 38.0);
            duo.paint(painter, large, 48.0, Duotone::of(palettes[0], MUTED, idle));
            for (row, palette) in palettes.iter().enumerate() {
                let y = inner.top() + 96.0 + 34.0 * row as f32;
                let states = [
                    (None, MUTED, idle),
                    (Some(hover), TEXT, hover),
                    (Some(palette.selected), TEXT, palette.selected),
                ];
                for (column, (pill, body, background)) in states.into_iter().enumerate() {
                    let center = pos2(inner.center().x + (column as f32 - 1.0) * 40.0, y);
                    if let Some(pill) = pill {
                        painter.rect_filled(
                            Rect::from_center_size(center, vec2(34.0, 30.0)),
                            8.0,
                            pill,
                        );
                    }
                    duo.paint(
                        painter,
                        center,
                        glyph_size,
                        Duotone::of(*palette, body, background),
                    );
                }
            }
            painter.text(
                pos2(inner.center().x, inner.bottom() - 10.0),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(11.0),
                MUTED,
            );
        }
    });
    crate::visual_study::reference(
        &sheet,
        "AIRC_DUOTONE",
        "airc-duotone.png",
        9,
        "Two-tone navigation",
        "Lavender and pink    /    Rail and settings glyphs at rest, hovered and selected",
        "MULTI",
    );
}

#[test]
#[ignore = "writes a PNG for visual inspection"]
fn glyph_inspector() {
    let filter = std::env::var("AIRC_GLYPHS_FILTER").unwrap_or_default();
    let icons: Vec<(Icon, &str)> = Icon::sheet()
        .into_iter()
        .filter(|(_, name)| name.contains(filter.as_str()))
        .collect();
    assert!(!icons.is_empty(), "no glyph name contains {filter:?}");
    let rows = icons.len().div_ceil(COLUMNS);
    let grid_height = CELL.y * rows as f32;
    let size = vec2(CELL.x * COLUMNS as f32, grid_height + CONTEXT);
    let context = Rect::from_min_size(pos2(0.0, grid_height), vec2(size.x, CONTEXT));
    let pointer = actions_origin(context) + vec2(32.0 * HOVERED_ACTION as f32 + 15.0, 14.0);
    let sheet = render(size, Some(pointer), |ui| {
        let painter = ui.painter();
        painter.rect_filled(Rect::from_min_size(Pos2::ZERO, size), 0.0, BACKGROUND);
        for (index, &(icon, name)) in icons.iter().enumerate() {
            let min = pos2(
                (index % COLUMNS) as f32 * CELL.x,
                (index / COLUMNS) as f32 * CELL.y,
            );
            cell(painter, Rect::from_min_size(min, CELL), icon, name);
        }
        in_context(ui, context);
    });
    crate::visual_study::reference(
        &sheet,
        "AIRC_GLYPHS",
        "airc-glyphs.png",
        8,
        "Glyph inventory",
        "Design grid and application sizes    /    Inline marks, toolbars and navigation",
        "LAVENDER",
    );
}

#[test]
fn a_tooltip_follows_the_control_where_the_pointer_stops() {
    let ctx = Context::default();
    let frame = |time, pointer: Option<Pos2>| {
        let mut output = ctx.run_ui(
            RawInput {
                time: Some(time),
                events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
                ..Default::default()
            },
            |ui| {
                for (icon, label, x) in [(Icon::Reply, "Reply", 120.), (Icon::More, "More", 150.)] {
                    icon.control(
                        ui,
                        Rect::from_center_size(pos2(x, 150.), vec2(28., 25.)),
                        super::Control {
                            id: Id::unique(label),
                            label,
                            visible: true,
                            selected: false,
                        },
                    );
                }
            },
        );
        output.textures_delta.clear();
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
    };
    frame(0., None);
    assert_eq!(frame(0.1, Some(pos2(120., 150.))), None);
    assert_eq!(frame(0.2, Some(pos2(150., 150.))), None);
    frame(0.9, None);
    assert_eq!(frame(1., None).as_deref(), Some("More"));
    frame(1.1, Some(pos2(500., 500.)));
    assert_eq!(frame(1.5, None), None);
}

/// The ordinary paint path must include both the accent fill and the outline.
#[test]
fn default_icon_uses_both_tones() {
    let (_, shapes, _) = run(vec2(40., 40.), PIXELS_PER_POINT, None, |ui| {
        Icon::Lock.paint(ui.painter(), pos2(20., 20.), 17., TEXT);
    });
    let fill = crate::theme::palette().surface();
    let mut paths = shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Path(path) => Some(path),
        _ => None,
    });
    assert!(paths.clone().any(|path| path.fill == fill));
    assert!(
        paths.any(|path| path.closed && path.stroke.color == egui::epaint::ColorMode::Solid(TEXT))
    );
}

#[test]
fn selection_lifts_the_fill_and_disabling_dims_both_tones() {
    let palette = crate::theme::Palette::default();
    let selected = super::Duotone::of(palette, TEXT, palette.selected);
    assert_eq!(selected.primary, TEXT);
    assert_eq!(
        selected.secondary,
        palette.surface().lerp_to_gamma(palette.accent, 0.3)
    );

    let disabled = super::Duotone::of(palette, MUTED.gamma_multiply(0.45), RAIL);
    assert!(disabled.primary.a() < 255);
    assert_eq!(disabled.secondary.a(), disabled.primary.a());
    assert_eq!(disabled.background, RAIL);
}

/// Every glyph stays inside its square at the size it is painted, so it
/// cannot bleed into a neighbouring control.
#[test]
fn glyphs_stay_inside_their_square() {
    let size = 24.0;
    for (icon, name) in Icon::sheet() {
        assert_fits(name, size, |p, c| icon.paint(p, c, size, Color32::WHITE));
    }
}

/// Check a rendered glyph against its size, including its stroke.
pub(super) fn assert_fits(name: &str, size: f32, paint: impl Fn(&Painter, Pos2)) {
    let side = size + 16.;
    let center = pos2(side / 2., side / 2.);
    let (ctx, shapes, _) = run(vec2(side, side), PIXELS_PER_POINT, None, |ui| {
        paint(ui.painter(), center)
    });
    let mut bounds = Rect::NOTHING;
    for primitive in ctx.tessellate(shapes, PIXELS_PER_POINT) {
        if let Primitive::Mesh(mesh) = primitive.primitive {
            for vertex in mesh.vertices.iter().filter(|v| v.color.a() > 0) {
                bounds.extend_with(vertex.pos);
            }
        }
    }
    assert!(bounds.is_positive(), "{name} paints nothing");
    // One point of slack covers the anti-aliasing feather.
    let square = Rect::from_center_size(center, vec2(size, size)).expand(1.0);
    assert!(
        square.contains_rect(bounds),
        "{name} paints {bounds:?} outside {square:?}"
    );
}

fn cell(painter: &Painter, rect: Rect, icon: Icon, name: &str) {
    let inner = rect.shrink(6.0);
    painter.rect_filled(inner, 6.0, RAIL);

    // The 24-unit design grid behind the large glyph.
    let grid = Rect::from_center_size(
        pos2(inner.center().x, inner.top() + 8.0 + LARGE / 2.0),
        vec2(LARGE, LARGE),
    );
    let unit = LARGE / 24.0;
    for step in 0..=24 {
        let offset = step as f32 * unit;
        let color = if step % 12 == 0 {
            BORDER
        } else if step % 4 == 0 {
            BORDER.gamma_multiply(0.6)
        } else {
            BORDER.gamma_multiply(0.25)
        };
        let stroke = Stroke::new(0.5, color);
        let x = grid.left() + offset;
        let y = grid.top() + offset;
        painter.line_segment([pos2(x, grid.top()), pos2(x, grid.bottom())], stroke);
        painter.line_segment([pos2(grid.left(), y), pos2(grid.right(), y)], stroke);
    }
    icon.paint(painter, grid.center(), LARGE, TEXT);

    // Sizes the application paints: an inline mark (13), a toolbar control
    // (17), and a rail destination (21).
    let row = grid.bottom() + 20.0;
    let at = |dx: f32| pos2(inner.center().x + dx, row);
    icon.paint(painter, at(-38.0), 13.0, accent());
    let toolbar = Rect::from_center_size(at(-6.0), vec2(30.0, 28.0));
    painter.rect_filled(toolbar, 6.0, TOOLBAR);
    icon.paint(painter, toolbar.center(), 17.0, TEXT);
    let rail = Rect::from_center_size(at(32.0), vec2(33.0, 30.0));
    painter.rect_stroke(rail, 8.0, Stroke::new(0.5, BORDER), StrokeKind::Inside);
    icon.paint(painter, rail.center(), 21.0, MUTED);

    painter.text(
        pos2(inner.center().x, inner.bottom() - 9.0),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(11.0),
        MUTED,
    );
}

const MESSAGE_TOP: f32 = ConversationHeader::HEIGHT + 20.0;

/// Where the message action bar starts: over the top right of the message.
fn actions_origin(context: Rect) -> Pos2 {
    pos2(
        context.right() - 32.0 - 6.0 * 32.0,
        context.top() + MESSAGE_TOP,
    )
}

/// Glyphs in the places the application uses them, built from its widgets.
fn in_context(ui: &mut Ui, context: Rect) {
    let area = context.shrink(12.0);
    ui.painter().rect_filled(area, 8.0, RAIL);

    // The rail: destinations with a selection and badges.
    let rail = Rect::from_min_size(area.min, vec2(64.0, area.height()));
    place(
        ui,
        rail.shrink2(vec2(6.0, 10.0)),
        Layout::top_down(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (index, (icon, label, badge)) in [
                (Icon::Home, "Home", 0),
                (Icon::Direct, "Direct", 3),
                (Icon::Unread, "Unread", 12),
                (Icon::Activity, "Activity", 1),
                (Icon::Bookmark, "Later", 0),
            ]
            .into_iter()
            .enumerate()
            {
                icon.destination(
                    ui,
                    Id::unique(("rail", index)),
                    label,
                    index == 0,
                    badge,
                    54.0,
                );
            }
        },
    );

    // The sidebar: conversation rows as `panels` paints them.
    let sidebar = Rect::from_min_size(rail.right_top(), vec2(250.0, area.height()));
    ui.painter().rect_filled(sidebar, 0.0, SIDEBAR);
    let mut row = Rect::from_min_size(sidebar.min + vec2(8.0, 12.0), vec2(234.0, 27.0));
    for (icon, depth, title, active, unread) in [
        (Icon::Channel, 0, "general", true, 0),
        (Icon::Branch, 1, "release-notes", false, 4),
        (Icon::Channel, 0, "design", false, 0),
        (Icon::Lock, 0, "old-planning", false, 0),
        (Icon::Direct, 0, "Ada, Grace", false, 1),
    ] {
        if active {
            ui.painter().rect_filled(row, 6.0, selected_fill());
        }
        let color = if active || unread > 0 { TEXT } else { MUTED };
        let x = row.left() + 10.0 + depth as f32 * 12.0;
        icon.paint_duotone(
            ui.painter(),
            pos2(x + 7., row.center().y),
            15.,
            super::Duotone::on(color, if active { selected_fill() } else { SIDEBAR }),
        );
        ui.painter().text(
            pos2(x + 23.0, row.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(13.0),
            color,
        );
        if unread > 0 {
            let at = pos2(row.right() - 16.0, row.center().y);
            ui.painter().rect_filled(
                Rect::from_center_size(at, vec2(24.0, 17.0)),
                8.0,
                selected_fill(),
            );
            ui.painter().text(
                at,
                Align2::CENTER_CENTER,
                unread.to_string(),
                FontId::proportional(11.0),
                accent(),
            );
        }
        row = row.translate(vec2(0.0, 29.0));
    }
    // Channel actions with the same buttons and style as the popup.
    let menu = Rect::from_min_size(
        pos2(sidebar.left() + 12.0, row.top() + 14.0),
        vec2(220.0, 0.0),
    );
    place(
        ui,
        menu.with_max_y(area.bottom() - 10.0),
        Layout::top_down_justified(Align::Min),
        |ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_width(200.0);
                let groups: [&[(Icon, &str)]; 3] = [
                    &[
                        (Icon::Unread, "Jump to first unread"),
                        (Icon::BellOff, "Mute notifications"),
                        (Icon::EyeOff, "Ignored chat…"),
                    ],
                    &[
                        (Icon::PersonAdd, "Invite participants…"),
                        (Icon::Feed, "Follow sub-channels…"),
                    ],
                    &[(Icon::Gear, "Channel settings…")],
                ];
                for (index, group) in groups.into_iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    for (icon, label) in group {
                        icon.menu_item(ui, label);
                    }
                }
            });
        },
    );

    // The conversation: header toolbar, a message with its actions, composer.
    let main = Rect::from_min_max(sidebar.right_top(), area.max);
    place(ui, main, Layout::top_down(Align::Min), |ui| {
        ConversationHeader {
            title: "general",
            history: false,
            icon: Icon::Channel,
            details_open: Some(true),
            online: true,
            ignored: None,
        }
        .show(ui, |_| {});
    });

    let message = main.min + vec2(20.0, MESSAGE_TOP);
    ui.painter().text(
        message,
        Align2::LEFT_TOP,
        "Ada",
        FontId::proportional(14.0),
        TEXT,
    );
    ui.painter().text(
        message + vec2(0.0, 20.0),
        Align2::LEFT_TOP,
        "The release notes are ready for review.",
        FontId::proportional(14.0),
        TEXT,
    );
    let origin = actions_origin(context);
    let actions = Rect::from_min_size(origin - vec2(4.0, 3.0), vec2(6.0 * 32.0 + 6.0, 34.0));
    ui.painter().rect_filled(actions, 8.0, ACTIONS);
    ui.painter().rect_stroke(
        actions,
        8.0,
        Stroke::new(1.0, ACTIONS_BORDER),
        StrokeKind::Inside,
    );
    place(
        ui,
        Rect::from_min_size(origin, vec2(6.0 * 32.0, 28.0)),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (index, (icon, label)) in [
                (Icon::React, "React"),
                (Icon::Reply, "Reply"),
                (Icon::Forward, "Forward"),
                (Icon::Bookmark, "Save"),
                (Icon::Copy, "Copy"),
                (Icon::MoreVertical, "More"),
            ]
            .into_iter()
            .enumerate()
            {
                icon.button(ui, Id::unique(("action", index)), label, true, false);
            }
        },
    );
    // A caption line with glyphs at text size.
    let caption = message + vec2(0.0, 62.0);
    let mut x = caption.x;
    for (icon, text) in [
        (Icon::Lock, "Encrypted"),
        (Icon::Reply, "3 replies"),
        (Icon::Check, "Read by 4"),
        (Icon::Picture, "diagram.png"),
    ] {
        icon.paint(ui.painter(), pos2(x + 6.0, caption.y), 12.0, MUTED);
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), FontId::proportional(12.0), MUTED);
        let width = galley.size().x;
        ui.painter().galley(
            pos2(x + 16.0, caption.y - galley.size().y / 2.0),
            galley,
            MUTED,
        );
        x += 16.0 + width + 16.0;
    }

    let composer = Rect::from_min_max(
        pos2(main.left() + 16.0, area.bottom() - 112.0),
        pos2(main.right() - 16.0, area.bottom() - 16.0),
    );
    ui.painter().rect_filled(composer, 10.0, SURFACE);
    ui.painter()
        .rect_stroke(composer, 10.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let id = Id::unique("inspector-composer");
    place(
        ui,
        composer.shrink2(vec2(11., 6.)),
        Layout::top_down(Align::Min),
        |ui| {
            compose::formatting_toolbar(ui, id, true);
        },
    );
    ui.painter().text(
        composer.left_center() + vec2(14.0, 6.0),
        Align2::LEFT_CENTER,
        "The updated icons are ready for review.",
        FontId::proportional(14.0),
        TEXT,
    );
    let bottom = Rect::from_min_max(
        composer.left_bottom() + vec2(11., -36.),
        composer.max - vec2(10., 6.),
    );
    place(ui, bottom, Layout::left_to_right(Align::Center), |ui| {
        compose::attach_button(ui, id, true);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            compose::send_button(ui, id, true);
            compose::task_button(ui, id, true);
        });
    });
}

/// Runs `add` in a child `Ui` confined to `rect`.
fn place(ui: &mut Ui, rect: Rect, layout: Layout, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), add);
}

/// A texture upload of one frame.
type Texture = (TextureId, ImageData);

/// Runs two frames of `size` points with the application's theme, the
/// pointer resting at `pointer`, and `paint` drawing each. The first frame
/// loads fonts and lays out widgets; the second is the one returned, with
/// its context, shapes, and every texture upload of both frames.
fn run(
    size: Vec2,
    density: f32,
    pointer: Option<Pos2>,
    paint: impl Fn(&mut Ui),
) -> (Context, Vec<ClippedShape>, Vec<Texture>) {
    let ctx = Context::default();
    crate::theme::install(&ctx);
    let mut textures = Vec::new();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
            ..Default::default()
        };
        input
            .viewports
            .entry(input.viewport_id)
            .or_default()
            .native_pixels_per_point = Some(density);
        let mut output = ctx.run_ui(input, |ui| paint(ui));
        textures.extend(
            output
                .textures_delta
                .set
                .clone()
                .into_iter()
                .flat_map(|(id, deltas)| deltas.into_iter().map(move |delta| (id, delta))),
        );
        output.textures_delta.clear();
        shapes = std::mem::take(&mut output.shapes);
    }
    let textures = apply(textures);
    (ctx, shapes, textures)
}

/// Folds texture uploads, whole images and patches, into one image per
/// texture.
fn apply(deltas: Vec<(TextureId, egui::epaint::ImageDelta)>) -> Vec<Texture> {
    let mut textures: Vec<(TextureId, egui::ColorImage)> = Vec::new();
    for (id, delta) in deltas {
        let ImageData::Color(image) = delta.image;
        match delta.pos {
            None => {
                textures.retain(|(existing, _)| *existing != id);
                textures.push((id, (*image).clone()));
            }
            Some([x0, y0]) => {
                let Some((_, target)) = textures.iter_mut().find(|(existing, _)| *existing == id)
                else {
                    continue;
                };
                let [width, height] = image.resolution();
                let stride = target.resolution()[0];
                for y in 0..height {
                    for x in 0..width {
                        target.pixels_mut()[(y0 + y) * stride + x0 + x] =
                            image.pixels()[y * width + x];
                    }
                }
            }
        }
    }
    textures
        .into_iter()
        .map(|(id, image)| (id, ImageData::Color(image.into())))
        .collect()
}

/// Paints, tessellates, and rasterizes a frame of `size` points.
pub(crate) fn render(
    size: Vec2,
    pointer: Option<Pos2>,
    paint: impl Fn(&mut Ui),
) -> image::RgbaImage {
    render_at(size, PIXELS_PER_POINT, pointer, paint)
}

/// Render at a device's pixel density before magnifying the pixels for comparison.
pub(super) fn render_at(
    size: Vec2,
    density: f32,
    pointer: Option<Pos2>,
    paint: impl Fn(&mut Ui),
) -> image::RgbaImage {
    let (ctx, shapes, textures) = run(size, density, pointer, paint);
    let width = (size.x * density) as u32;
    let height = (size.y * density) as u32;
    let mut pixels = vec![[0.0_f32; 3]; (width * height) as usize];
    for primitive in ctx.tessellate(shapes, density) {
        let clip = primitive.clip_rect;
        let Primitive::Mesh(mesh) = primitive.primitive else {
            continue;
        };
        let texture = textures.iter().find_map(|(id, image)| match image {
            ImageData::Color(image) if *id == mesh.texture_id => Some(image.clone()),
            _ => None,
        });
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let vertices = [0, 1, 2].map(|k| mesh.vertices[triangle[k] as usize]);
            fill_triangle(
                &mut pixels,
                (width, height),
                density,
                clip,
                vertices,
                texture.as_deref(),
            );
        }
    }
    image::RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b] = pixels[(y * width + x) as usize];
        image::Rgba([to_byte(r), to_byte(g), to_byte(b), 255])
    })
}

fn to_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Blends one textured, vertex-coloured triangle (premultiplied alpha) into
/// `pixels`, sampling each pixel at its centre and skipping pixels outside
/// `clip`.
fn fill_triangle(
    pixels: &mut [[f32; 3]],
    (width, height): (u32, u32),
    density: f32,
    clip: Rect,
    vertices: [egui::epaint::Vertex; 3],
    texture: Option<&egui::ColorImage>,
) {
    let q = vertices.map(|v| v.pos * density);
    let area = (q[1] - q[0]).x * (q[2] - q[0]).y - (q[2] - q[0]).x * (q[1] - q[0]).y;
    if area.abs() < 1e-9 {
        return;
    }
    let clip = Rect::from_min_max(clip.min * density, clip.max * density);
    let low = |v: [f32; 3], floor: f32| {
        v.into_iter()
            .fold(f32::MAX, f32::min)
            .max(floor)
            .floor()
            .max(0.0) as u32
    };
    let high = |v: [f32; 3], ceiling: f32, limit: u32| {
        (v.into_iter()
            .fold(f32::MIN, f32::max)
            .min(ceiling)
            .ceil()
            .max(0.0) as u32)
            .min(limit - 1)
    };
    let xs = q.map(|p| p.x);
    let ys = q.map(|p| p.y);
    let colors = vertices.map(|v| v.color.to_array().map(|c| f32::from(c) / 255.0));
    for y in low(ys, clip.top())..=high(ys, clip.bottom(), height) {
        for x in low(xs, clip.left())..=high(xs, clip.right(), width) {
            // Sampled a fraction of a pixel off its centre: a centre that
            // lies on the edge two triangles share would be inside both, and
            // a translucent stroke would be blended there twice.
            let at = pos2(x as f32 + 0.5 + 1.0 / 1024.0, y as f32 + 0.5 + 1.0 / 512.0);
            if !clip.contains(at) {
                continue;
            }
            let edge = |a: Pos2, b: Pos2| ((b - a).x * (at - a).y - (at - a).x * (b - a).y) / area;
            let weights = [edge(q[1], q[2]), edge(q[2], q[0]), edge(q[0], q[1])];
            if weights.iter().any(|&w| w < 0.0) {
                continue;
            }
            let mut color: [f32; 4] =
                std::array::from_fn(|i| (0..3).map(|k| weights[k] * colors[k][i]).sum());
            if let Some(texture) = texture {
                let uv = (0..3).fold(Vec2::ZERO, |sum, k| {
                    sum + vertices[k].uv.to_vec2() * weights[k]
                });
                for (channel, value) in color.iter_mut().zip(sample(texture, uv)) {
                    *channel *= value;
                }
            }
            let target = &mut pixels[(y * width + x) as usize];
            for i in 0..3 {
                target[i] = color[i] + target[i] * (1.0 - color[3]);
            }
        }
    }
}

/// Samples `texture` at `uv` with bilinear filtering and clamped edges, as a
/// GPU does for egui's textures, which use linear filtering. Channels are
/// premultiplied, from 0 to 1.
fn sample(texture: &egui::ColorImage, uv: Vec2) -> [f32; 4] {
    let [width, height] = texture.resolution();
    let texel = |x: isize, y: isize| {
        let x = x.clamp(0, width as isize - 1) as usize;
        let y = y.clamp(0, height as isize - 1) as usize;
        texture.pixels()[y * width + x]
            .to_array()
            .map(|channel| f32::from(channel) / 255.0)
    };
    // Texel centres sit at half-integer coordinates.
    let x = uv.x * width as f32 - 0.5;
    let y = uv.y * height as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as isize, y0 as isize);
    let [a, b, c, d] = [
        texel(x0, y0),
        texel(x0 + 1, y0),
        texel(x0, y0 + 1),
        texel(x0 + 1, y0 + 1),
    ];
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}
