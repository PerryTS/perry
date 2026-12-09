//! What a nursery minor promoted in place, kept for the promoted-cohort full
//! that may follow at the same safepoint (#10241: that full's sweep measures
//! how much of the promoted bytes is still reachable,
//! `promoted_cohort::survival`).
//!
//! The promotion walk parses every header of a block it promotes anyway; when
//! recording is armed it reports the block's extent and walkable bytes here.
//! Only facts about the block are kept, no per-object index.

use std::cell::RefCell;

#[derive(Clone, Copy)]
struct PromotedBlock {
    liveness: crate::arena::PromotionLiveness,
    extent: usize,
    bytes: u64,
}

enum State {
    Off,
    Recording(crate::fast_hash::PtrHashMap<usize, PromotedBlock>),
    Ready(crate::fast_hash::PtrHashMap<usize, PromotedBlock>),
}

crate::perry_thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Off) };
}

/// Record the blocks the next promotion walk promotes.
pub(crate) fn begin_recording() {
    STATE.with(|s| *s.borrow_mut() = State::Recording(crate::fast_hash::new_ptr_hash_map()));
    // #10241: the minor about to run notes its own remembered set; nothing an
    // earlier safepoint noted may reach this one's cohort full.
    super::super::promoted_cohort::survival::clear_minor_remembered_parents();
}

pub(crate) fn recording() -> bool {
    STATE.with(|s| matches!(*s.borrow(), State::Recording(_)))
}

/// The minor is over: keep what it recorded for a full at this safepoint.
pub(crate) fn finish_recording() {
    let ready = STATE.with(|s| {
        let mut state = s.borrow_mut();
        *state = match std::mem::replace(&mut *state, State::Off) {
            State::Recording(map) if !map.is_empty() => State::Ready(map),
            _ => State::Off,
        };
        matches!(*state, State::Ready(_))
    });
    if !ready {
        super::super::promoted_cohort::survival::clear_minor_remembered_parents();
    }
}

/// Drop every record: the safepoint is returning to the mutator.
pub(crate) fn discard() {
    let was_off = STATE.with(|s| {
        matches!(
            std::mem::replace(&mut *s.borrow_mut(), State::Off),
            State::Off
        )
    });
    // Every nursery safepoint discards; only one that recorded can have noted
    // a remembered set, so the common path leaves that thread-local untouched.
    if !was_off {
        super::super::promoted_cohort::survival::clear_minor_remembered_parents();
    }
}

/// `(data, extent, bytes)` for the untraced-only survival probe: empty unless
/// every recorded block was promoted assuming all of it live.
pub(crate) fn ready_blocks() -> Vec<(usize, usize, u64)> {
    STATE.with(|s| match &*s.borrow() {
        State::Ready(map)
            if map.values().all(|block| {
                matches!(
                    block.liveness,
                    crate::arena::PromotionLiveness::AssumeAllLive
                )
            }) =>
        {
            map.iter()
                .map(|(&data, block)| (data, block.extent, block.bytes))
                .collect()
        }
        _ => Vec::new(),
    })
}

/// The promotion walk parsed the whole of the block at `data` (`extent` bytes
/// allocated) and found `bytes` of walkable objects in it.
pub(crate) fn note_promoted_block(
    data: usize,
    extent: usize,
    bytes: u64,
    liveness: crate::arena::PromotionLiveness,
) {
    if extent == 0 || extent > crate::arena::BLOCK_SIZE {
        return;
    }
    STATE.with(|s| {
        if let State::Recording(map) = &mut *s.borrow_mut() {
            map.insert(
                data,
                PromotedBlock {
                    liveness,
                    extent,
                    bytes,
                },
            );
        }
    });
}
