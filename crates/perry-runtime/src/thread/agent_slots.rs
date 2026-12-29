//! What a perry/thread worker finds in the variables compiled code keeps per
//! agent.
//!
//! Such a slot is a thread-local of the program: the environment of a class
//! that captures variables of a function, a module's namespace object and, in
//! a program that also starts Workers, every file-level variable. Module code
//! fills it, and a perry/thread worker runs none. So the spawning thread reads
//! its slots when it launches ([`snapshot`]) and the worker writes the copies
//! into its own ([`AgentSlots::adopt`]).
//!
//! A word the worker may not have is adopted as [`TAG_OTHER_AGENT`]; the
//! compiled read of the slot refuses it by name
//! (`perry-codegen/src/codegen/thread_guard.rs`). That is every object of a
//! file-level variable. A captured object is a variable of a function and is
//! copied, but only for a class the worker can reach: one met in the function
//! and the elements sent to it, or one of the module that launches, whose code
//! can name it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{
    SerializedValue, deserialize_nanbox_on_current_thread, first_unsupported_transfer_type,
    serialize_nanbox_for_thread,
};
use crate::codegen_abi::TAG_OTHER_AGENT;

const REFUSED: SerializedValue = SerializedValue::Inline(TAG_OTHER_AGENT);
/// `index` of the slot that says whether a class was evaluated again.
const STATE: i32 = -1;
/// `index` of an entry without a slot: a class of the module that captures.
const CLASS: i32 = -2;

/// The program's function that calls [`js_thread_agent_slot`] for each slot,
/// always in the same order. 0 in a program without such slots.
static SLOTS: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Reading {
    copies: Vec<SerializedValue>,
    reached: BTreeSet<u32>,
    /// Classes evaluated more than once: their slots hold the captures of the
    /// first evaluation only, and a copied instance does not name its own.
    several: BTreeSet<u32>,
}

enum Walk {
    /// The classes of the launching module.
    Naming(Vec<u32>),
    Reading(Reading),
    Adopting(std::sync::Arc<AgentSlots>, usize),
}

crate::perry_thread_local! {
    static WALK: std::cell::RefCell<Option<Walk>> = const { std::cell::RefCell::new(None) };
    /// The launching module's part of [`SLOTS`].
    static MODULE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static IS_THREAD_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The copies one launch hands to its workers.
#[derive(Default)]
pub(super) struct AgentSlots {
    copies: Vec<SerializedValue>,
    reached: BTreeSet<u32>,
    declared: BTreeMap<u32, Vec<SerializedValue>>,
}

/// Is this thread a worker of spawn, parallelMap or parallelFilter?
pub(super) fn is_thread_worker() -> bool {
    IS_THREAD_WORKER.with(std::cell::Cell::get)
}

/// Compiled code, before a launch: the slot functions of the program and of
/// the launching module.
#[unsafe(no_mangle)]
pub extern "C" fn js_thread_agent_slots(program: i64, module: i64) {
    SLOTS.store(program as usize, Ordering::Release);
    MODULE.with(|code| code.set(module as usize));
}

fn walk_slots(code: usize) {
    if code != 0 {
        // SAFETY: the only stored value is the address of a compiled function
        // without parameters.
        let walk: unsafe extern "C" fn() = unsafe { std::mem::transmute(code) };
        unsafe { walk() };
    }
}

/// Collect the classes met by the serializer from here to [`snapshot`].
pub(super) fn begin() {
    if SLOTS.load(Ordering::Acquire) == 0 {
        return;
    }
    WALK.with(|walk| *walk.borrow_mut() = Some(Walk::Naming(Vec::new())));
    walk_slots(MODULE.with(std::cell::Cell::get));
    let named = WALK.with(|walk| walk.replace(Some(Walk::Reading(Reading::default()))));
    if let Some(Walk::Naming(classes)) = named {
        classes.into_iter().for_each(reach_class);
    }
}

/// The serializer copies class `class_id` or an instance of it.
pub(super) fn reach_class(class_id: u32) {
    WALK.with(|walk| {
        if let Some(Walk::Reading(reading)) = &mut *walk.borrow_mut() {
            let mut next = Some(class_id);
            while let Some(id) = next.filter(|id| *id != 0) {
                if !reading.reached.insert(id) {
                    break;
                }
                next = crate::object::get_parent_class_id(id);
            }
        }
    });
}

/// The copies for a launch started with [`begin`].
pub(super) unsafe fn snapshot() -> std::sync::Arc<AgentSlots> {
    let mut slots = AgentSlots::default();
    // A captured value can hold an instance of another class: read again until
    // no class is new.
    loop {
        let Some(before) = with_reading(|reading| {
            reading.copies.clear();
            reading.reached.len()
        }) else {
            return std::sync::Arc::default();
        };
        walk_slots(SLOTS.load(Ordering::Acquire));
        let reached = with_reading(|reading| reading.reached.clone()).unwrap_or_default();
        slots.declared.clear();
        for id in &reached {
            let several = with_reading(|r| r.several.contains(id)).unwrap_or(false);
            if let Some(values) = crate::object::class_capture_words(*id) {
                let values = values.into_iter();
                let copies = values.map(|bits| if several { REFUSED } else { copy(bits, true) });
                slots.declared.insert(*id, copies.collect());
            }
        }
        if with_reading(|reading| reading.reached.len()) == Some(before) {
            break;
        }
    }
    let walk = WALK.with(|walk| walk.borrow_mut().take());
    if let Some(Walk::Reading(reading)) = walk {
        slots.copies = reading.copies;
        slots.reached = reading.reached;
    }
    std::sync::Arc::new(slots)
}

fn with_reading<R>(f: impl FnOnce(&mut Reading) -> R) -> Option<R> {
    WALK.with(|walk| match &mut *walk.borrow_mut() {
        Some(Walk::Reading(reading)) => Some(f(reading)),
        _ => None,
    })
}

/// `bits` as the worker may have it. `objects`: a variable of a function, which
/// is copied whatever it holds.
pub(super) unsafe fn copy(bits: u64, objects: bool) -> SerializedValue {
    let value = crate::value::JSValue::from_bits(bits);
    let address = crate::value::addr_class::object_ref_addr(f64::from_bits(bits));
    let sendable = objects
        || value.is_any_string()
        || value.is_bigint()
        || address != 0 && crate::shared_sab::is_shared_sab(address);
    if !sendable {
        return if crate::value::is_reference_bits(bits) {
            REFUSED
        } else {
            SerializedValue::Inline(bits)
        };
    }
    let copy = serialize_nanbox_for_thread(bits);
    match first_unsupported_transfer_type(&copy) {
        Some(_) => REFUSED,
        None => copy,
    }
}

/// Compiled code: one slot of the program. `class_id` is 0 for a slot of a
/// module, else the class whose captured variable `index` it holds; the
/// [`STATE`] slot of a class comes before its others.
///
/// # Safety
/// `slot` is the calling thread's instance of a compiled slot, null for
/// [`CLASS`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_thread_agent_slot(slot: *mut u64, class_id: u32, index: i32) {
    if index == CLASS {
        WALK.with(|walk| {
            if let Some(Walk::Naming(classes)) = &mut *walk.borrow_mut() {
                classes.push(class_id);
            }
        });
        return;
    }
    let adopted = WALK.with(|walk| match &mut *walk.borrow_mut() {
        Some(Walk::Adopting(slots, next)) => {
            *next += 1;
            Some((slots.clone(), *next - 1))
        }
        _ => None,
    });
    if let Some((slots, position)) = adopted {
        if index == STATE {
            crate::object::class_env::js_class_env_register_state(class_id, slot.cast());
            if slots.reached.contains(&class_id) {
                crate::object::class_env::own_by_another_agent(class_id);
            }
            return;
        }
        if class_id != 0 {
            crate::object::class_env::js_class_env_register_slot(
                class_id,
                index as u32,
                slot.cast(),
            );
        }
        // GC_STORE_AUDIT(ROOT): the slot is registered as a root right here.
        *slot = deserialize_nanbox_on_current_thread(&slots.copies[position]);
        crate::gc::js_gc_register_global_root(slot as i64);
        return;
    }
    let Some(refused) = with_reading(|reading| {
        if index == STATE && f64::from_bits(*slot) != 0.0 {
            reading.several.insert(class_id);
        }
        reading.several.contains(&class_id)
    }) else {
        return;
    };
    let copied = if refused {
        REFUSED
    } else {
        let reached = with_reading(|reading| reading.reached.contains(&class_id));
        copy(*slot, class_id != 0 && reached == Some(true))
    };
    with_reading(|reading| reading.copies.push(copied));
}

impl AgentSlots {
    /// Fill the slots of this worker, before it runs any code of the program.
    pub(super) unsafe fn adopt(self: &std::sync::Arc<Self>) {
        IS_THREAD_WORKER.with(|worker| worker.set(true));
        if self.copies.is_empty() {
            return;
        }
        WALK.with(|walk| *walk.borrow_mut() = Some(Walk::Adopting(self.clone(), 0)));
        walk_slots(SLOTS.load(Ordering::Acquire));
        let walk = WALK.with(|walk| walk.borrow_mut().take());
        assert!(
            matches!(walk, Some(Walk::Adopting(_, visited)) if visited == self.copies.len()),
            "a worker walks the slots its launch copied"
        );
        for (class_id, values) in &self.declared {
            for (index, value) in values.iter().enumerate() {
                let bits = deserialize_nanbox_on_current_thread(value);
                crate::object::set_class_capture_value(*class_id, index, bits);
            }
        }
    }
}
