//! Local-calendar navigation from a conversation's date divider.

use egui::{Grid, Popup, PopupCloseBehavior, Response, Ui, vec2};
use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};

use crate::icons::Icon;

pub(crate) fn show(
    response: &Response,
    zone: &TimeZone,
    initial: Option<Date>,
) -> Option<Option<u64>> {
    let today = Timestamp::now().to_zoned_datetime(zone.clone()).date();
    let calendar_id = response.id.with("calendar");
    if response.clicked() {
        response
            .ctx
            .data_mut(|data| data.remove::<Date>(calendar_id));
    }
    Popup::menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.label(crate::theme::caption("Jump to…"));
            for (title, date) in [
                ("Today", Some(today)),
                ("Yesterday", today.yesterday().ok()),
                ("Last week", today.checked_sub(7.days()).ok()),
                ("Last month", today.checked_sub(1.month()).ok()),
            ] {
                if let Some(date) = date
                    && ui.button(title).clicked()
                {
                    ui.close();
                    return midnight(date, zone).map(Some);
                }
            }
            if ui.button("The very beginning").clicked() {
                ui.close();
                return Some(None);
            }
            ui.separator();
            let selected = ui.ctx().data(|data| data.get_temp::<Date>(calendar_id));
            if let Some(mut month) = selected {
                let date = calendar(ui, &mut month);
                ui.ctx()
                    .data_mut(|data| data.insert_temp(calendar_id, month));
                if let Some(date) = date {
                    ui.close();
                    return midnight(date, zone).map(Some);
                }
            } else if Icon::Calendar
                .menu_item(ui, "Jump to a specific date")
                .clicked()
            {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(calendar_id, initial.unwrap_or(today).first_of_month());
                });
            }
            None
        })
        .and_then(|result| result.inner)
}

fn midnight(date: Date, zone: &TimeZone) -> Option<u64> {
    date.to_zoned_datetime(zone.clone())
        .ok()
        .map(|local| local.timestamp().as_millisecond().max(0) as u64)
}

fn calendar(ui: &mut Ui, month: &mut Date) -> Option<Date> {
    ui.horizontal(|ui| {
        if ui.button("‹").on_hover_text("Previous month").clicked()
            && let Ok(previous) = month.checked_sub(1.month())
        {
            *month = previous;
        }
        ui.label(month.strftime("%B %Y").to_string());
        if ui.button("›").on_hover_text("Next month").clicked()
            && let Ok(next) = month.checked_add(1.month())
        {
            *month = next;
        }
    });
    Grid::new("activity-calendar")
        .spacing([3.0, 2.0])
        .show(ui, |ui| {
            for name in ["M", "T", "W", "T", "F", "S", "S"] {
                ui.label(crate::theme::caption(name));
            }
            ui.end_row();
            let offset = month.weekday().to_monday_zero_offset();
            let count = month.days_in_month();
            let mut date = None;
            for cell in 0..(offset + count + 6) / 7 * 7 {
                let day = cell - offset + 1;
                if (1..=count).contains(&day) {
                    if ui
                        .add_sized(vec2(24.0, 20.0), egui::Button::new(day.to_string()))
                        .clicked()
                    {
                        date = month.checked_add(i64::from(day - 1).days()).ok();
                    }
                } else {
                    ui.allocate_space(vec2(24.0, 20.0));
                }
                if cell % 7 == 6 {
                    ui.end_row();
                }
            }
            date
        })
        .inner
}
