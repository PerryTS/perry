//! The calendar and the date field, which GTK does not have: both are a `gtk4::Calendar`.

use gtk4::glib;
use gtk4::prelude::*;
use perry_ui::callback::Callback;
use perry_ui::js;

fn iso(calendar: &gtk4::Calendar) -> String {
    let date = calendar.date();
    let (year, month, day) = (date.year(), date.month(), date.day_of_month());
    format!("{year:04}-{month:02}-{day:02}")
}

fn calendar(handle: i64) -> Option<gtk4::Calendar> {
    super::get_widget(handle)?.downcast().ok()
}

fn show(calendar: &gtk4::Calendar, year: i64, month: i64, day: i64) {
    let (month, day) = (month.clamp(1, 12) as i32, day.clamp(1, 31) as i32);
    if let Ok(date) = glib::DateTime::from_local(year as i32, month, day, 0, 0, 0.0) {
        calendar.select_day(&date);
    }
}

pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let calendar = gtk4::Calendar::new();
    let year = if year > 0 { year } else { 2026 };
    let month = if (1..=12).contains(&month) { month } else { 1 };
    show(&calendar, year, month, 1);

    let on_change = Callback::new(on_change);
    calendar.connect_day_selected(move |calendar| {
        let date = iso(calendar);
        on_change.call(|| js::string(&date));
    });
    super::register_widget(calendar.upcast())
}

pub fn set_date(handle: i64, year: i64, month: i64, day: i64) {
    if let Some(calendar) = calendar(handle) {
        show(&calendar, year, month, day);
    }
}

/// `yyyy-MM-dd`, or `undefined` for a handle that names no calendar.
pub fn get_selected_date(handle: i64) -> f64 {
    js::optional_string(calendar(handle).map(|calendar| iso(&calendar)).as_deref())
}
