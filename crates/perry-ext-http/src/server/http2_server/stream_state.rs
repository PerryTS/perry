//! The life of an `Http2Stream`: one state, and the only transitions
//! allowed on it. `server_stream` emits the events; every method there asks
//! this table first.
//!
//! From Node 26.12.1's `lib/internal/http2/core.js` (`closeStream`,
//! `onStreamClose`, `_destroy`, `kMaybeDestroy`). Node keeps two facts, the
//! life of the stream and that of its writable side, so the state has both.
//!
//! | event            | life `Open`            | `Closed`          | `Destroyed`, `Gone` |
//! |------------------|------------------------|-------------------|---------------------|
//! | `close(code)`    | `Closed`, keeps `code` | nothing           | nothing             |
//! | `destroy(error)` | `Destroyed`            | `Destroyed`       | nothing             |
//! | peer's reset     | as `close(code)`; with a code also `destroy()` | nothing | nothing |
//! | session's end    | `Destroyed`            | `Destroyed`       | nothing             |
//! | both sides ended | `Closed`, `Destroyed`  | `Destroyed`       | nothing             |
//! | `'close'`        | -                      | -                 | `Gone`              |
//!
//! | event            | writable `Open`                    | `Ending`   | `Flushing` | `Finished`, `Failed` |
//! |------------------|------------------------------------|------------|------------|----------------------|
//! | `end()`          | `Ending`, or `Flushing` with data  | nothing    | nothing    | nothing              |
//! | `close(code)`    | `'aborted'`, then as `end()`       | nothing    | `cut`      | nothing              |
//! | `destroy(error)` | `'aborted'` if not closed, `Failed`| still ends | `Failed`   | nothing              |
//! | the tail runs    | -                                  | `Finished` | `Finished` | nothing              |
//!
//! `Failed` runs no `'finish'`, and its callbacks get the error. A `cut` side
//! fails with the stream instead of running its tail.

/// Ordered: a stream only moves forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Life {
    Open,
    /// It has a code, and `stream.closed` holds.
    Closed,
    /// `stream.destroyed` holds; `'error'` and `'close'` are on their way.
    Destroyed,
    /// `'close'` was emitted.
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writable {
    Open,
    /// Nothing is left to send: `'finish'` is on the next tick.
    Ending,
    /// `'finish'` waits until the transport has the data.
    Flushing,
    Finished,
    Failed,
}

/// What the transport last said about the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transport {
    Live,
    /// It let go of the stream: both sides ended, or it was reset from here.
    Done,
    /// The peer reset the stream, with this code.
    Reset(u32),
    /// The session is over.
    Lost,
}

/// The trailers of a stream started with `waitForTrailers`; only forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trailers {
    /// The body ends by itself.
    None,
    /// Only the program's `sendTrailers()` ends the body.
    Awaited,
    /// `'wantTrailers'` is due, or was emitted.
    Wanted,
    /// The transport may end the body.
    Released,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StreamState {
    life: Life,
    writable: Writable,
    transport: Transport,
    /// The writable side was ended, by `end()` or by a close.
    pub(crate) ended: bool,
    /// A write's callback has not run yet.
    pub(crate) writing: bool,
    /// A reset with a code dropped what `end()` left to send.
    pub(crate) cut: bool,
    /// Closed before it opened: Node opens the stream, then resets it.
    pub(crate) reset_due: bool,
    /// `'error'` was emitted; a stream has one.
    errored: bool,
    /// Of `session.request()`: the response comes after the request was sent.
    pub(crate) client: bool,
    pub(crate) trailers: Trailers,
    /// The head waits for what the program sends in this turn.
    pub(crate) head_waits: bool,
    /// The writable side ended, and the transport still sends a file.
    pub(crate) sending: bool,
    /// Node asks for the trailers before `'finish'` when the last data leaves
    /// at once, and after it when that has to wait.
    pub(crate) asks_first: bool,
}

/// What a `close()` that counts has to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Close {
    /// Emit `'aborted'` and end the writable side.
    pub(crate) aborts: bool,
    /// Reset the stream now, not after what `end()` left to send.
    pub(crate) resets: bool,
}

/// What a `destroy()` that counts has to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Destroy {
    pub(crate) aborts: bool,
    /// The stream was not closed: its code comes from here.
    pub(crate) sets_code: bool,
    /// Callbacks that will not see their data sent get the error.
    pub(crate) fails: bool,
}

impl StreamState {
    pub(crate) fn new() -> Self {
        Self {
            life: Life::Open,
            writable: Writable::Open,
            transport: Transport::Live,
            ended: false,
            writing: false,
            cut: false,
            reset_due: false,
            errored: false,
            client: false,
            trailers: Trailers::None,
            head_waits: false,
            sending: false,
            asks_first: false,
        }
    }

    pub(crate) fn client() -> Self {
        Self {
            client: true,
            ..Self::new()
        }
    }

    /// Nothing but the program's trailers ends the body.
    pub(crate) fn awaits_trailers(&self) -> bool {
        matches!(self.trailers, Trailers::Awaited | Trailers::Wanted)
    }

    pub(crate) fn life(&self) -> Life {
        self.life
    }

    pub(crate) fn writable(&self) -> Writable {
        self.writable
    }

    pub(crate) fn transport(&self) -> Transport {
        self.transport
    }

    /// The first report stands: a retired stream has no later one.
    pub(crate) fn report(&mut self, transport: Transport) {
        if self.transport == Transport::Live {
            self.transport = transport;
        }
    }

    /// `end()`: how the writable side now ends, or `None` if it already did.
    pub(crate) fn end(&mut self, has_data: bool) -> Option<Writable> {
        if self.writable != Writable::Open {
            return None;
        }
        self.ended = true;
        self.asks_first = if self.client {
            has_data || self.writing
        } else {
            has_data && (self.writing || !self.head_waits)
        };
        self.writable = if has_data || self.writing {
            Writable::Flushing
        } else {
            Writable::Ending
        };
        Some(self.writable)
    }

    pub(crate) fn close(&mut self, code: u32) -> Option<Close> {
        if self.life != Life::Open {
            return None;
        }
        self.life = Life::Closed;
        let aborts = self.writable == Writable::Open;
        Some(Close {
            aborts,
            resets: aborts || code != 0 || self.writable == Writable::Finished,
        })
    }

    pub(crate) fn destroy(&mut self) -> Option<Destroy> {
        if self.life >= Life::Destroyed {
            return None;
        }
        let sets_code = self.life == Life::Open;
        self.life = Life::Destroyed;
        let open = self.writable == Writable::Open;
        let fails = open || self.writable == Writable::Flushing;
        if fails {
            self.writable = Writable::Failed;
        }
        Some(Destroy {
            aborts: open && sets_code,
            sets_code,
            fails,
        })
    }

    /// The tail of the writable side runs now. Data the transport took also
    /// ended a server stream whose peer is done, which is then closed for its
    /// callbacks.
    pub(crate) fn finish(&mut self) -> bool {
        match self.writable {
            Writable::Ending => {}
            Writable::Flushing if self.client || self.transport == Transport::Live => {}
            Writable::Flushing => self.life = self.life.max(Life::Closed),
            _ => return false,
        }
        self.writable = Writable::Finished;
        true
    }

    /// `'error'` is due now, unless the stream had one.
    pub(crate) fn error(&mut self) -> bool {
        !std::mem::replace(&mut self.errored, true)
    }

    pub(crate) fn errored(&self) -> bool {
        self.errored
    }

    /// `'close'` is due now.
    pub(crate) fn gone(&mut self) -> bool {
        std::mem::replace(&mut self.life, Life::Gone) != Life::Gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_counts_once_and_aborts_only_an_open_writable() {
        let mut open = StreamState::new();
        let both = Close {
            aborts: true,
            resets: true,
        };
        assert_eq!(open.close(0), Some(both));
        assert_eq!(open.close(2), None);

        let mut ending = StreamState::new();
        assert_eq!(ending.end(true), Some(Writable::Flushing));
        let close = ending.close(2).unwrap();
        assert!(!close.aborts && close.resets);

        let mut sending = StreamState::new();
        sending.end(true);
        assert!(!sending.close(0).unwrap().resets, "the body goes out first");
    }

    #[test]
    fn a_finished_stream_is_closed_for_its_own_callbacks() {
        let mut state = StreamState::new();
        state.end(true);
        state.report(Transport::Done);
        assert!(state.finish());
        assert_eq!(state.close(2), None);
        let destroy = state.destroy().unwrap();
        assert!(!destroy.sets_code && !destroy.fails && !destroy.aborts);
        assert!(!state.finish());
    }

    #[test]
    fn an_answer_before_the_body_leaves_the_stream_open() {
        let mut state = StreamState::new();
        state.end(true);
        assert!(state.finish());
        assert_eq!(state.life(), Life::Open);
    }

    #[test]
    fn a_sent_request_still_waits_for_its_response() {
        let mut state = StreamState::client();
        state.end(true);
        assert!(state.finish());
        assert_eq!(state.life(), Life::Open);
    }

    #[test]
    fn destroy_fails_what_waits_for_the_transport_only() {
        let mut flushing = StreamState::new();
        flushing.end(true);
        assert!(flushing.destroy().unwrap().fails);
        assert!(!flushing.finish());

        let mut ending = StreamState::new();
        ending.end(false);
        assert!(!ending.destroy().unwrap().fails);
        assert!(ending.finish(), "its 'finish' was already on the next tick");
        assert_eq!(ending.life(), Life::Destroyed);
        assert!(ending.destroy().is_none());
    }

    #[test]
    fn the_trailers_are_asked_for_first_when_the_last_data_left_at_once() {
        let asks_first = |mut state: StreamState, has_data| {
            state.end(has_data);
            state.asks_first
        };
        let mut fresh = StreamState::new();
        fresh.head_waits = true;
        assert!(!asks_first(fresh, true), "it leaves with the head");
        assert!(asks_first(StreamState::new(), true));
        assert!(!asks_first(StreamState::new(), false));
        fresh.writing = true;
        assert!(asks_first(fresh, true));
        assert!(!asks_first(fresh, false));
        assert!(!asks_first(StreamState::client(), false));
        assert!(asks_first(StreamState::client(), true));
    }

    #[test]
    fn close_and_error_are_emitted_once() {
        let mut state = StreamState::new();
        state.report(Transport::Reset(8));
        state.report(Transport::Done);
        assert_eq!(state.transport(), Transport::Reset(8));
        state.destroy();
        assert!(state.error() && !state.error());
        assert!(state.gone() && !state.gone());
        assert_eq!(state.end(false), None);
    }
}
