//! Where characters, icon spaces and link labels are in a galley, and
//! what a link label does when pointed at or clicked.

use egui::{Galley, Rect, Ui};

use crate::icons::Icon;
use crate::markdown;
use crate::theme::literal;

pub(super) fn link_response(ui: &Ui, response: egui::Response, link: &markdown::Link) {
    let url = literal(&link.url, false);
    let opens = link.opens();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, opens, &url));
    if opens {
        if let Some(target) = &link.preview {
            target.hover(&response, &link.url);
        } else if link.forge == Some(crate::forge::Kind::Commit)
            && let Some((_, hash)) = link.url.rsplit_once('/')
        {
            response.context_menu(|ui| {
                if Icon::Copy.menu_item(ui, "Copy commit hash").clicked() {
                    ui.ctx().copy_text(hash.to_owned());
                    ui.close();
                }
            });
        }
        if link.preview.is_none() {
            response.clone().on_hover_text(format!("Open {url}"));
        }
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&link.url));
        }
    } else {
        response.on_hover_text(format!(
            "{url} is not opened: only http and https addresses are",
        ));
    }
}

/// The row and area of the character at byte `at` of the galley's text.
pub(super) fn glyph_rect(galley: &Galley, at: usize) -> Option<(usize, Rect)> {
    let (number, offset, glyph) = glyph_at(galley, at)?;
    Some((number, glyph.logical_rect().translate(offset)))
}

/// The row of the character at byte `at`, that row's offset in the galley,
/// and the character's glyph.
fn glyph_at(galley: &Galley, at: usize) -> Option<(usize, egui::Vec2, &egui::epaint::text::Glyph)> {
    let mut index = galley.text().get(..at)?.chars().count();
    for (number, placed) in galley.rows.iter().enumerate() {
        let row = &placed.row;
        let count = row.glyphs.len() + usize::from(placed.ends_with_newline);
        if index >= count {
            index -= count;
            continue;
        }
        return Some((number, placed.pos.to_vec2(), row.glyphs.get(index)?));
    }
    None
}

/// The area of the icon space laid out at byte `at`, before a forge
/// reference or the text of a checklist item: from the end of the character
/// before it on its row to the first character after it. The layout puts letter spacing before each of its
/// characters, so the space starts where that character ends.
pub(super) fn gap_rect(galley: &Galley, at: usize) -> Option<Rect> {
    let end = at + markdown::ICON_SPACE.len();
    let (row, first) = glyph_rect(galley, at)?;
    let before = galley.text()[..at]
        .chars()
        .next_back()
        .and_then(|previous| glyph_rect(galley, at - previous.len_utf8()));
    let left = match before {
        Some((previous_row, previous)) if previous_row == row => previous.right(),
        _ => first.left(),
    };
    let right = match glyph_rect(galley, end) {
        Some((label_row, label)) if label_row == row => label.left(),
        _ => glyph_rect(galley, end - 1)?.1.right(),
    };
    // Centred on the middle of the capitals, about 0.3 of the font's height
    // above the baseline, which the line spacing below the text does not
    // move.
    let (_, offset, glyph) = glyph_at(galley, at)?;
    let middle = offset.y + glyph.pos.y - glyph.font_height * 0.3;
    Some(Rect::from_x_y_ranges(
        left..=right.max(first.right()),
        middle - first.height() / 2.0..=middle + first.height() / 2.0,
    ))
}

/// The area of each link's label in `galley`, one rectangle per line the
/// label is on.
pub(super) fn link_rects(
    galley: &Galley,
    links: Vec<crate::markdown::Link>,
) -> Vec<(Rect, crate::markdown::Link)> {
    links
        .into_iter()
        .flat_map(|link| {
            label_rects(galley, link.label.clone())
                .into_iter()
                .map(move |rect| (rect, link.clone()))
        })
        .collect()
}

pub(super) fn label_rects(galley: &Galley, range: std::ops::Range<usize>) -> Vec<Rect> {
    use egui::text::CCursor;
    let mut areas = Vec::new();
    let text = galley.text();
    if let Some(label) = text.get(range.clone()) {
        let before = &text[..range.start];
        let first = before.chars().count();
        let mut line: Option<Rect> = None;
        for index in first..first + label.chars().count() {
            let from = galley.pos_from_cursor(CCursor {
                prefer_next_row: true,
                ..CCursor::new(index)
            });
            let to = galley.pos_from_cursor(CCursor::new(index + 1));
            // Hidden characters of a shortened hash take no space.
            if to.top() != from.top() || to.left() <= from.left() {
                continue;
            }
            let glyph = Rect::from_min_max(from.left_top(), to.left_bottom());
            match &mut line {
                Some(area) if area.top() == glyph.top() => *area = area.union(glyph),
                _ => {
                    if let Some(area) = line.replace(glyph) {
                        areas.push(area);
                    }
                }
            }
        }
        if let Some(area) = line {
            areas.push(area);
        }
    }
    areas
}
