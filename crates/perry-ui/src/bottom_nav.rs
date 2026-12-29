//! Bottom navigation bars, where a backend draws the tabs itself.

use crate::callback::Callback;
use crate::color::Color;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The views of one tab. A clone means the same views.
pub trait Tab: Clone {
    /// Without a `tint` the tab has the colour of the platform.
    fn style(&self, selected: bool, tint: Option<Color>);

    /// Without a text it has no badge.
    fn set_badge(&self, text: &str);
}

/// The bars of a backend, by the handle of their widget. No bar is borrowed while a view changes
/// or the program runs, because both can come back here.
pub struct Bars<T>(RefCell<BTreeMap<i64, Bar<T>>>);

struct Bar<T> {
    tabs: Vec<T>,
    /// The first one, until the user or the program selects another.
    selected: usize,
    selected_tint: Option<Color>,
    unselected_tint: Option<Color>,
    on_select: Callback,
}

impl<T: Tab> Default for Bars<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Tab> Bars<T> {
    pub const fn new() -> Self {
        Self(RefCell::new(BTreeMap::new()))
    }

    pub fn insert(&self, handle: i64, on_select: f64) {
        let bar = Bar {
            tabs: Vec::new(),
            selected: 0,
            selected_tint: None,
            unselected_tint: None,
            on_select: Callback::new(on_select),
        };
        self.0.borrow_mut().insert(handle, bar);
    }

    fn with<R>(&self, handle: i64, f: impl FnOnce(&mut Bar<T>) -> R) -> Option<R> {
        self.0.borrow_mut().get_mut(&handle).map(f)
    }

    /// Add the tab that `make` builds for its index.
    pub fn add(&self, handle: i64, make: impl FnOnce(i64) -> Option<T>) {
        let Some(index) = self.with(handle, |bar| bar.tabs.len()) else {
            return;
        };
        if let Some(tab) = make(index as i64) {
            self.with(handle, |bar| bar.tabs.push(tab));
            self.style(handle);
        }
    }

    pub fn tabs(&self, handle: i64) -> Vec<T> {
        self.with(handle, |bar| bar.tabs.clone())
            .unwrap_or_default()
    }

    /// Without calling `onSelect`. An index without a tab changes nothing.
    pub fn select(&self, handle: i64, index: i64) {
        self.with(handle, |bar| {
            if let Some(index) = usize::try_from(index).ok().filter(|&i| i < bar.tabs.len()) {
                bar.selected = index;
            }
        });
        self.style(handle);
    }

    /// The user chose the tab.
    pub fn tapped(&self, handle: i64, index: i64) {
        self.select(handle, index);
        if let Some(on_select) = self.with(handle, |bar| bar.on_select.clone()) {
            on_select.call(|| index as f64);
        }
    }

    pub fn set_badge(&self, handle: i64, index: i64, text: &str) {
        let index = usize::try_from(index).ok();
        let tab = self.with(handle, |bar| bar.tabs.get(index?).cloned());
        if let Some(tab) = tab.flatten() {
            tab.set_badge(text);
        }
    }

    pub fn set_tint(&self, handle: i64, color: Color) {
        self.with(handle, |bar| bar.selected_tint = Some(color));
        self.style(handle);
    }

    pub fn set_unselected_tint(&self, handle: i64, color: Color) {
        self.with(handle, |bar| bar.unselected_tint = Some(color));
        self.style(handle);
    }

    fn style(&self, handle: i64) {
        let bar = self.with(handle, |bar| {
            let tints = [bar.unselected_tint, bar.selected_tint];
            (bar.tabs.clone(), bar.selected, tints)
        });
        let Some((tabs, selected, tints)) = bar else {
            return;
        };
        for (index, tab) in tabs.iter().enumerate() {
            let selected = index == selected;
            tab.style(selected, tints[usize::from(selected)]);
        }
    }
}

/// The functions of a backend that only forward to its [`Bars`]. The backend writes `create` and
/// `add_item`.
#[macro_export]
macro_rules! bottom_nav {
    ($bars:ident) => {
        pub fn set_badge(handle: i64, index: i64, text: *const u8) {
            let text = unsafe { perry_ffi::copy_string_from_raw(text) };
            $bars.with(|bars| bars.set_badge(handle, index, &text));
        }

        pub fn set_selected(handle: i64, index: i64) {
            $bars.with(|bars| bars.select(handle, index));
        }

        pub fn set_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $bars.with(|bars| bars.set_tint(handle, [r, g, b, a]));
        }

        pub fn set_unselected_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $bars.with(|bars| bars.set_unselected_tint(handle, [r, g, b, a]));
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::{ClosureHeader, JsThis, alloc_closure, js_function_info};
    use std::rc::Rc;

    const RED: Color = [1.0, 0.0, 0.0, 1.0];
    const GREY: Color = [0.5, 0.5, 0.5, 1.0];

    thread_local! {
        static BARS: Bars<Fake> = const { Bars::new() };
        static CALLS: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<(bool, Option<Color>, String)>>);

    impl Tab for Fake {
        fn style(&self, selected: bool, tint: Option<Color>) {
            BARS.with(|bars| bars.tabs(1));
            let mut shown = self.0.borrow_mut();
            (shown.0, shown.1) = (selected, tint);
        }

        fn set_badge(&self, text: &str) {
            self.0.borrow_mut().2 = text.into();
        }
    }

    unsafe extern "C" fn selected(_: *const ClosureHeader, _: JsThis, index: f64) -> f64 {
        CALLS.with_borrow_mut(|calls| calls.push(index));
        BARS.with(|bars| bars.select(1, 0));
        0.0
    }

    fn shown() -> Vec<(bool, Option<Color>)> {
        let tabs = BARS.with(|bars| bars.tabs(1));
        tabs.iter()
            .map(|tab| (tab.0.borrow().0, tab.0.borrow().1))
            .collect()
    }

    #[test]
    fn a_bar_styles_its_tabs_and_tells_the_program_what_the_user_chose() {
        let closure = alloc_closure(js_function_info!(selected, 1), 0);
        let on_select = f64::from_bits(0x7FFD_0000_0000_0000 | closure as u64);
        BARS.with(|bars| {
            bars.insert(1, on_select);
            for expected in 0..3 {
                bars.add(1, |index| {
                    assert_eq!(index, expected);
                    Some(Fake::default())
                });
            }
            bars.add(1, |_| None);
            bars.add(2, |_| unreachable!("there is no such bar"));
            assert_eq!(shown(), [(true, None), (false, None), (false, None)]);

            bars.set_tint(1, RED);
            bars.select(1, 2);
            bars.select(1, 3);
            bars.select(1, -1);
            assert_eq!(shown(), [(false, None), (false, None), (true, Some(RED))]);
            assert!(CALLS.with_borrow(Vec::is_empty), "the program selected it");

            bars.set_unselected_tint(1, GREY);
            bars.tapped(1, 1);
            assert_eq!(CALLS.take(), [1.0]);
            let grey = (false, Some(GREY));
            assert_eq!(
                shown(),
                [(true, Some(RED)), grey, grey],
                "the callback had its say"
            );

            bars.set_badge(1, 1, "5");
            bars.set_badge(1, 9, "5");
            assert_eq!(bars.tabs(1)[1].0.borrow().2, "5");
        });
    }
}
