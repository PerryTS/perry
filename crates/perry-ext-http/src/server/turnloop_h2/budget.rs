//! What one peer may make a server connection do and hold.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PeerBudget {
    pub(crate) resets: ResetBudget,
    pub(crate) memory: SessionMemory,
    pub(crate) invalid: InvalidFrames,
    pub(crate) entries: SettingsEntries,
}

/// Node's `maxSessionMemory` and `maxSessionRejectedStreams`: a connection over
/// the first takes no new stream, and is lost once it refused more than the
/// second in a row. What is open already may exceed it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SessionMemory {
    limit: usize,
    most_refusals: u32,
    refusals: u32,
    /// What the open streams and their heads cost.
    heads: usize,
    /// Response bytes that wait for a window.
    queued: usize,
    /// Those that left for the socket, which has not taken them.
    pub(crate) in_socket: usize,
    /// Request bytes that no reader has taken.
    unread: usize,
}

/// What a stream costs besides its head.
const STREAM_COST: usize = 1000;

/// Whether a connection takes a new stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    Taken,
    Refused,
    /// Refused, and one time too many.
    Lost,
}

impl SessionMemory {
    pub(crate) fn new(megabytes: f64, most_refusals: u32) -> Self {
        Self {
            limit: (megabytes * 1e6) as usize,
            most_refusals,
            refusals: 0,
            heads: 0,
            queued: 0,
            in_socket: 0,
            unread: 0,
        }
    }

    /// Ask for a stream with a head of `head` bytes; [`SessionMemory::close`]
    /// gives back what it takes.
    pub(crate) fn open(&mut self, head: usize) -> Admission {
        if self.held() + STREAM_COST + head <= self.limit {
            self.heads += STREAM_COST + head;
            self.refusals = 0;
            return Admission::Taken;
        }
        if self.refusals > self.most_refusals {
            return Admission::Lost;
        }
        self.refusals += 1;
        Admission::Refused
    }

    fn held(&self) -> usize {
        self.heads + self.queued + self.in_socket
    }

    /// Whether what is open already is too much.
    pub(crate) fn is_over(&self) -> bool {
        self.held() > self.limit
    }

    /// A stream had `before` bytes waiting for its window, and has `now`.
    pub(crate) fn wait(&mut self, before: usize, now: usize) {
        self.queued = self.queued.saturating_sub(before) + now;
    }

    pub(crate) fn close(&mut self, head: usize) {
        self.heads = self.heads.saturating_sub(STREAM_COST + head);
    }

    pub(crate) fn hold(&mut self, unread: u32) {
        self.unread += unread as usize;
    }

    pub(crate) fn read(&mut self, bytes: u32) {
        self.unread = self.unread.saturating_sub(bytes as usize);
    }

    /// Whether the peer may send more to the connection, whose streams have
    /// windows of `window` bytes. A hundred full ones never stop it.
    pub(crate) fn takes_data(&self, window: usize) -> bool {
        self.unread <= self.limit.max(window.saturating_mul(100))
    }
}

impl Default for SessionMemory {
    fn default() -> Self {
        Self::new(10.0, 100)
    }
}

/// The acknowledgements of PING and SETTINGS that wait behind a write which the
/// socket has not taken. As in nghttp2, those of that write no longer count.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WaitingAcks(u32);

impl WaitingAcks {
    /// nghttp2's `max_outbound_ack`, which no option of Node changes.
    const MOST: u32 = 1000;

    /// One more; whether the session may have it.
    pub(crate) fn add(&mut self) -> bool {
        self.0 += 1;
        self.0 <= Self::MOST
    }

    /// The socket took the write before them. The transport has one write under
    /// way and sends all that waits as the next, so they are a write now.
    pub(crate) fn sent(&mut self) {
        self.0 = 0;
    }
}

/// Node's `maxSessionInvalidFrames`: the requests above `maxConcurrentStreams`
/// that a session refuses before it ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InvalidFrames {
    most: u32,
    seen: u32,
}

impl InvalidFrames {
    pub(crate) fn new(most: u32) -> Self {
        Self { most, seen: 0 }
    }

    /// One more; whether the session goes on. As in Node, one above the limit
    /// passes too.
    pub(crate) fn add(&mut self) -> bool {
        let goes_on = self.seen <= self.most;
        self.seen = self.seen.saturating_add(1);
        goes_on
    }
}

impl Default for InvalidFrames {
    fn default() -> Self {
        Self::new(1000)
    }
}

/// Node's `maxSettings`: the entries that one SETTINGS frame may have.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SettingsEntries(u32);

impl SettingsEntries {
    /// Node keeps the option, at least one, as an unsigned number of 32 bits,
    /// of which zero stands for the default.
    pub(crate) fn new(most: f64) -> Self {
        let most = if most < 1.0 { 1.0 } else { most };
        match (most % 4_294_967_296.0) as u32 {
            0 => Self::default(),
            most => Self(most),
        }
    }

    /// Whether a payload of `len` bytes has no more.
    pub(crate) fn take(self, len: usize) -> bool {
        len / 6 <= self.0 as usize
    }
}

impl Default for SettingsEntries {
    fn default() -> Self {
        Self(32)
    }
}

/// nghttp2's `stream_reset_rate_limit`: a peer opens and resets streams at
/// almost no cost, and each one is a request to the program.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResetBudget {
    burst: u64,
    /// Given back each second.
    rate: u64,
    left: u64,
    since: Option<Instant>,
}

impl ResetBudget {
    pub(crate) fn new(burst: u64, rate: u64) -> Self {
        Self {
            burst,
            rate,
            left: burst,
            since: None,
        }
    }

    /// Take one reset; whether there was one.
    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        let seconds = now.saturating_duration_since(since).as_secs();
        if seconds > 0 {
            let back = self.rate.saturating_mul(seconds);
            self.left = self.left.saturating_add(back).min(self.burst);
            self.since = Some(since + Duration::from_secs(seconds));
        }
        let had = self.left > 0;
        self.left = self.left.saturating_sub(1);
        had
    }
}

impl Default for ResetBudget {
    /// Node's defaults of `streamResetBurst` and `streamResetRate`.
    fn default() -> Self {
        Self::new(1000, 33)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_connection_refuses_streams_and_is_lost_after_the_last_refusal() {
        let mut memory = SessionMemory::new(0.01, 1);
        for _ in 0..5 {
            assert_eq!(memory.open(1000), Admission::Taken);
        }
        assert_eq!(memory.open(0), Admission::Refused);
        memory.close(1000);
        assert_eq!(memory.open(1000), Admission::Taken, "room again");
        assert_eq!(memory.open(0), Admission::Refused);
        assert_eq!(memory.open(0), Admission::Refused);
        assert_eq!(memory.open(0), Admission::Lost);
    }

    #[test]
    fn responses_that_wait_count_as_memory() {
        let mut memory = SessionMemory::new(0.01, 2);
        memory.wait(0, 9_500);
        assert_eq!(memory.open(0), Admission::Refused);
        memory.wait(9_500, 0);
        memory.in_socket = 9_500;
        assert_eq!(memory.open(0), Admission::Refused);
        memory.in_socket = 10_001;
        assert!(memory.is_over());
    }

    #[test]
    fn a_thousand_acknowledgements_wait_and_a_write_starts_again() {
        let mut acks = WaitingAcks::default();
        for _ in 0..2 {
            assert!((0..1000).all(|_| acks.add()));
            assert!(!acks.add());
            acks.sent();
        }
    }

    #[test]
    fn a_session_ends_at_the_second_invalid_frame_above_its_limit() {
        let mut frames = InvalidFrames::new(3);
        assert!((0..4).all(|_| frames.add()));
        assert!(!frames.add());
    }

    #[test]
    fn a_settings_frame_has_as_many_entries_as_the_option_says() {
        for (given, most) in [
            (-1.0, 1),
            (0.0, 1),
            (5.9, 5),
            (40.0, 40),
            (f64::NAN, 32),
            (f64::INFINITY, 32),
            (4_294_967_296.0, 32),
            (4_294_967_301.0, 5),
        ] {
            let entries = SettingsEntries::new(given);
            assert!(entries.take(most * 6) && !entries.take(most * 6 + 6));
        }
    }

    #[test]
    fn unread_bodies_stop_the_peer_until_they_are_read() {
        let mut memory = SessionMemory::new(1.0, 2);
        memory.hold(1_000_000);
        assert!(memory.takes_data(100));
        memory.hold(1);
        assert!(!memory.takes_data(100));
        assert!(memory.takes_data(65_535), "a hundred full windows");
        memory.read(1);
        assert!(memory.takes_data(100));
    }
}
