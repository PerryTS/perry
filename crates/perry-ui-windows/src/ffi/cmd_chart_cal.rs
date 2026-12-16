//! The command palette.

use crate::widgets;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(
    id: i64,
    label: i64,
    subtitle: i64,
    on_run: f64,
) {
    widgets::command_palette::register(
        id as *const u8,
        label as *const u8,
        subtitle as *const u8,
        on_run,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(id: i64) {
    widgets::command_palette::unregister(id as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {
    widgets::command_palette::clear();
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {
    widgets::command_palette::show();
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {
    widgets::command_palette::hide();
}
