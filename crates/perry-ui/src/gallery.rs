//! Which page each `ImageGallery` shows.

use crate::callback::Callback;
use std::cell::RefCell;
use std::collections::HashMap;

struct Pages {
    count: i64,
    current: i64,
    on_change: Callback,
}

thread_local! {
    static GALLERIES: RefCell<HashMap<i64, Pages>> = RefCell::default();
}

pub fn open(gallery: i64, on_change: f64) {
    let pages = Pages {
        count: 0,
        current: 0,
        on_change: Callback::new(on_change),
    };
    GALLERIES.with_borrow_mut(|galleries| galleries.insert(gallery, pages));
}

pub(crate) fn release(gallery: i64) {
    GALLERIES.with_borrow_mut(|galleries| galleries.remove(&gallery));
}

/// Count one more page. Returns its index.
pub fn add(gallery: i64) -> Option<i64> {
    GALLERIES.with_borrow_mut(|galleries| {
        let pages = galleries.get_mut(&gallery)?;
        pages.count += 1;
        Some(pages.count - 1)
    })
}

/// The user or the program turned to the page `index`: `show` it when there is such a page, then
/// tell the program when it is another one. The callback comes last, so that a page it turns to
/// is the one that stays.
pub fn turn(gallery: i64, index: i64, show: impl FnOnce()) {
    let turned = GALLERIES.with_borrow_mut(|galleries| {
        let pages = galleries
            .get_mut(&gallery)
            .filter(|pages| (0..pages.count).contains(&index))?;
        let changed = std::mem::replace(&mut pages.current, index) != index;
        Some(changed.then(|| pages.on_change.clone()))
    });
    let Some(on_change) = turned else {
        return;
    };
    show();
    if let Some(on_change) = on_change {
        on_change.call(|| index as f64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_existing_page_can_be_shown() {
        let gallery = 1;
        let turn = |gallery, index| {
            let mut shown = false;
            turn(gallery, index, || shown = true);
            shown
        };
        assert_eq!(add(gallery), None);
        open(gallery, 0.0);
        assert!(!turn(gallery, 0));
        assert_eq!((add(gallery), add(gallery)), (Some(0), Some(1)));
        assert!(turn(gallery, 1) && turn(gallery, 1));
        assert!(!turn(gallery, 2) && !turn(gallery, -1));
        crate::widget::release(gallery);
        assert!(!turn(gallery, 1));
    }
}
