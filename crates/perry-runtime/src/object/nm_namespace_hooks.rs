//! Armed dispatch for native-module NAMESPACE object behaviors (binary size).
//!
//! Generic object paths (`Object.getOwnPropertyDescriptor`, dynamic field
//! stores, `Reflect.defineProperty` redefine checks, own-key enumeration)
//! special-case objects with `class_id == NATIVE_MODULE_CLASS_ID`. Referencing
//! the native-module implementations statically from those always-linked
//! paths pinned the entire module-namespace web — `callable_exports`,
//! `constants`, the submodule export tables, and through them the
//! stream/sqlite/buffer/assert surfaces — into every binary, including ones
//! that import no module at all (measured on a `console.log` hello world via
//! `ld64 -why_live`).
//!
//! Instead, the generic paths call through this armed function-pointer table.
//! `install_native_module_vtable()` — reached from every path that can mint a
//! namespace-classed object, and nothing else — arms it, so:
//! - a program with no native-module import never links the implementations
//!   (the ops static lives on the native-module side and is dead with it);
//! - a program that CAN observe a namespace object arms the table before the
//!   first such object exists, so behavior is identical to the old static
//!   calls (unarmed + matching class_id is unreachable: the class id is only
//!   ever assigned by the same bootstrap that arms).
use std::sync::atomic::{AtomicPtr, Ordering};

use super::ObjectHeader;
use crate::string::StringHeader;

pub(crate) struct NmNamespaceOps {
    /// `Object.getOwnPropertyDescriptor` on a namespace object. Returns the
    /// NaN-boxed descriptor object, or `None` to fall through to the generic
    /// own-property handling.
    pub get_own_descriptor:
        unsafe fn(*mut ObjectHeader, *const StringHeader, key_name: Option<&str>) -> Option<f64>,
    /// Dynamic field store on a namespace object (CommonJS namespaces are
    /// mutable in Node — overrides are recorded, not thrown). Returns true
    /// when the store was fully handled.
    pub field_set_override: unsafe fn(*mut ObjectHeader, *const StringHeader, f64) -> bool,
    /// `Reflect.defineProperty`-style "is this an existing own key" probe.
    /// The key is the NaN-boxed property key value.
    pub reflect_has_enumerable: unsafe fn(*mut ObjectHeader, f64) -> bool,
    /// Own-key enumeration (`Object.keys` / `getOwnPropertyNames` clone
    /// paths). `None` when the value is not a namespace object.
    pub own_keys_array: unsafe fn(*const ObjectHeader) -> Option<*mut crate::array::ArrayHeader>,
    /// Bound-method materialization for a dynamic property get on a
    /// namespace object (`const fn = fs.lstatSync`): NaN-boxed namespace
    /// value + property-name bytes → bound callable (or undefined).
    pub bind_method: unsafe fn(f64, *const u8, usize) -> f64,
    /// What the module's tables say about an own member (`None`: no such
    /// member, or deleted, or hidden): see [`NmMember`].
    pub member: fn(&str, &str) -> Option<NmMember>,
}

/// An own member of a namespace as its module's tables describe it: the one
/// classification its descriptor (`nm_get_own_descriptor`) and `delete`
/// ([`nm_delete_member`]) read.
#[derive(Clone, Copy)]
pub(crate) enum NmMember {
    /// A `NODE_DEFINE_CONSTANT` (zlib, fs, os tables): non-writable,
    /// non-configurable data.
    ReadonlyConstant { enumerable: bool },
    /// An fs stream class or `fs.promises`: a configurable accessor.
    FsAccessor,
    /// `fs.constants`, `os.constants`, `process.permission` and the like:
    /// non-writable, non-configurable data.
    ReadonlyData,
    /// Writable data. Not configurable: the members Node has as fixed
    /// accessors, such as `crypto.webcrypto`.
    Data { configurable: bool },
}

impl NmMember {
    pub(crate) fn configurable(self) -> bool {
        matches!(
            self,
            NmMember::FsAccessor | NmMember::Data { configurable: true }
        )
    }
}

/// Enumerability of `key` when `obj` is a native namespace whose tables make it
/// a read-only constant. `[[Set]]` and `[[DefineOwnProperty]]` ask here: such a
/// member has no stored key or attributes for them to find. Does not allocate.
///
/// # Safety
/// `obj` must point to a live `ObjectHeader`.
pub(crate) unsafe fn nm_readonly_constant(obj: *const ObjectHeader, key: f64) -> Option<bool> {
    match nm_name(obj, key, nm_member)?? {
        NmMember::ReadonlyConstant { enumerable } => Some(enumerable),
        _ => None,
    }
}

/// The attributes of `key` when `obj` is a native namespace whose tables make it
/// a non-configurable member, and whether it is an accessor:
/// `[[DefineOwnProperty]]` checks a definition against them. Does not allocate.
///
/// # Safety
/// `obj` must point to a live `ObjectHeader`.
pub(crate) unsafe fn nm_fixed_attrs(
    obj: *const ObjectHeader,
    key: f64,
) -> Option<(super::PropertyAttrs, bool)> {
    let exit_code = |module: &str, name: &str| {
        matches!(module, "process" | "process.default") && name == "exitCode"
    };
    // A fixed accessor in Node, and no member of the table: only an assignment
    // sets the status.
    if nm_name(obj, key, exit_code)? {
        return Some((super::PropertyAttrs::new(false, true, false), true));
    }
    let (writable, enumerable) = match nm_name(obj, key, nm_member)?? {
        NmMember::ReadonlyConstant { enumerable } => (false, enumerable),
        NmMember::ReadonlyData => (false, true),
        NmMember::Data {
            configurable: false,
        } => (true, true),
        _ => return None,
    };
    Some((
        super::PropertyAttrs::new(writable, enumerable, false),
        false,
    ))
}

/// `Object.defineProperty` writes the member `key` of the namespace `obj`.
///
/// # Safety
/// `obj` must point to a live `ObjectHeader`.
pub(crate) unsafe fn nm_note_defined(obj: *const ObjectHeader, key: f64) {
    nm_name(obj, key, super::native_module::note_process_env_write);
}

/// Is `key` of the namespace `obj` one of the accessors of `fs`, still as Node
/// made it? Does not allocate.
///
/// # Safety
/// `obj` must point to a live `ObjectHeader`.
pub(crate) unsafe fn nm_is_fs_accessor(obj: *const ObjectHeader, key: f64) -> bool {
    matches!(
        nm_name(obj, key, nm_member).flatten(),
        Some(NmMember::FsAccessor)
    )
}

/// Did the program define `prop` of the namespace `obj` as an accessor or as
/// read-only? An assignment then is the ordinary `[[Set]]`, which calls the
/// setter or refuses, and stores nothing in the override table.
///
/// # Safety
/// `obj` must point to a live namespace object.
pub(crate) unsafe fn nm_defined_unassignable(obj: *const ObjectHeader, prop: &str) -> bool {
    super::native_module::native_namespace_has_attrs(obj)
        && (super::get_property_attrs(obj as usize, prop).is_some_and(|attrs| !attrs.writable())
            || super::descriptor_state::get_accessor_descriptor(obj as usize, prop).is_some())
}

/// A member that the program defined is also an own key of the namespace, and
/// a read may take its slot: an assignment stored in the override table is
/// written there too. Can collect; the caller uses no heap value after it.
///
/// # Safety
/// `obj` must point to a live namespace object.
pub(crate) unsafe fn nm_store_defined_slot(obj: *mut ObjectHeader, prop: &str, value: f64) {
    if !super::native_module::native_namespace_has_attrs(obj)
        || super::descriptor_state::get_accessor_descriptor(obj as usize, prop).is_some()
    {
        return;
    }
    let view = super::object_keys(obj);
    if let Some(position) =
        super::keys_find_property_slot_by_bytes(view, view.count(), prop.as_bytes())
    {
        super::field_get_set::store_object_key_field(
            obj,
            view.arr(),
            position,
            crate::value::JSValue::from_bits(value.to_bits()),
        );
    }
}

/// The module name under which the override table lists the accessors of `fs`
/// that a definition or a delete replaced: an assignment leaves the accessor in
/// place, so a stored value alone does not tell.
pub(crate) const FS_ACCESSORS_REPLACED: &str = "fs accessors replaced";

/// Makes `key`, an accessor of the namespace `fs`, a data member from now on.
///
/// # Safety
/// `obj` must point to a live `ObjectHeader`.
pub(crate) unsafe fn nm_replace_fs_accessor(obj: *const ObjectHeader, key: f64) {
    if nm_is_fs_accessor(obj, key) {
        nm_name(obj, key, |_, name| {
            super::native_module::native_namespace_prop_override_store(
                FS_ACCESSORS_REPLACED,
                name,
                f64::from_bits(crate::value::TAG_TRUE),
            );
        });
    }
}

fn nm_member(module: &str, name: &str) -> Option<NmMember> {
    (nm_namespace_ops()?.member)(module, name)
}

/// `ask` with the module and the name of `key` when `obj` is a native namespace.
unsafe fn nm_name<R>(
    obj: *const ObjectHeader,
    key: f64,
    ask: impl FnOnce(&str, &str) -> R,
) -> Option<R> {
    if (*obj).class_id != super::native_module::NATIVE_MODULE_CLASS_ID {
        return None;
    }
    let (mut module_buf, mut key_buf) = (
        [0u8; crate::value::SHORT_STRING_MAX_LEN],
        [0u8; crate::value::SHORT_STRING_MAX_LEN],
    );
    let module = crate::string::js_string_key_bytes(
        super::js_object_get_field(obj as *mut _, 0),
        &mut module_buf,
    )?;
    let name = crate::string::js_string_key_bytes(
        crate::value::JSValue::from_bits(key.to_bits()),
        &mut key_buf,
    )?;
    Some(ask(
        std::str::from_utf8(module).ok()?,
        std::str::from_utf8(name).ok()?,
    ))
}

/// `[[Delete]]` of an own member of a native namespace (`delete console.log`,
/// `delete require("path").join`). Called only by the program-level deletes
/// (`delete o.k`, `delete o[k]`, `Reflect.deleteProperty` and a trap-less
/// proxy), so a binary without one links none of it; the module tables are
/// reached through the armed ops (a namespace exists only once they are). A
/// member that the tables or the program's definition of it make
/// non-configurable is kept: `Some(0)`. A
/// described or stored member is marked deleted in the override table, then
/// `None`: the caller's ordinary delete drops any own field, accessor or
/// attributes of the key and answers `true`. A key that is no string is
/// converted once, so its delete is finished here.
#[inline(never)]
pub(crate) unsafe fn nm_delete_member(obj: f64, key: f64) -> Option<i32> {
    let ops = nm_namespace_ops()?;
    let ptr = crate::value::js_nanbox_get_pointer(obj) as *const ObjectHeader;
    if !(crate::value::JSValue::from_bits(obj.to_bits()).is_pointer()
        && crate::value::addr_class::is_above_handle_band(ptr as usize)
        && super::is_valid_obj_ptr(ptr as *const u8)
        && (*ptr).class_id == super::native_module::NATIVE_MODULE_CLASS_ID)
    {
        return None;
    }
    if !crate::value::JSValue::from_bits(key.to_bits()).is_any_string()
        && crate::symbol::js_is_symbol(key) == 0
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_nanbox_f64(obj);
        let key = scope.root_nanbox_f64(super::js_to_property_key(key));
        let (obj, key) = (|| obj.get_nanbox_f64(), || key.get_nanbox_f64());
        return nm_delete_member(obj(), key())
            .or_else(|| Some(super::delete_rest::delete_dynamic_value(obj(), key())));
    }
    // Both names borrow heap strings: nothing below allocates before the
    // override store has copied them.
    let (mut module_buf, mut key_buf) = (
        [0u8; crate::value::SHORT_STRING_MAX_LEN],
        [0u8; crate::value::SHORT_STRING_MAX_LEN],
    );
    let module = crate::string::js_string_key_bytes(
        super::js_object_get_field(ptr as *mut _, 0),
        &mut module_buf,
    )?;
    let name = crate::string::js_string_key_bytes(
        crate::value::JSValue::from_bits(key.to_bits()),
        &mut key_buf,
    )?;
    let (module, name) = (
        std::str::from_utf8(module).ok()?,
        std::str::from_utf8(name).ok()?,
    );
    interp_refuse_nm_member(ptr as usize, module, name, true);
    match (ops.member)(module, name) {
        Some(member) if !member.configurable() => return Some(0),
        None if name == "__module__"
            || super::native_module::native_namespace_prop_override_get(module, name).is_none() =>
        {
            return None;
        }
        _ => {}
    }
    if super::get_property_attrs(ptr as usize, name).is_some_and(|attrs| !attrs.configurable()) {
        return Some(0);
    }
    nm_replace_fs_accessor(ptr, key);
    super::native_module::native_namespace_prop_override_delete(module, name);
    None
}

/// R-INTERP-NS: interpreted code writing namespace `obj` (`dyn_eval_hooks::
/// interp_writes`) replaces or deletes no member module `module`'s tables
/// describe (what it has before any override); it may add members.
/// `console` is the other way round: its members may be replaced (CWN Q2),
/// but like every built-in namespace object it gains none. An indirect write
/// (`ADDS_ONLY`) may replace and delete everywhere.
pub(crate) fn interp_refuse_nm_member(obj: usize, module: &str, name: &str, delete: bool) {
    if !crate::dyn_eval_hooks::interp_writes(obj) {
        return;
    }
    let Some(ops) = nm_namespace_ops() else {
        return;
    };
    // The default-export spelling (`util.default`) is the module's own name.
    let object = module.strip_suffix(".default").unwrap_or(module);
    let console = object == "console";
    let own = (ops.member)(module, name).is_some();
    let added =
        !own && super::native_module::native_namespace_prop_override_get(module, name).is_some();
    if own == console
        || console && delete
        || added
        || !console && crate::dyn_eval_hooks::interp_write_is_indirect()
    {
        return;
    }
    let member = format!(".{name}");
    let violation = if console {
        super::builtin_proto::Violation::Add(member)
    } else if delete {
        super::builtin_proto::Violation::Delete(member)
    } else {
        super::builtin_proto::Violation::Replace(member)
    };
    super::builtin_proto::throw_interp_violation(object, &violation)
}

static NM_NAMESPACE_OPS: AtomicPtr<NmNamespaceOps> = AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn arm_nm_namespace_ops(ops: &'static NmNamespaceOps) {
    // `black_box` for the same reason as `NM_INSTALL_ALL_HOOK` / the fs
    // thread codec: whole-program opt speculatively devirtualizes a
    // single-store AtomicPtr back into direct references, re-pinning
    // everything this table exists to unpin.
    NM_NAMESPACE_OPS.store(
        std::hint::black_box(ops as *const NmNamespaceOps as *mut NmNamespaceOps),
        Ordering::Release,
    );
}

/// EventEmitter behaviors of the bound `events` / `stream` exports, split out
/// of [`NmNamespaceOps`] (binary size): that table is armed by every namespace
/// (including the always-present `console` / `process`), and these two ops pin
/// the whole EventEmitter/stream method tower. They only ever act on a bound
/// `events.EventEmitter` / `EventEmitterAsyncResource` / `stream.Stream`
/// callable, which exists only after its module's `js_nm_install_events()` /
/// `js_nm_install_stream()` ran (every import form emits it; dynamic `require`
/// / `getBuiltinModule` go through install-all) — those installers arm this.
pub(crate) struct NmEeOps {
    /// #5477: install the EventEmitter prototype methods on the synthetic
    /// prototype of the bound `events.EventEmitter` export. No-op for every
    /// other function value.
    pub ee_prototype_install: unsafe fn(f64, *mut ObjectHeader),
    /// Declared layout of an events prototype, null for another function.
    pub ee_prototype_layout: unsafe fn(f64) -> *const super::layout_desc::PerryLayoutDesc,
    /// Dynamic `super()` for `class X extends <runtime EventEmitter export>`:
    /// installs the EE methods on the fresh instance. `None` when the callee
    /// is not the bound events export (fall through to normal call dispatch).
    /// The second argument is the call's `this` (the fresh instance).
    pub ee_dynamic_super: unsafe fn(f64, crate::closure::JsThis, *const f64, usize) -> Option<f64>,
}

static NM_EE_OPS: AtomicPtr<NmEeOps> = AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn arm_nm_ee_ops(ops: &'static NmEeOps) {
    NM_EE_OPS.store(
        std::hint::black_box(ops as *const NmEeOps as *mut NmEeOps),
        Ordering::Release,
    );
}

#[inline]
pub(crate) fn nm_ee_ops() -> Option<&'static NmEeOps> {
    let p = NM_EE_OPS.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        // SAFETY: only ever stores `&'static NmEeOps`.
        Some(unsafe { &*p })
    }
}

#[inline]
pub(crate) fn nm_namespace_ops() -> Option<&'static NmNamespaceOps> {
    let p = NM_NAMESPACE_OPS.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        // SAFETY: only ever stores `&'static NmNamespaceOps`.
        Some(unsafe { &*p })
    }
}
