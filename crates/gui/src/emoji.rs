//! Native color glyphs for emoji controls, with a text fallback.

pub(crate) mod picker;
pub(super) mod reaction_hover;

use egui::{
    Align2, CursorIcon, FontId, Id, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, vec2,
};

use crate::icons::Icon;
use crate::theme::{ACCENT, BORDER, HOVER, SURFACE, TEXT};
pub(crate) use picker::show as picker;

const ICON_SIZE: f32 = 17.0;
const PILL_HEIGHT: f32 = 25.0;

pub(crate) fn button(
    ui: &mut Ui,
    id: Id,
    emoji: &str,
    count: usize,
    selected: bool,
    enabled: bool,
) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let count_galley =
            ui.painter()
                .layout_no_wrap(count.to_string(), FontId::proportional(13.0), TEXT);
        let width = ICON_SIZE + 5.0 + count_galley.size().x + 12.0;
        let (_, rect) = ui.allocate_space(vec2(width, PILL_HEIGHT));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, enabled, selected, format!("{emoji} {count}"))
        });
        let color = paint_pill(ui, &response, selected);
        let icon = Rect::from_center_size(
            Pos2::new(rect.left() + 6.0 + ICON_SIZE * 0.5, rect.center().y),
            vec2(ICON_SIZE, ICON_SIZE),
        );
        paint(ui, icon, emoji, color);
        let position = Pos2::new(
            icon.right() + 5.0,
            rect.center().y - count_galley.size().y * 0.5,
        );
        ui.painter()
            .galley_with_override_text_color(position, count_galley, color);
        response.on_hover_cursor(CursorIcon::PointingHand)
    })
    .inner
}

pub(crate) fn add(ui: &mut Ui, id: Id, label: &str) -> Response {
    let (_, rect) = ui.allocate_space(vec2(31.0, PILL_HEIGHT));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let selected = egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
    let color = paint_pill(ui, &response, selected);
    Icon::React.paint(ui.painter(), rect.center(), ICON_SIZE, color);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

/// A pill showing one emoji and a cross. A click asks to remove the emoji.
pub(crate) fn removable(ui: &mut Ui, id: Id, emoji: &str) -> Response {
    let (_, rect) = ui.allocate_space(vec2(ICON_SIZE + 33.0, PILL_HEIGHT));
    let response = ui.interact(rect, id, Sense::click());
    let label = format!("Remove {emoji}");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    let color = paint_pill(ui, &response, false);
    let icon = Rect::from_center_size(
        Pos2::new(rect.left() + 8.0 + ICON_SIZE * 0.5, rect.center().y),
        vec2(ICON_SIZE, ICON_SIZE),
    );
    paint(ui, icon, emoji, TEXT);
    Icon::Close.paint(
        ui.painter(),
        Pos2::new(icon.right() + 10.0, rect.center().y),
        11.0,
        color,
    );
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub(crate) fn overflow(ui: &mut Ui, hidden: usize) -> Response {
    let text = format!("+{hidden}");
    let (_, rect) = ui.allocate_space(vec2(32.0, PILL_HEIGHT));
    let response = ui.interact(
        rect,
        ui.make_persistent_id("more-reactions"),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), "More reactions"));
    let color = paint_pill(ui, &response, false);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.0),
        color,
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("More reactions")
}

fn paint_pill(ui: &Ui, response: &Response, selected: bool) -> egui::Color32 {
    let visuals = ui.style().interact(response);
    let fill = if response.hovered() || response.has_focus() {
        HOVER
    } else {
        SURFACE
    };
    let outline = if response.has_focus() {
        Stroke::new(1.0_f32, ACCENT)
    } else if selected {
        Stroke::new(1.0_f32, BORDER.gamma_multiply(1.45))
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        response.rect,
        PILL_HEIGHT / 2.0,
        fill,
        outline,
        StrokeKind::Inside,
    );
    visuals.fg_stroke.color
}

pub(crate) fn paint(ui: &Ui, rect: Rect, emoji: &str, text_color: egui::Color32) {
    #[cfg(target_os = "macos")]
    if let Some(texture) = macos::texture(ui.ctx(), emoji, rect.height() >= 48.0) {
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        return;
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        emoji,
        FontId::proportional(rect.height()),
        text_color,
    );
}

#[cfg(target_os = "macos")]
mod macos {
    use std::collections::{HashMap, VecDeque};

    use core_foundation::{
        attributed_string::CFMutableAttributedString,
        base::{CFRange, TCFType},
        string::CFString,
    };
    use core_graphics::{
        base::{kCGBitmapByteOrder32Big, kCGImageAlphaPremultipliedLast},
        color_space::CGColorSpace,
        context::CGContext,
    };
    use core_text::{font, line::CTLine};
    use egui::{ColorImage, Context, Id, TextureHandle, TextureOptions};

    #[derive(Clone, Default)]
    struct EmojiCache {
        entries: HashMap<String, Option<TextureHandle>>,
        order: VecDeque<String>,
    }

    pub(super) fn texture(ctx: &Context, value: &str, large: bool) -> Option<TextureHandle> {
        let id = Id::unique(("color-emoji-cache", large));
        if let Some(cached) = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<EmojiCache>(id)
                .entries
                .get(value)
                .cloned()
        }) {
            return cached;
        }
        let (resolution, cache_limit) = if large { (128, 32) } else { (48, 128) };
        let texture = rasterize(value, resolution)
            .map(|image| ctx.load_texture("color emoji", image, TextureOptions::LINEAR));
        ctx.data_mut(|data| {
            let cache = data.get_temp_mut_or_default::<EmojiCache>(id);
            if cache.entries.len() == cache_limit
                && let Some(evict) = cache.order.pop_front()
            {
                cache.entries.remove(&evict);
            }
            cache.order.push_back(value.to_owned());
            cache.entries.insert(value.to_owned(), texture.clone());
        });
        texture
    }

    fn rasterize(value: &str, resolution: usize) -> Option<ColorImage> {
        let side = resolution as f64;
        let font = font::new_from_name("AppleColorEmoji", side * (38.0 / 48.0)).ok()?;
        let mut text = CFMutableAttributedString::new();
        text.replace_str(&CFString::new(value), CFRange::init(0, 0));
        // NSFont is the value of Core Text's font attribute key on macOS.
        let font_attribute = CFString::new("NSFont");
        text.set_attribute(
            CFRange::init(0, text.char_len()),
            font_attribute.as_concrete_TypeRef(),
            &font,
        );
        let line = CTLine::new_with_attributed_string(text.as_concrete_TypeRef().cast());
        let mut pixels = CGContext::create_bitmap_context(
            None,
            resolution,
            resolution,
            8,
            resolution * 4,
            &CGColorSpace::create_device_rgb(),
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big,
        );
        let bounds = line.get_image_bounds(&pixels);
        let longest = bounds.size.width.max(bounds.size.height);
        if !longest.is_finite() || longest <= 0.0 {
            return None;
        }
        let scale = ((side - 4.0) / longest).min(1.0);
        pixels.translate(
            (side - bounds.size.width * scale) * 0.5,
            (side - bounds.size.height * scale) * 0.5,
        );
        pixels.scale(scale, scale);
        pixels.set_text_position(-bounds.origin.x, -bounds.origin.y);
        line.draw(&pixels);
        pixels.flush();
        let rgba = pixels.data();
        rgba.as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0)
            .then(|| ColorImage::from_rgba_premultiplied([resolution, resolution], rgba))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn native_emoji_raster_retains_color_and_alpha() {
            for (emoji, resolution) in [("🎉", 48), ("👍", 48), ("❤", 48), ("👩‍💻", 48), ("🎉", 128)]
            {
                let image = rasterize(emoji, resolution)
                    .unwrap_or_else(|| panic!("missing glyph for {emoji}"));
                assert_eq!(image.resolution(), [resolution, resolution]);
                assert!(image.pixels().iter().any(|pixel| pixel.a() == 0), "{emoji}");
                assert!(
                    image.pixels().iter().any(|pixel| {
                        pixel.a() > 160
                            && (pixel.r().abs_diff(pixel.g()) > 12
                                || pixel.r().abs_diff(pixel.b()) > 12)
                    }),
                    "{emoji}"
                );
            }
        }
    }
}
