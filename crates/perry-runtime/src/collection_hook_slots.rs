//! Map and Set operations the generic value paths reach through slots, so that
//! a program that can create neither links neither.
//!
//! Two groups, by what makes each reachable:
//!
//! - **Operations on a value** (array reads, `forEach`, iterator steps) need a
//!   Map or a Set to exist. A collection is born with its store, and the two
//!   `alloc_store` functions fill these slots.
//! - **The constructors and their prototypes** need the program to name one. The
//!   `collection_dispatch` install fills these.
use crate::array::ArrayHeader;
use crate::closure::ClosureHeader;
use crate::feature_hooks::Hook;
use crate::iter_result::IterResultTarget;
use crate::map::MapHeader;
use crate::object::{BuiltinConstructorIdentity, ObjectHeader};
use crate::set::SetHeader;

type IteratorStep = unsafe fn(*mut ObjectHeader, &str, IterResultTarget, bool) -> f64;

static MAP_ENTRIES: Hook<extern "C" fn(*const MapHeader) -> *mut ArrayHeader> = Hook::empty();
static MAP_ENTRY_KEY_AT: Hook<extern "C" fn(*const MapHeader, u32) -> f64> = Hook::empty();
static MAP_FOREACH: Hook<extern "C" fn(*const MapHeader, f64, f64)> = Hook::empty();
static SET_TO_ARRAY: Hook<extern "C" fn(*const SetHeader) -> *mut ArrayHeader> = Hook::empty();
static SET_VALUE_AT: Hook<extern "C" fn(*const SetHeader, u32) -> f64> = Hook::empty();
static SET_FOREACH: Hook<extern "C" fn(*const SetHeader, f64, f64)> = Hook::empty();
static MAP_ITERATOR_STEP: Hook<IteratorStep> = Hook::empty();
static SET_ITERATOR_STEP: Hook<IteratorStep> = Hook::empty();

pub(crate) fn js_map_entries(map: *const MapHeader) -> *mut ArrayHeader {
    MAP_ENTRIES.installed()(map)
}
pub(crate) fn js_map_entry_key_at(map: *const MapHeader, index: u32) -> f64 {
    MAP_ENTRY_KEY_AT.installed()(map, index)
}
pub(crate) fn js_map_foreach(map: *const MapHeader, callback: f64, this_arg: f64) {
    MAP_FOREACH.installed()(map, callback, this_arg)
}
pub(crate) fn js_set_to_array(set: *const SetHeader) -> *mut ArrayHeader {
    SET_TO_ARRAY.installed()(set)
}
pub(crate) fn js_set_value_at(set: *const SetHeader, index: u32) -> f64 {
    SET_VALUE_AT.installed()(set, index)
}
pub(crate) fn js_set_foreach(set: *const SetHeader, callback: f64, this_arg: f64) {
    SET_FOREACH.installed()(set, callback, this_arg)
}
pub(crate) fn map_iterator_step() -> IteratorStep {
    MAP_ITERATOR_STEP.installed()
}
pub(crate) fn set_iterator_step() -> IteratorStep {
    SET_ITERATOR_STEP.installed()
}

/// Called before the birth of every Map store.
#[inline(always)]
pub(crate) fn map_is_born() {
    if MAP_ENTRIES.peek().is_none() {
        install_map_values();
    }
}

/// Called before the birth of every Set store.
#[inline(always)]
pub(crate) fn set_is_born() {
    if SET_TO_ARRAY.peek().is_none() {
        install_set_values();
    }
}

#[cold]
#[inline(never)]
fn install_map_values() {
    MAP_ENTRY_KEY_AT.set(crate::map::js_map_entry_key_at);
    MAP_FOREACH.set(crate::map::js_map_foreach);
    MAP_ITERATOR_STEP.set(crate::collection_iter_object::dispatch_map_iterator_method_emit);
    // Last: `map_is_born` reads it as "all filled".
    MAP_ENTRIES.set(crate::map::js_map_entries);
}

#[cold]
#[inline(never)]
fn install_set_values() {
    SET_VALUE_AT.set(crate::set::js_set_value_at);
    SET_FOREACH.set(crate::set::js_set_foreach);
    SET_ITERATOR_STEP.set(crate::collection_iter_object::dispatch_set_iterator_method_emit);
    // Last: `set_is_born` reads it as "all filled".
    SET_TO_ARRAY.set(crate::set::js_set_to_array);
}

type Construct = unsafe fn(BuiltinConstructorIdentity, f64, &[f64], f64) -> f64;
static CONSTRUCT: Hook<Construct> = Hook::empty();
static PROTOTYPE_METHODS: Hook<fn(&str, *mut ObjectHeader) -> bool> = Hook::empty();
static CONSTRUCT_WEAK: Hook<fn(BuiltinConstructorIdentity, &[f64]) -> f64> = Hook::empty();
static WEAK_PROTOTYPE_METHODS: Hook<fn(&str, *mut ObjectHeader) -> bool> = Hook::empty();
static MAP_STATICS: Hook<fn(*mut ClosureHeader)> = Hook::empty();

/// `[[Construct]]` of Map, Set, WeakMap and WeakSet.
pub(crate) fn construct() -> Construct {
    CONSTRUCT.installed()
}

/// Installs the prototype methods of a collection and answers whether `name`
/// is one. A program that names none has no reader for the methods.
pub(crate) fn install_prototype_methods(name: &str, prototype: *mut ObjectHeader) -> bool {
    match PROTOTYPE_METHODS.get() {
        Some(install) => install(name, prototype),
        None => matches!(name, "Map" | "Set" | "WeakMap" | "WeakSet"),
    }
}

/// `[[Construct]]` of WeakRef and FinalizationRegistry.
pub(crate) fn construct_weak(name: BuiltinConstructorIdentity, args: &[f64]) -> f64 {
    CONSTRUCT_WEAK.installed()(name, args)
}

/// [`install_prototype_methods`] for WeakRef and FinalizationRegistry.
pub(crate) fn install_weak_prototype_methods(name: &str, prototype: *mut ObjectHeader) -> bool {
    match WEAK_PROTOTYPE_METHODS.get() {
        Some(install) => install(name, prototype),
        None => matches!(name, "WeakRef" | "FinalizationRegistry"),
    }
}

pub(crate) fn install_map_statics(constructor: *mut ClosureHeader) {
    if let Some(install) = MAP_STATICS.get() {
        install(constructor);
    }
}

/// The `collection_dispatch` install.
pub(crate) fn install_constructors(
    construct: Construct,
    prototype_methods: fn(&str, *mut ObjectHeader) -> bool,
    map_statics: fn(*mut ClosureHeader),
) {
    install_map_values();
    install_set_values();
    CONSTRUCT.set(construct);
    PROTOTYPE_METHODS.set(prototype_methods);
    MAP_STATICS.set(map_statics);
    CONSTRUCT_WEAK.set(crate::object::construct_weak);
    WEAK_PROTOTYPE_METHODS.set(crate::object::install_weakref_proto_methods);
}
