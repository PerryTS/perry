//! When the scroll-end callback of a list or a scroll view fires.

/// Rows from the end that count as the end when the program gives 0 or less.
const DEFAULT_THRESHOLD_ROWS: i64 = 5;
/// The same for a scroll view, whose threshold is in pixels.
const DEFAULT_THRESHOLD_PX: f64 = 200.0;

#[derive(Debug)]
pub struct ScrollEnd {
    /// In rows, or in pixels for a scroll view.
    threshold: f64,
    /// Cleared when the callback fires, so one page is requested at a time.
    armed: bool,
}

impl ScrollEnd {
    pub fn new(threshold_rows: i64) -> Self {
        Self {
            threshold: if threshold_rows > 0 {
                threshold_rows
            } else {
                DEFAULT_THRESHOLD_ROWS
            } as f64,
            armed: true,
        }
    }

    /// For a scroll view, whose rows are one pixel high.
    pub fn pixels(threshold_px: f64) -> Self {
        Self {
            threshold: if threshold_px > 0.0 {
                threshold_px
            } else {
                DEFAULT_THRESHOLD_PX
            },
            armed: true,
        }
    }

    /// Whether to call back, with `below` the height of the content under the visible rect.
    pub fn scrolled(&mut self, below: f64, row_height: f64) -> bool {
        let in_zone = below <= self.threshold * row_height;
        let fire = in_zone && self.armed;
        self.armed = !in_zone;
        fire
    }

    /// Rows were added. A list short enough to stay near its end at every scroll position
    /// would otherwise never ask for another page.
    pub fn grew(&mut self) {
        self.armed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_once_until_the_user_scrolls_back() {
        let mut end = ScrollEnd::new(3);
        assert!(!end.scrolled(31.0, 10.0));
        assert!(end.scrolled(30.0, 10.0));
        assert!(!end.scrolled(0.0, 10.0));
        assert!(!end.scrolled(31.0, 10.0));
        assert!(end.scrolled(30.0, 10.0));
    }

    #[test]
    fn a_short_list_asks_again_after_it_grows() {
        let mut end = ScrollEnd::new(3);
        assert!(end.scrolled(0.0, 10.0));
        assert!(!end.scrolled(5.0, 10.0));
        end.grew();
        assert!(end.scrolled(5.0, 10.0));
    }

    #[test]
    fn a_threshold_of_zero_or_less_is_five_rows() {
        for threshold in [0, -1] {
            assert!(!ScrollEnd::new(threshold).scrolled(51.0, 10.0));
            assert!(ScrollEnd::new(threshold).scrolled(50.0, 10.0));
        }
    }

    #[test]
    fn a_scroll_view_without_a_threshold_takes_200_pixels() {
        for threshold in [0.0, -1.0, f64::NAN] {
            assert!(!ScrollEnd::pixels(threshold).scrolled(201.0, 1.0));
            assert!(ScrollEnd::pixels(threshold).scrolled(200.0, 1.0));
        }
        assert!(ScrollEnd::pixels(10.5).scrolled(10.5, 1.0));
    }
}
