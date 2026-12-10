use std::collections::HashMap;
use std::sync::LazyLock;

use egui::{
    Align, Color32, CursorIcon, FontId, Frame, Id, Key, Label, Layout, Margin, Popup,
    PopupCloseBehavior, Rect, RectAlign, Response, RichText, Role, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, WidgetInfo, vec2,
};

use crate::icons::{Control, Icon};
use crate::theme::{
    BACKGROUND, BORDER, HOVER, MUTED, TEXT, accent, caption, on_selected, selected_fill,
};

/// The newest emoji version offered. Later emoji may lack a glyph in the
/// system emoji font.
const NEWEST: emojis::UnicodeVersion = emojis::UnicodeVersion::new(17, 0);
const GROUPS: [(&str, &str); 9] = [
    ("Smileys & Emotion", "😀"),
    ("People & Body", "👋"),
    ("Animals & Nature", "🌿"),
    ("Food & Drink", "🍊"),
    ("Travel & Places", "🚀"),
    ("Activities", "⚽"),
    ("Objects", "💡"),
    ("Symbols", "❤️"),
    ("Flags", "🏁"),
];
const COLUMNS: usize = 9;
const CELL: f32 = 34.0;
const GAP: f32 = 3.0;
const GRID_WIDTH: f32 = COLUMNS as f32 * CELL + (COLUMNS - 1) as f32 * GAP;
const WIDTH: f32 = GRID_WIDTH + 8.0;
const BODY_HEIGHT: f32 = 304.0;

#[derive(Clone, Copy)]
struct Emoji<'a> {
    value: &'a str,
    name: &'static str,
}

#[derive(Clone)]
struct Choice {
    value: String,
    name: &'static str,
}

impl Emoji<'_> {
    fn chosen(self) -> Choice {
        Choice {
            value: self.value.to_owned(),
            name: self.name,
        }
    }
}

/// Fully qualified emoji in Unicode CLDR order, each followed by its skin
/// tones, by group. Names are lowercase for search.
static CATALOG: LazyLock<[Vec<Emoji<'static>>; GROUPS.len()]> = LazyLock::new(|| {
    let mut groups = std::array::from_fn(|_| Vec::new());
    for base in emojis::iter() {
        let index = match base.group() {
            emojis::Group::SmileysAndEmotion => 0,
            emojis::Group::PeopleAndBody => 1,
            emojis::Group::AnimalsAndNature => 2,
            emojis::Group::FoodAndDrink => 3,
            emojis::Group::TravelAndPlaces => 4,
            emojis::Group::Activities => 5,
            emojis::Group::Objects => 6,
            emojis::Group::Symbols => 7,
            emojis::Group::Flags => 8,
        };
        let tones = base.skin_tones();
        let variants = tones.is_none().then_some(base).into_iter();
        for emoji in variants.chain(tones.into_iter().flatten()) {
            let value = emoji.as_str();
            if emoji.unicode_version() <= NEWEST && airc_proto::is_reaction_emoji(value) {
                let name = emoji.name();
                // The catalog lives as long as the process.
                let name = if name.chars().any(char::is_uppercase) {
                    &*name.to_lowercase().leak()
                } else {
                    name
                };
                groups[index].push(Emoji { value, name });
            }
        }
    }
    groups
});

/// Names by fully qualified emoji.
static NAMES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    catalog_emoji()
        .map(|emoji| (emoji.value, emoji.name))
        .collect()
});

static POPULAR: LazyLock<Vec<Emoji<'static>>> = LazyLock::new(|| {
    [
        "👍", "❤️", "😂", "🎉", "🙌", "👀", "✅", "🔥", "🚀", "👎", "💯", "🤔", "🙏", "👏", "💡",
        "✨", "👋", "🫡",
    ]
    .into_iter()
    .filter_map(|value| catalog_emoji().find(|emoji| emoji.value == value))
    .collect()
});

fn catalog_emoji() -> impl Iterator<Item = Emoji<'static>> {
    CATALOG.iter().flatten().copied()
}

/// The name of `value`, qualified or not, if the catalog offers it.
pub(super) fn name(value: &str) -> Option<&'static str> {
    NAMES.get(emojis::get(value)?.as_str()).copied()
}

fn search(query: &str) -> Vec<Emoji<'_>> {
    if airc_proto::is_reaction_emoji(query) {
        let name = name(query).unwrap_or("Pasted emoji");
        return vec![Emoji { value: query, name }];
    }

    let query = query.to_lowercase();
    let terms: Vec<_> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<_> = catalog_emoji()
        .filter(|emoji| terms.iter().all(|term| emoji.name.contains(term)))
        .collect();
    matches.sort_by_key(|emoji| {
        if emoji.name == query {
            0
        } else if emoji.name.starts_with(terms[0]) {
            1
        } else {
            2
        }
    });
    matches
}

#[derive(Clone, Default)]
struct State {
    query: String,
    category: Option<usize>,
}

enum Row<'a> {
    Heading(&'static str),
    Tiles(&'a [Emoji<'a>]),
}

fn section<'a>(rows: &mut Vec<Row<'a>>, heading: &'static str, items: &'a [Emoji<'a>]) {
    rows.push(Row::Heading(heading));
    rows.extend(items.chunks(COLUMNS).map(Row::Tiles));
}

/// Opens the emoji browser from either reaction control and returns the selected emoji.
pub(crate) fn show(anchor: &Response) -> Option<String> {
    let popup = Popup::from_toggle_button_response(anchor);
    let opening = anchor.clicked() && !popup.is_open();
    let id = anchor.id;
    popup
        .align(RectAlign::BOTTOM_END)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .gap(6.0)
        .frame(
            Frame::popup(&anchor.ctx.global_style())
                .corner_radius(12)
                .inner_margin(12),
        )
        .show(|ui| contents(ui, id, opening))
        .and_then(|popup| popup.inner)
}

pub(crate) fn contents(ui: &mut Ui, id: Id, opening: bool) -> Option<String> {
    let state_id = Id::unique("emoji-picker-state");
    let recent_id = Id::unique("recent-reaction-emoji");
    let (mut state, mut recent) = ui.data_mut(|data| {
        (
            if opening {
                State::default()
            } else {
                data.get_temp::<State>(state_id).unwrap_or_default()
            },
            data.get_temp::<Vec<Choice>>(recent_id).unwrap_or_default(),
        )
    });

    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing = vec2(GAP, 5.0);
    let (changed, enter) = search_field(ui, id, &mut state.query, opening);
    let mut reset_scroll = opening || changed;

    // One segmented control: the groups are alternatives, of which one is
    // chosen.
    Frame::new()
        .fill(BACKGROUND)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let segment = vec2(
                    (ui.available_width() / (GROUPS.len() + 1) as f32).floor(),
                    26.0,
                );
                let searching = !state.query.trim().is_empty();
                if category_button(
                    ui,
                    id.with("all"),
                    segment,
                    None,
                    "All emoji",
                    !searching && state.category.is_none(),
                )
                .clicked()
                {
                    state.query.clear();
                    state.category = None;
                    reset_scroll = true;
                }
                for (index, &(name, icon)) in GROUPS.iter().enumerate() {
                    let selected = !searching && state.category == Some(index);
                    let id = id.with(("category", index));
                    if category_button(ui, id, segment, Some(icon), name, selected).clicked() {
                        state.query.clear();
                        state.category = Some(index);
                        reset_scroll = true;
                    }
                }
            });
        });
    ui.add_space(2.0);

    let query = state.query.trim();
    let view_id = id.with((state.category, query));
    let matches = search(query);
    let recent_items: Vec<_> = recent
        .iter()
        .map(|item| Emoji {
            value: &item.value,
            name: item.name,
        })
        .collect();
    let mut rows = Vec::new();
    if !query.is_empty() {
        if !matches.is_empty() {
            section(&mut rows, "Search results", &matches);
        }
    } else if let Some(index) = state.category {
        section(&mut rows, GROUPS[index].0, &CATALOG[index]);
    } else {
        if recent_items.is_empty() {
            section(&mut rows, "Popular", &POPULAR);
        } else {
            section(&mut rows, "Recently used", &recent_items);
        }
        for (&(name, _), group) in GROUPS.iter().zip(CATALOG.iter()) {
            section(&mut rows, name, group);
        }
    }

    let mut scroll = ScrollArea::vertical()
        .id_salt("emoji-grid")
        .max_height(BODY_HEIGHT)
        .min_scrolled_height(BODY_HEIGHT)
        .auto_shrink([false, false]);
    if reset_scroll {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    let mut chosen = scroll
        .show_rows(ui, CELL, rows.len().max(1), |ui, visible| {
            if rows.is_empty() {
                ui.add_sized([WIDTH, CELL], Label::new(caption("No matching emoji")));
                return None;
            }

            let mut chosen = None;
            for index in visible {
                match rows[index] {
                    Row::Heading(name) => {
                        ui.allocate_ui_with_layout(
                            vec2(GRID_WIDTH, CELL),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(name)
                                        .family(crate::theme::bold_family())
                                        .size(13.0)
                                        .color(TEXT),
                                );
                            },
                        );
                    }
                    Row::Tiles(tiles) => {
                        ui.horizontal(|ui| {
                            for &emoji in tiles {
                                let id = view_id.with((index, emoji.value));
                                let response = tile(ui, id, vec2(CELL, CELL), emoji.name, false);
                                paint_emoji(ui, response.rect, emoji.value, 26.0);
                                if response.clicked() {
                                    chosen = Some(emoji.chosen());
                                }
                            }
                        });
                    }
                }
            }
            chosen
        })
        .inner;
    if enter && let Some(first) = matches.first() {
        chosen = Some(first.chosen());
    }

    ui.data_mut(|data| data.insert_temp(state_id, state));
    let chosen = chosen?;
    recent.retain(|item| item.value != chosen.value);
    recent.insert(0, chosen.clone());
    recent.truncate(COLUMNS * 2);
    ui.data_mut(|data| data.insert_temp(recent_id, recent));
    ui.close();
    Some(chosen.value)
}

fn search_field(ui: &mut Ui, id: Id, query: &mut String, opening: bool) -> (bool, bool) {
    let input_id = id.with("emoji-search");
    let focus = opening || ui.memory(|memory| memory.has_focus(input_id));
    let stroke = Stroke::new(1.0_f32, if focus { accent() } else { BORDER });
    Frame::new()
        .fill(BACKGROUND)
        .stroke(stroke)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(7, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (_, icon) = ui.allocate_space(vec2(22.0, 26.0));
                Icon::Search.paint(ui.painter(), icon.center(), 17.0, MUTED);
                let response = ui.add(
                    TextEdit::singleline(query)
                        .id(input_id)
                        .font(FontId::proportional(13.0))
                        .hint_text(
                            RichText::new("Search or paste an emoji")
                                .color(crate::theme::PLACEHOLDER),
                        )
                        .desired_width(WIDTH - 2.0 - 14.0 - 44.0 - 2.0 * GAP)
                        .margin(Margin::ZERO)
                        .align(egui::Align2::LEFT_CENTER)
                        .frame(egui::Frame::NONE),
                );
                let (_, clear) = ui.allocate_space(vec2(22.0, 26.0));
                let clear = !query.is_empty()
                    && Icon::Close
                        .control(
                            ui,
                            clear,
                            Control {
                                id: id.with("clear-emoji-search"),
                                label: "Clear emoji search",
                                visible: true,
                                selected: false,
                            },
                        )
                        .clicked();
                if clear {
                    query.clear();
                }
                if opening || clear {
                    response.request_focus();
                }
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                (response.changed() || clear, enter)
            })
            .inner
        })
        .inner
}

fn category_button(
    ui: &mut Ui,
    id: Id,
    size: egui::Vec2,
    icon: Option<&str>,
    name: &str,
    selected: bool,
) -> Response {
    let response = tile(ui, id, size, name, selected);
    if selected {
        // The outline of the chosen segment of a segmented control.
        ui.painter().rect_stroke(
            response.rect,
            6,
            Stroke::new(1.0_f32, accent().gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
    }
    let center = response.rect.center();
    if let Some(icon) = icon {
        paint_emoji(ui, response.rect, icon, 16.0);
    } else {
        let color = if selected { accent() } else { MUTED };
        for row in [-4.0, 0.0, 4.0] {
            for col in [-4.0, 0.0, 4.0] {
                ui.painter()
                    .circle_filled(center + vec2(col, row), 1.0, color);
            }
        }
    }
    response
}

fn tile(ui: &mut Ui, id: Id, size: egui::Vec2, name: &str, selected: bool) -> Response {
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, name));
    let fill = if selected || response.is_pointer_button_down_on() {
        selected_fill()
    } else if response.hovered() || response.has_focus() {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if response.has_focus() {
        let ring = if fill == selected_fill() {
            on_selected()
        } else {
            accent()
        };
        Stroke::new(1.0_f32, ring)
    } else {
        Stroke::NONE
    };
    ui.painter().rect(rect, 7, fill, stroke, StrokeKind::Inside);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name)
}

fn paint_emoji(ui: &Ui, rect: Rect, value: &str, size: f32) {
    let glyph = Rect::from_center_size(rect.center(), vec2(size, size));
    super::paint(ui, glyph, value, TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, pos2};

    /// Every emoji up to [`NEWEST`], each skin tone included.
    fn offered_versions() -> impl Iterator<Item = &'static emojis::Emoji> {
        emojis::iter()
            .flat_map(|base| {
                let tones = base.skin_tones();
                tones
                    .is_none()
                    .then_some(base)
                    .into_iter()
                    .chain(tones.into_iter().flatten())
            })
            .filter(|emoji| emoji.unicode_version() <= NEWEST)
    }

    #[test]
    fn every_emoji_offered_for_reactions_and_statuses_is_a_reaction_emoji() {
        for emoji in catalog_emoji().chain(POPULAR.iter().copied()) {
            assert!(
                airc_proto::is_reaction_emoji(emoji.value),
                "{}",
                emoji.value
            );
        }
        // The catalog leaves out no emoji up to the newest version offered.
        let refused: Vec<&str> = offered_versions()
            .map(emojis::Emoji::as_str)
            .filter(|value| !airc_proto::is_reaction_emoji(value))
            .collect();
        assert_eq!(refused, Vec::<&str>::new());
        assert_eq!(catalog_emoji().count(), offered_versions().count());
    }

    #[test]
    fn catalog_search_accepts_names_and_exact_emoji() {
        assert!(CATALOG.iter().all(|category| !category.is_empty()));
        assert!(catalog_emoji().count() > 3_900);
        assert_eq!(POPULAR.len(), COLUMNS * 2);
        assert_eq!(search("  ").len(), 0);
        assert_eq!(search("notanemojiname").len(), 0);
        assert_eq!(search(":fire_engine:")[0].value, "🚒");
        assert_eq!(search("ROCKET")[0].value, "🚀");
        assert_eq!(search("👩🏽‍💻")[0].value, "👩🏽‍💻");
        // Unqualified and fully qualified forms share a name.
        assert_eq!(name("❤"), Some("red heart"));
        assert_eq!(name("❤️"), Some("red heart"));
        assert_eq!(name("👍🏽"), Some("thumbs up: medium skin tone"));
        assert_eq!(name("🇵🇹"), Some("flag: portugal"));
        assert_eq!(name("a"), None);
    }

    #[test]
    fn browser_supports_search_paste_categories_and_recent_picks() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let id = Id::unique("test-emoji-picker");
        let popup_id = id.with("popup");
        let input_id = id.with("emoji-search");
        let frame = |events| {
            let mut picked = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(650.0, 480.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    CentralPanel::default().show(ui, |ui| {
                        picked = show(&super::super::add(ui, id, "Add reaction"));
                    });
                },
            );
            output.textures_delta.clear();
            picked
        };
        let click = |target| {
            let center = ctx.read_response(target).unwrap().rect.center();
            let event = |pressed| Event::PointerButton {
                pos: center,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            assert!(frame(vec![Event::PointerMoved(center), event(true)]).is_none());
            let picked = frame(vec![event(false)]);
            frame(Vec::new());
            picked
        };

        frame(Vec::new());
        assert_eq!(click(id), None);
        assert!(Popup::is_id_open(&ctx, popup_id));
        assert_eq!(click(input_id), None);
        assert!(Popup::is_id_open(&ctx, popup_id));
        frame(vec![Event::Text("rocket".to_owned())]);
        frame(Vec::new());
        let rocket = id.with((None::<usize>, "rocket")).with((1, "🚀"));
        assert_eq!(click(rocket).as_deref(), Some("🚀"));
        assert!(!Popup::is_id_open(&ctx, popup_id));

        assert_eq!(click(id), None);
        let recent = id.with((None::<usize>, "")).with((1, "🚀"));
        assert!(ctx.read_response(recent).is_some());
        assert_eq!(click(id.with(("category", 3))), None);
        let grapes = id.with((Some(3_usize), "")).with((1, "🍇"));
        assert!(ctx.read_response(grapes).is_some());

        assert_eq!(click(input_id), None);
        frame(vec![Event::Paste("👩🏽‍💻".to_owned())]);
        let picked = frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert_eq!(picked.as_deref(), Some("👩🏽‍💻"));
        assert!(!Popup::is_id_open(&ctx, popup_id));

        assert_eq!(click(id), None);
        let outside = pos2(610.0, 445.0);
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(outside),
                Event::PointerButton {
                    pos: outside,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        assert!(!Popup::is_id_open(&ctx, popup_id));
    }
}
