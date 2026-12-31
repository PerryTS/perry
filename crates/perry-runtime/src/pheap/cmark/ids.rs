//! Handle ids inside a marking cycle (Fetch, streams, the shared pool).
//!
//! An id is no address: its record is a row of a registry, released when a full trace
//! met no word that names it. The ids the marker and the starting collection meet are
//! noted and offered to the registry in the trace that ends the cycle.
//!
//! R-RECORD-EDGES. A record names cells (a property bag, cached methods, callbacks). A
//! young collection takes every record for live and its root scanners report all these
//! edges. The snapshot has them only if a word reachable at t0 names the id. So the
//! start does not give the marker the edges of a record that only a JS value owns: it
//! keeps them beside the id, and the marker gets them when it meets the id. Given at
//! once, a record whose bag names its own id would live forever.
//!
//! R-ID-ROOM. A new id takes no byte of the heap, so births of ids alone would never
//! pay for a slice, and the ids run out while the cycle that is to free them stays
//! open. A registry that asks for a trace says how many ids the program may take until
//! it is over; each birth pays its share of what is left to scan.

use super::*;

/// `room` ids may be born, from the moment the marker had scanned `from` bytes.
#[derive(Clone, Copy)]
pub struct IdPace {
    room: usize,
    born: usize,
    from: usize,
}

/// The ids a program may take while the trace a registry asks for is under way. `grown`
/// ids were born since its last trace and `left` can still be given out. A third of the
/// growth, as for bytes ([`cycle_room`]); and half of what is left, because a second
/// trace is needed for an id that was young in the first.
pub fn id_room(grown: usize, left: usize) -> usize {
    (grown / 3).min(left / 2).max(1)
}

/// A handle registry asks for a trace. An open cycle has to end within `room` births;
/// a request that finds none open is kept for the cycle it starts.
pub fn ids_asked(room: usize) {
    if !BUILT {
        return;
    }
    let cm = &mut heap().cm;
    let left = cm.id_pace.map_or(room, |p| (p.room - p.born).min(room));
    cm.id_pace = Some(IdPace {
        room: left.max(1),
        born: 0,
        from: cm.scanned,
    });
}

/// An id is born while a registry waits for a trace. The marker runs, nothing collects:
/// legal wherever a cell may be born, under a registry's lock too.
#[inline(never)]
pub fn id_born() {
    if !BUILT {
        return;
    }
    let h = heap();
    if h.cm.phase != Phase::Marking || h.mode != Mode::Idle || h.cm.late != 0 {
        return;
    }
    let Some(pace) =
        h.cm.id_pace
            .as_mut()
            .filter(|_| h.cm.sab2 & S2_IDSFREE == 0)
    else {
        return;
    };
    pace.born += 1;
    let owed = if pace.born >= pace.room {
        pace.born = pace.room;
        usize::MAX
    } else {
        let left = h.cm.t0_old_bytes.saturating_sub(pace.from) as u128;
        let share = (left * pace.born as u128 / pace.room as u128) as usize;
        (pace.from + share).saturating_sub(h.cm.scanned).div_ceil(8)
    };
    if owed != 0 && step(&mut h.cm, owed) {
        try_finish(h);
    }
}

/// Note a handle id. When the list is full its repeats go first, so it stays
/// within twice the number of ids that exist.
pub(super) fn push_id(cm: &mut Cm, word: u64) {
    if cm.ids.len() == cm.ids.capacity() {
        cm.ids.sort_unstable();
        cm.ids.dedup();
    }
    let id = word & ADDRESS_BITS;
    cm.ids.push(id);
    if cm.id_edges_open {
        give_edges(cm, id);
    }
}
/// The starting collection met the handle word `bits`.
pub fn note_id(bits: u64) {
    if !BUILT {
        return;
    }
    let cm = &mut heap().cm;
    if cm.edge_owner != 0 {
        keep_edge(cm, bits & ADDRESS_BITS);
    } else if cm.ids_on {
        push_id(cm, bits);
    }
}
/// The ids of the cycle that is ending.
pub fn take_ids() -> Vec<u64> {
    let mut ids = std::mem::take(&mut heap().cm.ids);
    ids.sort_unstable();
    ids.dedup();
    ids
}
pub(super) fn at_start(cm: &mut Cm) {
    forget(cm);
    // What was asked for before t0 starts to count now.
    cm.id_pace = cm.id_pace.map(|p| IdPace { from: 0, ..p });
    cm.ids_on = cm.sab & SAB_NOIDS == 0 && crate::gc::has_handle_provider();
    crate::gc::note_handle_ids(cm.ids_on);
}
pub(super) fn forget(cm: &mut Cm) {
    (cm.ids, cm.id_edges) = (Vec::new(), Vec::new());
    (cm.id_edges_open, cm.edge_owner) = (false, 0);
}
/// The registries see a full trace now: none waits for this cycle any more.
pub fn ids_answered() {
    if BUILT {
        heap().cm.id_pace = None;
    }
}

/// A root scanner reports the edges of the record `id` now (0: of none, or of one
/// native code owns). `id`: only JS values own the record, and the trace after this
/// collection releases it if it meets no word that names it.
pub fn judged_edges_of(id: u64) {
    if !BUILT {
        return;
    }
    let cm = &mut heap().cm;
    let kept = cm.starting && !cm.closing && cm.ids_on && cm.sab2 & S2_RECORDGIVES == 0;
    cm.edge_owner = if kept { id } else { 0 };
}
pub(super) fn keep_edge(cm: &mut Cm, word: u64) {
    cm.id_edges.push((cm.edge_owner, word));
}
/// The malloc cell at `header` is met as a root of the starting collection. True: it is
/// an edge of a record, and not marked now. No young collection frees a malloc cell,
/// and one with a young child is on the remembered list.
pub fn keeps_malloc_edge(header: usize) -> bool {
    if !BUILT {
        return false;
    }
    let cm = &mut heap().cm;
    if cm.edge_owner == 0 {
        return false;
    }
    keep_edge(cm, (header + HEADER) as u64);
    true
}

/// t0: the start has reported every edge. The ids it met get theirs.
pub(super) fn open_edges(cm: &mut Cm) {
    cm.edge_owner = 0;
    if cm.id_edges.is_empty() {
        return;
    }
    cm.id_edges.sort_unstable();
    cm.id_edges_open = true;
    let mut met = cm.ids.clone();
    met.sort_unstable();
    met.dedup();
    for id in met {
        give_edges(cm, id);
    }
}
/// Has the record the id `word` names edges the marker was not given?
pub(super) fn withheld(cm: &Cm, word: u64) -> bool {
    let record = crate::gc::handle_record_id(word & ADDRESS_BITS);
    let first = cm.id_edges.partition_point(|edge| edge.0 < record);
    cm.id_edges[first..]
        .iter()
        .take_while(|edge| edge.0 == record)
        .any(|edge| edge.1 != 0)
}
/// The marker met `id`: what its record named at t0 is reachable. Once per id.
fn give_edges(cm: &mut Cm, id: u64) {
    if cm.sab2 & S2_NOIDEDGES != 0 {
        return;
    }
    // A record may name another id: a list, not a recursion.
    let mut next = Vec::new();
    let mut id = Some(id);
    while let Some(at) = id {
        let record = crate::gc::handle_record_id(at);
        let mut i = cm.id_edges.partition_point(|edge| edge.0 < record);
        while i < cm.id_edges.len() && cm.id_edges[i].0 == record {
            let word = std::mem::replace(&mut cm.id_edges[i].1, 0);
            if word != 0 && crate::gc::is_provider_word(word) {
                cm.ids.push(word);
                next.push(word);
            } else if word != 0 {
                visit_word(cm, word);
            }
            i += 1;
        }
        id = next.pop();
    }
}
