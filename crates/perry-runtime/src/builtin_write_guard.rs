//! The built-in-member write guard (owner 2026-12-22, lane STATICWRITE).
//!
//! A program compiled without `--allow-computed-builtin-writes` calls the
//! built-in statics of a constructor (`Buffer.from`) and the built-in global
//! functions directly unless its source stores that member under a name the
//! compiler can read (`Buffer.from = f`; `perry_hir::patched_builtins`). A
//! store whose key only exists at run time (`o[k] = v`, an `Object.assign`
//! copy, `Object.defineProperty(o, k, d)`, `delete o[k]`) is not in that set,
//! so it may not replace such a member: it throws a `TypeError`, before the
//! store. Adding a member, replacing a program function, and storing the value
//! the member already has are allowed, as is every store of a name the
//! compiler read.
//!
//! What is protected is what the compiler bound: `main` arms the guard
//! ([`js_builtin_write_guard_arm`]) with the members the program calls without
//! reading them (`perry_hir::patched_builtins::direct_members`), and a store
//! is refused only when such a call would ignore it. A member no direct call
//! names is replaced as in Node. The receiver is a built-in function that is
//! (or passes the member on to) the holder of the call, the realm global, a
//! built-in namespace object (`Math`, `JSON`), or a native namespace object
//! that inherits the member from its interface prototype
//! (`crypto.randomUUID`). The own members of a native namespace are a module's
//! exports and are not protected. A constructor may always be replaced
//! on the global: `new X`, `instanceof X` and `X.m` see it as before.

use crate::string::intern::{key_word_of_hash, KEY_WORD_MIN};
use crate::string::StringHeader;
use crate::value::{POINTER_MASK, POINTER_TAG};
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The direct calls of the program, one `holder.member` a line, in its image.
static MEMBERS: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());
static MEMBERS_LEN: AtomicUsize = AtomicUsize::new(0);
/// Bit `w % 4096` for the key word `w` (`key_word_of_hash`) of each member
/// name: a store of any other key asks nothing else. All clear while the guard
/// is not armed.
static NAMES: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
/// [`NAMES`] for the member names a short string holds, by [`short_bit`].
static SHORT_NAMES: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
/// Bit `n` for each member name of `n` bytes, 63 for the longer ones.
static LENGTHS: AtomicU64 = AtomicU64::new(0);

/// `main` of a program with direct calls, compiled without
/// `--allow-computed-builtin-writes`.
///
/// # Safety
/// `members` names `len` bytes of UTF-8 that live as long as the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_builtin_write_guard_arm(members: *const u8, len: usize) {
    MEMBERS.store(members as *mut u8, Relaxed);
    MEMBERS_LEN.store(len, Relaxed);
    for (_, name) in members_of_program() {
        let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
        let word = key_word_of_hash(hash);
        NAMES[(word >> 6 & 63) as usize].fetch_or(1 << (word & 63), Relaxed);
        LENGTHS.fetch_or(1 << name.len().min(63), Relaxed);
        if let Some(short) = crate::JSValue::try_short_string(name.as_bytes()) {
            let bit = short_bit(short.bits());
            SHORT_NAMES[bit >> 6].fetch_or(1 << (bit & 63), Relaxed);
        }
    }
}

/// `(holder, member)` of every direct call; the holder of a global is empty.
fn members_of_program() -> impl Iterator<Item = (&'static str, &'static str)> {
    let (members, len) = (MEMBERS.load(Relaxed), MEMBERS_LEN.load(Relaxed));
    let text = if members.is_null() {
        ""
    } else {
        // SAFETY: `js_builtin_write_guard_arm`'s contract.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(members, len)) }
    };
    text.lines().filter_map(|line| line.rsplit_once('.'))
}

/// The bit of a short string's value word, which is its text (equal texts are
/// one word), of 4096.
#[inline(always)]
fn short_bit(bits: u64) -> usize {
    (bits.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize
}

#[inline(always)]
fn word_names(word: u32) -> bool {
    NAMES[(word >> 6 & 63) as usize].load(Relaxed) >> (word & 63) & 1 != 0
}

/// May the property key with text hash `hash` be the name of a member some
/// call is bound to? One bit test; `false` is exact.
#[inline(always)]
pub(crate) fn hash_names(hash: u64) -> bool {
    word_names(key_word_of_hash(hash))
}

/// [`hash_names`] of a key value, from the hash or key word its string
/// carries. A key that is no string is `false`: its conversion asks again
/// (`js_put_value_set`, `js_object_define_property`).
#[inline(always)]
pub(crate) fn may_name(key: f64) -> bool {
    let bits = key.to_bits();
    if bits & !POINTER_MASK != crate::value::STRING_TAG {
        let bit = short_bit(bits);
        return bits & crate::value::TAG_MASK == crate::value::SHORT_STRING_TAG
            && SHORT_NAMES[bit >> 6].load(Relaxed) >> (bit & 63) & 1 != 0;
    }
    let text = (bits & POINTER_MASK) as *const StringHeader;
    // SAFETY: a string-tagged value holds a live string header; an atom
    // carries its hash.
    unsafe {
        if crate::string::is_property_atom(text) {
            return hash_names(crate::string::property_atom_hash(text));
        }
        if (*text).refcount >= KEY_WORD_MIN {
            return word_names((*text).refcount);
        }
    }
    text_names(text)
}

/// [`may_name`] of a heap string that was no key before: its bytes are hashed
/// when a member name has their length.
#[inline(never)]
fn text_names(text: *const StringHeader) -> bool {
    // SAFETY: a live string header.
    unsafe {
        let len = (*text).byte_len as usize;
        LENGTHS.load(Relaxed) >> len.min(63) & 1 != 0
            && hash_names(crate::object::key_bytes_hash(
                crate::string::string_data(text),
                len,
            ))
    }
}

#[inline(always)]
fn pointer(value: f64) -> usize {
    let bits = value.to_bits();
    if bits & !POINTER_MASK == POINTER_TAG {
        (bits & POINTER_MASK) as usize
    } else {
        0
    }
}

/// Is `value` a function the runtime provides: a built-in constructor, a
/// native-module export (the `Buffer` statics), or a runtime body that
/// captures nothing? A body the compiler emitted is the program's
/// (`FN_COMPILED_BODY`, on every one of them and on no other). A runtime body with captures was made for one use
/// (a bound or interpreted function, a promise's `resolve`), so the member
/// that holds it was the program's to begin with. `FN_BUILTIN` does not
/// answer this: it is a calling convention only some runtime bodies declare.
fn is_builtin_function(value: f64) -> bool {
    use crate::closure::{closure_info, is_closure_ptr, real_capture_count, ClosureHeader};
    let addr = pointer(value);
    if addr == 0 || !is_closure_ptr(addr) {
        return false;
    }
    let closure = addr as *const ClosureHeader;
    let Some(info) = closure_info(closure) else {
        return false;
    };
    if info.flags & crate::codegen_abi::FN_COMPILED_BODY != 0 {
        return false;
    }
    // SAFETY: `is_closure_ptr` proved a live closure cell.
    let captures = real_capture_count(unsafe { (*closure).capture_count });
    captures == 0
        || info.code == crate::closure::BOUND_METHOD_FUNC_PTR
        || crate::object::constructor_identity(value).is_some()
        // The two constructors born outside the identity table.
        || crate::object::is_buffer_constructor_value(value)
        || crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire)
            as usize
            == addr
}

/// Is `addr` a native namespace object? Its class id is the fact the add paths
/// of the keyed store already decline on, so such a store always reaches the
/// end of the complete store, which asks [`guards`].
fn is_native_namespace(addr: usize) -> bool {
    object_class(addr) == Some(crate::object::NATIVE_MODULE_CLASS_ID)
}

/// The name of the built-in namespace (`Math`, `JSON`, `console`, ...) the
/// object at `addr` is.
#[inline]
fn builtin_namespace(addr: usize) -> Option<&'static str> {
    object_class(addr)?;
    // SAFETY: `object_class` proved a live object.
    unsafe { crate::object::builtin_namespace::namespace_name(addr as *const _) }
}

/// The class id of the object at `addr`; `None` for every other heap value.
#[inline(always)]
fn object_class(addr: usize) -> Option<u32> {
    // SAFETY: the reader answers `None` for an address without a header; the
    // class id is read off an object only.
    unsafe {
        crate::value::addr_class::try_read_gc_header(addr)
            .filter(|header| crate::gc_type_is_object!(header.obj_type))
            .map(|_| (*(addr as *const crate::ObjectHeader)).class_id)
    }
}

/// Is the guard armed and `target` a holder it protects: the realm global, a
/// built-in function, a built-in namespace (`Math`) or a native namespace
/// object? Allocation-free.
#[inline]
pub(crate) fn guards(target: f64) -> bool {
    let addr = pointer(target);
    if addr == 0 || MEMBERS_LEN.load(Relaxed) == 0 {
        return false;
    }
    match object_class(addr) {
        Some(class) => {
            class == crate::object::NATIVE_MODULE_CLASS_ID
                || crate::object::global_this::is_thread_realm_global(addr as *mut _)
                || builtin_namespace(addr).is_some()
        }
        None => is_builtin_function(target),
    }
}

/// A [[Set]] of the runtime key `key` is about to run. Returns the operands
/// (the check of a protected holder can collect); throws when the store would
/// replace a built-in member.
#[inline(always)]
pub(crate) fn checked_set(target: f64, key: f64, value: f64) -> (f64, f64, f64) {
    if may_name(key) {
        return checked_named_set(target, key, value);
    }
    (target, key, value)
}

/// [`checked_set`] of a key [`may_name`] or [`hash_names`] found.
#[cold]
#[inline(never)]
pub(crate) fn checked_named_set(target: f64, key: f64, value: f64) -> (f64, f64, f64) {
    if !guards(target) {
        return (target, key, value);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let (t, k, v) = (
        scope.root_nanbox_f64(target),
        scope.root_nanbox_f64(key),
        scope.root_nanbox_f64(value),
    );
    refuse(target, key, Some(value));
    (t.get_nanbox_f64(), k.get_nanbox_f64(), v.get_nanbox_f64())
}

/// The member of the protected holder `target` that `key` names, when it is a
/// built-in one: its current value (the hole, which no store holds, for a
/// built-in accessor).
#[cold]
#[inline(never)]
fn builtin_member(target: f64, key: f64) -> Option<f64> {
    use crate::object::descriptors::OwnProperty;
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let holder = scope.root_nanbox_f64(target);
    let global = crate::object::global_this::is_thread_realm_global(pointer(target) as *mut _);
    let addr = pointer(target);
    if !global && is_native_namespace(addr) && builtin_namespace(addr).is_none() {
        return interface_member(&holder, &key);
    }
    loop {
        // SAFETY: rooted operands of a live store.
        match unsafe {
            crate::object::descriptors::own_property(holder.get_nanbox_f64(), key.get_nanbox_f64())
        } {
            Some(OwnProperty::Data(v, _) | OwnProperty::Public(v)) => {
                return is_builtin_function(v).then_some(v);
            }
            Some(OwnProperty::Accessor(get, ..)) => {
                return (global && is_builtin_function(get))
                    .then_some(f64::from_bits(crate::value::TAG_HOLE));
            }
            None if global => return None,
            None => {}
        }
        // A static a built-in constructor inherits from its parent constructor
        // (`%TypedArray%.of`); not what every function inherits.
        let parent = crate::object::js_object_get_prototype_of(holder.get_nanbox_f64());
        if !is_builtin_function(parent)
            || pointer(parent) == crate::array::function_prototype_addr()
        {
            return None;
        }
        holder.set_nanbox_f64(parent);
    }
}

/// The built-in method `key` names that the native namespace object `holder`
/// inherits from its interface prototype (`Crypto.prototype.randomUUID`); not
/// what every object inherits, and not under an own member.
fn interface_member(
    holder: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
) -> Option<f64> {
    use crate::object::descriptors::{own_property, OwnProperty};
    // SAFETY: rooted operands of a live store.
    if unsafe { own_property(holder.get_nanbox_f64(), key.get_nanbox_f64()) }.is_some() {
        return None;
    }
    loop {
        let parent = crate::object::js_object_get_prototype_of(holder.get_nanbox_f64());
        if pointer(parent) == 0 || pointer(parent) == crate::array::object_prototype_addr() {
            return None;
        }
        holder.set_nanbox_f64(parent);
        // SAFETY: as above.
        match unsafe { own_property(holder.get_nanbox_f64(), key.get_nanbox_f64()) } {
            Some(OwnProperty::Data(v, _) | OwnProperty::Public(v)) => {
                return is_builtin_function(v).then_some(v);
            }
            Some(OwnProperty::Accessor(..)) => return None,
            None => {}
        }
    }
}

/// Is some call of the program bound to the built-in member `key` (now
/// `current`) of `target`? For a function holder also when the call names a
/// constructor that inherits the member from it (`Float64Array.of`, a member
/// of `%TypedArray%`).
fn called_directly(
    target: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
    current: f64,
) -> bool {
    let holder = target.get_nanbox_f64();
    let Some(member) = crate::object::property_ops::set::key_to_rust_string(key.get_nanbox_f64())
    else {
        return false;
    };
    let mut holders = members_of_program()
        .filter(|(_, m)| *m == member)
        .map(|(h, _)| h);
    if crate::object::global_this::is_thread_realm_global(pointer(holder) as *mut _) {
        return crate::object::constructor_identity(current).is_none()
            && holders.any(str::is_empty);
    }
    if let Some(name) = builtin_namespace(pointer(holder)) {
        return holders.any(|h| h == name);
    }
    if is_native_namespace(pointer(holder)) {
        // The global `crypto` is the module's `crypto.webcrypto`; its
        // `crypto.subtle` is named as the source does.
        // SAFETY: a live native namespace object.
        let name = unsafe {
            crate::object::native_module::read_native_module_name(pointer(holder) as *const _)
        }
        .unwrap_or_default();
        return holders.any(|h| {
            !h.is_empty()
                && (name.ends_with(h)
                    || name
                        .strip_prefix(h)
                        .is_some_and(|rest| rest.starts_with('.')))
        });
    }
    let name = if crate::object::is_buffer_constructor_value(holder) {
        "Buffer"
    } else {
        crate::object::constructor_identity(holder).map_or("", |identity| identity.name())
    };
    holders.any(|h| !h.is_empty() && (h == name || inherits(h, target, key)))
}

/// Does the global constructor `name` inherit the static `member` from
/// `parent`?
fn inherits(
    name: &str,
    parent: &crate::gc::RuntimeHandle<'_>,
    member: &crate::gc::RuntimeHandle<'_>,
) -> bool {
    use crate::object::descriptors::{own_property, OwnProperty};
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let global = crate::object::js_get_global_this();
    // SAFETY: the live realm global and a rooted key.
    let Some(OwnProperty::Data(ctor, _) | OwnProperty::Public(ctor)) =
        (unsafe { own_property(global, key.get_nanbox_f64()) })
    else {
        return false;
    };
    // An own member of the constructor is what its call names (`Buffer.from`
    // under a store to `Uint8Array.from`).
    // SAFETY: a live constructor and a rooted key.
    is_builtin_function(ctor)
        && unsafe { own_property(ctor, member.get_nanbox_f64()) }.is_none()
        && pointer(crate::object::js_object_get_prototype_of(ctor))
            == pointer(parent.get_nanbox_f64())
}

/// Throw when a store of `value` (`None`: a definition or a delete) under
/// `key` replaces a built-in member of the protected holder `target`. Only a
/// string key names one.
#[cold]
#[inline(never)]
fn refuse(target: f64, key: f64, value: Option<f64>) {
    let tag = crate::JSValue::from_bits(key.to_bits());
    if !tag.is_string() && !tag.is_short_string()
        || crate::object::own_override::in_builtin_definition()
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let (t, k) = (scope.root_nanbox_f64(target), scope.root_nanbox_f64(key));
    let v = value.map(|v| scope.root_nanbox_f64(v));
    let Some(current) = builtin_member(target, key) else {
        return;
    };
    if v.is_some_and(|v| v.get_nanbox_u64() == current.to_bits())
        || !called_directly(&t, &k, current)
    {
        return;
    }
    let holder = t.get_nanbox_f64();
    let holder = if is_builtin_function(holder) {
        crate::object::constructor_identity(holder)
            .map_or("a built-in function", |identity| identity.name())
            .to_string()
    } else if let Some(name) = builtin_namespace(pointer(holder)) {
        name.to_string()
    } else if is_native_namespace(pointer(holder)) {
        // SAFETY: a live native namespace object.
        unsafe {
            crate::object::native_module::read_native_module_name(pointer(holder) as *const _)
        }
        .unwrap_or_else(|| "a built-in object".to_string())
    } else {
        "globalThis".to_string()
    };
    let member = crate::object::property_ops::set::key_to_rust_string(k.get_nanbox_f64())
        .unwrap_or_default();
    let message = format!(
        "Cannot replace built-in member {member} of {holder} through a computed or copied key: \
         this program was compiled to call it directly. Write the name in the source \
         (X.{member} = f), or recompile with --allow-computed-builtin-writes \
         (PERRY_ALLOW_COMPUTED_BUILTIN_WRITES=1)"
    );
    crate::collection_iter::throw_type_error(&message)
}

/// The arguments `[target, key, ..]` of a write-acting built-in called
/// through its function value: the compiler read no name in that call.
/// Returns them (the check can collect).
#[inline]
pub(crate) fn checked_call<const N: usize>(args: [f64; N], value: Option<f64>) -> [f64; N] {
    if !may_name(args[1]) || !guards(args[0]) {
        return args;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = args.map(|arg| scope.root_nanbox_f64(arg));
    refuse(args[0], args[1], value);
    roots.map(|root| root.get_nanbox_f64())
}

/// A definition or delete of a runtime property key on `target`.
#[inline]
pub(crate) fn check_key(target: f64, key: f64) {
    if may_name(key) && guards(target) {
        refuse(target, key, None);
    }
}

/// `Object.setPrototypeOf(target, proto)` and its other spellings are about to
/// change the prototype of `target`. Throws when `target` is a built-in
/// constructor and a direct call of the program names a static it inherits
/// (`Uint8Array.from`, a member of `%TypedArray%`): that call would ignore the
/// new prototype. Returns the operands (the check can collect).
#[inline]
pub(crate) fn checked_relink(target: f64, proto: f64) -> (f64, f64) {
    if MEMBERS_LEN.load(Relaxed) == 0 || !is_builtin_function(target) {
        return (target, proto);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let (t, p) = (scope.root_nanbox_f64(target), scope.root_nanbox_f64(proto));
    refuse_relink(target, proto);
    (t.get_nanbox_f64(), p.get_nanbox_f64())
}

#[cold]
#[inline(never)]
fn refuse_relink(target: f64, proto: f64) {
    if crate::object::own_override::in_builtin_definition() {
        return;
    }
    let Some(identity) = crate::object::constructor_identity(target) else {
        return;
    };
    let name = identity.name();
    let scope = crate::gc::RuntimeHandleScope::new();
    let (target, proto) = (scope.root_nanbox_f64(target), scope.root_nanbox_f64(proto));
    let parent = crate::object::js_object_get_prototype_of(target.get_nanbox_f64());
    if parent.to_bits() == proto.get_nanbox_u64()
        || !is_builtin_function(parent)
        || pointer(parent) == crate::array::function_prototype_addr()
    {
        return;
    }
    for (_, member) in members_of_program().filter(|(h, _)| *h == name) {
        let key = crate::string::js_string_from_bytes(member.as_ptr(), member.len() as u32);
        let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
        // SAFETY: a rooted constructor and a rooted key.
        let own = unsafe {
            crate::object::descriptors::own_property(target.get_nanbox_f64(), key.get_nanbox_f64())
        };
        if own.is_none() && builtin_member(target.get_nanbox_f64(), key.get_nanbox_f64()).is_some()
        {
            crate::collection_iter::throw_type_error(&format!(
                "Cannot change the prototype of built-in {name}: this program was compiled to \
                 call its inherited member {member} directly"
            ));
        }
    }
}

/// A store, definition or delete codegen emits for a key it does not know,
/// asked before it. `value` is the stored value (`undefined` for a definition
/// or a delete).
#[unsafe(no_mangle)]
pub extern "C" fn js_builtin_write_check(target: f64, key: f64, value: f64) {
    if may_name(key) && guards(target) {
        refuse(target, key, Some(value));
    }
}

/// `Reflect.set(target, key, value, receiver)` called through its function
/// value: the store lands on `receiver`, or on `target` behind a proxy that is
/// the receiver, so both are asked.
#[inline]
pub(crate) fn checked_reflect_set(args: [f64; 4]) -> [f64; 4] {
    let [target, key, value, receiver] = checked_call(args, Some(args[2]));
    let [receiver, key, value, target] = checked_call([receiver, key, value, target], Some(value));
    [target, key, value, receiver]
}

/// What `Object.assign` copies from `source`, read once: its enumerable own
/// keys (a proxy answers its traps, a getter runs) as data properties of a
/// fresh object without a prototype, so a key `__proto__` stays a key.
#[cold]
#[inline(never)]
pub(crate) fn snapshot(source: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let empty = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
    // SAFETY: a fresh object and a rooted source; the fresh object is no
    // holder, so its copy is the ordinary one.
    unsafe { crate::object::js_object_assign_one(empty, source.get_nanbox_f64()) }
}

/// `Object.assign(target, source)` / `Object.defineProperties(target, source)`
/// whose source the compiler did not read: every enumerable own string key of
/// `source`, a [`snapshot`], is a key it does not know.
#[cold]
#[inline(never)]
pub(crate) fn check_copy(target: f64, source: f64, values: bool) {
    use crate::object::descriptors::OwnProperty;
    if pointer(source) == 0 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let (t, s) = (scope.root_nanbox_f64(target), scope.root_nanbox_f64(source));
    let names =
        scope.root_nanbox_f64(crate::object::descriptors::js_object_get_own_property_names(source));
    let array = |names: f64| pointer(names) as *const crate::array::ArrayHeader;
    let count = crate::array::js_array_length(array(names.get_nanbox_f64()));
    for i in 0..count {
        let key = scope.root_nanbox_f64(crate::array::js_array_get_f64(
            array(names.get_nanbox_f64()),
            i,
        ));
        // SAFETY: rooted operands.
        let value = match unsafe {
            crate::object::descriptors::own_property(s.get_nanbox_f64(), key.get_nanbox_f64())
        } {
            Some(OwnProperty::Data(v, attrs)) if attrs.enumerable() => values.then_some(v),
            Some(OwnProperty::Public(v)) => values.then_some(v),
            Some(OwnProperty::Accessor(_, _, attrs)) if attrs.enumerable() => None,
            _ => continue,
        };
        refuse(t.get_nanbox_f64(), key.get_nanbox_f64(), value);
    }
}

#[cfg(test)]
#[path = "builtin_write_guard_tests.rs"]
mod tests;
