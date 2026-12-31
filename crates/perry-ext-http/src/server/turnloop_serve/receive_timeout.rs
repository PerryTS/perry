//! HTTP time belongs to the Socket's parser: receive a request, answer it,
//! then wait for another request. Body activity never restarts receipt time.
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) enum Clock {
    Receiving(Instant),
    KeepAlive(Instant),
    Off,
}
impl Clock {
    /// `now` is read only when receipt starts here.
    pub(super) fn receiving(&mut self, now: impl FnOnce() -> Instant) {
        if !matches!(self, Self::Receiving(_)) {
            *self = Self::Receiving(now());
        }
    }

    /// When the limit that runs now ends.
    pub(super) fn due(
        self,
        headers_received: bool,
        request_ms: f64,
        headers_ms: f64,
        idle_ms: u64,
    ) -> Option<Instant> {
        let positive =
            |ms: f64| (ms > 0.0 && ms.is_finite()).then(|| Duration::from_millis(ms as u64));
        let (since, limit) = match self {
            Self::Receiving(since) => {
                let request = positive(request_ms);
                let headers = (!headers_received).then(|| positive(headers_ms)).flatten();
                let limit = match (request, headers) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                }?;
                (since, limit)
            }
            Self::KeepAlive(since) if idle_ms > 0 => (since, Duration::from_millis(idle_ms)),
            Self::KeepAlive(_) | Self::Off => return None,
        };
        since.checked_add(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn after(start: Instant, ms: u64) -> Option<Instant> {
        Some(start + Duration::from_millis(ms))
    }
    #[test]
    fn receipt_uses_its_start_clock_and_does_not_restart_on_activity() {
        let start = Instant::now();
        let mut clock = Clock::Receiving(start);
        clock.receiving(|| start + Duration::from_millis(30));
        assert_eq!(clock.due(false, 80.0, 40.0, 5), after(start, 40));
        assert_eq!(clock.due(true, 80.0, 40.0, 5), after(start, 80));
    }
    #[test]
    fn disabled_request_timeout_keeps_only_the_incomplete_header_limit() {
        let start = Instant::now();
        let clock = Clock::Receiving(start);
        assert_eq!(clock.due(false, 0.0, 40.0, 5), after(start, 40));
        assert_eq!(clock.due(true, 0.0, 40.0, 5), None);
        assert_eq!(clock.due(false, 0.0, 0.0, 5), None);
    }
    #[test]
    fn a_response_has_no_receipt_deadline_and_keepalive_begins_after_it() {
        let start = Instant::now();
        assert_eq!(Clock::Off.due(false, 1.0, 1.0, 5), None);
        assert_eq!(
            Clock::KeepAlive(start).due(false, 1.0, 1.0, 5),
            after(start, 5)
        );
        assert_eq!(Clock::KeepAlive(start).due(false, 1.0, 1.0, 0), None);
    }
}
