//! Keyed `ForEach`: rows are matched by key, so a kept row keeps its native
//! view and owner, only new rows render, only gone rows dispose, and only
//! rows outside the longest increasing subsequence move.
//!
//! Each row owns two core states created inside its owner: the item and its
//! index. A kept row whose item or position changed only `set`s them, so the
//! bindings inside the row update without re-rendering. A disposed row clears
//! its states' values (they stop being GC roots); the slots are not reused, so
//! a handle a closure still holds reads `undefined`.

use std::collections::HashMap;
use std::ffi::c_void;

use perry_ffi::{ArrayHeader, JsValue};

use super::{UNDEFINED_BITS, ops, owner, state_create, state_get, state_set, with_core};
use std::cell::Cell;

unsafe extern "C" {
    fn js_closure_call2(closure: *const u8, this: perry_ffi::JsThis, a: f64, b: f64) -> f64;
    fn js_array_is_array(value: f64) -> f64;
    fn js_trap_call(body: unsafe extern "C-unwind" fn(*mut c_void), ctx: *mut c_void) -> i32;
    fn js_get_exception() -> f64;
    fn js_jsvalue_same_value_zero(a: f64, b: f64) -> i32;
    fn js_clear_exception();
}

unsafe extern "C-unwind" {
    fn js_throw_program_value(value: f64) -> !;
}

const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
const CANONICAL_NAN: u64 = 0x7FF8_0000_0000_0000;

/// How a row's item and index states are made, read, written and dropped.
/// The default is the core's own cells; a backend with its own state registry
/// installs its ops with [`register_state_ops`].
pub struct StateOps {
    pub create: fn(f64) -> i64,
    pub get: fn(i64) -> f64,
    pub set: fn(i64, f64),
    /// Drop a disposed row's state; a handle a closure still holds reads
    /// `undefined`.
    pub release: fn(i64),
    /// Drop the bindings made under a disposed row's owner (its bits).
    pub dispose: fn(u64),
}

static CORE_STATE_OPS: StateOps = StateOps {
    create: state_create,
    get: state_get,
    set: state_set,
    release: clear_state,
    dispose: |_| {},
};

thread_local! {
    static STATE_OPS: Cell<&'static StateOps> = const { Cell::new(&CORE_STATE_OPS) };
}

/// Install the calling thread's row-state ops.
pub fn register_state_ops(ops: &'static StateOps) {
    STATE_OPS.with(|s| s.set(ops));
}

pub(super) fn states() -> &'static StateOps {
    STATE_OPS.with(Cell::get)
}

/// A row key. Numbers compare by value (`-0 == 0`, `NaN == NaN`), strings by
/// content; any other value by its NaN-box bits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Num(u64),
    Str(String),
    Other(u64),
}

impl Key {
    fn of(value: f64) -> Self {
        let bits = value.to_bits();
        if !value.is_nan() {
            return Key::Num(if value == 0.0 { 0 } else { bits });
        }
        if bits == CANONICAL_NAN || bits == CANONICAL_NAN | (1 << 63) {
            return Key::Num(CANONICAL_NAN);
        }
        if JsValue::from_bits(bits).is_any_string() {
            let ptr = perry_ffi::string_arg_ptr(value);
            return Key::Str(unsafe { perry_ffi::copy_string_from_raw(ptr) });
        }
        Key::Other(bits)
    }
}

/// What to do to turn the old row list into the new one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// Per new position, the old row it keeps; `None` is a new row.
    pub reuse: Vec<Option<usize>>,
    /// Old rows no new position keeps, ascending.
    pub dispose: Vec<usize>,
    /// Per new position, whether a kept row must leave and re-enter the host.
    pub moved: Vec<bool>,
}

/// Indices into `seq` of one longest strictly increasing subsequence.
pub(super) fn longest_increasing(seq: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; seq.len()];
    for (i, &v) in seq.iter().enumerate() {
        let at = tails.partition_point(|&t| seq[t] < v);
        if at > 0 {
            prev[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut at = tails.last().copied();
    while let Some(i) = at {
        out.push(i);
        at = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    out.reverse();
    out
}

/// Match `new` keys against `old` rows. The positional prefix of equal keys
/// is kept without hashing; the rest goes through a key map. A key seen again
/// in the remainder is a new row.
pub(super) fn plan(old: &[Key], new: &[Key]) -> Plan {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let mut reuse: Vec<Option<usize>> = (0..prefix).map(Some).collect();
    let mut by_key: HashMap<&Key, usize> = HashMap::new();
    for (i, key) in old.iter().enumerate().skip(prefix) {
        by_key.entry(key).or_insert(i);
    }
    reuse.extend(new[prefix..].iter().map(|key| by_key.remove(key)));

    let mut kept = vec![false; old.len()];
    for old_index in reuse.iter().flatten() {
        kept[*old_index] = true;
    }
    let dispose = (0..old.len()).filter(|i| !kept[*i]).collect();

    let tail: Vec<(usize, usize)> = reuse
        .iter()
        .enumerate()
        .skip(prefix)
        .filter_map(|(pos, old_index)| old_index.map(|o| (pos, o)))
        .collect();
    let seq: Vec<usize> = tail.iter().map(|(_, o)| *o).collect();
    let mut moved = vec![false; new.len()];
    for (pos, _) in &tail {
        moved[*pos] = true;
    }
    for i in longest_increasing(&seq) {
        moved[tail[i].0] = false;
    }
    Plan {
        reuse,
        dispose,
        moved,
    }
}

struct Row {
    key: Key,
    owner: owner::OwnerId,
    widget: i64,
    item: i64,
    index: i64,
}

/// One keyed `forEach` host.
pub(super) struct Host {
    key_closure: f64,
    render_closure: f64,
    parent: Option<owner::OwnerId>,
    rows: Vec<Row>,
    /// The items being reconciled; rooted so a GC during a user closure keeps
    /// them and rewrites their slots.
    items: Vec<f64>,
    /// A reconcile is running; a re-entrant one records itself in `dirty`.
    busy: bool,
    dirty: bool,
    /// The items a re-entrant reconcile asked for; rooted.
    retry: f64,
    /// The running pass's keys, rooted so an object key follows a moving GC.
    new_keys: Vec<Key>,
}

pub(super) fn scan(host: &mut Host, visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    visitor.visit_nanbox_f64_slot(&mut host.key_closure);
    visitor.visit_nanbox_f64_slot(&mut host.render_closure);
    visitor.visit_nanbox_f64_slot(&mut host.retry);
    for item in &mut host.items {
        visitor.visit_nanbox_f64_slot(item);
    }
    let keys = host.rows.iter_mut().map(|r| &mut r.key);
    for key in keys.chain(host.new_keys.iter_mut()) {
        if let Key::Other(bits) = key {
            let mut slot = f64::from_bits(*bits);
            visitor.visit_nanbox_f64_slot(&mut slot);
            *bits = slot.to_bits();
        }
    }
}

/// The items of a list. An element read can run the program: not to be called
/// with the core borrowed, and each item is rooted before the next is read.
fn read_items(scope: &perry_ffi::TransientRootScope, value: f64) -> Vec<f64> {
    if unsafe { js_array_is_array(value) }.to_bits() != TAG_TRUE {
        return Vec::new();
    }
    let array = JsValue::from_bits(value.to_bits()).as_pointer::<ArrayHeader>();
    let len = unsafe { perry_ffi::js_array_length(array) };
    (0..len)
        .map(|i| {
            let item = f64::from_bits(unsafe { perry_ffi::js_array_get(array, i) }.bits());
            scope.root_nanbox(item).get()
        })
        .collect()
}

fn handle_value(id: i64) -> f64 {
    f64::from_bits(JsValue::from_handle(id as u64).bits())
}

fn clear_state(handle: i64) {
    with_core(|core| {
        if let Some(slot) = super::handle::index(handle).and_then(|i| core.states.get_mut(i)) {
            *slot = f64::from_bits(UNDEFINED_BITS);
        }
    });
}

fn dispose_row(container: i64, row: &Row, remove_view: bool) {
    if remove_view {
        (ops().remove_child)(container, row.widget);
    }
    owner::dispose(row.owner);
}

fn item_at(container: i64, pos: usize) -> Option<f64> {
    with_core(|core| core.keyed.get(&container)?.items.get(pos).copied())
}

/// Register a host and report whether it was new. Rows are children of the
/// owner current at first paint.
pub(super) fn ensure_host(container: i64, key_closure: f64, render_closure: f64) -> bool {
    with_core(|core| {
        if let Some(host) = core.keyed.get_mut(&container) {
            host.key_closure = key_closure;
            host.render_closure = render_closure;
            return false;
        }
        core.keyed.insert(
            container,
            Host {
                key_closure,
                render_closure,
                parent: owner::current(),
                rows: Vec::new(),
                items: Vec::new(),
                busy: false,
                dirty: false,
                retry: f64::from_bits(UNDEFINED_BITS),
                new_keys: Vec::new(),
            },
        );
        true
    })
}

/// Drop a discarded host, disposing its rows newest first.
pub(super) fn forget(container: i64) {
    let Some(host) = with_core(|core| core.keyed.remove(&container)) else {
        return;
    };
    for row in host.rows.iter().rev() {
        dispose_row(container, row, false);
    }
}

/// Reconcile the host's rows with `value`, the items array.
pub(super) fn reconcile(container: i64, value: f64) {
    let mut value = value;
    loop {
        let scope = perry_ffi::TransientRootScope::enter();
        let items = read_items(&scope, value);
        let entered = with_core(|core| {
            let host = core.keyed.get_mut(&container)?;
            if host.busy {
                host.dirty = true;
                host.retry = value;
                return None;
            }
            host.busy = true;
            host.items = items;
            Some((host.key_closure, host.render_closure))
        });
        drop(scope);
        let Some((key_closure, render_closure)) = entered else {
            return;
        };
        let mut work = Work {
            container,
            key_closure,
            render_closure,
            old_rows: Vec::new(),
            new_rows: Vec::new(),
            creating: None,
        };
        unsafe extern "C-unwind" fn body(raw: *mut c_void) {
            pass(unsafe { &mut *raw.cast::<Work>() });
        }
        let threw = unsafe { js_trap_call(body, (&raw mut work).cast()) } != 0;
        if threw {
            abandon(work);
        }
        let again = with_core(|core| {
            let host = core.keyed.get_mut(&container)?;
            host.busy = false;
            let again = std::mem::take(&mut host.dirty);
            // Drop the pass's roots so an idle list keeps no array alive.
            host.new_keys.clear();
            host.items.clear();
            let retry = std::mem::replace(&mut host.retry, f64::from_bits(UNDEFINED_BITS));
            if threw {
                return None;
            }
            again.then_some(retry)
        });
        if threw {
            let error = unsafe { js_get_exception() };
            unsafe { js_clear_exception() };
            unsafe { js_throw_program_value(error) };
        }
        match again {
            Some(next) => value = next,
            None => return,
        }
    }
}

/// The rows a pass holds outside the host. A throw out of a user closure
/// lands in `reconcile` with them here, so they can be disposed.
struct Work {
    container: i64,
    key_closure: f64,
    render_closure: f64,
    old_rows: Vec<Option<Row>>,
    new_rows: Vec<Row>,
    creating: Option<owner::OwnerId>,
}

/// A user closure threw mid-pass: every row the pass held is dropped, so the
/// next reconcile renders the items afresh. Rows still in the host are kept.
fn abandon(work: Work) {
    if let Some(owner) = work.creating {
        owner::dispose(owner);
    }
    let held: Vec<Row> = work
        .old_rows
        .into_iter()
        .flatten()
        .chain(work.new_rows)
        .collect();
    for row in held.iter().rev() {
        dispose_row(work.container, row, true);
    }
}

fn pass(work: &mut Work) {
    let container = work.container;
    let ops = ops();
    let key_ptr = (ops.closure_ptr)(work.key_closure);
    let render_ptr = (ops.closure_ptr)(work.render_closure);
    if key_ptr.is_null() || render_ptr.is_null() {
        return;
    }
    let count = with_core(|core| core.keyed.get(&container).map_or(0, |h| h.items.len()));
    for pos in 0..count {
        let Some(item) = item_at(container, pos) else {
            return;
        };
        let key =
            unsafe { js_closure_call2(key_ptr, perry_ffi::JsThis::UNDEFINED, item, pos as f64) };
        let key = Key::of(key);
        with_core(|core| {
            if let Some(host) = core.keyed.get_mut(&container) {
                host.new_keys.push(key);
            }
        });
    }
    let (plan, old_rows) = with_core(|core| {
        let host = core.keyed.get_mut(&container)?;
        // Fewer keys than items: the host went away during a key call.
        if host.new_keys.len() != count {
            return None;
        }
        let old_keys: Vec<Key> = host.rows.iter().map(|r| r.key.clone()).collect();
        Some((
            plan(&old_keys, &host.new_keys),
            std::mem::take(&mut host.rows),
        ))
    })
    .unwrap_or_else(|| (plan(&[], &[]), Vec::new()));
    if plan.reuse.len() != count {
        return;
    }
    work.old_rows = old_rows.into_iter().map(Some).collect();

    for &old in plan.dispose.iter().rev() {
        if let Some(row) = work.old_rows[old].take() {
            dispose_row(container, &row, true);
        }
    }
    // The host's child order as the backend holds it, so every insert lands
    // right after the previous row whatever rows still wait to move.
    let mut order: Vec<i64> = work.old_rows.iter().flatten().map(|r| r.widget).collect();
    let place = |order: &mut Vec<i64>, widget: i64, rows: &[Row]| {
        order.retain(|w| *w != widget);
        let at = rows.last().map_or(0, |prev| {
            order
                .iter()
                .rposition(|w| *w == prev.widget)
                .map_or(0, |i| i + 1)
        });
        order.insert(at, widget);
        (ops.insert_child)(container, widget, at);
    };

    let mut aborted = false;
    for pos in 0..count {
        let (Some(item), Some(key)) = (item_at(container, pos), new_key_at(container, pos)) else {
            aborted = true;
            break;
        };
        match plan.reuse[pos] {
            Some(old) => {
                let Some(mut row) = work.old_rows[old].take() else {
                    continue;
                };
                row.key = key;
                // Held in `new_rows` before any `set`: an onChange may throw.
                work.new_rows.push(row);
                let row = &work.new_rows[work.new_rows.len() - 1];
                let (item_state, index_state, widget) = (row.item, row.index, row.widget);
                let states = states();
                if unsafe { js_jsvalue_same_value_zero((states.get)(item_state), item) } == 0 {
                    (states.set)(item_state, item);
                }
                if (states.get)(index_state) != pos as f64 {
                    (states.set)(index_state, pos as f64);
                }
                if plan.moved[pos] {
                    let placed = work.new_rows.len() - 1;
                    place(&mut order, widget, &work.new_rows[..placed]);
                }
            }
            None => {
                let Some(parent) = with_core(|core| core.keyed.get(&container).map(|h| h.parent))
                else {
                    aborted = true;
                    break;
                };
                let owner = owner::create(parent);
                work.creating = Some(owner);
                let states = states();
                let (item_state, index_state, result) = owner::with_owner(owner, || {
                    let item_state = (states.create)(item);
                    let index_state = (states.create)(pos as f64);
                    owner::on_cleanup(move || {
                        (states.release)(item_state);
                        (states.release)(index_state);
                        (states.dispose)(owner.bits());
                    });
                    let result = unsafe {
                        js_closure_call2(
                            render_ptr,
                            perry_ffi::JsThis::UNDEFINED,
                            handle_value(item_state),
                            handle_value(index_state),
                        )
                    };
                    (item_state, index_state, result)
                });
                let widget = (ops.child_handle)(result);
                work.creating = None;
                if widget == 0 {
                    owner::dispose(owner);
                    continue;
                }
                place(&mut order, widget, &work.new_rows);
                work.new_rows.push(Row {
                    key,
                    owner,
                    widget,
                    item: item_state,
                    index: index_state,
                });
            }
        }
    }
    let stored = with_core(|core| match core.keyed.get_mut(&container) {
        Some(host) if !aborted => {
            host.rows = std::mem::take(&mut work.new_rows);
            true
        }
        _ => false,
    });
    if !stored {
        let leftover: Vec<Row> = std::mem::take(&mut work.old_rows)
            .into_iter()
            .flatten()
            .chain(std::mem::take(&mut work.new_rows))
            .collect();
        for row in leftover.iter().rev() {
            dispose_row(container, row, false);
        }
    }
}

fn new_key_at(container: i64, pos: usize) -> Option<Key> {
    with_core(|core| core.keyed.get(&container)?.new_keys.get(pos).cloned())
}

/// Render the initial rows and register for later `state_set`s.
pub fn for_each_keyed_init(
    container: i64,
    state_handle: i64,
    key_closure: f64,
    render_closure: f64,
) {
    let items = super::state_get(state_handle);
    if ensure_host(container, key_closure, render_closure) {
        owner::on_cleanup(move || super::update::forget_container(container, false));
    }
    reconcile(container, items);
    super::add_binding(
        |core| &mut core.for_each,
        state_handle,
        super::ForEachBinding {
            container_handle: container,
            render_closure,
            keyed: true,
        },
    );
}

/// Whether `container` is a live keyed host.
pub fn has_host(container: i64) -> bool {
    with_core(|core| core.keyed.contains_key(&container))
}

/// Ends the keyed host in `container` and its rows, as its creating row's disposal does.
pub fn forget_host(container: i64) {
    super::update::forget_container(container, true);
}

/// Handler for the runtime's keyed `forEach` path: reconcile the host's rows
/// with `items`, creating the host on first paint.
pub fn foreach_keyed_handler(container: i64, key_closure: f64, render_closure: f64, items: f64) {
    if ensure_host(container, key_closure, render_closure) {
        owner::on_cleanup(move || super::update::forget_container(container, true));
    }
    reconcile(container, items);
}

#[cfg(test)]
mod plan_tests;
