//! The marker takes the references of a cell from its slots (`pheap::cmark::slots`, R-SLOTS).
//!
//! First half: a word of a cell that is no slot names an old object nothing else names. The
//! object is gone after the cycle. Each has a sabotage word that gives the marker that word
//! back, and then the object stays; in the check mode the same word is a stray mark.
//! Second half: a slot that leaves the bounds of its cell while the marker is before it, in
//! it or behind it keeps the value it held.
use super::super::*;
use super::support::*;
use crate::object::overflow;
use crate::pheap::cmark;

const KEEP: u32 = 0;
const STASH: u32 = 1;
const VALUES: usize = 24;
/// More words than the marker has to read in a fixture.
const CUTS: usize = 90;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

fn address(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize
}
fn old_object(fields: u32) -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(fields).0 } as usize)
}
fn kept(slot: u32) -> usize {
    address(js_shadow_slot_get(slot))
}
fn put(slot: u32, field: u32, word: u64) {
    let owner = kept(slot) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(owner, field, crate::JSValue::from_bits(word));
}
fn alive(bits: u64) -> bool {
    crate::pheap::is_cell_start(address(bits) - GC_HEADER_SIZE)
}
fn guards() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(STASH, UNDEFINED);
    (scan, triggers, guard)
}
fn start(check: u8, sab: u32, sab2: u32) {
    cmark::configure(true, check, sab);
    cmark::sabotage2_in_tests(sab2);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    cmark::births_pay_nothing_in_tests();
}
fn end() {
    cmark::run_to_end(0);
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
}

fn text_key(name: &str) -> *const crate::StringHeader {
    crate::string::intern_ascii_literal(name.as_bytes()) as *const _
}
/// An old object in `KEEP` whose old overflow table has two entries and room for more.
fn table_holder() -> *mut overflow::Table {
    let young = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(KEEP, ptr_bits(young as usize));
    for name in ["slots_a", "slots_b"] {
        let key = text_key(name);
        unsafe { overflow::insert(kept(KEEP) as *mut _, key, 1.5f64.to_bits(), 0) };
    }
    promote_young_space_for_tests();
    let table = unsafe { overflow::table(kept(KEEP) as *const _) };
    unsafe { assert!((*table).length >= 2 && (*table).length < (*table).capacity) };
    assert!(crate::pheap::is_old(
        (table as usize - GC_HEADER_SIZE) as *mut u8
    ));
    table
}

#[derive(Clone, Copy, Debug)]
enum Beside {
    /// The value, and the key, behind the length of an overflow table.
    Value,
    Key,
    /// The padding of the state of an async resource.
    Padding,
    /// A field behind the count of the shape, the last word of the cell's class.
    Tail,
}
/// `(what holds the word, the sabotage word that gives it to the marker)`.
const BESIDE: [(Beside, u32); 4] = [
    (Beside::Value, cmark::S2_OVERFLOWALL),
    (Beside::Key, cmark::S2_OVERFLOWALL),
    (Beside::Padding, cmark::S2_PADDINGWORDS),
    (Beside::Tail, cmark::S2_CLASSTAIL),
];
/// An address that is no slot of the cell `KEEP` holds, and an object to name there.
fn beside(place: Beside) -> (*mut u64, u64) {
    let slot = match place {
        Beside::Value | Beside::Key => unsafe {
            let table = table_holder();
            if matches!(place, Beside::Value) {
                overflow::value_at(table, (*table).length)
            } else {
                overflow::key_at(table, (*table).length)
            }
        },
        Beside::Padding => {
            crate::async_hooks::reset_for_tests();
            crate::async_hooks::test_set_hooks_active(true);
            let undefined = f64::from_bits(UNDEFINED);
            let state = crate::async_hooks::init_scheduled_resource("TickObject", undefined, None);
            js_shadow_slot_set(KEEP, old_object(1));
            put(KEEP, 0, ptr_bits(state.async_id as usize));
            crate::async_hooks::test_set_hooks_active(false);
            crate::async_hooks::resource_state::padding_word_in_tests(state.async_id)
        }
        Beside::Tail => {
            js_shadow_slot_set(KEEP, old_object(1));
            let header = kept(KEEP) - GC_HEADER_SIZE;
            let bytes = crate::pheap::cell_of(header).expect("a cell").bytes;
            (header + bytes - 8) as *mut u64
        }
    };
    // The low byte of a word with padding is a field: name an object whose address has it.
    let low = unsafe { *slot } & 0xff;
    let named = loop {
        let bits = old_object(1);
        if !matches!(place, Beside::Padding) || bits & 0xff == low {
            break bits;
        }
    };
    (slot, named)
}
/// Does the object only the word beside the slots names live after a cycle?
fn beside_keeps(place: Beside, check: u8, sab2: u32) -> (bool, u64) {
    let _guards = guards();
    let (slot, named) = beside(place);
    unsafe { *slot = named };
    start(check, 0, sab2);
    cmark::run_to_end(0);
    let stray = cmark::stray_in_tests();
    end();
    (alive(named), stray)
}

#[test]
fn a_word_that_is_no_slot_keeps_nothing() {
    for (place, _) in BESIDE {
        for check in [0, 2] {
            assert_eq!(
                beside_keeps(place, check, 0),
                (false, 0),
                "{place:?}, check {check}"
            );
        }
    }
}
#[test]
fn a_marker_given_such_a_word_keeps_a_dead_object() {
    for (place, sab2) in BESIDE {
        assert!(beside_keeps(place, 0, sab2).0, "{place:?}");
    }
}
#[test]
fn the_check_sees_a_mark_that_comes_from_no_slot() {
    for (place, sab2) in BESIDE {
        assert_ne!(beside_keeps(place, 2, sab2).1, 0, "{place:?}");
    }
}

/// An Error as the runtime makes it, with a cause, an errors array and an own property: the
/// field that holds each reference, and the cell it names. The names are the struct's, not
/// the descriptors' the marker and the exact trace share.
fn named_by_an_error() -> Vec<(&'static str, usize)> {
    let cause = old_object(1);
    let message = crate::string::js_string_from_bytes(b"what an old error says".as_ptr(), 22);
    let error = crate::error::js_error_new_with_message(message);
    js_shadow_slot_set(KEEP, ptr_bits(error as usize));
    let array = crate::array::js_array_push(
        crate::array::js_array_alloc(1),
        crate::JSValue::from_bits(cause),
    );
    let error = || kept(KEEP) as *mut crate::error::ErrorHeader;
    unsafe {
        (*error()).cause = f64::from_bits(cause);
        (*error()).errors = array;
    }
    crate::node_submodules::diagnostics::set_error_user_prop(error() as usize, "own", 1.5);
    promote_young_space_for_tests();
    let error = error();
    assert!(crate::pheap::is_old(
        (error as usize - GC_HEADER_SIZE) as *mut u8
    ));
    unsafe {
        vec![
            ("message", (*error).message as usize),
            ("name", (*error).name as usize),
            ("stack", (*error).stack as usize),
            ("cause", address((*error).cause.to_bits())),
            ("errors", (*error).errors as usize),
            ("meta", (*error).meta as usize),
            ("frames", (*error).frames as usize),
        ]
    }
}
#[test]
fn an_error_keeps_what_its_fields_name() {
    for check in [0, 1] {
        let _guards = guards();
        let named = named_by_an_error();
        let holder = old_object(1);
        let error = js_shadow_slot_get(KEEP);
        js_shadow_slot_set(KEEP, holder);
        put(KEEP, 0, error);
        let cells: Vec<_> = named
            .iter()
            .filter(|(_, cell)| *cell != 0 && alive(ptr_bits(*cell)))
            .collect();
        for field in ["message", "cause", "errors", "meta"] {
            assert!(cells.iter().any(|(name, _)| *name == field), "{field}");
        }
        start(check, 0, 0);
        end();
        for (field, cell) in cells {
            assert!(alive(ptr_bits(*cell)), "{field}, check {check}");
        }
    }
}

/// An entry added while marking, by the general insert or by the append of a plain store:
/// what the room held before is not logged.
fn raised(append: bool, sab2: u32) -> bool {
    let _guards = guards();
    let table = table_holder();
    let named = old_object(1);
    let key = text_key("slots_c");
    unsafe { *overflow::value_at(table, (*table).length) = named };
    start(0, 0, sab2);
    unsafe {
        let before = (*table).length;
        if append {
            let atom = crate::string::property_atom(key);
            let word = crate::JSValue::string_ptr(atom as *mut _).bits();
            overflow::append_plain(table, word, overflow::key_hash(word), 2.5f64.to_bits());
        } else {
            overflow::insert(kept(KEEP) as *mut _, key, 2.5f64.to_bits(), 0);
        }
        assert_eq!(overflow::table(kept(KEEP) as *const _), table, "no growth");
        assert_eq!((*table).length, before + 1);
    }
    end();
    alive(named)
}
#[test]
fn an_entry_added_while_marking_logs_nothing_stale() {
    for append in [false, true] {
        assert!(!raised(append, 0), "append {append}");
        assert!(
            raised(append, cmark::S2_RAISELOGS),
            "the sabotage word: a log before the length, append {append}"
        );
    }
}

/// How a slot leaves the bounds of its cell.
#[derive(Clone, Copy, Debug)]
enum Leave {
    /// `array.length = 0`, `pop` and `shift`.
    Cut,
    Pop,
    Shift,
    /// The array grows into another cell.
    Grow,
    /// The store of a Map (its keys and values) or a Set grows.
    Map,
    Set,
}
const LEAVE: [Leave; 6] = [
    Leave::Cut,
    Leave::Pop,
    Leave::Shift,
    Leave::Grow,
    Leave::Map,
    Leave::Set,
];
impl Leave {
    /// Is the cell the values moved to emptied as well? That logs them a second time and
    /// hides whether the growth did, so what the growth owes is asked without it.
    fn emptied(self) -> &'static [bool] {
        match self {
            Leave::Grow | Leave::Map | Leave::Set => &[false, true],
            _ => &[false],
        }
    }
}

/// After `cut` words of marking the program moves every value to an object born in the
/// cycle, which the marker never reads, and takes them out of the cell. How many live?
fn left(leave: Leave, emptied: bool, cut: usize, sab: u32, sab2: u32) -> usize {
    let _guards = guards();
    let values = [(); VALUES].map(|()| old_object(1));
    let float = f64::from_bits;
    // The holder of the cell; its field is stored after the cell is old.
    let cell = match leave {
        Leave::Map => {
            let mut map = crate::map::js_map_alloc(VALUES as u32 / 2);
            for pair in values.chunks(2) {
                map = crate::map::js_map_set(map, float(pair[0]), float(pair[1]));
            }
            map as usize
        }
        Leave::Set => {
            let mut set = crate::set::js_set_alloc(VALUES as u32);
            for value in values {
                set = crate::set::js_set_add(set, float(value));
            }
            set as usize
        }
        _ => {
            let mut array = crate::array::js_array_alloc(VALUES as u32);
            for value in values {
                array = crate::array::js_array_push(array, crate::JSValue::from_bits(value));
            }
            array as usize
        }
    };
    js_shadow_slot_set(KEEP, ptr_bits(cell));
    promote_young_space_for_tests();
    let cell = kept(KEEP);
    assert!(crate::pheap::is_old((cell - GC_HEADER_SIZE) as *mut u8));
    js_shadow_slot_set(KEEP, old_object(1));
    put(KEEP, 0, ptr_bits(cell));
    start(0, sab, sab2);
    cmark::step_words(cut);
    js_shadow_slot_set(STASH, old_object(VALUES as u32));
    for (field, value) in values.iter().enumerate() {
        put(STASH, field as u32, *value);
    }
    let array = cell as *mut crate::array::ArrayHeader;
    match leave {
        Leave::Cut => crate::array::js_array_set_length(array, 0.0),
        Leave::Pop => (0..VALUES).for_each(|_| {
            crate::array::js_array_pop_f64(array);
        }),
        Leave::Shift => (0..VALUES).for_each(|_| {
            crate::array::js_array_shift_f64(array);
        }),
        Leave::Grow => {
            let mut grown = array;
            for i in 0..4 * VALUES {
                grown = crate::array::js_array_push(grown, crate::JSValue::from_bits(i as u64));
            }
            assert_ne!(grown, array, "the array grew into another cell");
            if emptied {
                crate::array::js_array_set_length(grown, 0.0);
            }
        }
        Leave::Map => {
            let map = cell as *mut crate::map::MapHeader;
            let store = unsafe { (*map).entries };
            for i in 0..4 * VALUES {
                crate::map::js_map_set(map, i as f64, 0.5);
            }
            assert_ne!(unsafe { (*map).entries }, store, "the store grew");
            if emptied {
                crate::map::js_map_clear(map);
            }
        }
        Leave::Set => {
            let set = cell as *mut crate::set::SetHeader;
            let store = unsafe { (*set).elements };
            for i in 0..4 * VALUES {
                crate::set::js_set_add(set, i as f64);
            }
            assert_ne!(unsafe { (*set).elements }, store, "the store grew");
            if emptied {
                crate::set::js_set_clear(set);
            }
        }
    }
    end();
    values.iter().filter(|value| alive(**value)).count()
}
#[test]
fn a_slot_that_leaves_its_cell_while_marking_keeps_its_value() {
    for leave in LEAVE {
        for &emptied in leave.emptied() {
            for cut in 0..CUTS {
                assert_eq!(
                    left(leave, emptied, cut, 0, 0),
                    VALUES,
                    "{leave:?}, emptied {emptied}, cut {cut}"
                );
            }
        }
    }
}
#[test]
fn without_the_log_the_values_are_lost() {
    for leave in LEAVE {
        // The store an array had is read as well: see the next test.
        let sab2 = match leave {
            Leave::Grow => cmark::S2_GROWNWORDS,
            _ => 0,
        };
        for &emptied in leave.emptied() {
            assert_eq!(
                left(leave, emptied, 0, cmark::SAB_NOLOG, sab2),
                0,
                "{leave:?}, emptied {emptied}"
            );
        }
    }
}
/// The elements of an array that grows are kept twice: its growth logs them, and the marker
/// reads the store they were in. Either is enough; without both they are lost (above).
#[test]
fn an_array_that_grows_keeps_its_elements_by_the_log_or_by_its_old_store() {
    for (sab, sab2) in [(cmark::SAB_NOLOG, 0), (0, cmark::S2_GROWNWORDS)] {
        assert_eq!(
            left(Leave::Grow, false, 0, sab, sab2),
            VALUES,
            "sabotage words {sab}, {sab2}"
        );
    }
}
/// The store that retires silently: what was in it goes, for the copy is never read.
#[test]
fn a_store_that_grows_silently_loses_its_entries() {
    for leave in [Leave::Map, Leave::Set] {
        assert_eq!(
            left(leave, false, 0, 0, cmark::S2_GROWSILENT),
            0,
            "{leave:?}"
        );
    }
}

/// The finalizer of a resource there is nothing to drop of.
unsafe extern "C" fn drops_nothing(_: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {}
/// A native handle that is disposed of names its owner no more.
fn disposed(cut: usize, sab2: u32) -> bool {
    let _guards = guards();
    // With a finalizer: the disposal answers 1 only if it ran one.
    let drops = drops_nothing as *mut std::ffi::c_void;
    let name = std::ptr::null();
    let handle = crate::native_handle::js_native_handle_new_owned(8, 1, 1, 0, drops, name, 0);
    js_shadow_slot_set(KEEP, handle.to_bits());
    promote_young_space_for_tests();
    let handle = f64::from_bits(js_shadow_slot_get(KEEP));
    let owner = old_object(1);
    unsafe { *crate::native_handle::owner_slot_in_tests(handle) = owner };
    js_shadow_slot_set(KEEP, old_object(1));
    put(KEEP, 0, handle.to_bits());
    // The start scans the malloc cells of every parent on the remembered list itself, and
    // would mark the owner before the program disposes of the handle. A young collection
    // takes the parent off the list.
    let _ = gc_collect_minor();
    let holder = kept(KEEP) - GC_HEADER_SIZE;
    assert!(!crate::pheap::listed_parents().contains(&holder));
    start(0, 0, sab2);
    cmark::step_words(cut);
    js_shadow_slot_set(STASH, old_object(1));
    put(STASH, 0, owner);
    assert_eq!(crate::native_handle::js_native_handle_dispose(handle), 1);
    end();
    alive(owner)
}
#[test]
fn a_disposed_handle_keeps_what_it_named_through_the_cycle() {
    for cut in 0..20 {
        assert!(disposed(cut, 0), "cut {cut}");
    }
    assert!(!disposed(0, cmark::S2_DISPOSESILENT), "the sabotage word");
}
