//! A typed array's `[[Prototype]]` chain read from structure, for the two
//! operations a renderer runs on typed arrays it holds in untyped places:
//! `ta.set(source, offset)` at a method site the compiler could not fold
//! (an Array-annotated or untyped receiver), and `v instanceof Float32Array`.
//! Each answer is exact or `None`; on `None` the caller performs the
//! complete operation.

use super::ObjectHeader;
use crate::byte_cell_support::TypedArrayCell;
use crate::typedarray_hook_slots::TypedArrayHeader;
use crate::value::{POINTER_MASK, POINTER_TAG};

pub(crate) mod cells;
pub(super) mod written;

/// The intrinsic prototype of typed-array element kind `kind`, if the realm
/// has bound it.
pub(crate) fn kind_prototype(kind: u8) -> Option<usize> {
    let addr = crate::array::intrinsic_prototype_addr_if_bound(kind_identity(kind)?);
    (addr != 0).then_some(addr)
}

/// The builtin constructor of typed-array element kind `kind`.
const fn kind_identity(kind: u8) -> Option<super::BuiltinConstructorIdentity> {
    use super::BuiltinConstructorIdentity as I;
    use crate::typedarray as k;
    Some(match kind {
        k::KIND_INT8 => I::Int8Array,
        k::KIND_UINT8 => I::Uint8Array,
        k::KIND_UINT8_CLAMPED => I::Uint8ClampedArray,
        k::KIND_INT16 => I::Int16Array,
        k::KIND_UINT16 => I::Uint16Array,
        k::KIND_INT32 => I::Int32Array,
        k::KIND_UINT32 => I::Uint32Array,
        k::KIND_FLOAT16 => I::Float16Array,
        k::KIND_FLOAT32 => I::Float32Array,
        k::KIND_FLOAT64 => I::Float64Array,
        k::KIND_BIGINT64 => I::BigInt64Array,
        k::KIND_BIGUINT64 => I::BigUint64Array,
        _ => return None,
    })
}

/// The `[[Prototype]]` of the prototype object `obj`: its recorded link, or
/// `%Object.prototype%` when it keeps its default (`object_static_prototype`).
fn prototype_link(obj: usize) -> Option<u64> {
    match super::prototype_chain::object_static_prototype(obj) {
        Some(bits) => Some(bits),
        None => {
            let object_proto = crate::array::object_prototype_addr_if_resolved();
            (object_proto != 0).then_some(POINTER_TAG | object_proto as u64)
        }
    }
}

/// The own string-keyed property `key` of the ordinary object `obj` as its
/// shape answers it: `Some(Some(bits))` a data value, `Some(None)` no own
/// property of that name, `None` when the shape alone does not decide it (an
/// overflow, an accessor, a family layout's key). One probe of the shape's key
/// index (a direct compare for a short list); allocation-free.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
unsafe fn own_data(obj: usize, key: &[u8]) -> Option<Option<u64>> {
    let obj = obj as *const ObjectHeader;
    if super::overflow::has_overflow(obj) {
        return None;
    }
    match super::layout_desc::family_own_key(obj, key) {
        Some(None) => return Some(None),
        Some(Some(_)) => return None,
        None => {}
    }
    let d = super::shapes::object_shape_descriptor(obj)?;
    let count = d.logical_key_count;
    if d.keys == 0 || count == 0 {
        return Some(None);
    }
    let keys_view = d.keys_view();
    // A short list is compared directly, as a method lookup does
    // (`own_slot::find_method_slot`): cheaper than hashing into the index.
    let verdict = if count <= 8 {
        match super::keys_find_slot_by_bytes(keys_view, count, key) {
            Some(pos) => super::shapes::KeysIndexVerdict::Found(pos),
            None => super::shapes::KeysIndexVerdict::Absent,
        }
    } else {
        let hash = super::key_bytes_hash(key.as_ptr(), key.len());
        super::shapes::shape_slot_lookup_verdict(keys_view, key, hash, count, true)
    };
    let pos = match verdict {
        super::shapes::KeysIndexVerdict::Found(pos) => pos,
        super::shapes::KeysIndexVerdict::Absent => return Some(None),
        super::shapes::KeysIndexVerdict::Unindexed => {
            match super::keys_find_slot_by_bytes(keys_view, count, key) {
                Some(pos) => pos,
                None => return Some(None),
            }
        }
    };
    let keys = d.keys as usize as *const crate::array::ArrayHeader;
    if super::key_attrs::key_is_accessor_at(keys, pos) {
        return None;
    }
    let slot = super::key_attrs::key_storage_slot(keys, pos);
    let value =
        super::field_get_set::object_field_at_with_live(obj, slot, d.live_inline_slot_count).bits();
    // A slot holding the hole is an absent key.
    Some((value != crate::value::TAG_HOLE).then_some(value))
}

/// `(kind, kind prototype)` of the typed array `addr` when its
/// `[[Prototype]]` is its kind's intrinsic prototype and it has no own named
/// property: both live only in the cell's property bag (`buffer::store`), so
/// a cell without one has neither.
///
/// # Safety
/// `addr` is any address.
unsafe fn default_chain(addr: usize) -> Option<(u8, usize)> {
    let kind = crate::typedarray_hook_slots::lookup_typed_array_kind(addr)?;
    if !crate::buffer::store::bag(addr).is_null() {
        return None;
    }
    Some((kind, kind_prototype(kind)?))
}

fn typed_array_prototype() -> Option<usize> {
    let addr =
        super::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire) as usize;
    (addr != 0).then_some(addr)
}

/// The typed array `recv` when `Get(recv, "set")` is `%TypedArray%.prototype.set`,
/// read from structure. Link by link:
///
/// * `recv` is on its default chain ([`default_chain`]), so it has no own
///   `set` and its prototype is its kind's intrinsic prototype;
/// * that prototype has no own `set` and links to `%TypedArray%.prototype`;
/// * `%TypedArray%.prototype` holds `set` as own data, and the value is the
///   realm's `%TypedArray%.prototype.set` function.
///
/// GC leaf: it allocates nothing on the heap and runs no code.
///
/// # Safety
/// `recv` is any NaN-boxed value.
pub(crate) unsafe fn builtin_set_receiver(recv: f64) -> Option<*mut TypedArrayHeader> {
    let bits = recv.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    let (_, kind_proto) = default_chain(addr)?;
    let ta_proto = typed_array_prototype()?;
    let key = b"set";
    if own_data(kind_proto, key)?.is_some()
        || prototype_link(kind_proto)? != POINTER_TAG | ta_proto as u64
    {
        return None;
    }
    let method_bits = own_data(ta_proto, key)??;
    if method_bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let closure = (method_bits & POINTER_MASK) as *const crate::closure::ClosureHeader;
    let info = crate::closure::closure_info(closure)?;
    let set_thunk: extern "C" fn(
        *const crate::closure::ClosureHeader,
        crate::closure::JsThis,
        f64,
        f64,
        f64,
    ) -> f64 = super::typed_array_proto_thunks::ta_set_thunk;
    (info.code == set_thunk as *const u8).then_some(addr as *mut TypedArrayHeader)
}

/// R-UNBORN-CALL: whether `Get(recv, name)` is a builtin METHOD of the
/// typed array `recv`'s chain while its kind prototype is unborn, so the
/// caller runs its native body without the `Get` (which would birth the
/// family). Link by link, in the realm the `Get` reads (this realm's
/// intrinsic slots, as `typed_array_instance_prototype`):
///
/// * `recv` is on its default chain ([`default_chain`]'s cell test) and not
///   a Node `Buffer` (whose `[[Prototype]]` is `Buffer.prototype`);
/// * its kind prototype is UNBORN, so it holds exactly its declared keys
///   (`runtime_layouts::<KIND>_ARRAY_PROTOTYPE`) and links to
///   `%TypedArray%.prototype` as declared; a born kind prototype answers
///   `false`: its `Get` reads structure and births nothing;
/// * `%TypedArray%.prototype` when born is read from structure (a program
///   write to `%TypedArray%.prototype.fill` is seen), when unborn from its
///   declaration (`runtime_layouts::TYPED_ARRAY_PROTOTYPE`).
///
/// The first holder must be a declared data METHOD (born: an own data value
/// that is a runtime builtin method closure); anything else, or a name the
/// chain reaches past `%TypedArray%.prototype`, answers `false` (today's
/// complete path). GC leaf: allocates nothing and runs no code.
///
/// # Safety
/// `recv` is any NaN-boxed value.
pub(crate) unsafe fn unborn_chain_builtin_method(recv: f64, name: &[u8]) -> bool {
    use crate::object::runtime_layouts::{DeclaredKey, declared_key};
    let bits = recv.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return false;
    }
    let addr = (bits & POINTER_MASK) as usize;
    let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(addr) else {
        return false;
    };
    if !crate::buffer::store::bag(addr).is_null() || crate::buffer::is_node_buffer(addr) {
        return false;
    }
    if kind_prototype(kind).is_some() {
        return false;
    }
    let Some(kind_atoms) = crate::object::runtime_layouts::typed_array_kind_prototype_atoms(kind)
    else {
        return false;
    };
    match declared_key(kind_atoms, name) {
        DeclaredKey::Method => return true,
        DeclaredKey::Other => return false,
        DeclaredKey::Absent => {}
    }
    match typed_array_prototype() {
        // Born on its declared layout and unwritten (`on_declared_layout`):
        // it holds its declaration's builtins.
        Some(ta_proto)
            if on_declared_layout(
                ta_proto,
                crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::WORD,
            ) =>
        {
            declared_key(
                crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::ATOMS,
                name,
            ) == DeclaredKey::Method
        }
        Some(ta_proto) => match own_data(ta_proto, name) {
            Some(Some(value)) => {
                super::builtin_proto::is_builtin_method(f64::from_bits(value))
                    && declared_key(
                        crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::ATOMS,
                        name,
                    ) == DeclaredKey::Method
            }
            _ => false,
        },
        None => {
            declared_key(
                crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::ATOMS,
                name,
            ) == DeclaredKey::Method
        }
    }
}

/// `(address, kind)` of `value` when it is a typed-array cell without a
/// property bag (`buffer::store`): it has no own named property and no
/// `[[Prototype]]` of its own (a subclass instance, a relinked view), both of
/// which live only there. A Node `Buffer`, whose `[[Prototype]]` is
/// `Buffer.prototype`, is none.
///
/// # Safety
/// `value` is any NaN-boxed value.
#[inline(always)]
unsafe fn bagless_typed_array(value: f64) -> Option<(usize, u8)> {
    let bits = value.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    let kind = crate::typedarray_hook_slots::lookup_typed_array_kind(addr)?;
    (crate::buffer::store::bag(addr).is_null() && !crate::buffer::is_node_buffer(addr))
        .then_some((addr, kind))
}

/// R-DECL-CALL: whether the prototype chain of typed-array kind `kind` holds a
/// builtin METHOD under `name`, read from the declared layouts. It is the
/// chain half of [`unborn_chain_builtin_method`] with a BORN kind prototype
/// admitted while it is on its declared layout: one compare of its layout word
/// ([`on_declared_layout`]) proves it holds exactly its declared keys with
/// their birth fills and links to `%TypedArray%.prototype`. Link by link:
///
/// * the kind prototype is unborn or on its declared layout
///   (`runtime_layouts::<KIND>_ARRAY_PROTOTYPE`);
/// * `%TypedArray%.prototype` is unborn or on its declared layout
///   (`runtime_layouts::TYPED_ARRAY_PROTOTYPE`).
///
/// The first declaration naming `name` must declare a data method. Every other
/// chain or name answers `false`. GC leaf: allocates nothing, runs no code.
///
/// # Safety
/// The realm's intrinsic prototypes, when bound, are live.
unsafe fn declared_chain_method(kind: u8, name: &[u8]) -> bool {
    use crate::object::runtime_layouts::{DeclaredKey, TYPED_ARRAY_PROTOTYPE, declared_key};
    #[cfg(test)]
    if decl_call_sabotaged("chain") {
        return true;
    }
    let Some(kind_atoms) = crate::object::runtime_layouts::typed_array_kind_prototype_atoms(kind)
    else {
        return false;
    };
    if let Some(kind_proto) = kind_prototype(kind) {
        let on_layout = crate::object::runtime_layouts::typed_array_kind_prototype_word(kind)
            .is_some_and(|word| on_declared_layout(kind_proto, word));
        if !on_layout {
            return false;
        }
    }
    match declared_key(kind_atoms, name) {
        DeclaredKey::Method => return true,
        DeclaredKey::Other => return false,
        DeclaredKey::Absent => {}
    }
    // Unborn, it would be born holding the declared builtin; born on its
    // declared layout, the slot still holds its birth fill.
    declared_key(TYPED_ARRAY_PROTOTYPE::ATOMS, name) == DeclaredKey::Method
        && typed_array_prototype()
            .is_none_or(|ta_proto| on_declared_layout(ta_proto, TYPED_ARRAY_PROTOTYPE::WORD))
}

/// R-DECL-CALL at the by-name method call: `recv.name(args)` for a typed array
/// whose structure says `Get(recv, name)` is the builtin
/// ([`bagless_typed_array`], [`declared_chain_method`]) runs that builtin's
/// body, entered as the method tower enters it after its probes. None of the
/// probes skipped claims such a receiver: it has no own property, accessor or
/// `[[Prototype]]`, and it is no primitive, handle, function or class
/// instance. On a chain the program has written, the member the chain's shapes
/// answer is called ([`written`]). `None` for every other receiver: the
/// caller's complete path.
///
/// # Safety
/// `recv` is any NaN-boxed value; `args_ptr` names `args_len` values (or is
/// null); `name` is `key`'s text.
#[inline]
pub(crate) unsafe fn try_declared_chain_call(
    recv: f64,
    key: &super::native_call_method::class_holder::MethodKey<'_>,
    name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let (addr, kind) = bagless_typed_array(recv)?;
    declared_chain_call(recv, addr, kind, key, name, args_ptr, args_len)
}

/// [`try_declared_chain_call`] for the bag-less typed array `recv` at `addr`.
///
/// The body may run program code (a species constructor) and allocate, while
/// the argument buffer is no GC root and the caller may hold the receiver only
/// in this call. So the receiver is rooted for the whole call, and the
/// arguments are admitted only when a collection cannot invalidate the
/// buffer: a number, undefined, null or a boolean is no reference, and a
/// bag-less typed array is rooted here beside the receiver and does not move
/// (the old arena, every kind). An object, function or string argument answers
/// `None`: the tower roots it.
///
/// Admitting an argument does not mean that its conversion runs no program
/// code: `ta.fill(otherView)` reaches a patched `Object.prototype.valueOf` or
/// `%TypedArray%.prototype.toString`. That is fine for rooting only because
/// nothing in the buffer is a movable reference.
///
/// Between the proof and the body nothing allocates and no program code runs:
/// tag tests, then root pushes. A conversion inside the body comes after the
/// `Get` of the method (ECMA-262 13.3.6), so a write it makes to the chain
/// does not change which method this call runs.
///
/// # Safety
/// As [`try_declared_chain_call`]; `addr` and `kind` are `recv`'s.
#[inline(never)]
unsafe fn declared_chain_call(
    recv: f64,
    addr: usize,
    kind: u8,
    key: &super::native_call_method::class_holder::MethodKey<'_>,
    name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let args: &[f64] = if args_len > 0 && !args_ptr.is_null() {
        std::slice::from_raw_parts(args_ptr, args_len)
    } else {
        &[]
    };
    let is_plain_value = |arg: f64| {
        let value = crate::JSValue::from_bits(arg.to_bits());
        value.is_number() || value.is_undefined() || value.is_null() || value.is_bool()
    };
    if !args
        .iter()
        .all(|&arg| is_plain_value(arg) || bagless_typed_array(arg).is_some())
        || !declared_chain_method(kind, name.as_bytes())
    {
        // Asked for every argument: a written chain decides the method
        // whatever the arguments are.
        return written::bagless_call(recv, addr, kind, key, name, args);
    }
    // `addr` stays valid because no byte cell moves; the body reads its
    // arguments from their roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(recv);
    debug_assert!(is_non_moving_cell(addr), "a typed-array receiver can move");
    let _buffer = unsafe { scope.hold_buffer(args.as_ptr(), args.len()) };
    let rooted = scope.root_args(args);
    for &arg in args.iter().filter(|&&arg| !is_plain_value(arg)) {
        debug_assert!(
            is_non_moving_cell((arg.to_bits() & POINTER_MASK) as usize),
            "a typed-array argument can move"
        );
    }
    written::builtin_body(addr, name, rooted)
}

/// Whether no collection moves the live cell at `addr`: it lies outside the
/// young blocks a copying minor empties, and its type is one old-page
/// evacuation leaves in place.
fn is_non_moving_cell(addr: usize) -> bool {
    // SAFETY: the caller proved `addr` a live byte cell.
    let obj_type = unsafe { (*crate::buffer::store::header(addr)).obj_type };
    !crate::arena::pointer_in_nursery(addr) && !crate::gc::gc_type_is_movable(obj_type)
}

/// The faults the tests of R-DECL-CALL plant (`PERRY_DECL_CALL_SABOTAGE`), each
/// of which must turn `decl_call_tests` red: `chain` answers every chain as
/// declared; `unwritten` treats a written chain as unwritten; `skip-kind` and
/// `skip-shared` leave one prototype out of the walk; `any-builtin` continues
/// by name for any builtin; `ask-again` looks the method up after the
/// arguments; `skip-own` takes a receiver with members of its own for a bare one.
#[cfg(test)]
fn decl_call_sabotaged(fault: &str) -> bool {
    std::env::var("PERRY_DECL_CALL_SABOTAGE").ok().as_deref() == Some(fault)
}

/// Is the prototype `obj` on its declared layout `word` and unwritten? One
/// compare of its layout word. A prototype born there (R-DECL-FILL) and
/// sealed keeps `word` exactly while it holds the declared keys with their
/// declared attributes and [[Prototype]] (an add, delete, redefine, freeze or
/// relink moves the layout id) and no program write reached it since its
/// seal: a value write into any slot sets `LAYOUT_SHADOW_BIT`, bit 30 of this
/// same word (`builtin_proto::note_sealed_write`), which `word` has clear.
/// So its slots still hold their birth fills.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
#[inline(always)]
unsafe fn on_declared_layout(obj: usize, word: u32) -> bool {
    (*(obj as *const ObjectHeader)).parent_class_id == word
}

/// A `%TypedArray%.prototype` method a folded call site runs when `Get`
/// selects it: its key, its position in the prototype's declaration
/// (`runtime_layouts::typed_array_method_position`, a constant) and the code
/// of its builtin function.
pub(crate) struct DeclaredMethod {
    key: &'static [u8],
    position: u32,
    code: *const u8,
}

/// `%TypedArray%.prototype.subarray`.
fn subarray_method() -> DeclaredMethod {
    const POSITION: u32 = crate::object::runtime_layouts::typed_array_method_position(
        crate::object::runtime_layouts::atom_hash(b"subarray"),
    );
    let thunk: extern "C" fn(
        *const crate::closure::ClosureHeader,
        crate::closure::JsThis,
        f64,
        f64,
        f64,
    ) -> f64 = super::typed_array_proto_thunks::ta_subarray_thunk;
    DeclaredMethod {
        key: b"subarray",
        position: POSITION,
        code: thunk as *const u8,
    }
}

/// The key list (its first `logical_key_count` slots) and the descriptor of
/// the ordinary prototype `obj` when its shape alone lists its own string
/// keys: no overflow table, no family layout keeping `key` outside the shape.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
#[inline(always)]
unsafe fn shape_keys(
    obj: usize,
    key: &[u8],
) -> Option<(super::KeySlots, usize, super::shapes::ShapeDescriptor)> {
    let obj = obj as *const ObjectHeader;
    // A family object answers from its descriptor (a word test for any
    // other object): not read here.
    if super::overflow::has_overflow(obj) || super::layout_desc::family_own_key(obj, key).is_some()
    {
        return None;
    }
    let d = super::shapes::object_shape_descriptor(obj)?;
    if d.keys == 0 {
        return Some((super::KeySlots::null(), 0, d));
    }
    let keys = d.keys as usize as *const crate::array::ArrayHeader;
    let (slots, len) = super::keys_array_dense_slots(keys);
    if slots.is_null() {
        return None;
    }
    let len = len.min(d.logical_key_count as usize);
    Some((slots, len, d))
}

/// Whether the key slot `slot` holds the string `bytes`.
#[inline(always)]
unsafe fn key_is(slot: f64, bytes: &[u8]) -> bool {
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(crate::JSValue::from_bits(slot.to_bits()), &mut sso)
        .is_some_and(|stored| crate::string::key_bytes_equal(stored, bytes))
}

/// Whether the born kind prototype `obj` holds exactly its declared keys
/// (`atoms`, its layout's `ATOMS`), each at its declared position: its own
/// keys are the declaration's, so a key the declaration lacks (the method
/// [`typed_array_method_position`] proved absent from every kind
/// declaration) is no own key of it. A deleted `constructor` or an added
/// key changes the count or a position and answers `false`.
///
/// [`typed_array_method_position`]: crate::object::runtime_layouts::typed_array_method_position
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
unsafe fn holds_declared_keys(
    obj: usize,
    atoms: &[crate::object::runtime_layouts::LayoutAtom],
    key: &[u8],
) -> bool {
    let Some((slots, len, d)) = shape_keys(obj, key) else {
        return false;
    };
    if d.logical_key_count as usize != atoms.len() || len != atoms.len() {
        return false;
    }
    atoms.iter().enumerate().all(|(i, &(atom, ..))| {
        crate::object::layout_desc::atom_bytes(atom)
            .is_some_and(|bytes| key_is(*slots.add(i), bytes))
    })
}

/// The value of the born `%TypedArray%.prototype` `obj` at `method`'s
/// declared position, when the key there is still `method`'s key as an own
/// data property: one key compare at a fixed position, no lookup. Own keys
/// are unique, so that value is `Get(obj, key)`. A deleted earlier key, an
/// accessor redefinition or an overflow answers `None`.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
unsafe fn declared_method_value(obj: usize, method: &DeclaredMethod) -> Option<u64> {
    let (slots, len, d) = shape_keys(obj, method.key)?;
    let pos = method.position;
    if pos as usize >= len || !key_is(*slots.add(pos as usize), method.key) {
        return None;
    }
    let keys = d.keys as usize as *const crate::array::ArrayHeader;
    if super::key_attrs::key_is_accessor_at(keys, pos) {
        return None;
    }
    let slot = super::key_attrs::key_storage_slot(keys, pos);
    let value = super::field_get_set::object_field_at_with_live(
        obj as *const ObjectHeader,
        slot,
        d.live_inline_slot_count,
    )
    .bits();
    (value != crate::value::TAG_HOLE).then_some(value)
}

/// The typed array `recv` when `Get(recv, method.key)` is `method`'s
/// `%TypedArray%.prototype` builtin, read from structure with each link's
/// declared layout (`runtime_layouts::typed_array_prototypes`). Link by link:
///
/// * `recv` has no own key and no `[[Prototype]]` of its own: its property
///   bag (`buffer::store`), if it has one, holds neither (it may hold the
///   view's internal keys, such as its materialized `ArrayBuffer`), and it is
///   not a Node `Buffer` (whose `[[Prototype]]` is `Buffer.prototype`); so its
///   prototype is its kind's intrinsic prototype;
/// * that prototype, unborn, holds its declaration, which lacks the key
///   (proven when `method.position` is evaluated) and links to
///   `%TypedArray%.prototype`; born, it holds exactly its declared keys at
///   their declared positions ([`holds_declared_keys`]) and links to
///   `%TypedArray%.prototype`;
/// * `%TypedArray%.prototype`, unborn, would be born holding the builtin at
///   the declared position; born, the key at that position is the method's,
///   as own data, and its value runs `method.code`
///   ([`declared_method_value`]).
///
/// No link is searched by name. GC leaf: it allocates nothing and runs no
/// code.
///
/// # Safety
/// `recv` is any NaN-boxed value.
unsafe fn declared_method_receiver(recv: f64, method: &DeclaredMethod) -> Option<TypedArrayCell> {
    let bits = recv.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    // A Node `Buffer` has a cell type of its own, which is not admitted.
    let cell = TypedArrayCell::admit(addr)?;
    let kind = cell.kind();
    let bag = crate::buffer::store::bag(addr);
    if !bag.is_null()
        && !crate::buffer::store::bag_lacks_each(
            bag,
            [method.key, crate::buffer::store::PROTOTYPE_KEY.as_bytes()],
        )
    {
        return None;
    }
    let ta_proto = typed_array_prototype();
    if let Some(kind_proto) = kind_prototype(kind) {
        let ta_proto = ta_proto?;
        let word = crate::object::runtime_layouts::typed_array_kind_prototype_word(kind)?;
        // On its declared layout, unwritten: its own keys are the declaration
        // (which lacks the key) and it links to `%TypedArray%.prototype`, the
        // one object carrying the serial the layout names. Else read it.
        if !on_declared_layout(kind_proto, word) {
            let atoms = crate::object::runtime_layouts::typed_array_kind_prototype_atoms(kind)?;
            if !holds_declared_keys(kind_proto, atoms, method.key)
                || prototype_link(kind_proto)? != POINTER_TAG | ta_proto as u64
            {
                return None;
            }
        }
    }
    let Some(ta_proto) = ta_proto else {
        return Some(cell);
    };
    if on_declared_layout(
        ta_proto,
        crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE::WORD,
    ) {
        // Every declared slot still holds its birth fill: the key at
        // `method.position` is the method's builtin (`typed_array_method_position`
        // proved the position from the declaration).
        return Some(cell);
    }
    let method_bits = declared_method_value(ta_proto, method)?;
    if method_bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let closure = (method_bits & POINTER_MASK) as *const crate::closure::ClosureHeader;
    let info = crate::closure::closure_info(closure)?;
    (info.code == method.code).then_some(cell)
}

/// `recv.subarray(begin, end)` at a site the compiler folded to the typed-array
/// view (a TypedArray-typed receiver): the view when `Get(recv, "subarray")`
/// is `%TypedArray%.prototype.subarray` ([`declared_method_receiver`]), else
/// `Call(Get(recv, "subarray"))` with the site's `argc` arguments (an own
/// `subarray`, one on its kind prototype or a relinked chain, a replaced
/// `%TypedArray%.prototype.subarray`).
///
/// # Safety
/// `recv`, `begin` and `end` are NaN-boxed values; `argc` is 0, 1 or 2.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_typed_array_subarray_call(
    recv: f64,
    begin: f64,
    end: f64,
    argc: i32,
) -> f64 {
    if let Some(cell) = declared_method_receiver(recv, &subarray_method()) {
        if let Some(view) = crate::typedarray_view::default_subarray(
            &cell,
            (argc >= 1).then_some(begin),
            (argc >= 2).then_some(end),
        ) {
            return crate::value::js_nanbox_pointer(view as i64);
        }
        let view = crate::typedarray_hook_slots::js_typed_array_subarray(
            cell.ptr(),
            i32::from(argc >= 1),
            begin,
            i32::from(argc >= 2),
            end,
        );
        return crate::value::js_nanbox_pointer(view as i64);
    }
    // Call(Get(recv, "subarray")): whatever the chain holds (an own
    // `subarray`, one on the kind prototype, a replaced
    // `%TypedArray%.prototype.subarray`) is called; the builtin continues by
    // name with `recv` and the arguments re-read (the `Get` may collect).
    let mut recv = recv;
    let mut args = [begin, end];
    let argc = argc.clamp(0, 2) as usize;
    if let Some(value) =
        super::builtin_proto::redirect_or_refresh(&mut recv, b"subarray", &mut args[..argc])
    {
        return value;
    }
    crate::object::js_native_call_method(
        recv,
        b"subarray".as_ptr() as *const i8,
        8,
        args.as_ptr(),
        argc,
    )
}

/// The bytes of `recv.subarray(begin, end)` when that call would only make a
/// view of them ([`crate::typedarray_view::default_subarray_bytes`]). For a
/// site that reads the view once and drops it. GC leaf: it allocates nothing
/// and runs no code.
///
/// # Safety
/// `recv`, `begin` and `end` are NaN-boxed values; `argc` is 0, 1 or 2.
pub(crate) unsafe fn subarray_call_bytes(
    recv: f64,
    begin: f64,
    end: f64,
    argc: i32,
) -> Option<(*const u8, usize)> {
    let cell = declared_method_receiver(recv, &subarray_method())?;
    crate::typedarray_view::default_subarray_bytes(
        &cell,
        (argc >= 1).then_some(begin),
        (argc >= 2).then_some(end),
    )
}

/// OrdinaryHasInstance(C, `value`) for `C` the realm's typed-array
/// constructor with instance class id `class_id`, whose `prototype` (not
/// writable, not configurable) is its kind's intrinsic prototype `P`, when
/// `value` is a typed array on its default chain `K.prototype`,
/// `%TypedArray%.prototype`, ...:
///
/// the chain is walked link by link from `K.prototype` while each hop is a
/// kind prototype or `%TypedArray%.prototype` (intrinsics whose link the
/// realm records, relinked or not): `P` met is `true`; `%Object.prototype%`
/// (whose `[[Prototype]]` is immutably null) or null met is `false`.
///
/// `None` for every other value or chain. Reads no property and runs no code.
///
/// # Safety
/// `value` is any NaN-boxed value.
pub(crate) unsafe fn typed_array_has_instance(value: f64, class_id: u32) -> Option<bool> {
    let first = crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY;
    let last = crate::typedarray_hook_slots::CLASS_ID_FLOAT16_ARRAY;
    if !(first..=last).contains(&class_id) {
        return None;
    }
    let bits = value.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let (_, kind_proto) = default_chain((bits & POINTER_MASK) as usize)?;
    let target = kind_prototype((class_id - first) as u8)?;
    // The chain from `K.prototype`, link by link, while each hop is one of the
    // intrinsics whose link the realm records (a kind prototype or
    // `%TypedArray%.prototype`, relinked or not); `%Object.prototype%`'s
    // `[[Prototype]]` is immutably null. A hop elsewhere is the complete walk's.
    let ta_proto = typed_array_prototype()?;
    let object_proto = crate::array::object_prototype_addr_if_resolved();
    let mut hop = kind_proto;
    for step in 0..16 {
        if hop == target {
            return Some(true);
        }
        if object_proto != 0 && hop == object_proto {
            return Some(false);
        }
        // The first hop is the value's own kind prototype.
        if step != 0 && hop != ta_proto && !is_kind_prototype(hop) {
            return None;
        }
        let link = prototype_link(hop)?;
        if link == crate::value::TAG_NULL {
            return Some(false);
        }
        if link & !POINTER_MASK != POINTER_TAG {
            return None;
        }
        hop = (link & POINTER_MASK) as usize;
    }
    None
}

/// Is `addr` one of the realm's typed-array kind prototypes?
fn is_kind_prototype(addr: usize) -> bool {
    use crate::typedarray as k;
    [
        k::KIND_INT8,
        k::KIND_UINT8,
        k::KIND_UINT8_CLAMPED,
        k::KIND_INT16,
        k::KIND_UINT16,
        k::KIND_INT32,
        k::KIND_UINT32,
        k::KIND_FLOAT16,
        k::KIND_FLOAT32,
        k::KIND_FLOAT64,
        k::KIND_BIGINT64,
        k::KIND_BIGUINT64,
    ]
    .into_iter()
    .any(|kind| kind_prototype(kind) == Some(addr))
}

/// [`typed_array_has_instance`] for every value a typed-array constructor
/// meets in practice, answered from structure (`P`, its kind's intrinsic
/// prototype, is a typed-array prototype: no other object is it):
///
/// * a primitive: OrdinaryHasInstance step 3, `false`;
/// * a typed array on its default chain: [`typed_array_has_instance`];
/// * an Array with no recorded `[[Prototype]]`: its chain is
///   `%Array.prototype%` (a locked intrinsic, never relinked) and
///   `%Object.prototype%` (immutably null-linked), neither `P`: `false`;
/// * a plain record (no class surface) whose shape names the realm's
///   `%Object.prototype%` and which records no other link: `false`.
///
/// `None` for every other value (a proxy, a class instance, a relinked
/// object, a function): the complete operation answers.
///
/// # Safety
/// `value` is any NaN-boxed value.
pub(crate) unsafe fn typed_array_constructor_has_instance(
    value: f64,
    class_id: u32,
) -> Option<bool> {
    let first = crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY;
    let last = crate::typedarray_hook_slots::CLASS_ID_FLOAT16_ARRAY;
    if !(first..=last).contains(&class_id) {
        return None;
    }
    let bits = value.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        // No heap pointer: a Number, a boolean, nullish, a short string, an
        // INT32 word (a class reference is a function: refused below by
        // its tag, never answered here).
        let js = crate::JSValue::from_bits(bits);
        return (js.is_number() && bits >> 48 != 0
            || js.is_bool()
            || js.is_null()
            || js.is_undefined()
            || js.is_short_string())
        .then_some(false);
    }
    let addr = (bits & POINTER_MASK) as usize;
    if let Some(answer) = typed_array_has_instance(value, class_id) {
        return Some(answer);
    }
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    if crate::gc_type_is_array!(header.obj_type) {
        return super::prototype_chain::object_static_prototype(addr)
            .is_none()
            .then_some(false);
    }
    if crate::gc_type_is_object!(header.obj_type) {
        let obj = addr as *const ObjectHeader;
        let record = super::shapes::object_shape_record(obj)?;
        return (record.kind_is(super::shapes::ShapeObjectKind::Ordinary)
            || record.kind_is(super::shapes::ShapeObjectKind::OrdinaryIndexed))
        .then_some(())
        .filter(|_| {
            record.proto_id() == super::shapes::PROTO_ID_DEFAULT
                && super::shapes::object_prototype_word(obj as *mut ObjectHeader) == 0
                && super::shapes::object_is_plain_record(obj)
        })
        .map(|_| false);
    }
    None
}

/// `recv.set(source, offset)` at a site the compiler folded to the typed-array
/// copy (an Array- or TypedArray-typed receiver): the copy when
/// `Get(recv, "set")` is `%TypedArray%.prototype.set` ([`builtin_set_receiver`]),
/// else the ordinary method call of whatever `Get(recv, "set")` is, with the
/// site's `argc` arguments (a user `set` on the receiver, its kind prototype
/// or a relinked chain; on an Array, the missing method's TypeError).
///
/// # Safety
/// `recv`, `source` and `offset` are NaN-boxed values; `argc` is 0, 1 or 2.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_typed_array_set_call(
    recv: f64,
    source: f64,
    offset: f64,
    argc: i32,
) -> f64 {
    if let Some(ta) = builtin_set_receiver(recv) {
        let offset = if argc > 1 { offset } else { 0.0 };
        return crate::typedarray_hook_slots::js_typed_array_set_from(ta, source, offset);
    }
    let args = [source, offset];
    crate::object::js_native_call_method(
        recv,
        b"set".as_ptr() as *const i8,
        3,
        args.as_ptr(),
        argc.clamp(0, 2) as usize,
    )
}

#[cfg(test)]
#[path = "typed_array_member_call_tests.rs"]
mod member_call_tests;
