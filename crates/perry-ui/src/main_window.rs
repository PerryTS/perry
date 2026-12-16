//! What a program asks of its main window, read once for every desktop.

use std::cell::Cell;

use crate::frame::WindowState;

/// How high the window stands above those of other apps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowLevel {
    Normal,
    Floating,
    StatusBar,
    Modal,
}

/// Whether the app shows in the dock or the taskbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivationPolicy {
    #[default]
    Regular,
    Accessory,
    Background,
}

thread_local! {
    static POLICY: Cell<ActivationPolicy> = const { Cell::new(ActivationPolicy::Regular) };
}

impl WindowLevel {
    /// An unknown name is the normal level, and an empty one asks for nothing.
    pub fn read(name: i64) -> Option<Self> {
        Some(match option(name)?.as_str() {
            "floating" => Self::Floating,
            "statusBar" => Self::StatusBar,
            "modal" => Self::Modal,
            _ => Self::Normal,
        })
    }
}

impl ActivationPolicy {
    pub fn read(name: i64) -> Option<Self> {
        Some(match option(name)?.as_str() {
            "accessory" => Self::Accessory,
            "background" => Self::Background,
            _ => Self::Regular,
        })
    }

    /// The policy of the whole app. A program may choose it before it has a window.
    pub fn current() -> Self {
        POLICY.get()
    }

    pub fn set_current(self) {
        POLICY.set(self);
    }

    /// Without a place in the dock, the app lives in the tray and opens its windows on demand: the
    /// main one does not show by itself.
    pub fn hides_main_window(self) -> bool {
        self != Self::Regular
    }
}

/// The state in which the window opens.
pub fn window_state(name: i64) -> WindowState {
    option(name)
        .and_then(|name| WindowState::from_name(&name))
        .unwrap_or_default()
}

/// The text of an option, unless it is empty.
pub fn option(text: i64) -> Option<String> {
    let text = unsafe { perry_ffi::copy_string_from_raw(text as *const u8) };
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> i64 {
        perry_ffi::alloc_string(text).as_raw() as i64
    }

    #[test]
    fn an_empty_option_asks_for_nothing_and_an_unknown_one_for_the_default() {
        assert_eq!(WindowLevel::read(name("")), None);
        assert_eq!(WindowLevel::read(name("high")), Some(WindowLevel::Normal));
        assert_eq!(
            WindowLevel::read(name("statusBar")),
            Some(WindowLevel::StatusBar)
        );
        assert_eq!(ActivationPolicy::read(0), None);
        assert_eq!(
            ActivationPolicy::read(name("background")),
            Some(ActivationPolicy::Background)
        );
        assert_eq!(window_state(name("maximized")), WindowState::Maximized);
        assert_eq!(window_state(name("tiny")), WindowState::Normal);
    }
}
