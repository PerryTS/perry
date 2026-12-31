//! The text of a `Date` header, which changes once a second.
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Give `f` the text for now, written anew when the second is another one.
pub(crate) fn with_now<R>(f: impl FnOnce(&str) -> R) -> R {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    at(since.unwrap_or_default(), f)
}

fn at<R>(since: Duration, f: impl FnOnce(&str) -> R) -> R {
    static TEXT: Mutex<(u64, String)> = Mutex::new((u64::MAX, String::new()));
    let second = since.as_secs();
    let mut kept = TEXT.lock().unwrap_or_else(PoisonError::into_inner);
    let (of, text) = &mut *kept;
    if *of != second {
        *text = httpdate::fmt_http_date(UNIX_EPOCH + since);
        *of = second;
    }
    f(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_follows_the_second_in_both_directions() {
        let text = |ms| at(Duration::from_millis(ms), str::to_string);
        assert_eq!(text(784_111_777_000), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(text(784_111_777_999), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(text(784_111_778_000), "Sun, 06 Nov 1994 08:49:38 GMT");
        assert_eq!(text(784_111_777_000), "Sun, 06 Nov 1994 08:49:37 GMT");
    }
}
