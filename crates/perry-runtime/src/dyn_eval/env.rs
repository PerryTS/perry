//! Interpreter environments (#6559).
//!
//! A scope is a runtime object (null prototype, class_id 0). Its first two
//! fields are the parent scope and the object-environment bindings
//! ([`OBJECT_BINDINGS_KEY`]), under keys that can never collide with a JS
//! identifier; every further field is a variable. Environments therefore live
//! in the normal GC object graph — an interpreted closure keeps its whole
//! defining chain alive through one traced capture slot, and moving
//! collections relocate scopes like any other object (no Rust-side pointer can
//! go stale because every held value routes through the rooted stack in
//! `mod.rs`).

use std::cell::RefCell;
use std::collections::HashMap;

use perry_parser::run_time_text::LexicalName;

use crate::fast_hash::FastKeyHasher;

use super::{root_get, root_push, root_set, roots_truncate};

/// Parent-scope key. Contains a space, so no declared identifier can ever
/// shadow or collide with it (interpreted code only reaches environments via
/// identifier resolution, never via computed access). Short, as is
/// [`OBJECT_BINDINGS_KEY`]: the birth of a scope hashes it.
const PARENT_KEY: &str = " parent";
/// The field of [`PARENT_KEY`]: every scope is born with it first.
const PARENT_FIELD: u32 = 0;
/// Optional ObjectEnvironmentRecord bindings for this scope, or `null` when no
/// assignment changes its names ([`make_immutable`]), or a number: how many of
/// the names it was born with, the first ones, are `const`. The space keeps the
/// slot unreachable through interpreted identifiers, like `PARENT_KEY`.
const OBJECT_BINDINGS_KEY: &str = " object";
/// The field of [`OBJECT_BINDINGS_KEY`]: every scope is born with it second.
const OBJECT_BINDINGS_FIELD: u32 = 1;
/// The position of the first name of a scope.
const FIRST_NAME: u32 = 2;
/// Inline fields a scope is born with beyond its first names, for the names
/// its statements declare later.
const LATER_NAMES: u32 = 4;
/// Present on the object environment of a `with` statement: its bindings
/// honor `Symbol.unscopables`, a call they resolve gets the binding object as
/// `this`, and it is never a variable environment.
const WITH_MARKER_KEY: &str = "perry dyn with";

/// `new.target` of the running function. No name below can be an identifier
/// either; [`hidden`] reads them.
pub(crate) const NEW_TARGET: &str = "new.target";
/// `this` of a derived constructor: uninitialized until `super()` returns.
pub(crate) const DERIVED_THIS: &str = "perry dyn this";
/// The running derived constructor, whose prototype `super()` constructs.
pub(crate) const DERIVED_CONSTRUCTOR: &str = "perry dyn constructor";
/// The home object of a method, whose prototype `super.x` reads.
pub(crate) const HOME: &str = "perry dyn home";

thread_local! {
    /// identifier name → its cached `StringHeader`, so a scope-chain read / write does not
    /// allocate a fresh heap `StringHeader` for the key (`js_string_from_bytes` never
    /// SSO-inlines): a hot validator touches `value` / `ok` / a loop var thousands of times
    /// (a top #6693 execution cost). Env keys are the same small vocabulary reused forever, so
    /// we allocate each once in the LONGLIVED arena (stable pointer for the thread's life,
    /// never swept/moved — issue #179, the `PARSE_KEY_CACHE` precedent) and reuse
    /// the pointer. Rooted by `scan_env_key_cache_mut` (called from
    /// `scan_dyn_eval_roots_mut`).
    static ENV_KEY_CACHE: RefCell<HashMap<Box<str>, *const crate::string::StringHeader, FastKeyHasher>> =
        const { RefCell::new(HashMap::with_hasher(FastKeyHasher)) };
}

/// Upper bound on distinct interned env keys. Real bodies reuse a tiny
/// identifier vocabulary; this only guards against codegen-heavy / adversarial
/// `new Function` bodies with an unbounded set of distinct local names, each of
/// which would otherwise pin one never-freed longlived allocation for the
/// thread's life.
const ENV_KEY_CACHE_MAX: usize = 4096;

pub(super) fn key_string(name: &str) -> *const crate::string::StringHeader {
    if let Some(ptr) = ENV_KEY_CACHE.with(|c| c.borrow().get(name).copied()) {
        return ptr;
    }
    // Past the cap, use a fresh GC-managed key per access (correct, just uncached and
    // collectable, so the longlived arena can't grow without limit).
    if ENV_KEY_CACHE.with(|c| c.borrow().len()) >= ENV_KEY_CACHE_MAX {
        return crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
            as *const crate::string::StringHeader;
    }
    let ptr = crate::string::js_string_from_bytes_longlived(name.as_ptr(), name.len() as u32);
    ENV_KEY_CACHE.with(|c| {
        c.borrow_mut().insert(name.into(), ptr);
    });
    ptr
}

/// Mark the cached longlived key strings so a collection never treats them as
/// garbage (belt-and-suspenders — longlived blocks are never reset — and it
/// rewrites the slot on the rare evacuating pass, matching `PARSE_KEY_CACHE`).
pub(super) fn scan_env_key_cache_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    ENV_KEY_CACHE.with(|c| {
        for ptr in c.borrow_mut().values_mut() {
            visitor.visit_tagged_raw_const_ptr_slot(ptr, crate::value::STRING_TAG);
        }
    });
}

fn env_object_ptr(env: f64) -> *mut crate::object::ObjectHeader {
    crate::value::js_nanbox_get_pointer(env) as *mut crate::object::ObjectHeader
}

/// Allocate a scope that already holds the names of `entries`, whose first two
/// are the parent and the object bindings; no name occurs twice. The key list
/// is published once, not one key-add per name.
fn env_born(entries: &[(&str, f64)]) -> f64 {
    debug_assert!(entries[PARENT_FIELD as usize].0 == PARENT_KEY);
    debug_assert!(entries[OBJECT_BINDINGS_FIELD as usize].0 == OBJECT_BINDINGS_KEY);
    let birth = crate::gc::GcSuppressScope::new();
    // SAFETY: collection is suppressed, so the values stay valid until they
    // are stored, and the names are distinct.
    let obj = unsafe {
        crate::object::alloc::object_alloc_null_proto_with_key_attrs_room::<LATER_NAMES>(
            entries,
            &[],
        )
    };
    let env_idx = root_push(crate::value::js_nanbox_pointer(obj as i64));
    // Runs a collection the allocations above owed.
    drop(birth);
    let env = root_get(env_idx);
    roots_truncate(env_idx);
    env
}

/// Allocate a fresh scope with no parent (a Function instance's root scope).
pub(crate) fn env_new_root() -> f64 {
    env_new(super::bridge::undefined())
}

/// Allocate a fresh scope chained to `parent`.
pub(crate) fn env_new(parent: f64) -> f64 {
    env_new_object(Some(parent), super::bridge::undefined())
}

/// Allocate the scope of a call: chained to `parent`, with the names every
/// call of the function binds before its first statement runs, and the
/// uninitialized names of its body.
pub(crate) fn env_new_call<'a>(
    parent: f64,
    names: impl Iterator<Item = (&'a str, f64)>,
    lexical: impl Iterator<Item = LexicalName<'a>> + Clone,
) -> f64 {
    let entry = |name: LexicalName<'a>| (name.name, f64::from_bits(UNINITIALIZED));
    let mut entries = Vec::with_capacity(8);
    entries.push((PARENT_KEY, parent));
    entries.push((OBJECT_BINDINGS_KEY, super::bridge::undefined()));
    entries.extend(lexical.clone().filter(|name| name.constant).map(entry));
    let constants = entries.len() - FIRST_NAME as usize;
    if constants != 0 {
        entries[OBJECT_BINDINGS_FIELD as usize].1 = constants as f64;
    }
    entries.extend(names);
    entries.extend(lexical.filter(|name| !name.constant).map(entry));
    env_born(&entries)
}

/// Allocate the scope of a block, whose own `names` are uninitialized.
pub(crate) fn env_new_block(parent: f64, names: &[LexicalName<'_>]) -> f64 {
    env_new_call(parent, std::iter::empty(), names.iter().copied())
}

/// Allocate the scope of a call whose parameters run code: their `names` are
/// uninitialized.
pub(crate) fn env_new_parameters(parent: f64, names: &[String]) -> f64 {
    let lexical = names.iter().map(|name| LexicalName::from(name.as_str()));
    env_new_call(parent, std::iter::empty(), lexical)
}

/// Allocate the scope of the next iteration of a `let` loop: the same `names`
/// with the values they have now.
pub(crate) fn env_copy(env: f64, names: &[LexicalName<'_>]) -> f64 {
    let scope = Scope::of(env);
    env_new_call(
        scope.parent().unwrap_or_else(super::bridge::undefined),
        names.iter().map(|LexicalName { name, .. }| {
            let value = scope.slot(name).map(|slot| scope.read(slot));
            (*name, value.unwrap_or_else(super::bridge::undefined))
        }),
        std::iter::empty(),
    )
}

/// No assignment changes the names of this scope: a class or a function
/// expression named for itself.
pub(crate) fn make_immutable(env: f64) {
    Scope::of(env).write(OBJECT_BINDINGS_FIELD, super::bridge::null());
}

/// Read one of the hidden names. No object environment is asked for it.
pub(crate) fn hidden(env: f64, name: &str) -> Option<f64> {
    let mut cur = env;
    loop {
        if let Some(value) = own(cur, name) {
            return Some(value);
        }
        cur = env_parent(cur)?;
    }
}

/// The scope that binds the hidden `name`.
pub(crate) fn hidden_scope(env: f64, name: &str) -> Option<f64> {
    let mut cur = env;
    while own(cur, name).is_none() {
        cur = env_parent(cur)?;
    }
    Some(cur)
}

/// The value `name` has in exactly this scope.
pub(crate) fn own(env: f64, name: &str) -> Option<f64> {
    let scope = Scope::of(env);
    scope.slot(name).map(|slot| scope.read(slot))
}

/// Allocate an object-environment scope. Identifier reads and writes delegate
/// to `bindings` while lexical declarations continue to live on the wrapper.
/// This is the shared seam used by VM globals and compileFunction context
/// extensions; the bindings object remains live and is never copied/mutated
/// with interpreter bookkeeping.
pub(crate) fn env_new_object(parent: Option<f64>, bindings: f64) -> f64 {
    env_born(&[
        (PARENT_KEY, parent.unwrap_or_else(super::bridge::undefined)),
        (OBJECT_BINDINGS_KEY, bindings),
    ])
}

/// Allocate the object environment of `with (object)`; `object` has already
/// gone through ToObject.
pub(crate) fn env_new_with(parent: f64, object: f64) -> f64 {
    let env_idx = root_push(env_new_object(Some(parent), object));
    define(
        root_get(env_idx),
        WITH_MARKER_KEY,
        super::bridge::boolean(true),
    );
    let env = root_get(env_idx);
    roots_truncate(env_idx);
    env
}

fn is_with_env(env: f64) -> bool {
    env_has_own(env, WITH_MARKER_KEY)
}

/// HasBinding of the object environment `env` whose binding object is
/// `bindings`; a `with` environment also consults `@@unscopables`.
fn object_env_has_binding(env: f64, bindings: f64, name: &str) -> bool {
    if is_with_env(env) {
        crate::object::js_with_has_binding(bindings, key_string(name)) != 0
    } else {
        object_has_binding(bindings, name)
    }
}

fn env_object_bindings(env: f64) -> Option<f64> {
    Scope::of(env).object_bindings()
}

fn object_has_binding(bindings: f64, name: &str) -> bool {
    let key = crate::value::js_nanbox_string(key_string(name) as i64);
    crate::value::js_is_truthy(crate::object::js_object_has_property(bindings, key)) != 0
}

fn object_read_binding(bindings: f64, name: &str) -> f64 {
    let key = crate::value::js_nanbox_string(key_string(name) as i64);
    crate::proxy::js_reflect_get(bindings, key, bindings)
}

fn object_write_binding(bindings: f64, name: &str, value: f64, strict: bool) {
    let key = crate::value::js_nanbox_string(key_string(name) as i64);
    super::bridge::set_index(bindings, key, value, strict);
}

/// What the field of [`OBJECT_BINDINGS_KEY`] says of the names of a scope.
enum Names {
    /// The first ones, as many as this, are `const`.
    Own { constants: u32 },
    /// Of a class or a function expression: no assignment changes them.
    Immutable,
    /// This object binds names too.
    Object(f64),
}

/// One scope as its shape record describes it: names, parent and object
/// bindings read from one record. Nothing may allocate while it is held.
///
/// Scope objects are private null-prototype data objects. Their immutable
/// key list resolves a name to a slot, including overflow slots; no generic
/// property machinery, getters, or Function.prototype checks are needed.
struct Scope {
    obj: *mut crate::object::ObjectHeader,
    keys: crate::object::ObjectKeys,
    live: u32,
}

impl Scope {
    fn of(env: f64) -> Self {
        let obj = env_object_ptr(env);
        // SAFETY: `env` is a live scope object.
        let (keys, live) = unsafe { crate::object::object_keys_and_live_slot_count(obj) };
        Scope { obj, keys, live }
    }

    fn slot(&self, name: &str) -> Option<u32> {
        self.position(name)
            .map(|position| self.storage_slot(position))
    }

    /// The storage slot of a key position of this scope.
    fn storage_slot(&self, position: u32) -> u32 {
        // SAFETY: as in `position`.
        unsafe { self.keys.storage_slot(position) }
    }

    fn position(&self, name: &str) -> Option<u32> {
        if self.keys.count() == FIRST_NAME {
            return None;
        }
        // SAFETY: the key list was read from the live shape record in `of`,
        // and nothing allocated since.
        unsafe {
            crate::object::keys_find_slot_by_bytes_resolved(
                self.keys,
                self.keys.count(),
                name.as_bytes(),
            )
        }
    }

    fn is_constant(&self, position: u32) -> bool {
        if let Names::Own { constants } = self.names()
            && position - FIRST_NAME < constants
        {
            return true;
        }
        // SAFETY: as in `position`.
        let entry = unsafe { crate::object::key_attrs::keys_entry(self.keys.arr(), position) };
        entry & CONSTANT != 0
    }

    fn read(&self, slot: u32) -> f64 {
        // SAFETY: a live object and the inline bound of its record.
        let value = unsafe {
            crate::object::field_get_set::object_field_at_with_live(self.obj, slot, self.live)
        };
        f64::from_bits(value.bits())
    }

    fn parent(&self) -> Option<f64> {
        let value = self.read(PARENT_FIELD);
        (!super::bridge::is_undefined(value)).then_some(value)
    }

    fn names(&self) -> Names {
        let value = self.read(OBJECT_BINDINGS_FIELD);
        match value.to_bits() {
            crate::value::TAG_UNDEFINED => Names::Own { constants: 0 },
            crate::value::TAG_NULL => Names::Immutable,
            // Every boxed value is a NaN, so a number is the count.
            _ if !value.is_nan() => Names::Own {
                constants: value as u32,
            },
            _ => Names::Object(value),
        }
    }

    fn object_bindings(&self) -> Option<f64> {
        match self.names() {
            Names::Object(bindings) => Some(bindings),
            _ => None,
        }
    }

    fn write(&self, slot: u32, value: f64) {
        let value = crate::value::JSValue::from_bits(value.to_bits());
        if slot < self.live {
            crate::object::js_object_set_field(self.obj, slot, value);
        } else {
            crate::object::overflow_set(self.obj as usize, slot as usize, value.bits());
        }
    }
}

pub(crate) fn env_parent(env: f64) -> Option<f64> {
    Scope::of(env).parent()
}

fn env_has_own(env: f64, name: &str) -> bool {
    Scope::of(env).slot(name).is_some()
}

pub(crate) fn variable_environment(env: f64) -> f64 {
    let cur_idx = root_push(env);
    loop {
        if env_object_bindings(root_get(cur_idx)).is_some() && !is_with_env(root_get(cur_idx)) {
            let result = root_get(cur_idx);
            roots_truncate(cur_idx);
            return result;
        }
        match env_parent(root_get(cur_idx)) {
            Some(parent) => root_set(cur_idx, parent),
            None => {
                let result = root_get(cur_idx);
                roots_truncate(cur_idx);
                return result;
            }
        }
    }
}

pub(crate) fn ensure_var_binding(env: f64, name: &str) {
    let env_idx = root_push(env);
    if let Some(bindings) = env_object_bindings(root_get(env_idx)) {
        if !object_has_binding(bindings, name) {
            object_write_binding(
                env_object_bindings(root_get(env_idx)).unwrap(),
                name,
                super::bridge::undefined(),
                false,
            );
        }
    } else if !env_has_own(root_get(env_idx), name) {
        define(root_get(env_idx), name, super::bridge::undefined());
    }
    roots_truncate(env_idx);
}

fn env_write(env: f64, name: &str, value: f64) {
    let scope = Scope::of(env);
    if let Some(slot) = scope.slot(name) {
        scope.write(slot, value);
        return;
    }
    let env_idx = root_push(env);
    let value_idx = root_push(value);
    let key = key_string(name);
    crate::object::js_object_set_field_by_name(
        env_object_ptr(root_get(env_idx)),
        key,
        root_get(value_idx),
    );
    roots_truncate(env_idx);
}

/// Declare `name` in exactly this scope (let/const/var-hoist/param/function).
pub(crate) fn define(env: f64, name: &str, value: f64) {
    env_write(env, name, value);
}

/// The value of a binding in its temporal dead zone; reads and writes throw.
pub(super) const UNINITIALIZED: u64 = crate::value::TAG_HOLE;

/// The key attribute of a `const` of the scope that vm scripts share, which
/// gets its names script by script. Only [`assign`] asks for it: a declaration
/// writes the field.
const CONSTANT: u8 = crate::object::key_attrs::ENTRY_NON_WRITABLE;

/// Declare `name` in this scope before its initializer runs (a class name
/// while its heritage evaluates); [`define`] initializes it.
pub(crate) fn define_uninitialized(env: f64, name: &str) {
    env_write(env, name, f64::from_bits(UNINITIALIZED));
}

/// Declare `names` in the scope that vm scripts share.
pub(crate) fn declare_uninitialized(env_idx: usize, names: &[LexicalName<'_>]) {
    for &LexicalName { name, constant } in names {
        if constant && !env_has_own(root_get(env_idx), name) {
            let key = key_string(name);
            let no_move = crate::gc::GcSuppressScope::new();
            // SAFETY: a live scope and key, which nothing moves.
            unsafe {
                crate::object::object_ops::ensure_key_in_keys_array_with_entry(
                    env_object_ptr(root_get(env_idx)),
                    key,
                    CONSTANT,
                );
            }
            drop(no_move);
        }
        define_uninitialized(root_get(env_idx), name);
    }
}

fn throw_if_uninitialized(value: f64, name: &str) {
    if value.to_bits() == UNINITIALIZED {
        super::bridge::throw_reference_error(&format!(
            "Cannot access '{name}' before initialization"
        ));
    }
}

/// Read `name`, walking the scope chain. `None` when no scope binds it (the
/// caller then falls back to the real `globalThis`).
///
/// A private scope is read in place: nothing allocates between its levels.
/// The cursor is rooted only while an object environment runs user code.
pub(crate) fn lookup(env: f64, name: &str) -> Option<f64> {
    lookup_with_this(env, name).map(|(value, _)| value)
}

/// [`lookup`] plus the `this` a call of the result receives: the binding
/// object when a `with` environment resolved `name` (WithBaseObject),
/// otherwise undefined.
pub(crate) fn lookup_with_this(env: f64, name: &str) -> Option<(f64, f64)> {
    let mut cur = env;
    loop {
        let scope = Scope::of(cur);
        if let Some(slot) = scope.slot(name) {
            let value = scope.read(slot);
            throw_if_uninitialized(value, name);
            return Some((value, super::bridge::undefined()));
        }
        if let Some(bindings) = scope.object_bindings() {
            let cur_idx = root_push(cur);
            if object_env_has_binding(cur, bindings, name) {
                let value =
                    object_read_binding(env_object_bindings(root_get(cur_idx)).unwrap(), name);
                let this = if is_with_env(root_get(cur_idx)) {
                    env_object_bindings(root_get(cur_idx)).unwrap()
                } else {
                    super::bridge::undefined()
                };
                roots_truncate(cur_idx);
                return Some((value, this));
            }
            cur = root_get(cur_idx);
            roots_truncate(cur_idx);
            cur = env_parent(cur)?;
        } else {
            cur = scope.parent()?;
        }
    }
}

/// Whether any scope in the chain binds `name`.
pub(crate) fn is_bound(env: f64, name: &str) -> bool {
    let cur_idx = root_push(env);
    loop {
        let present = env_has_own(root_get(cur_idx), name);
        if present {
            roots_truncate(cur_idx);
            return true;
        }
        if let Some(bindings) = env_object_bindings(root_get(cur_idx))
            && object_env_has_binding(root_get(cur_idx), bindings, name)
        {
            roots_truncate(cur_idx);
            return true;
        }
        match env_parent(root_get(cur_idx)) {
            Some(p) => root_set(cur_idx, p),
            None => {
                roots_truncate(cur_idx);
                return false;
            }
        }
    }
}

/// Does `name` mean the property of `global`, bound by no scope of the text?
pub(crate) fn is_global(env: f64, name: &str, global: f64) -> bool {
    let global_idx = root_push(global);
    let cur_idx = root_push(env);
    let found = loop {
        if env_has_own(root_get(cur_idx), name) {
            break false;
        }
        if let Some(bindings) = env_object_bindings(root_get(cur_idx)) {
            let same = bindings.to_bits() == root_get(global_idx).to_bits();
            if same && !is_with_env(root_get(cur_idx)) {
                break true;
            }
            if object_env_has_binding(root_get(cur_idx), bindings, name) {
                break false;
            }
        }
        match env_parent(root_get(cur_idx)) {
            Some(parent) => root_set(cur_idx, parent),
            None => break true,
        }
    };
    roots_truncate(global_idx);
    found
}

/// Assign `name = value`: writes the nearest binding scope, or the property of
/// the global at root index `global_idx`. Without either, strict code throws and sloppy code makes the
/// property (find-my-way's generated matcher never declares its `value`).
pub(crate) fn assign(env: f64, name: &str, value: f64, strict: bool, global_idx: usize) {
    let mut cur = env;
    let mut value = value;
    loop {
        let scope = Scope::of(cur);
        if let Some(position) = scope.position(name) {
            let slot = scope.storage_slot(position);
            throw_if_uninitialized(scope.read(slot), name);
            if scope.is_constant(position) {
                super::bridge::throw_type_error("Assignment to constant variable.");
            }
            if !matches!(scope.names(), Names::Immutable) {
                scope.write(slot, value);
            } else if strict {
                super::bridge::throw_type_error("Assignment to constant variable.");
            }
            return;
        }
        if let Some(bindings) = scope.object_bindings() {
            let value_idx = root_push(value);
            let cur_idx = root_push(cur);
            if object_env_has_binding(cur, bindings, name) {
                object_write_binding(
                    env_object_bindings(root_get(cur_idx)).unwrap(),
                    name,
                    root_get(value_idx),
                    strict,
                );
                roots_truncate(value_idx);
                return;
            }
            cur = root_get(cur_idx);
            value = root_get(value_idx);
            roots_truncate(value_idx);
        }
        let Some(parent) = env_parent(cur) else { break };
        cur = parent;
    }
    let value_idx = root_push(value);
    // The root of a script's chain is the object environment of its global.
    let holder_idx = root_push(env_object_bindings(cur).unwrap_or_else(|| root_get(global_idx)));
    if matches!(name, "undefined" | "NaN" | "Infinity") {
        if strict {
            super::bridge::throw_type_error(&format!(
                "Cannot assign to read only property '{name}' of object '#<Object>'"
            ));
        }
    } else if strict && !super::bridge::global_has_property(root_get(holder_idx), name) {
        super::bridge::throw_reference_error(&format!("{name} is not defined"));
    } else {
        object_write_binding(root_get(holder_idx), name, root_get(value_idx), strict);
    }
    roots_truncate(value_idx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_scope_slots_keep_undefined_shadowing_overflow_and_assignment() {
        let roots = root_push(super::super::bridge::undefined());
        let global = root_push(crate::object::js_get_global_this());
        let outer = root_push(env_new_root());
        define(root_get(outer), "shadow", 42.0);
        define(root_get(outer), "counter", 1.0);
        let inner = root_push(env_new(root_get(outer)));
        define(root_get(inner), "shadow", super::super::bridge::undefined());
        for i in 0..64 {
            define(root_get(inner), &format!("local{i}"), i as f64);
        }
        assert_eq!(
            lookup(root_get(inner), "shadow").unwrap().to_bits(),
            crate::value::TAG_UNDEFINED
        );
        assert_eq!(lookup(root_get(inner), "local63"), Some(63.0));
        assert_eq!(lookup(root_get(inner), "local64"), None);
        assign(root_get(inner), "counter", 2.0, false, global);
        assign(root_get(inner), "local63", 99.0, false, global);
        assert_eq!(lookup(root_get(outer), "counter"), Some(2.0));
        assert_eq!(lookup(root_get(inner), "local63"), Some(99.0));
        assert!(is_bound(root_get(inner), "shadow"));
        // A sibling's shorter key list can share a backing with this scope.
        // A binding from the long list must stay absent on the short one.
        let short = root_push(env_new(root_get(outer)));
        define(root_get(short), "shadow", 7.0);
        assert_eq!(lookup(root_get(short), "local63"), None);
        assert_eq!(lookup(root_get(short), "shadow"), Some(7.0));
        roots_truncate(roots);
    }
}
