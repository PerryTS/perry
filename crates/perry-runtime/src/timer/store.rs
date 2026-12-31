//! turnloop P3: the owning agent's timer heap and callback queues.
//!
//! Before P3 the runtime kept three process-global `Mutex<Vec<_>>` timer queues
//! (`TIMER_QUEUE`, `CALLBACK_TIMERS`, `INTERVAL_TIMERS`). Every tick, every
//! next-deadline computation and every liveness question walked them end to
//! end, filtering on owner, `cleared` and ref state; a clear was a `retain`
//! over the whole queue, and firing a batch meant detaching a `Vec` of records
//! the collector could not see (#8036). Ordering across the three was by queue,
//! not by deadline, so an expired `setInterval(g, 3)` fired after an expired
//! `setTimeout(f, 5)` — Node walks one expiry-ordered structure and runs `g`
//! first.
//!
//! This module replaces all three with **one store per JS agent** (DESIGN
//! §5a.7, "Per-agent timers"):
//!
//! - a **slab** of entries, so an entry's identity is a stable index that
//!   survives every reordering (the incremental GC scan resumes on it);
//! - two **binary min-heaps** of slab indices ordered by `(deadline, seq)` —
//!   one for ref'd entries, one for unref'd ones — giving O(log n) insert,
//!   O(log n) cancel with the entry removed immediately rather than
//!   tombstoned (DESIGN D6), and an O(1) earliest deadline;
//! - a **check queue** (`setImmediate` and the native completion callbacks
//!   that share its delivery), FIFO, drained by the check phase;
//! - an id index, so `clearTimeout`/`ref`/`unref`/`refresh` are O(log n)
//!   lookups instead of reverse scans of a `Vec`.
//!
//! Splitting the store by agent is what removes the owner filter from every
//! read: `owns(owner)` is exactly `owner == current_agent()` (`agent.rs`), so
//! selecting the current agent's partition answers the same question
//! structurally. An agent that exits drops its whole partition.
//!
//! **Keep-alive counters are republished, not maintained pairwise.** P0's
//! counters were incremented and decremented at every mutation site, with a
//! debug assertion re-deriving them because an unpaired site is invisible in
//! release. Here the counters are derived from the partition itself after every
//! mutation (`publish_primary`), so there is no pairing to get wrong.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::agent::{AgentId, PRIMARY_AGENT};
use crate::async_hook_slots::AsyncResourceIds;
use crate::promise::Promise;

/// Which JS API produced an entry. The class decides which phase runs it and
/// which slots the collector visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    /// `js_set_timeout*` — resolves a promise, runs no user callback.
    Promise,
    /// `setTimeout(fn, delay)`.
    Timeout,
    /// `setInterval(fn, period)`.
    Interval,
    /// `setImmediate(fn)`. Runs in the check phase, never in the timers phase.
    Immediate,
    /// A native completion callback (`fs`, `dns`, `crypto`) — Node delivers
    /// these in the **poll** phase, ahead of the same iteration's immediates.
    Pending,
}

impl Class {
    /// Entries the timers phase owns.
    pub(super) fn is_timer(self) -> bool {
        matches!(self, Class::Promise | Class::Timeout | Class::Interval)
    }
}

/// Not in any heap.
const NO_POS: usize = usize::MAX;

/// One scheduled timer or immediate.
///
/// Flat rather than an enum per class: the collector visits the same slots on
/// every entry (guarded by `class`), which is what keeps the incremental scan a
/// simple index walk.
pub(super) struct Entry {
    /// #10447: pins this id's ref state in the handle registry for exactly as
    /// long as the entry is queued. Dropping the entry — `take`, a slab slot
    /// being reused, `purge_agent_timers` — retires the id, so no removal site
    /// can forget to, and a still-queued timer can never be evicted out from
    /// under `.hasRef()`/`.ref()`/`.unref()`.
    ///
    /// `None` for promise timers, which have no JS handle to query.
    /// Declared FIRST so it drops last, after the fields it guards.
    pub(super) _scheduled: Option<super::ref_states::ScheduledTimerId>,
    /// JS handle id. Promise timers have no JS handle and use 0.
    pub(super) id: i64,
    pub(super) class: Class,
    /// When the timers phase may run this entry. Meaningless for `Immediate`
    /// and `Pending`: they run in queue order and carry the timer origin, so
    /// scheduling one reads no clock.
    pub(super) deadline: Instant,
    /// Creation order, the tie-break for equal deadlines (Node fires
    /// same-deadline timers in creation order).
    pub(super) seq: u64,
    /// The delay `Timeout.refresh()` re-applies, and an interval's period.
    pub(super) delay_ms: u64,
    /// The `_idleStart` the program wrote since the timer was last started.
    pub(super) written_start: Option<f64>,
    pub(super) refed: bool,
    /// `Class::Promise` only.
    pub(super) promise: *mut Promise,
    /// `Class::Promise` only: the NaN-boxed resolution value.
    pub(super) value: f64,
    /// Closure pointer for the callback classes; 0 for `Class::Promise`.
    pub(super) callback: i64,
    /// The `Timeout`/`Immediate` object the callback runs with as `this`, or
    /// `TAG_UNDEFINED` when there is none. A GC root like `callback`/`args`.
    pub(super) js_handle: f64,
    /// The callback runs with an object as `this` though there is no handle
    /// (`Receiver::Job`).
    pub(super) job_receiver: bool,
    pub(super) args: Vec<f64>,
    pub(super) context: crate::async_context::AsyncContextSnapshot,
    pub(super) async_id: u64,
    pub(super) trigger_async_id: u64,
    /// A fired one-shot whose callback returned: its async resource ended too.
    over: bool,
    /// Position in the heap that currently holds this entry, or [`NO_POS`].
    heap_pos: usize,
}

// SAFETY: `promise`, `callback` and any NaN-boxed `args` point into the arena
// of the agent whose partition holds this entry. The partition is selected by
// `current_agent()` at every read, so an entry is only ever dereferenced by a
// thread acting for its owner — the property #6185's owner tag asserted and
// this structure enforces. A thread that acts for the primary agent from its
// own arena takes its entries with it when that arena is freed
// (`release_entries_in_freed_ranges`).
unsafe impl Send for Entry {}

/// Which timer it is and when it is due.
pub(super) struct Due {
    pub(super) id: i64,
    pub(super) class: Class,
    pub(super) deadline: Instant,
    pub(super) delay_ms: u64,
}

impl Entry {
    /// A callback entry with everything but the scheduling fields filled in.
    pub(super) fn callback(
        Due {
            id,
            class,
            deadline,
            delay_ms,
        }: Due,
        callback: i64,
        js_handle: f64,
        args: Vec<f64>,
        context: crate::async_context::AsyncContextSnapshot,
        AsyncResourceIds {
            async_id,
            trigger_async_id,
        }: AsyncResourceIds,
        scheduled: Option<super::ref_states::ScheduledTimerId>,
    ) -> Self {
        // SNAPK4 census: the entry names the init that queued it.
        #[cfg(perry_gc_instruments)]
        let context = {
            let mut context = context;
            context.snap_init = crate::snap_census::job_owner();
            context
        };
        Self {
            _scheduled: scheduled,
            id,
            class,
            deadline,
            seq: 0,
            delay_ms,
            written_start: None,
            refed: true,
            promise: std::ptr::null_mut(),
            value: 0.0,
            callback,
            js_handle,
            job_receiver: false,
            args,
            context,
            async_id,
            trigger_async_id,
            over: false,
            heap_pos: NO_POS,
        }
    }

    /// Whether the program holds a `Timeout` that can start this one-shot again.
    pub(super) fn is_one_shot_of_program(&self) -> bool {
        self.class == Class::Timeout && self.js_handle.to_bits() != crate::value::TAG_UNDEFINED
    }

    /// A copy of a fired entry for the store while the popped one is dispatched. libuv re-arms a repeating timer before calling its
    /// callback, so `clearInterval` from inside the callback has something to
    /// cancel; the dispatching copy is rooted separately for the call.
    ///
    /// Takes `&mut self` to MOVE the #10447 pin into the copy. The copy is what
    /// goes back in the heap and is therefore the live timer; `self` is
    /// dispatched and then dropped. Leaving the pin on `self` would retire the
    /// id the moment the callback finished, while the re-armed entry was still
    /// queued — and `ScheduledTimerId` is deliberately `!Clone`, so the
    /// borrow checker does not let the mistake be written accidentally.
    pub(super) fn duplicate_for_rearm(&mut self) -> Self {
        Self {
            _scheduled: self._scheduled.take(),
            id: self.id,
            class: self.class,
            deadline: self.deadline,
            seq: 0,
            delay_ms: self.delay_ms,
            written_start: None,
            refed: self.refed,
            promise: self.promise,
            value: self.value,
            callback: self.callback,
            js_handle: self.js_handle,
            job_receiver: self.job_receiver,
            args: self.args.clone(),
            context: self.context.clone(),
            async_id: self.async_id,
            trigger_async_id: self.trigger_async_id,
            over: false,
            heap_pos: NO_POS,
        }
    }

    pub(super) fn promise(
        deadline: Instant,
        promise: *mut Promise,
        value: f64,
        refed: bool,
    ) -> Self {
        Self {
            // A promise timer has no JS handle, so nothing can query its ref
            // state and there is nothing to pin.
            _scheduled: None,
            id: 0,
            class: Class::Promise,
            deadline,
            seq: 0,
            delay_ms: 0,
            written_start: None,
            refed,
            promise,
            value,
            callback: 0,
            js_handle: f64::from_bits(crate::value::TAG_UNDEFINED),
            job_receiver: false,
            args: Vec::new(),
            context: {
                #[allow(unused_mut)]
                let mut context = crate::async_context::AsyncContextSnapshot::default();
                // SNAPK4 census: the entry names the init that queued it.
                #[cfg(perry_gc_instruments)]
                {
                    context.snap_init = crate::snap_census::job_owner();
                }
                context
            },
            async_id: 0,
            trigger_async_id: 0,
            over: false,
            heap_pos: NO_POS,
        }
    }
}

/// `AgentTimers::phase` and `AgentTimers::firing_interval`.
pub(super) type PhaseState = (Option<(Instant, u64)>, i64);

/// One agent's timers. Everything here belongs to one JS heap.
#[derive(Default)]
pub(super) struct AgentTimers {
    slab: Vec<Option<Entry>>,
    free: Vec<usize>,
    /// Slab indices, min-heap on `(deadline, seq)`, ref'd entries only.
    refed: Vec<usize>,
    /// Slab indices, min-heap on `(deadline, seq)`, unref'd entries only.
    unrefed: Vec<usize>,
    /// Check-phase queue in scheduling order, as `(slab index, seq)`. A
    /// cancelled entry leaves its placeholder behind and its slot may be
    /// reused, so a placeholder is live only while the slot's `seq` matches.
    check: VecDeque<(usize, u64)>,
    /// Ref'd entries currently in `check`.
    refed_check: usize,
    /// Live (not cancelled) entries in `check`, and in the two poll queues.
    /// Counted rather than derived: `check_pending` is asked on every schedule
    /// and every cancel — it is what keeps the loop's park decision and its
    /// armed deadline in step — and a scan there would make a program that
    /// queues n callbacks cost O(n^2).
    check_live: usize,
    poll_live: usize,
    /// Native completion callbacks waiting for the poll phase that will run
    /// them, and the ones still waiting to become eligible. See
    /// [`AgentTimers::promote_pending`]. Same `(slab index, seq)` scheme as `check`.
    poll_ready: VecDeque<(usize, u64)>,
    poll_staged: VecDeque<(usize, u64)>,
    by_id: BTreeMap<i64, usize>,
    next_seq: u64,
    /// The clock read and the `seq_horizon` of the latest timers phase.
    /// Still set when the phase is over: an old one bounds nothing.
    phase: Option<(Instant, u64)>,
    /// The interval whose callback the timers phase runs, or 0.
    firing_interval: i64,
}

impl AgentTimers {
    fn alloc(&mut self, mut entry: Entry) -> usize {
        entry.seq = self.next_seq;
        self.next_seq += 1;
        entry.heap_pos = NO_POS;
        let id = entry.id;
        let index = match self.free.pop() {
            Some(index) => {
                self.slab[index] = Some(entry);
                index
            }
            None => {
                self.slab.push(Some(entry));
                self.slab.len() - 1
            }
        };
        if id != 0 {
            self.by_id.insert(id, index);
        }
        index
    }

    fn take(&mut self, index: usize) -> Option<Entry> {
        let entry = self.slab.get_mut(index)?.take()?;
        self.free.push(index);
        if entry.id != 0 {
            // Only unmap the id if it still points here: `refresh` can rebuild
            // an entry under the same id, and a later removal of the old index
            // must not orphan the new one.
            if self.by_id.get(&entry.id) == Some(&index) {
                self.by_id.remove(&entry.id);
            }
        }
        Some(entry)
    }

    /// Order key: earliest deadline first, then creation order.
    fn key(&self, index: usize) -> (Instant, u64) {
        let entry = self.slab[index].as_ref().expect("heap index is live");
        (entry.deadline, entry.seq)
    }

    fn heap(&mut self, refed: bool) -> &mut Vec<usize> {
        if refed {
            &mut self.refed
        } else {
            &mut self.unrefed
        }
    }

    fn set_pos(&mut self, index: usize, pos: usize) {
        if let Some(entry) = self.slab[index].as_mut() {
            entry.heap_pos = pos;
        }
    }

    fn heap_push(&mut self, index: usize) {
        let refed = self.slab[index].as_ref().expect("live entry").refed;
        let pos = if refed {
            self.refed.len()
        } else {
            self.unrefed.len()
        };
        self.heap(refed).push(index);
        self.set_pos(index, pos);
        self.sift_up(refed, pos);
    }

    fn sift_up(&mut self, refed: bool, mut pos: usize) {
        while pos > 0 {
            let parent = (pos - 1) / 2;
            let (a, b) = {
                let heap = if refed { &self.refed } else { &self.unrefed };
                (heap[pos], heap[parent])
            };
            if self.key(a) >= self.key(b) {
                break;
            }
            {
                let heap = self.heap(refed);
                heap.swap(pos, parent);
            }
            self.set_pos(a, parent);
            self.set_pos(b, pos);
            pos = parent;
        }
    }

    fn sift_down(&mut self, refed: bool, mut pos: usize) {
        loop {
            let len = if refed {
                self.refed.len()
            } else {
                self.unrefed.len()
            };
            let mut best = pos;
            for child in [pos * 2 + 1, pos * 2 + 2] {
                if child < len {
                    let (c, b) = {
                        let heap = if refed { &self.refed } else { &self.unrefed };
                        (heap[child], heap[best])
                    };
                    if self.key(c) < self.key(b) {
                        best = child;
                    }
                }
            }
            if best == pos {
                return;
            }
            let (a, b) = {
                let heap = if refed { &self.refed } else { &self.unrefed };
                (heap[pos], heap[best])
            };
            {
                let heap = self.heap(refed);
                heap.swap(pos, best);
            }
            self.set_pos(a, best);
            self.set_pos(b, pos);
            pos = best;
        }
    }

    /// Detach `index` from whichever heap holds it. Cancelled entries leave no
    /// tombstone behind (DESIGN D6).
    fn heap_detach(&mut self, index: usize) {
        let (refed, pos) = {
            let Some(entry) = self.slab.get(index).and_then(|e| e.as_ref()) else {
                return;
            };
            (entry.refed, entry.heap_pos)
        };
        if pos == NO_POS {
            return;
        }
        let last = {
            let heap = self.heap(refed);
            let last = heap.pop().expect("heap holds the detached entry");
            if last == index {
                self.set_pos(index, NO_POS);
                return;
            }
            heap[pos] = last;
            last
        };
        self.set_pos(index, NO_POS);
        self.set_pos(last, pos);
        self.sift_up(refed, pos);
        self.sift_down(refed, pos);
    }

    fn heap_top(&self, refed: bool) -> Option<usize> {
        let heap = if refed { &self.refed } else { &self.unrefed };
        heap.first().copied()
    }

    /// Insert a timers-phase entry.
    pub(super) fn insert_timer(&mut self, entry: Entry) -> usize {
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        crate::snap_census::clock_input("clock.timer", entry.delay_ms);
        crate::effect!(host_write, timer);
        debug_assert!(entry.class.is_timer());
        let index = self.alloc(entry);
        self.heap_push(index);
        index
    }

    /// Append a check-phase entry.
    pub(super) fn insert_check(&mut self, entry: Entry) -> usize {
        debug_assert_eq!(entry.class, Class::Immediate);
        let refed = entry.refed;
        let index = self.alloc(entry);
        let seq = self.slab[index].as_ref().expect("just allocated").seq;
        self.check.push_back((index, seq));
        self.refed_check += usize::from(refed);
        self.check_live += 1;
        index
    }

    /// The two heap roots, so the caller can decide whether the unref'd one is
    /// even a candidate before paying for that question.
    ///
    /// `should_run_unref_*` reaches into stdlib (`js_stdlib_has_active_handles`,
    /// which walks the WS/HTTP/pump registries), and the deadline is recomputed
    /// on every schedule and every cancel to keep the loop's armed timer in
    /// step. A program with no unref'd timer — the overwhelmingly common case —
    /// must not pay for it.
    pub(super) fn deadline_candidates(&self) -> (Option<Instant>, Option<Instant>) {
        (
            self.heap_top(true).map(|i| self.key(i).0),
            self.heap_top(false).map(|i| self.key(i).0),
        )
    }

    /// The earliest timers-phase deadline this agent must wake for.
    ///
    /// `allow_unref` mirrors `should_run_unref_*`: an unref'd timer still fires
    /// while some other source keeps the loop alive, but never keeps it alive
    /// by itself, so when nothing else does it must not contribute a deadline.
    #[cfg(test)]
    pub(super) fn next_deadline(&self, allow_unref: bool) -> Option<Instant> {
        let refed = self.heap_top(true).map(|i| self.key(i).0);
        let unrefed = if allow_unref {
            self.heap_top(false).map(|i| self.key(i).0)
        } else {
            None
        };
        match (refed, unrefed) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Remove and return the earliest entry due at `now`, or `None`.
    ///
    /// `horizon` is the phase's snapshot boundary: an entry created during the
    /// phase has `seq >= horizon` and waits for the next iteration, as in Node.
    /// The deadline of such an entry is always after the phase's clock read: a
    /// delay is at least 1 ms, and `set_idle_start` sees to it too. Stopping at
    /// one therefore skips nothing that was already due.
    /// Ref state does not gate *firing*: an unref'd timer whose deadline has
    /// passed runs like any other, and only fails to run when nothing keeps the
    /// loop alive to reach this phase at all — which is exactly Node's rule
    /// (measured: an unref'd timer fires if a ref'd one holds the loop open
    /// past its deadline, and an unref'd interval alone never ticks). Ref state
    /// gates the *deadline* instead, in `next_deadline`.
    pub(super) fn pop_due(&mut self, now: Instant, horizon: u64) -> Option<Entry> {
        let refed = self.heap_top(true).filter(|&i| self.key(i).0 <= now);
        let unrefed = self.heap_top(false).filter(|&i| self.key(i).0 <= now);
        let index = match (refed, unrefed) {
            (Some(a), Some(b)) => {
                if self.key(a) <= self.key(b) {
                    a
                } else {
                    b
                }
            }
            (a, b) => a.or(b)?,
        };
        if self.key(index).1 >= horizon {
            return None;
        }
        self.heap_detach(index);
        if self.slab[index].as_ref()?.is_one_shot_of_program() {
            // Node looks at a one-shot again after its callback, so `refresh()`
            // in there arms it. Until then it is in the slab and in no heap.
            let mut fired = self.slab[index].take()?;
            let mut kept = fired.duplicate_for_rearm();
            kept.written_start = fired.written_start;
            self.slab[index] = Some(kept);
            return Some(fired);
        }
        self.take(index)
    }

    /// Remove and return the next check-phase entry whose `seq` is below
    /// `horizon`. The horizon is the check phase's snapshot: an immediate
    /// scheduled *by* a check callback runs on the next turn, as in Node.
    pub(super) fn pop_check(&mut self, horizon: u64) -> Option<Entry> {
        loop {
            let (index, seq) = *self.check.front()?;
            let live = match self.slab.get(index).and_then(|e| e.as_ref()) {
                // Cancelled, or the slot was reused by a later insert.
                None => None,
                Some(entry) if entry.seq != seq => None,
                Some(entry) => Some((entry.seq, entry.refed)),
            };
            let Some((entry_seq, refed)) = live else {
                self.check.pop_front();
                continue;
            };
            if entry_seq >= horizon {
                return None;
            }
            self.check.pop_front();
            self.refed_check -= usize::from(refed);
            self.check_live -= 1;
            return self.take(index);
        }
    }

    /// Queue a native completion callback for a later poll phase.
    ///
    /// Perry performs the `fs`/`dns`/`crypto` syscall **eagerly** and defers
    /// only the callback, so the completion is already available at the moment
    /// the JS call returns. Node's is not: the operation is still on the
    /// threadpool, so its callback cannot be delivered in the poll phase that
    /// is already running, and a `setImmediate` queued beside it wins — 10/10
    /// runs, in either registration order (measured on 26.5.1).
    ///
    /// Staging reproduces that one turn of latency exactly: an entry queued
    /// here is passed over by the poll phase in flight (or, for a top-level
    /// call, by the first one) and runs in the next. It is not a delay Perry
    /// invents — it is the delay Perry's eager syscall removed.
    pub(super) fn insert_pending(&mut self, entry: Entry) -> usize {
        debug_assert_eq!(entry.class, Class::Pending);
        let index = self.alloc(entry);
        let seq = self.slab[index].as_ref().expect("just allocated").seq;
        self.poll_staged.push_back((index, seq));
        self.poll_live += 1;
        index
    }

    /// Take the next native completion callback the poll phase may run.
    pub(super) fn pop_poll(&mut self) -> Option<Entry> {
        loop {
            let (index, seq) = *self.poll_ready.front()?;
            let live = matches!(
                self.slab.get(index).and_then(|e| e.as_ref()),
                Some(entry) if entry.seq == seq
            );
            if !live {
                self.poll_ready.pop_front();
                continue;
            }
            self.poll_ready.pop_front();
            self.poll_live -= 1;
            return self.take(index);
        }
    }

    /// Make the staged native completions eligible for the NEXT poll phase.
    /// Called at the end of each poll phase, after `pop_poll` has drained what
    /// this one may run.
    pub(super) fn promote_pending(&mut self) {
        self.poll_ready.append(&mut self.poll_staged);
    }

    /// Native completion callbacks queued but not yet run, in either queue.
    pub(super) fn poll_pending(&self) -> bool {
        debug_assert_eq!(
            self.poll_live,
            self.poll_ready
                .iter()
                .chain(self.poll_staged.iter())
                .filter(|&&(i, seq)| matches!(
                    self.slab.get(i).and_then(|e| e.as_ref()),
                    Some(entry) if entry.seq == seq
                ))
                .count(),
            "poll_live drifted from the poll queues"
        );
        self.poll_live != 0
    }

    /// The sequence number the next scheduled entry will get — the check
    /// phase's snapshot boundary.
    pub(super) fn seq_horizon(&self) -> u64 {
        self.next_seq
    }

    /// Start a timers phase at `now` and return its horizon.
    pub(super) fn begin_phase(&mut self, now: Instant) -> u64 {
        self.phase = Some((now, self.next_seq));
        self.firing_interval = 0;
        self.next_seq
    }

    /// The phase a nested loop interrupts, for `restore_phase`.
    pub(super) fn phase_state(&self) -> PhaseState {
        (self.phase, self.firing_interval)
    }

    pub(super) fn restore_phase(&mut self, (phase, firing_interval): PhaseState) {
        self.phase = phase;
        self.firing_interval = firing_interval;
    }

    /// The callback of a timer returned and its microtasks run next. Node has
    /// started an interval anew by then: `set_idle_start` reaches it again.
    ///
    /// Returns whether the async resource of a `kept` one-shot
    /// ([`Entry::is_one_shot_of_program`]) ended: not when the callback armed it
    /// again, and a clear has queued the `destroy` itself.
    pub(super) fn end_callback(&mut self, id: i64, kept: bool) -> bool {
        self.firing_interval = 0;
        if !kept {
            return false;
        }
        let Some(entry) = self.fired_entry(id) else {
            return false;
        };
        entry.over = true;
        entry.async_id = 0;
        true
    }

    /// The one-shot `id` that fired and is not armed again.
    fn fired_entry(&mut self, id: i64) -> Option<&mut Entry> {
        let entry = self.slab.get_mut(*self.by_id.get(&id)?)?.as_mut()?;
        (entry.class.is_timer() && entry.heap_pos == NO_POS).then_some(entry)
    }

    /// `refresh()` of a one-shot after its callback returned: the handle, for
    /// the new async resource that Node gives it. `None` for any other timer.
    pub(super) fn take_over(&mut self, id: i64) -> Option<f64> {
        let entry = self.fired_entry(id)?;
        std::mem::take(&mut entry.over).then_some(entry.js_handle)
    }

    /// Bring back a one-shot that was dropped after its callback, as it was
    /// then: in no heap, and over.
    pub(super) fn restore_fired(&mut self, mut entry: Entry) {
        entry.over = true;
        self.alloc(entry);
    }

    /// The new async resource of the timer that `take_over` named.
    pub(super) fn renew(
        &mut self,
        id: i64,
        context: crate::async_context::AsyncContextSnapshot,
        ids: AsyncResourceIds,
    ) {
        if let Some(entry) = self.fired_entry(id) {
            entry.context = context;
            entry.async_id = ids.async_id;
            entry.trigger_async_id = ids.trigger_async_id;
        }
    }

    /// The microtasks of a one-shot's callback ran: drop it unless it is armed.
    /// The caller drops the entry after it released the store.
    pub(super) fn forget_fired(&mut self, id: i64) -> Option<Entry> {
        self.fired_entry(id)?;
        self.remove_by_id(id, |class| class == Class::Timeout)
    }

    /// The next entry of the phase that `begin_phase` started. An interval is
    /// armed again before its callback runs, as libuv does (`uv_timer_again`,
    /// then `timer_cb`), so that the callback's own `clearInterval` cancels it.
    /// Arming it afterwards would revive an interval the callback had cleared.
    pub(super) fn next_of_phase(&mut self, now: Instant, horizon: u64) -> Option<Entry> {
        self.firing_interval = 0;
        let mut entry = self.pop_due(now, horizon)?;
        if entry.class == Class::Interval {
            self.firing_interval = entry.id;
            // The #10447 pin moves into the armed copy, which is the live timer
            // from here on.
            self.rearm_interval(entry.duplicate_for_rearm(), now);
        }
        Some(entry)
    }

    /// Remove the entry with `id`, if its class is admitted by `accept`.
    pub(super) fn remove_by_id(
        &mut self,
        id: i64,
        accept: impl Fn(Class) -> bool,
    ) -> Option<Entry> {
        let index = *self.by_id.get(&id)?;
        let class = self.slab.get(index)?.as_ref()?.class;
        if !accept(class) {
            return None;
        }
        self.remove_at(index)
    }

    /// Detach the live entry at slab `index` from whichever queue holds it.
    fn remove_at(&mut self, index: usize) -> Option<Entry> {
        let entry = self.slab.get(index)?.as_ref()?;
        let (class, refed) = (entry.class, entry.refed);
        if class.is_timer() {
            self.heap_detach(index);
        } else if class == Class::Pending {
            // Leave the queue placeholder; `pop_poll` skips it.
            self.poll_live -= 1;
        } else {
            // Leave the queue placeholder: `pop_check` skips it.
            // Removing it here would be O(n) in the queue length for no gain.
            self.refed_check -= usize::from(refed);
            self.check_live -= 1;
        }
        self.take(index)
    }

    /// Remove every entry `dead` admits. The entries are returned so the
    /// caller drops them (and their ref-state ids) after releasing the store.
    fn remove_where(&mut self, dead: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let doomed: Vec<usize> = self
            .slab
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.as_ref().is_some_and(&dead))
            .map(|(index, _)| index)
            .collect();
        doomed
            .into_iter()
            .filter_map(|index| self.remove_at(index))
            .collect()
    }

    /// Remove every entry `take` admits, in scheduling order.
    pub(super) fn take_where(&mut self, take: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let mut taken = self.remove_where(take);
        taken.sort_by_key(|entry| entry.seq);
        taken
    }

    /// Apply `ref()`/`unref()` to a queued entry. Returns whether one was found.
    pub(super) fn set_ref(&mut self, id: i64, refed: bool) -> bool {
        let Some(&index) = self.by_id.get(&id) else {
            return false;
        };
        let Some(entry) = self.slab.get_mut(index).and_then(|e| e.as_mut()) else {
            return false;
        };
        if entry.refed == refed {
            return true;
        }
        let class = entry.class;
        if class.is_timer() && entry.heap_pos == NO_POS {
            entry.refed = refed;
        } else if class.is_timer() {
            self.heap_detach(index);
            self.slab[index].as_mut().expect("live entry").refed = refed;
            self.heap_push(index);
        } else {
            entry.refed = refed;
            if refed {
                self.refed_check += 1;
            } else {
                self.refed_check -= 1;
            }
        }
        true
    }

    /// `Timeout.refresh()`: re-arm the entry at `now + delay`. Returns whether
    /// a queued entry was found.
    ///
    /// Ref state is **preserved**, not reset: Node's `refresh()` re-inserts the
    /// timer into its list and never touches `[kRefed]`, so an unref'd handle
    /// stays unref'd across a refresh and still reports `hasRef() === false`
    /// (measured on 26.5.1).
    pub(super) fn refresh(&mut self, id: i64, now: Instant) -> bool {
        let Some(&index) = self.by_id.get(&id) else {
            return false;
        };
        let Some(entry) = self.slab.get(index).and_then(|e| e.as_ref()) else {
            return false;
        };
        if !entry.class.is_timer() {
            return false;
        }
        let delay = std::time::Duration::from_millis(entry.delay_ms);
        self.heap_detach(index);
        {
            let entry = self.slab[index].as_mut().expect("live entry");
            entry.deadline = now + delay;
            entry.written_start = None;
            entry.seq = self.next_seq;
        }
        self.next_seq += 1;
        self.heap_push(index);
        true
    }

    /// `Timeout._idleStart` of a queued timer: the loop clock, in milliseconds
    /// since `origin`, from which its delay counts.
    pub(super) fn idle_start(&self, id: i64, origin: Instant) -> Option<f64> {
        let entry = self.slab.get(*self.by_id.get(&id)?)?.as_ref()?;
        if !entry.class.is_timer() {
            return None;
        }
        if entry.written_start.is_some() {
            return entry.written_start;
        }
        let due = entry.deadline.saturating_duration_since(origin).as_millis() as f64;
        Some(due - entry.delay_ms as f64)
    }

    /// Writing `Timeout._idleStart` moves the deadline. The timer keeps its
    /// place among those of the same deadline, as in Node's lists. Node starts
    /// an interval anew after its callback, so a write in there has no effect.
    pub(super) fn set_idle_start(&mut self, id: i64, origin: Instant, start: f64) -> bool {
        let Some(&index) = self.by_id.get(&id) else {
            return false;
        };
        let Some(entry) = self.slab.get(index).and_then(|e| e.as_ref()) else {
            return false;
        };
        if !entry.class.is_timer() || entry.heap_pos == NO_POS || id == self.firing_interval {
            return false;
        }
        // A negative sum is long due; the cast saturates. A start beyond this
        // century waits like any other, and stays inside the clock's range.
        const FAR_MS: f64 = 4e12;
        let due = (start + entry.delay_ms as f64).ceil().min(FAR_MS) as u64;
        let mut deadline = origin + std::time::Duration::from_millis(due);
        // Armed since the phase began: not for this phase, so not due in it.
        if let Some((now, horizon)) = self.phase
            && entry.seq >= horizon
        {
            deadline = deadline.max(now + std::time::Duration::from_millis(1));
        }
        self.heap_detach(index);
        let entry = self.slab[index].as_mut().expect("live entry");
        entry.deadline = deadline;
        entry.written_start = Some(start);
        self.heap_push(index);
        true
    }

    /// Re-arm a fired interval one period past the timers phase's clock read.
    /// libuv restarts a repeating timer from the loop's cached time, which is
    /// strictly in the past-or-now, so the re-armed deadline is always after
    /// the phase's horizon and an interval can never fire twice in one phase.
    pub(super) fn rearm_interval(&mut self, mut entry: Entry, phase_now: Instant) {
        entry.deadline = phase_now + std::time::Duration::from_millis(entry.delay_ms.max(1));
        entry.heap_pos = NO_POS;
        self.insert_timer(entry);
    }

    pub(super) fn has_timers(&self) -> bool {
        !self.refed.is_empty() || !self.unrefed.is_empty()
    }

    pub(super) fn refed_timers(&self) -> usize {
        self.refed.len()
    }

    #[cfg(test)]
    pub(super) fn refed_check(&self) -> usize {
        self.refed_check
    }

    /// Whether the loop has work that must run on the very next turn, with no
    /// park in between: a queued immediate (Node computes a zero poll timeout
    /// when the immediate queue is non-empty) or a native completion callback
    /// waiting for its poll phase.
    pub(super) fn check_pending(&self) -> bool {
        debug_assert_eq!(
            self.check_live,
            self.check
                .iter()
                .filter(|&&(i, seq)| matches!(
                    self.slab.get(i).and_then(|e| e.as_ref()),
                    Some(entry) if entry.seq == seq
                ))
                .count(),
            "check_live drifted from the check queue"
        );
        self.check_live != 0 || self.poll_pending()
    }

    /// Any entry at all, including unref'd ones: the "is a timer phase worth
    /// running" predicate.
    pub(super) fn any_pending(&self) -> bool {
        self.has_timers() || self.check_pending()
    }

    /// Ref'd check-phase and poll-phase entries: the keep-alive contribution of
    /// everything that is not a timer. A native completion callback always
    /// keeps the loop alive — dropping one would lose the completion.
    pub(super) fn refed_non_timer(&self) -> usize {
        self.refed_check + usize::from(self.poll_pending())
    }

    /// Queued `setTimeout` and `setInterval` entries — `process.getActiveResourcesInfo`.
    pub(super) fn timeout_resource_count(&self) -> usize {
        self.slab
            .iter()
            .flatten()
            .filter(|e| matches!(e.class, Class::Timeout | Class::Interval) && e.heap_pos != NO_POS)
            .count()
    }

    /// Bytes this partition's own allocations hold, for `PERRY_GC_CENSUS`.
    fn census(&self) -> (usize, usize) {
        let live = self.slab.iter().flatten().count();
        let args: usize = self
            .slab
            .iter()
            .flatten()
            .map(|e| e.args.capacity() * std::mem::size_of::<f64>())
            .sum();
        let bytes = self.slab.capacity() * std::mem::size_of::<Option<Entry>>()
            + (self.refed.capacity() + self.unrefed.capacity() + self.free.capacity())
                * std::mem::size_of::<usize>()
            + (self.check.capacity() + self.poll_ready.capacity() + self.poll_staged.capacity())
                * std::mem::size_of::<usize>()
            + args;
        (live, bytes)
    }

    /// Drop every entry (test scaffolding for the GC root-scanner fixtures).
    #[cfg(test)]
    pub(super) fn test_clear(&mut self) {
        self.slab.clear();
        self.free.clear();
        self.refed.clear();
        self.unrefed.clear();
        self.check.clear();
        self.poll_ready.clear();
        self.poll_staged.clear();
        self.refed_check = 0;
        self.check_live = 0;
        self.poll_live = 0;
        self.by_id.clear();
    }

    #[cfg(test)]
    pub(super) fn test_find_by_id(&self, id: i64) -> Option<&Entry> {
        let index = *self.by_id.get(&id)?;
        self.slab.get(index)?.as_ref()
    }

    #[cfg(test)]
    pub(super) fn test_last_of_class(&self, class: Class) -> Option<&Entry> {
        self.slab
            .iter()
            .flatten()
            .filter(|e| e.class == class)
            .max_by_key(|e| e.seq)
    }

    /// Rebuild the partition keeping only the entries `keep` admits.
    #[cfg(test)]
    pub(super) fn test_retain(&mut self, keep: impl Fn(&Entry) -> bool) {
        let kept: Vec<Entry> = self
            .slab
            .iter_mut()
            .filter_map(|slot| slot.take())
            .filter(|entry| keep(entry))
            .collect();
        self.test_clear();
        for entry in kept {
            match entry.class {
                c if c.is_timer() => {
                    self.insert_timer(entry);
                }
                Class::Pending => {
                    self.insert_pending(entry);
                }
                _ => {
                    self.insert_check(entry);
                }
            };
        }
    }

    /// Slab length, for the incremental GC scan's index walk.
    pub(super) fn slab_len(&self) -> usize {
        self.slab.len()
    }

    pub(super) fn slab_entry_mut(&mut self, index: usize) -> Option<&mut Entry> {
        self.slab.get_mut(index).and_then(|e| e.as_mut())
    }
}

/// Every agent's timers. One lock: the partitions are disjoint and a thread
/// only ever touches its own agent's, so contention is between a JS thread and
/// a pump acting for the same agent (Android), which is the case that has to
/// serialize anyway.
pub(super) struct Store {
    agents: BTreeMap<AgentId, AgentTimers>,
}

impl Store {
    const fn new() -> Self {
        Self {
            agents: BTreeMap::new(),
        }
    }
}

per_test_global!(pub(super) static STORE: Mutex<Store> = Mutex::new(Store::new()));

// The primary agent's counters, republished from its partition after every
// mutation. The generated event loop asks these several times per turn; a
// mutex plus a map lookup per question is what the P0 counters existed to
// avoid. Worker agents take the lock (there are at most a handful of them and
// they do not run the generated loop's liveness disjunction).
per_test_global! {
    static PRIMARY_REFED_TIMERS: AtomicUsize = AtomicUsize::new(0);
    static PRIMARY_REFED_CHECK: AtomicUsize = AtomicUsize::new(0);
    static PRIMARY_CHECK_PENDING: AtomicUsize = AtomicUsize::new(0);
    static PRIMARY_ANY_PENDING: AtomicUsize = AtomicUsize::new(0);
}

fn publish_primary(timers: &AgentTimers) {
    PRIMARY_REFED_TIMERS.store(timers.refed_timers(), Ordering::Release);
    PRIMARY_REFED_CHECK.store(timers.refed_non_timer(), Ordering::Release);
    PRIMARY_CHECK_PENDING.store(usize::from(timers.check_pending()), Ordering::Release);
    PRIMARY_ANY_PENDING.store(usize::from(timers.any_pending()), Ordering::Release);
}

/// Run `f` against the calling agent's partition, creating it on first use.
///
/// The counters are republished on the way out, so no caller has to remember to
/// pair an increment with a decrement.
pub(super) fn with_current<R>(f: impl FnOnce(&mut AgentTimers) -> R) -> R {
    let agent = crate::agent::current_agent();
    let mut store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let timers = store.agents.entry(agent).or_default();
    let result = f(timers);
    if agent == PRIMARY_AGENT {
        publish_primary(timers);
    }
    result
}

/// Run `f` against the calling agent's partition only if it already exists.
/// Reads take this so a question never allocates a partition.
pub(super) fn with_current_existing<R>(f: impl FnOnce(&AgentTimers) -> R) -> Option<R> {
    let agent = crate::agent::current_agent();
    let store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store.agents.get(&agent).map(f)
}

/// Drop an exited agent's timers. Its arena is about to be unmapped, so nothing
/// in the partition can ever legally run again (`agent::retire_agent`).
pub(crate) fn purge_agent(agent: AgentId) {
    let mut store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store.agents.remove(&agent);
    if agent == PRIMARY_AGENT {
        publish_primary(&AgentTimers::default());
    }
}

/// Thread exit (#11471): drop every entry whose promise, callback, receiver,
/// value or arguments lie in an exiting thread's arena.
///
/// A worker's partition is purged whole at retirement (`purge_agent`). A thread
/// that never entered a worker agent acts for the primary agent while
/// allocating in its own arena, so the entries it queued sit in the primary
/// partition and name blocks the next thread's arena may reuse; the next check
/// phase would call whatever object now lives there.
///
/// Runs in the exiting thread's TLS destructor (`arena::thread_exit`): the
/// store's lock only, poison-tolerant, no thread-locals. The removed entries
/// drop after the lock is released, because each one's `ScheduledTimerId`
/// retires its id under the ref-state registry's own lock.
pub(crate) fn release_entries_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    // Under `cfg(test)` the store is per thread and dies with its thread.
    #[cfg(not(test))]
    {
        let dead = take_primary_entries_in_freed_ranges(freed);
        drop(dead);
    }
    #[cfg(test)]
    let _ = freed;
}

/// Remove matching entries from the existing primary partition only.
///
/// A thread with no worker agent queues its entries in PRIMARY_AGENT even when
/// its own arena is exiting. Worker-owned partitions are purged as a whole by
/// `retire_agent` before their arenas are dropped, so they do not belong in
/// this address-range cleanup path. Returning the removed entries lets their
/// ref-state pins drop only after the store lock has been released.
fn take_primary_entries_in_freed_ranges(
    freed: &crate::arena::thread_exit::FreedRanges,
) -> Vec<Entry> {
    take_primary_entries_from_store(&STORE, freed)
}

fn take_primary_entries_from_store(
    store: &Mutex<Store>,
    freed: &crate::arena::thread_exit::FreedRanges,
) -> Vec<Entry> {
    {
        let mut store = store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(timers) = store.agents.get_mut(&PRIMARY_AGENT) else {
            return Vec::new();
        };
        let dead = timers.remove_where(|entry| entry_in_freed_ranges(freed, entry));
        if !dead.is_empty() {
            publish_primary(timers);
        }
        dead
    }
}

fn entry_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges, entry: &Entry) -> bool {
    freed.contains(entry.promise as usize)
        || freed.holds_i64(entry.callback)
        || freed.holds_value(entry.js_handle)
        || freed.holds_value(entry.value)
        || entry.args.iter().any(|&arg| freed.holds_value(arg))
}

/// O(1) for the primary agent: are there ref'd timers keeping it alive?
pub(super) fn has_refed_timers() -> bool {
    if crate::agent::current_agent() == PRIMARY_AGENT {
        return PRIMARY_REFED_TIMERS.load(Ordering::Acquire) != 0;
    }
    with_current_existing(|t| t.refed_timers() != 0).unwrap_or(false)
}

/// O(1) for the primary agent: are there ref'd check-phase entries?
pub(super) fn has_refed_check() -> bool {
    if crate::agent::current_agent() == PRIMARY_AGENT {
        return PRIMARY_REFED_CHECK.load(Ordering::Acquire) != 0;
    }
    with_current_existing(|t| t.refed_non_timer() != 0).unwrap_or(false)
}

/// Whether the check phase has work queued, ref'd or not. The event loop skips
/// its park while this is true.
pub(super) fn check_pending() -> bool {
    if crate::agent::current_agent() == PRIMARY_AGENT {
        return PRIMARY_CHECK_PENDING.load(Ordering::Acquire) != 0;
    }
    with_current_existing(|t| t.check_pending()).unwrap_or(false)
}

/// Whether anything at all is queued for this agent.
pub(crate) fn any_pending() -> bool {
    if crate::agent::current_agent() == PRIMARY_AGENT {
        return PRIMARY_ANY_PENDING.load(Ordering::Acquire) != 0;
    }
    with_current_existing(|t| t.any_pending()).unwrap_or(false)
}

/// SNAPK4 census: one scheduled entry as the census names it, read from the
/// entry itself: its class, the init that queued it
/// (`AsyncContextSnapshot::snap_init`, stamped when the entry is built), its
/// callback's code address (0 for a promise timer, which runs no callback), its
/// delay and whether it repeats.
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapPendingTimer {
    pub kind: &'static str,
    pub owner: u32,
    pub code: usize,
    pub delay_ms: u64,
    pub repeat: bool,
}

/// SNAPK4 census: the calling agent's live entries (timer heaps, the check
/// queue of immediates, the poll queues of native completions) in scheduling
/// order. None while the store is locked.
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
pub(crate) fn snap_pending_timers() -> Option<Vec<SnapPendingTimer>> {
    let agent = crate::agent::current_agent();
    let store = match STORE.try_lock() {
        Ok(store) => store,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    let Some(timers) = store.agents.get(&agent) else {
        return Some(Vec::new());
    };
    let mut live: Vec<&Entry> = timers.slab.iter().flatten().collect();
    live.sort_by_key(|e| e.seq);
    Some(
        live.into_iter()
            .map(|e| SnapPendingTimer {
                kind: match e.class {
                    Class::Promise => "promise",
                    Class::Timeout => "timeout",
                    Class::Interval => "interval",
                    Class::Immediate => "immediate",
                    Class::Pending => "native",
                },
                owner: e.context.snap_init,
                code: crate::promise::snap_closure_code(e.callback as crate::promise::ClosurePtr),
                delay_ms: e.delay_ms,
                repeat: e.class == Class::Interval,
            })
            .collect(),
    )
}

/// `PERRY_GC_CENSUS`: one row for the calling agent's timer store.
pub(super) fn census_rows() -> Vec<crate::gc::census::SideTableRow> {
    match with_current_existing(|timers| timers.census()) {
        Some((live, bytes)) => vec![("timer.agent_store", live, bytes)],
        None => Vec::new(),
    }
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    let mut store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store.agents.clear();
    publish_primary(&AgentTimers::default());
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(all(test, perry_gc_instruments))]
#[path = "snap_pending_timer_tests.rs"]
mod snap_pending_timer_tests;
