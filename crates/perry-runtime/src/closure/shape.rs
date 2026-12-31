//! Every function object carries a real ShapeId (the every-receiver-shape
//! lane, stage 1).
//!
//! A closure's word at payload +4 — the same word an `ObjectHeader` keeps its
//! ShapeId in — names:
//!
//! * [`ShapeObjectKind::Function`] with the prototype its body kind implies
//!   (`Function.prototype`, `%AsyncFunction.prototype%`,
//!   `%GeneratorFunction.prototype%`, `%AsyncGeneratorFunction.prototype%`),
//!   while the closure's own properties are exactly the intrinsic ones
//!   (`name`, `length`, `prototype`) and nothing recorded a [[Prototype]];
//! * [`ShapeObjectKind::FunctionDictionary`] once anything else was installed:
//!   the answer then lives on the object (its side tables), exactly as a
//!   dictionary-mode `ObjectHeader`'s does.
//!
//! Both are minted in the exotic band (`shapes::EXOTIC_SHAPE_ID_BASE`), which
//! no own-inline-slot site word accepts, so no emitted cache can ever load
//! `closure + 16 + 8*slot` as if it were an object slot.
//!
//! The transition is one-way and happens at the funnels that change what a
//! closure answers: an own-property install (`closure_set_dynamic_prop`), a
//! delete, an accessor/descriptor install, a recorded [[Prototype]]. The kind
//! of a cell is its GC type byte — never a magic word in its payload.
use super::ClosureHeader;
use crate::codegen_abi::LayoutWord;
#[cfg(test)]
use crate::codegen_abi::ShapeId;
use crate::object::shapes::{self, ShapeObjectKind};

pub(crate) use perry_abi::intrinsic_serials::{
    INTRINSIC_SERIAL_ARRAY_PROTOTYPE, INTRINSIC_SERIAL_ASYNC_FUNCTION,
    INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION, INTRINSIC_SERIAL_CLASS_CONSTRUCTOR_MARKER,
    INTRINSIC_SERIAL_DATA_VIEW_PROTOTYPE, INTRINSIC_SERIAL_DUPLEX_PROTOTYPE,
    INTRINSIC_SERIAL_EVENT_EMITTER_PROTOTYPE, INTRINSIC_SERIAL_FUNCTION,
    INTRINSIC_SERIAL_GENERATOR_FUNCTION, INTRINSIC_SERIAL_HTTP_SERVER_PROTOTYPE,
    INTRINSIC_SERIAL_IMMEDIATE, INTRINSIC_SERIAL_INCOMING_MESSAGE_PROTOTYPE,
    INTRINSIC_SERIAL_NATIVE_CTOR_DUPLEX, INTRINSIC_SERIAL_NATIVE_CTOR_EVENT_EMITTER,
    INTRINSIC_SERIAL_NATIVE_CTOR_INCOMING_MESSAGE, INTRINSIC_SERIAL_NATIVE_CTOR_OUTGOING_MESSAGE,
    INTRINSIC_SERIAL_NATIVE_CTOR_PASSTHROUGH, INTRINSIC_SERIAL_NATIVE_CTOR_READABLE,
    INTRINSIC_SERIAL_NATIVE_CTOR_SERVER_RESPONSE, INTRINSIC_SERIAL_NATIVE_CTOR_STREAM,
    INTRINSIC_SERIAL_NATIVE_CTOR_TRANSFORM, INTRINSIC_SERIAL_NATIVE_CTOR_WRITABLE,
    INTRINSIC_SERIAL_OUTGOING_MESSAGE_PROTOTYPE, INTRINSIC_SERIAL_PASSTHROUGH_PROTOTYPE,
    INTRINSIC_SERIAL_READABLE_PROTOTYPE, INTRINSIC_SERIAL_READABLE_STATE,
    INTRINSIC_SERIAL_SERVER_RESPONSE_PROTOTYPE, INTRINSIC_SERIAL_STREAM_PROTOTYPE,
    INTRINSIC_SERIAL_TIMEOUT, INTRINSIC_SERIAL_TRANSFORM_PROTOTYPE,
    INTRINSIC_SERIAL_TYPED_ARRAY_PROTOTYPE, INTRINSIC_SERIAL_URL,
    INTRINSIC_SERIAL_URL_SEARCH_PARAMS, INTRINSIC_SERIAL_WRITABLE_PROTOTYPE,
    INTRINSIC_SERIAL_WRITABLE_STATE,
};

pub(crate) use perry_abi::FunctionProtoKind;

crate::perry_thread_local! {
    pub(crate) static FUNCTION_PROTOTYPE_SLOT: std::sync::atomic::AtomicI64 =
        const { std::sync::atomic::AtomicI64::new(0) };
}

/// This agent's `Function.prototype` — the object the base Function
/// ShapeId's `proto_id` names — published when the global table populates it.
/// A GC pointer in a static: scanned (kept alive AND rewritten on a move) by
/// [`scan_function_prototype_roots_mut`], registered from
/// `object::scan_object_cache_roots_mut`.
pub(crate) static FUNCTION_PROTOTYPE_PTR: crate::object::RealmAtomicI64<FUNCTION_PROTOTYPE_SLOT> =
    crate::object::RealmAtomicI64::new(&FUNCTION_PROTOTYPE_SLOT);

/// This realm's `%Function.prototype%`, birthing the Function family alone
/// (`ensure_function_intrinsics`, never the realm global) when none exists yet. For a read that continues ON that
/// object: a function's [[Prototype]] exists as soon as the function does,
/// whether or not code has named it yet. [`FUNCTION_PROTOTYPE_PTR`] alone is
/// 0 until then and answers only "has anything been installed there".
/// Allocates on the first call: callers root what they hold across it.
pub(crate) fn function_prototype_ptr_materialized() -> usize {
    let proto = FUNCTION_PROTOTYPE_PTR.load(std::sync::atomic::Ordering::Acquire);
    if proto != 0 {
        return proto as usize;
    }
    crate::object::ensure_function_intrinsics() as usize
}

/// GC root for [`FUNCTION_PROTOTYPE_PTR`].
pub(crate) fn scan_function_prototype_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    FUNCTION_PROTOTYPE_PTR.with_slot(|slot| {
        visitor.visit_atomic_i64_slot(
            slot,
            std::sync::atomic::Ordering::Acquire,
            std::sync::atomic::Ordering::Release,
        );
    });
}

/// The attribute summary a Function shape publishes. Its keys are not in a
/// shared keys array, so the summary cannot be derived from them: the base
/// shape describes the intrinsic `name`/`length`/`prototype`, none of which is
/// a default (writable, enumerable, configurable) data property, and a
/// FunctionDictionary shape may describe accessors too. Reporting them keeps
/// every summary-first reader from treating a function as all-default.
pub(crate) fn function_shape_summary(kind: ShapeObjectKind) -> u8 {
    use crate::object::key_attrs::{
        SUMMARY_ACCESSOR, SUMMARY_NON_CONFIGURABLE, SUMMARY_NON_ENUMERABLE, SUMMARY_NON_WRITABLE,
    };
    let intrinsic = SUMMARY_NON_WRITABLE | SUMMARY_NON_ENUMERABLE | SUMMARY_NON_CONFIGURABLE;
    match kind {
        ShapeObjectKind::FunctionDictionary => intrinsic | SUMMARY_ACCESSOR,
        _ => intrinsic,
    }
}

/// The position of `length` among a function family record's info keys (`length`, `name`).
pub(crate) const FAMILY_LENGTH_POS: u32 = 0;
/// The position of `prototype` in a constructing family's record (after the
/// info keys): writable, non-enumerable, non-configurable; its value is the
/// object the materialize point creates on the first read (the hole until then).
/// It is the function's first own slot. A generator's second own slot holds
/// its original prototype (`props::original_prototype_slot`), which the
/// record does not list: it is no key.
pub(crate) const FAMILY_PROTOTYPE_POS: u32 = 2;

/// Does family row `index` list `prototype`? Constructing plain functions
/// (row 0) and generators (rows 2, 3) do; async functions, the dictionary,
/// bound layouts, the class row (its bag holds it) and the non-constructing
/// plain family do not.
pub(crate) const fn family_lists_prototype(index: u32) -> bool {
    matches!(index, 0 | 2 | 3)
}

/// Immutable intrinsic facts seeded in the shape table at agent creation.
/// Index 0..3 names the four body kinds, 4 the dictionary, 5..7 the
/// resolved bound layouts, and 8 the sticky class-constructor layout.
pub(crate) fn intrinsic_shapes() -> impl Iterator<Item = (u32, ShapeObjectKind, u64, u8)> {
    use ShapeObjectKind::*;
    let rows: [(ShapeObjectKind, u64); crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize] = [
        (Function, INTRINSIC_SERIAL_FUNCTION),
        (Function, INTRINSIC_SERIAL_ASYNC_FUNCTION),
        (Function, INTRINSIC_SERIAL_GENERATOR_FUNCTION),
        (Function, INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION),
        (FunctionDictionary, shapes::PROTO_ID_PER_OBJECT),
        (FunctionBoundCall, INTRINSIC_SERIAL_FUNCTION),
        (FunctionBoundApply, INTRINSIC_SERIAL_FUNCTION),
        (FunctionBound, INTRINSIC_SERIAL_FUNCTION),
        (
            FunctionDictionary,
            INTRINSIC_SERIAL_CLASS_CONSTRUCTOR_MARKER,
        ),
        // 9: plain bodies that cannot construct (no `prototype`).
        (Function, INTRINSIC_SERIAL_FUNCTION),
    ];
    rows.into_iter()
        .enumerate()
        .map(|(index, (kind, proto))| (base_slot(index), kind, proto, function_shape_summary(kind)))
}

#[inline(always)]
fn base_slot(index: usize) -> u32 {
    if index == 4 {
        crate::codegen_abi::FUNCTION_DICTIONARY_SHAPE
    } else {
        crate::codegen_abi::FUNCTION_SHAPE_BASE + index as u32
    }
}

/// The base ShapeId for a closure of `kind`'s bodies.
#[inline]
pub(crate) fn function_base_shape(kind: FunctionProtoKind) -> LayoutWord {
    LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(
        kind as u32,
    ))
}

/// The shared FunctionDictionary ShapeId: "ask the object".
#[inline]
pub(crate) fn function_dictionary_shape() -> LayoutWord {
    LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(4))
}

/// The ShapeId of every class function object (`object::class_value`): its
/// kind is a shape fact. Dictionary-kind ("ask the object": statics, the
/// recorded [[Prototype]], accessors live on the object) and STICKY — no
/// own-property transition moves a class function object off it, so a site
/// that compares ShapeIds tells a class constructor from any other function
/// with that one compare.
#[inline]
pub(crate) fn function_class_shape() -> LayoutWord {
    LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(8))
}

/// Is `info` the class function object info — i.e. is a closure carrying it a
/// class function object? Equivalent to its ShapeId being
/// [`function_class_shape`] (both are set at mint and never change); used on
/// hot paths where the shape id would need a thread-local read.
#[inline(always)]
pub(crate) fn is_class_info(info: *const super::JsFunctionInfo) -> bool {
    std::ptr::eq(info, &crate::object::class_value::CLASS_CONSTRUCTOR_INFO)
}

/// Ordinary bound layout, including inline partial arguments.
#[inline(always)]
pub(crate) fn function_bound_shape() -> LayoutWord {
    LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(7))
}

/// The ShapeId a fresh closure of the body `info` describes is born with.
#[inline]
pub(crate) fn birth_shape_for_body(info: *const super::JsFunctionInfo) -> LayoutWord {
    // Only the bound-function sentinel can carry the resolved layouts.
    // Ordinary bodies need one code admission, not both layout comparisons.
    if unsafe { info.as_ref() }.is_some_and(|body| body.code == super::BOUND_FUNCTION_FUNC_PTR) {
        if std::ptr::eq(info, &super::dispatch::bound_intrinsic::CALL_INFO) {
            return LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(5));
        }
        if std::ptr::eq(info, &super::dispatch::bound_intrinsic::APPLY_INFO) {
            return LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(6));
        }
        return LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(7));
    }
    // SAFETY: a non-null info is a static one (the allocation entries' contract).
    let kind = match unsafe { info.as_ref() } {
        Some(info) => FunctionProtoKind::of_flags(info.flags),
        // A function object with no body: every call through it is refused
        // (`get_valid_info` answers null), and it has the plain Function shape.
        None => FunctionProtoKind::Function,
    };
    if matches!(kind, FunctionProtoKind::Function)
        && unsafe { info.as_ref() }
            .is_some_and(|body| body.flags & (super::FN_ARROW | super::FN_NON_CONSTRUCTOR) != 0)
    {
        return function_non_constructor_shape();
    }
    function_base_shape(kind)
}

/// The family word of plain bodies that cannot construct.
#[inline(always)]
pub(crate) fn function_non_constructor_shape() -> LayoutWord {
    LayoutWord(crate::codegen_abi::intrinsic_function_layout_word(
        crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX,
    ))
}

/// Is `id` one of the two plain-body family words (constructing or not)?
#[inline(always)]
pub(crate) fn is_plain_base_shape(id: LayoutWord) -> bool {
    id == function_base_shape(FunctionProtoKind::Function) || id == function_non_constructor_shape()
}

/// The family rows whose word is the whole shape of a compiled body's
/// function object: the constructing plain family (0), async (1),
/// generator (2), async generator (3) and the non-constructing plain family
/// (arrows and methods). On such a word the family record lists every own
/// key (`length`, `name`, a constructing family's `prototype`) and names the
/// [[Prototype]]: an own key added, redefined or deleted moves the function
/// to a keyed or dictionary word (`refresh_closure_shape`). The dictionary
/// (4), bound (5-7) and class (8) rows answer from the object.
const COMPILED_FAMILY_ROWS: u32 = 0b1111 | 1 << crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX;

/// Is `word` one of the [`COMPILED_FAMILY_ROWS`] words?
#[inline(always)]
pub(crate) fn is_compiled_family_word(word: u32) -> bool {
    let row = word.wrapping_sub(crate::codegen_abi::FUNCTION_LAYOUT_WORD);
    row <= crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX && COMPILED_FAMILY_ROWS >> row & 1 != 0
}

/// The bound family rows: `call` (5), `apply` (6) and every other bound
/// function (7). Only a bound body (`BOUND_FUNCTION_FUNC_PTR`) is born on
/// them ([`birth_shape_for_body`]). On such a word the record's `length` and
/// `name` are the function's whole own shape and the record names its
/// [[Prototype]]: an own key added, defined or deleted (the lazy `"bound "`
/// name too) or a target [[Prototype]] other than `%Function.prototype%`
/// moves it to a keyed, dictionary or linked word (`refresh_closure_shape`,
/// `closure_link_on_shape`).
const BOUND_FAMILY_ROWS: u32 = 0b111 << 5;

/// The family rows whose record is the receiver's whole own shape: the
/// [`COMPILED_FAMILY_ROWS`] and the [`BOUND_FAMILY_ROWS`].
const OWN_FAMILY_ROWS: u32 = COMPILED_FAMILY_ROWS | BOUND_FAMILY_ROWS;

/// Is `word` one of the [`OWN_FAMILY_ROWS`] words?
#[inline(always)]
pub(crate) fn is_own_family_word(word: u32) -> bool {
    let row = word.wrapping_sub(crate::codegen_abi::FUNCTION_LAYOUT_WORD);
    row <= crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX && OWN_FAMILY_ROWS >> row & 1 != 0
}

/// Is `word` one of the [`BOUND_FAMILY_ROWS`] words?
#[inline(always)]
pub(crate) fn is_bound_family_word(word: u32) -> bool {
    word.wrapping_sub(crate::codegen_abi::FUNCTION_LAYOUT_WORD + 5) < 3
}

/// Is `closure` a bound function on its family word
/// ([`is_bound_family_word`])? Its own keys are its family record's
/// (`length` from its captures, `name`), its [[Prototype]] the record's;
/// its bag holds no key.
///
/// # Safety
/// `closure` is a live closure cell.
#[inline(always)]
pub(crate) unsafe fn closure_on_bound_family(closure: *const ClosureHeader) -> bool {
    let on = is_bound_family_word((*closure).shape_id.0);
    debug_assert!(
        !on || (!(*closure).info.is_null()
            && (*(*closure).info).code == super::BOUND_FUNCTION_FUNC_PTR
            && ((*closure).props.is_null()
                || crate::object::object_keys((*closure).props).count() == 0)),
        "only a bound body without own bag keys sits on a bound family word"
    );
    on
}

/// Is `closure` a compiled body's function object on its family word
/// ([`is_compiled_family_word`], `FN_COMPILED_BODY`: never a builtin, bound,
/// native-module or class function)? Its own keys are its family record's,
/// with values from its info and its `prototype` slot; its bag holds no key.
///
/// # Safety
/// `closure` is a live closure cell.
#[inline(always)]
pub(crate) unsafe fn closure_on_compiled_family(closure: *const ClosureHeader) -> bool {
    is_compiled_family_word((*closure).shape_id.0) && compiled_body_on_family(closure)
}

/// The body half of [`closure_on_compiled_family`], for a caller that
/// already knows `closure` sits on an own family word
/// ([`is_own_family_word`]): is its body compiled (`FN_COMPILED_BODY`)?
///
/// # Safety
/// `closure` is a live closure cell.
#[inline(always)]
pub(crate) unsafe fn compiled_body_on_family(closure: *const ClosureHeader) -> bool {
    let info = (*closure).info;
    let on = !info.is_null() && (*info).flags & crate::codegen_abi::FN_COMPILED_BODY != 0;
    debug_assert!(
        !on || (*closure).props.is_null()
            || crate::object::object_keys((*closure).props).count() == 0,
        "a function on its family word has no key in its bag"
    );
    on
}

/// The base word of `closure`: its body's birth word, or the non-constructing
/// family for a builtin the runtime marked non-constructable.
///
/// # Safety
/// `closure` is a live closure cell.
pub(crate) unsafe fn closure_base_shape(closure: *const ClosureHeader) -> LayoutWord {
    let base = birth_shape_for_body((*closure).info);
    if base == function_base_shape(FunctionProtoKind::Function)
        && (*crate::gc::header_from_trusted_user_ptr(closure.cast()))._reserved
            & crate::gc::GC_CLOSURE_NON_CONSTRUCTABLE
            != 0
    {
        return function_non_constructor_shape();
    }
    base
}

/// Is `closure` on a DESCRIBED Function shape (base or keyed, any body
/// kind) — i.e. not FunctionDictionary? Such a closure has no accessor, no
/// symbol key and no delete marker, and its shape names its [[Prototype]]
/// (its body kind's intrinsic, or a link: [`closure_on_base_identity`]).
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline]
pub(crate) unsafe fn closure_on_base_shape(closure: *const ClosureHeader) -> bool {
    // A closure's word is a base Function id or the one FunctionDictionary
    // id (the only transition this stage makes), so one compare answers it.
    let id = (*closure).shape_id;
    debug_assert!(
        id == function_dictionary_shape()
            || id == function_class_shape()
            || shapes::shape_object_kind_for_word(id)
                .is_some_and(ShapeObjectKind::is_function_layout),
        "a closure carries a Function, FunctionDictionary or class shape: {id:#x}"
    );
    // The class shape is sticky and implies the class info,
    // so the info-pointer compare (a link-time constant, no thread-local
    // read) excludes it for free on this hot path.
    id != function_dictionary_shape() && !is_class_info((*closure).info)
}

/// Is `closure` on a described Function shape that names its body kind's
/// intrinsic [[Prototype]] (no link moved it)?
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline]
pub(crate) unsafe fn closure_on_base_identity(closure: *const ClosureHeader) -> bool {
    closure_on_base_shape(closure)
        && shapes::shape_proto_id((*closure).shape_id) == Some(base_identity(closure))
}

/// Is `closure` on a described Function shape of a plain function body: its
/// own properties are its bag plus the synthesized intrinsic ones, and its
/// [[Prototype]] is its shape's identity (`%Function.prototype%` until a
/// link)? Not FunctionDictionary, a class constructor, a bound function or
/// method (whose reads have their own dispatch), or an async or generator
/// body (another intrinsic prototype).
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline(always)]
pub(crate) unsafe fn closure_on_plain_function_shape(closure: *const ClosureHeader) -> bool {
    let info = (*closure).info;
    if info.is_null() || (*closure).shape_id == function_dictionary_shape() || is_class_info(info) {
        return false;
    }
    let code = (*info).code;
    code != super::BOUND_FUNCTION_FUNC_PTR
        && code != super::BOUND_METHOD_FUNC_PTR
        && (*info).flags & (super::FN_ASYNC | super::FN_GENERATOR | super::FN_ASYNC_GENERATOR) == 0
}

/// Record that `closure` now answers something its base shape does not:
/// a non-intrinsic own property, a delete, a descriptor, or a recorded
/// [[Prototype]]. Idempotent; the ShapeId word is not a pointer, so the
/// store needs no barrier.
///
/// # Safety
/// `closure` is a live `GC_TYPE_CLOSURE` cell (forwarding already resolved).
#[inline]
pub(crate) unsafe fn closure_become_dictionary(closure: *mut ClosureHeader) {
    // A sealed native constructor's own bag also describes its parent
    // link. Accessors, symbols, deletes and relinks all reach this funnel,
    // including constructors already on FunctionDictionary.
    super::props::note_write(
        closure as usize,
        crate::object::builtin_proto::Mutation::Publication,
        "function own state",
    );
    let dict = function_dictionary_shape();
    let id = (*closure).shape_id;
    // A class function object keeps its (sticky, dictionary-kind) class shape.
    if id != dict && !is_class_info((*closure).info) {
        // FunctionDictionary answers nothing about the function's
        // [[Prototype]] ("ask the object"): a link its described shape named
        // moves into the function's own record, as an ordinary dictionary
        // receiver's lives in its own record.
        if let Some(bits) = described_link_bits(closure) {
            super::props::state_set_prototype(closure as usize, bits);
        }
        // GC_STORE_AUDIT(POINTER_FREE): a ShapeId, never a heap reference.
        (*closure).shape_id = dict;
    }
}

/// Recompute the closure's ShapeId from its own-property bag after a string
/// key was added or removed: the base Function shape of its body kind while
/// the bag is empty; a KEYED Function shape (the bag's keys, count and inline
/// bound, this body kind's prototype) while the bag is an ordinary tombstone-
/// free object; FunctionDictionary otherwise. FunctionDictionary is sticky —
/// it keeps fast paths conservative for accessors, symbol keys, recorded
/// prototypes and delete markers. Property attributes remain in the bag.
///
/// Keyed Function records are pinned (`RECORD_FLAG_EXTERNAL_CARRIER`): a
/// closure is not a shape carrier the collector notes, so its record must not
/// be pruned while the closure lives. They are canonical per facts, so the
/// set is bounded by the program's distinct function key lists.
pub(crate) fn refresh_closure_shape(ptr: usize) {
    unsafe {
        let closure = ptr as *mut ClosureHeader;
        if (*closure).shape_id == function_dictionary_shape() || is_class_info((*closure).info) {
            return;
        }
        // The link is carried: a described shape names the function's
        // [[Prototype]] identity (its body kind's intrinsic until a link).
        refresh_closure_shape_as(ptr, None);
    }
}

/// The [[Prototype]] identity of the base shape `closure` is born on: its
/// body kind's intrinsic (`%Function.prototype%`, ...), by reserved serial.
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline]
pub(crate) unsafe fn base_identity(closure: *const ClosureHeader) -> u64 {
    base_identity_of(closure_base_shape(closure))
}

/// [`base_identity`] of the base shape `base`: the four body-kind words
/// (`function_base_shape`) name the reserved serials in kind order, with no
/// record read; a bound body's word answers from its record.
#[inline]
fn base_identity_of(base: LayoutWord) -> u64 {
    let kind = base
        .0
        .wrapping_sub(function_base_shape(FunctionProtoKind::Function).0);
    let id = if kind <= FunctionProtoKind::AsyncGenerator as u32 {
        INTRINSIC_SERIAL_FUNCTION + kind as u64
    } else {
        shapes::shape_proto_id(base).unwrap_or(INTRINSIC_SERIAL_FUNCTION)
    };
    debug_assert_eq!(Some(id), shapes::shape_proto_id(base).or(Some(id)));
    id
}

/// The linked [[Prototype]] bits a DESCRIBED (non-dictionary, non-class)
/// function's shape names, when a link moved it off its base identity:
/// `TAG_NULL`, or the identity's prototype word. `None` on its base identity
/// (nothing linked), for a dictionary or class shape, or an identity with no
/// word.
///
/// # Safety
/// `closure` is a proven, live closure cell.
pub(crate) unsafe fn described_link_bits(closure: *const ClosureHeader) -> Option<u64> {
    let id = (*closure).shape_id;
    if id == function_dictionary_shape() || is_class_info((*closure).info) {
        return None;
    }
    // The base shape names the base identity: one compare, no record read.
    let base = closure_base_shape(closure);
    if id == base {
        return None;
    }
    let pid = shapes::shape_proto_id(id)?;
    if pid == base_identity_of(base) {
        return None;
    }
    if pid == shapes::PROTO_ID_NULL {
        return Some(crate::value::TAG_NULL);
    }
    let word = shapes::identity_prototype_word(pid);
    (word != 0).then_some(word)
}

/// Link a DESCRIBED function to `proto_bits` (`Object.setPrototypeOf(fn, p)`,
/// a pointer or null) on its shape: the prototype gets its stable serial, as
/// the ordinary link funnel gives it, and the function moves to the Function
/// shape of its own keys with that identity. False, with nothing done, when
/// the function must keep the link in its own record instead: a dictionary
/// or class shape, internal state, or a prototype with no stable identity.
///
/// # Safety
/// `ptr` is a proven, live closure cell; `proto_bits` is a pointer or
/// `TAG_NULL`.
pub(crate) unsafe fn closure_link_on_shape(ptr: usize, proto_bits: u64) -> bool {
    let closure = ptr as *mut ClosureHeader;
    if (*closure).shape_id == function_dictionary_shape()
        || is_class_info((*closure).info)
        || super::props::has_state(ptr)
    {
        return false;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let value = crate::value::JSValue::from_bits(proto_bits);
    if value.is_pointer() {
        let addr = value.as_pointer::<u8>() as usize;
        if crate::object::proto_validity::mark_object_as_prototype(addr).is_none() {
            return false;
        }
    } else if proto_bits != crate::value::TAG_NULL {
        return false;
    }
    let Some(proto_id) = shapes::stable_function_link_identity(proto_bits) else {
        return false;
    };
    shapes::write_identity_word(proto_id, proto_bits);
    super::props::note_write(
        closure as usize,
        crate::object::builtin_proto::Mutation::Relink,
        "function own state",
    );
    refresh_closure_shape_as(ptr, Some(proto_id));
    true
}

/// [`refresh_closure_shape`] naming `link` as the function's [[Prototype]]
/// identity, or (`None`) carrying the identity its current shape names: its
/// body kind's intrinsic on the base shape, else the current descriptor's,
/// read once with the canonical check below.
///
/// # Safety
/// `ptr` is a proven, live, described closure cell.
unsafe fn refresh_closure_shape_as(ptr: usize, link: Option<u64>) {
    let closure = ptr as *mut ClosureHeader;
    if super::props::has_state(ptr) {
        closure_become_dictionary(closure);
        return;
    }
    let base = closure_base_shape(closure);
    let current = (*closure).shape_id;
    let current_desc = if current != base {
        shapes::shape_descriptor_of_receiver(current.0)
    } else {
        None
    };
    let proto_id = link.unwrap_or_else(|| {
        current_desc
            .as_ref()
            .map_or_else(|| base_identity_of(base), |f| f.proto_id)
    });
    let base_kind = || shapes::shape_object_kind_for_word(base).unwrap();
    let mint =
        |keys: crate::object::ObjectKeys, logical: u32, live: u32, facts: shapes::ReceiverFacts| {
            let id = shapes::publish_shape_result(shapes::shape_descriptor_ensure_with_generation(
                keys,
                logical,
                live,
                0,
                base_kind(),
                proto_id,
                facts,
            ));
            shapes::note_external_carrier_of_word(id.0);
            id
        };
    // No own key beyond the intrinsic ones: the base shape on the base
    // identity, else the keyless shape naming the link.
    let keyless = || -> LayoutWord {
        if base_identity_of(base) == proto_id {
            return base;
        }
        if current_desc.as_ref().is_some_and(|f| {
            f.keys == 0
                && f.semantic_generation == 0
                && f.proto_id == proto_id
                && f.object_kind == base_kind()
        }) {
            return current;
        }
        mint(
            crate::object::ObjectKeys::NONE,
            0,
            0,
            shapes::ReceiverFacts::summary(function_shape_summary(ShapeObjectKind::Function)),
        )
    };
    let next = match super::props::store_shape(ptr) {
        super::props::StoreShape::NoStore => keyless(),
        super::props::StoreShape::Store(d) => match d {
            Some(d)
                if d.object_kind.is_ordinary_layout()
                    && d.hole_count == 0
                    && d.semantic_generation == 0 =>
            {
                if d.logical_key_count == 0 {
                    keyless()
                } else {
                    // The keyed id is canonical in exactly these inputs:
                    // when the closure already carries the id they name
                    // (a value store, an attribute edit that changed
                    // nothing), there is nothing to mint.
                    if current_desc.as_ref().is_some_and(|f| {
                        f.keys == d.keys
                            && f.logical_key_count == d.logical_key_count
                            && f.live_inline_slot_count == d.live_inline_slot_count
                            && f.semantic_generation == 0
                            && f.proto_id == proto_id
                            && f.brands() == d.brands()
                            && f.object_kind == base_kind()
                    }) {
                        return;
                    }
                    mint(
                        d.keys_view(),
                        d.logical_key_count,
                        d.live_inline_slot_count,
                        // The bag's brands are the closure's (#11791).
                        shapes::ReceiverFacts::of_descriptor(
                            &d,
                            function_shape_summary(ShapeObjectKind::Function),
                        ),
                    )
                }
            }
            _ => function_dictionary_shape(),
        },
    };
    // GC_STORE_AUDIT(POINTER_FREE): a ShapeId, never a heap reference.
    (*closure).shape_id = next;
    shapes::log_stamped_shape_keys(next.0);
}

crate::perry_thread_local! {
    /// The shape of the last function that got its bag of the once wrapper
    /// layout, and the shape it had before.
    static ONCE_WRAPPER_SHAPE: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// [`refresh_closure_shape`] of a fresh function whose bag was born on
/// `STREAM_ONCE_WRAPPER`: every such function of one body kind has one shape.
/// The mint holds a shape for the agent's life, so its word stays valid.
///
/// # Safety
/// `ptr` is a live closure without own state, its bag on that layout.
pub(crate) unsafe fn stamp_once_wrapper_shape(ptr: usize) {
    let closure = ptr as *mut ClosureHeader;
    let before = (*closure).shape_id;
    let (from, to) = ONCE_WRAPPER_SHAPE.with(std::cell::Cell::get);
    if before.0 == from && from != 0 {
        // GC_STORE_AUDIT(POINTER_FREE): a ShapeId, never a heap reference.
        (*closure).shape_id = LayoutWord(to);
        return;
    }
    refresh_closure_shape_as(ptr, None);
    ONCE_WRAPPER_SHAPE.with(|shape| shape.set((before.0, (*closure).shape_id.0)));
}

/// Does function `closure` inherit `key` from `Function.prototype`? True for
/// a base or keyed (never dictionary) Function shape whose prototype identity
/// is Function.prototype's and whose own keys do not contain `key`.
///
/// # Safety
/// `closure` is a proven, live closure cell.
pub(crate) unsafe fn function_shape_inherits_from_function_prototype(
    closure: *const ClosureHeader,
    key: &[u8],
) -> bool {
    let id = (*closure).shape_id;
    // The common receiver: no own keys, Function.prototype — one compare.
    if is_plain_base_shape(id) {
        return true;
    }
    if id == function_dictionary_shape() {
        return false;
    }
    // A keyed shape (the class shape is dictionary-kind: `keyed_function_kind`
    // answers None for it): its prototype identity is the shape's, its own
    // keys are its bag's, read on each use.
    if !matches!(key, b"bind" | b"call" | b"apply") {
        return keyed_shape_lacks_key(id, key);
    }
    keyed_lacking_kind(closure, key) == Some(0)
}

/// The body kind whose intrinsic prototype the base or keyed (never
/// dictionary) Function shape of `closure` names, when its own keys lack
/// `key`, one of `Function.prototype`'s `bind`, `call` and `apply`. An async,
/// generator or async-generator function inherits those through its kind's
/// intrinsic prototype, which defines none of them itself.
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline(always)]
pub(crate) unsafe fn function_shape_kind_lacking(
    closure: *const ClosureHeader,
    key: &[u8],
) -> Option<FunctionProtoKind> {
    let kinds = [
        FunctionProtoKind::Function,
        FunctionProtoKind::AsyncFunction,
        FunctionProtoKind::Generator,
        FunctionProtoKind::AsyncGenerator,
    ];
    let id = (*closure).shape_id;
    if id == function_dictionary_shape() {
        return None;
    }
    if matches!(key, b"bind" | b"call" | b"apply") {
        // One question for base and keyed shapes alike: a base shape's record
        // names its kind's prototype, and its bag holds none of these keys.
        return keyed_lacking_kind(closure, key).map(|kind| kinds[usize::from(kind)]);
    }
    kinds
        .into_iter()
        .find(|k| function_base_shape(*k) == id)
        .or((id == function_non_constructor_shape()).then_some(FunctionProtoKind::Function))
}

/// Which of the four function kinds' intrinsic prototypes (in
/// `FunctionProtoKind` order) the keyed Function shape of `closure` names,
/// when its own keys lack `key`, one of `bind`, `call`, `apply`. One record
/// answers both: the shape's record holds the prototype identity (a Function
/// layout whose prototype identity is serial 1..=4); the bag's record, read
/// once by the bag arm, answers the key's absence. The keyed shape is minted
/// from the bag's ordinary descriptor (`refresh_closure_shape`), so the bag's
/// keys are the shape's. A bag the arm cannot answer is searched by the
/// shape's key list's bytes.
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline(always)]
unsafe fn keyed_lacking_kind(closure: *const ClosureHeader, key: &[u8]) -> Option<u8> {
    let id = (*closure).shape_id;
    // The unchecked lookup: `id` is the own header word of a live closure
    // (the caller proved the cell), and a live receiver's own word always
    // names a present record of the agent's slab, which is all the checked
    // `shape_record_for_word` would establish.
    let r = shapes::shape_record_of_function_receiver(id.0)?;
    let proto = r.proto_id();
    if !(r.object_kind().is_function_layout()
        && (INTRINSIC_SERIAL_FUNCTION..=INTRINSIC_SERIAL_ASYNC_GENERATOR_FUNCTION).contains(&proto))
    {
        return None;
    }
    // The shape's own record answers: a keyed shape is minted from the bag's
    // descriptor, so its key list is the bag's, and the record carries the
    // absence fact written when it was published. A record without the fact
    // asks the store out of line.
    let lacks = r.proves_no_function_method_keys() || keyed_lacks_by_store(closure, id, key);
    lacks.then(|| (proto - INTRINSIC_SERIAL_FUNCTION) as u8)
}

/// [`keyed_lacking_kind`] for a shape record without the absence fact: the
/// store record's fact, else the store's own lookup, else the key list.
#[cold]
#[inline(never)]
unsafe fn keyed_lacks_by_store(closure: *const ClosureHeader, id: LayoutWord, key: &[u8]) -> bool {
    use crate::object::runtime_layouts::{BP_ATOM_APPLY, BP_ATOM_BIND, BP_ATOM_CALL, atom_hash};
    const BIND: u64 = atom_hash(b"bind");
    const CALL: u64 = atom_hash(b"call");
    const APPLY: u64 = atom_hash(b"apply");
    let (atom, hash) = match key {
        b"bind" => (BP_ATOM_BIND.string as usize, BIND),
        b"call" => (BP_ATOM_CALL.string as usize, CALL),
        _ => (BP_ATOM_APPLY.string as usize, APPLY),
    };
    crate::object::layout_probe::closure_own_keys_lack_function_methods(closure)
        || match crate::object::layout_probe::closure_bag_own(
            closure,
            atom as u64 | crate::value::STRING_TAG,
            hash,
        ) {
            Ok(_) => false,
            Err(true) => true,
            Err(false) => keyed_shape_key_list_lacks(id, key),
        }
}

/// A keyed Function shape naming Function.prototype whose key list lacks `key`.
fn keyed_shape_lacks_key(id: LayoutWord, key: &[u8]) -> bool {
    shapes::shape_descriptor_for_word(id).is_some_and(|d| {
        d.object_kind.is_function_layout() && d.proto_id == INTRINSIC_SERIAL_FUNCTION
    }) && keyed_shape_key_list_lacks(id, key)
}

/// A shape whose key list lacks `key`.
fn keyed_shape_key_list_lacks(id: LayoutWord, key: &[u8]) -> bool {
    let Some(descriptor) = shapes::shape_descriptor_for_word(id) else {
        return false;
    };
    if descriptor.keys == 0 || descriptor.logical_key_count == 0 {
        return true;
    }
    // SAFETY: a live slab record's keys array.
    unsafe {
        crate::object::keys_find_slot_by_bytes_resolved(
            descriptor.keys_view(),
            descriptor.logical_key_count,
            key,
        )
        .is_none()
    }
}

/// The function's own `prototype` value (#10507): `Some(Some(v))` the value,
/// `Some(None)` no own `prototype` yet (nothing materialized it), `None` the
/// shape does not say (a class function object, a property requiring
/// ordinary Get, a bag the arm cannot answer here).
///
/// A keyed Function shape is minted from the bag's ordinary descriptor
/// (`refresh_closure_shape`), so the bag's record holds its key list: the
/// value is read on each use by the bag arm, which answers a plain data slot
/// and declines (a hole) anything else. `prototype` of a function is a
/// non-configurable data property, so a hit holds its value.
///
/// # Safety
/// `closure` is a proven, live closure cell.
#[inline]
pub(crate) unsafe fn closure_own_prototype_by_shape(
    closure: *const ClosureHeader,
) -> Option<Option<f64>> {
    // The `prototype` slot holds the made value (layout, not a bag key).
    if let Some(v) = super::props::prototype_slot_value(closure as usize) {
        return Some(Some(v));
    }
    let id = (*closure).shape_id;
    // FunctionDictionary describes the function's extra behavior, not an
    // opaque property layout. Its bag still owns the live shape and can
    // answer an own data read, including after an unrelated symbol, accessor
    // or prototype change: bag_get reads the bag's current keys, attributes
    // and value.
    if id == function_dictionary_shape() {
        return super::props::bag_get(closure as usize, b"prototype").map(Some);
    }
    if is_class_info((*closure).info)
        || !shapes::shape_record_for_word(id).is_some_and(|r| r.object_kind().is_function_layout())
    {
        return None;
    }
    use crate::object::runtime_layouts::{BP_ATOM_PROTOTYPE, atom_hash};
    const PROTOTYPE: u64 = atom_hash(b"prototype");
    match crate::object::layout_probe::closure_bag_own(
        closure,
        BP_ATOM_PROTOTYPE.string as usize as u64 | crate::value::STRING_TAG,
        PROTOTYPE,
    ) {
        Ok(v) if v.to_bits() != crate::value::TAG_HOLE => Some(Some(v)),
        // A bag-less constructing function: its record lists `prototype`,
        // the hole until the materialize point creates it.
        Ok(_) if !super::props::has_store(closure as usize) => Some(None),
        Ok(_) | Err(false) => None,
        Err(true) => Some(None),
    }
}

/// Raw kind probe for a pointer the caller has already range/band-checked
/// (the successor of the old `*(ptr + 12) == CLOSURE_MAGIC` read, with the
/// same safety contract): the GC header's type byte says CLOSURE and the
/// cell has not been evacuated.
///
/// # Safety
/// `ptr` is a heap address whose preceding 8 bytes are readable.
#[inline(always)]
pub unsafe fn closure_kind_probe(ptr: usize) -> bool {
    let header = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    (*header).obj_type == crate::gc::GC_TYPE_CLOSURE
        && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
}

/// A property funnel keyed by raw address installed something on `owner`
/// that a base Function shape does not describe (a symbol key, an accessor,
/// a deleted intrinsic, a recorded [[Prototype]], a non-intrinsic string
/// key). If `owner` is a function object, it leaves its base shape.
/// Arbitrary words are fine: ownership is proven before any header byte is
/// trusted (`is_closure_ptr`).
#[inline]
pub(crate) fn note_function_own_state_changed(owner: usize) {
    if super::is_closure_ptr(owner) {
        // SAFETY: `is_closure_ptr` proved a live, non-forwarded closure cell.
        unsafe { closure_become_dictionary(owner as *mut ClosureHeader) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closure::{
        closure_set_dynamic_prop, closure_set_static_prototype, js_closure_alloc,
    };

    extern "C" fn plain_body(_c: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
        1.0
    }
    extern "C" fn async_body(_c: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
        2.0
    }

    fn kind_of(c: *const ClosureHeader) -> Option<ShapeObjectKind> {
        shapes::shape_object_kind_of_receiver(unsafe { ((*c).shape_id).0 })
    }

    static PLAIN_BODY: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        plain_body as crate::codegen_abi::JsBody0<ClosureHeader>,
    );
    static ASYNC_BODY: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        async_body as crate::codegen_abi::JsBody0<ClosureHeader>,
    )
    .with_flags(crate::closure::FN_ASYNC);

    fn fresh(info: &'static crate::closure::JsFunctionInfo) -> *mut ClosureHeader {
        let _ = crate::state::state();
        js_closure_alloc(info, 0)
    }

    #[test]
    fn intrinsic_ids_are_seeded_and_canonical_in_each_agent() {
        let _lock = crate::gc::global_side_table_test_lock();
        std::thread::spawn(|| {
            let _ = crate::state::state();
            for (id, kind, proto, summary) in intrinsic_shapes() {
                // The non-constructing plain family shares row 0's keyless facts;
                // its record differs by its key list only.
                if id == base_slot(crate::codegen_abi::NON_CONSTRUCTOR_FAMILY_INDEX as usize) {
                    continue;
                }
                let descriptor = shapes::shape_descriptor_by_id(ShapeId(id)).unwrap();
                assert_eq!(descriptor.object_kind, kind);
                assert_eq!(descriptor.proto_id, proto);
                assert_eq!(descriptor.logical_key_count, 0);
                let interned =
                    shapes::publish_shape_result(shapes::shape_descriptor_ensure_with_generation(
                        std::ptr::null(),
                        0,
                        0,
                        0,
                        kind,
                        proto,
                        shapes::ReceiverFacts::summary(summary),
                    ));
                assert_eq!(
                    Some(interned),
                    shapes::handle_by_identity(ShapeId(id)),
                    "interning must use the seeded record"
                );
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_closure_is_born_with_the_base_function_shape_at_plus_four() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let c = fresh(&PLAIN_BODY);
        let word =
            unsafe { *((c as *const u8).add(super::super::CLOSURE_SHAPE_OFFSET) as *const u32) };
        assert!(shapes::is_exotic_layout_word(word), "{word:#x}");
        assert!(
            !shapes::is_site_matchable_layout_word(word),
            "no own-slot site may hold it"
        );
        assert_eq!(kind_of(c), Some(ShapeObjectKind::Function));
        assert_eq!(
            shapes::shape_proto_id(LayoutWord(word)),
            Some(INTRINSIC_SERIAL_FUNCTION)
        );
        assert!(unsafe { closure_on_base_shape(c) });
        assert!(crate::closure::is_closure_ptr(c as usize));
    }

    #[test]
    fn an_async_body_is_born_with_the_async_function_prototype() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();

        let c = fresh(&ASYNC_BODY);
        let id = unsafe { (*c).shape_id };
        assert_eq!(kind_of(c), Some(ShapeObjectKind::Function));
        assert_eq!(
            shapes::shape_proto_id(id),
            Some(INTRINSIC_SERIAL_ASYNC_FUNCTION)
        );
        assert_ne!(id, unsafe { (*fresh(&PLAIN_BODY)).shape_id });
    }

    /// An async function (base or keyed) inherits `Function.prototype`'s
    /// methods through `%AsyncFunction.prototype%`: its ShapeId names that
    /// kind while its own keys lack the method, and never answers the
    /// Function.prototype-only predicate.
    #[test]
    fn an_async_shape_names_its_kind_for_the_function_prototype_methods() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let a = fresh(&ASYNC_BODY);
        let base = unsafe { (*a).shape_id };
        assert_eq!(
            unsafe { function_shape_kind_lacking(a, b"apply") },
            Some(FunctionProtoKind::AsyncFunction)
        );
        closure_set_dynamic_prop(a as usize, "tag", 7.0);
        let keyed = unsafe { (*a).shape_id };
        assert_ne!(keyed, base);
        for key in [&b"apply"[..], b"call", b"bind"] {
            assert_eq!(
                unsafe { function_shape_kind_lacking(a, key) },
                Some(FunctionProtoKind::AsyncFunction)
            );
            assert!(!unsafe { function_shape_inherits_from_function_prototype(a, key) });
        }
        assert_eq!(unsafe { function_shape_kind_lacking(a, b"tag") }, None);
        closure_set_dynamic_prop(a as usize, "call", 1.0);
        let own_call = unsafe { (*a).shape_id };
        assert_ne!(own_call, keyed);
        assert_eq!(unsafe { function_shape_kind_lacking(a, b"call") }, None);
        assert_eq!(
            unsafe { function_shape_kind_lacking(a, b"apply") },
            Some(FunctionProtoKind::AsyncFunction)
        );
        let plain = fresh(&PLAIN_BODY);
        closure_set_dynamic_prop(plain as usize, "tag", 7.0);
        assert_ne!(
            unsafe { (*plain).shape_id },
            function_base_shape(FunctionProtoKind::Function)
        );
        assert_eq!(
            unsafe { function_shape_kind_lacking(plain, b"apply") },
            Some(FunctionProtoKind::Function)
        );
        assert!(unsafe { function_shape_inherits_from_function_prototype(plain, b"apply") });
        let dict = fresh(&PLAIN_BODY);
        crate::object::descriptor_state::set_accessor_descriptor(
            dict as usize,
            "unrelated".to_string(),
            crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 },
        );
        assert_eq!(kind_of(dict), Some(ShapeObjectKind::FunctionDictionary));
        assert_eq!(unsafe { function_shape_kind_lacking(dict, b"apply") }, None);
    }

    /// An own string key moves a function to a KEYED Function shape: the
    /// same key list gives the same ShapeId (canonical per facts), the value
    /// lives in the bag, and the shape stays described (not dictionary).
    #[test]
    fn own_keys_give_a_canonical_keyed_function_shape() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let a = fresh(&PLAIN_BODY);
        let b = fresh(&PLAIN_BODY);
        let base = unsafe { (*a).shape_id };
        for c in [a, b] {
            closure_set_dynamic_prop(c as usize, "tag", 7.0);
            closure_set_dynamic_prop(c as usize, "kind", 8.0);
        }
        let ka = unsafe { (*a).shape_id };
        assert_ne!(ka, base, "an own key leaves the base shape");
        assert_eq!(ka, unsafe { (*b).shape_id }, "same keys, same ShapeId");
        assert_eq!(kind_of(a), Some(ShapeObjectKind::Function));
        assert!(
            shapes::is_exotic_layout_word(ka.0) && !shapes::is_site_matchable_layout_word(ka.0)
        );
        assert_eq!(shapes::shape_proto_id(ka), Some(INTRINSIC_SERIAL_FUNCTION));
        assert!(unsafe { closure_on_base_shape(a) });
        assert!(!unsafe { function_shape_inherits_from_function_prototype(a, b"tag") });
        assert!(unsafe { function_shape_inherits_from_function_prototype(a, b"bind") });
        assert_eq!(
            crate::closure::closure_get_own_dynamic_prop(a as usize, "kind"),
            Some(8.0)
        );
        // Attributed keys are removed by rebuilding the canonical list, so
        // the function retains the keyed shape described by its own bag.
        assert!(crate::closure::closure_delete_own_dynamic_prop(
            a as usize, "tag"
        ));
        assert_eq!(kind_of(a), Some(ShapeObjectKind::Function));
        let bag_desc = unsafe { crate::closure::props::shape_descriptor(a as usize) }.unwrap();
        let fn_desc = shapes::shape_descriptor_of_receiver(unsafe { ((*a).shape_id).0 }).unwrap();
        assert_eq!(fn_desc.keys, bag_desc.keys);
        assert_eq!(fn_desc.logical_key_count, bag_desc.logical_key_count);
        assert_eq!(
            crate::closure::closure_get_own_dynamic_prop(a as usize, "tag"),
            None
        );
    }

    #[test]
    fn a_link_names_its_identity_and_a_delete_and_an_accessor_leave_the_base_shape() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let a = fresh(&PLAIN_BODY);
        let proto = crate::object::js_object_alloc(0, 0);
        let bits = crate::value::js_nanbox_pointer(proto as i64).to_bits();
        closure_set_static_prototype(a as usize, bits);
        // The link stays a shape fact: a described Function shape whose
        // identity names it, off the base identity.
        assert_eq!(kind_of(a), Some(ShapeObjectKind::Function));
        assert!(!unsafe { closure_on_base_identity(a) });
        assert_eq!(
            crate::closure::closure_static_prototype(a as usize),
            Some(bits)
        );

        let b = fresh(&PLAIN_BODY);
        crate::closure::closure_mark_key_deleted(b as usize, "length");
        assert_eq!(kind_of(b), Some(ShapeObjectKind::FunctionDictionary));

        let c = fresh(&PLAIN_BODY);
        crate::object::descriptor_state::set_accessor_descriptor(
            c as usize,
            "x".to_string(),
            crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 },
        );
        assert_eq!(kind_of(c), Some(ShapeObjectKind::FunctionDictionary));
    }

    #[test]
    fn a_symbol_keyed_own_property_leaves_the_base_shape() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let c = fresh(&PLAIN_BODY);
        let sym =
            unsafe { crate::symbol::js_symbol_new(f64::from_bits(crate::value::TAG_UNDEFINED)) };
        crate::symbol::store_object_symbol_property_root(
            c as usize,
            (sym.to_bits() & crate::value::POINTER_MASK) as usize,
            1.0f64.to_bits(),
        );
        assert_eq!(kind_of(c), Some(ShapeObjectKind::FunctionDictionary));
    }

    #[test]
    fn dictionary_function_prototype_reads_the_live_bag_and_refuses_accessors() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let c = fresh(&PLAIN_BODY);
        let proto = crate::object::js_object_alloc(0, 0);
        let value = crate::value::js_nanbox_pointer(proto as i64);
        closure_set_dynamic_prop(c as usize, "prototype", value);
        crate::object::descriptor_state::set_accessor_descriptor(
            c as usize,
            "unrelated".to_string(),
            crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 },
        );
        assert_eq!(kind_of(c), Some(ShapeObjectKind::FunctionDictionary));
        assert_eq!(
            unsafe { closure_own_prototype_by_shape(c) }.map(|own| own.map(f64::to_bits)),
            Some(Some(value.to_bits()))
        );
        // The function id stays dictionary while its own data slot changes.
        closure_set_dynamic_prop(c as usize, "prototype", 17.0);
        assert_eq!(
            unsafe { closure_own_prototype_by_shape(c) },
            Some(Some(17.0))
        );
        crate::object::descriptor_state::set_accessor_descriptor(
            c as usize,
            "prototype".to_string(),
            crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 },
        );
        assert_eq!(unsafe { closure_own_prototype_by_shape(c) }, None);
    }

    #[test]
    fn is_closure_ptr_answers_from_the_gc_kind_not_the_shape_word_alone() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let obj = crate::object::js_object_alloc(0, 0);
        let arr = crate::array::js_array_alloc(4);
        assert!(!crate::closure::is_closure_ptr(obj as usize));
        assert!(!crate::closure::is_closure_ptr(arr as usize));
        // Forge a Function ShapeId into an OBJECT's shape word: the header
        // still says OBJECT, so it is not a function.
        unsafe {
            let saved = (*obj).parent_class_id;
            (*obj).parent_class_id = function_base_shape(FunctionProtoKind::Function).0;
            assert!(!crate::closure::is_closure_ptr(obj as usize));
            assert!(!closure_kind_probe(obj as usize));
            (*obj).parent_class_id = saved;
        }
        assert!(crate::closure::is_closure_ptr(fresh(&PLAIN_BODY) as usize));
    }

    extern "C" fn three_arg_body(
        _c: *const ClosureHeader,
        _this: crate::closure::JsThis,
        a: f64,
        b: f64,
        c: f64,
    ) -> f64 {
        a + b + c
    }

    /// A bind result carries its `.length` in capture 4 (read back through
    /// `builtin_closure_length`, the one reader every `.length` path uses)
    /// and its captures are one tag-checked birth, so a bind leaves no
    /// per-object mask and no metadata-table entry for a minor to prune.
    #[test]
    fn a_bind_result_keeps_its_length_in_a_capture() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();

        let target = js_closure_alloc(crate::fn_info!(three_arg_body, 3; with_declared(3)), 0);
        let args = [f64::from_bits(crate::value::TAG_UNDEFINED), 1.0];
        let bound = unsafe {
            crate::closure::js_function_bind(
                crate::value::js_nanbox_pointer(target as i64),
                args.as_ptr(),
                args.len(),
            )
        };
        let b = (bound.to_bits() & crate::value::POINTER_MASK) as usize;
        assert_eq!(unsafe { crate::closure::bound_function_length(b) }, Some(2));
        assert_eq!(
            crate::object::native_module::builtin_closure_length(b),
            Some(2)
        );
        assert_eq!(
            unsafe { (*(b as *const ClosureHeader)).capture_count },
            6,
            "target, this, argument count, name snapshot, bound length, inline argument"
        );
        // The bound call still sees target + partial args + call args.
        let r = crate::closure::js_closure_call2(
            b as *const ClosureHeader,
            crate::closure::plain_call_receiver(),
            2.0,
            3.0,
        );
        assert_eq!(r, 6.0);
    }

    /// Every accessor installer leaves the base shape, so the base-shape read
    /// shortcut in `closure_get_dynamic_prop` (which skips the accessor table)
    /// can never skip a real getter.
    #[test]
    fn every_accessor_installer_leaves_the_base_shape() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _t = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let acc = crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 };
        let attrs = crate::object::PropertyAttrs::new(false, false, true);
        let a = fresh(&PLAIN_BODY);
        crate::object::descriptor_state::install_fresh_accessor_property(
            a as usize,
            "length".into(),
            acc,
            attrs,
        );
        assert_eq!(kind_of(a), Some(ShapeObjectKind::FunctionDictionary));
        let b = fresh(&PLAIN_BODY);
        crate::object::descriptor_state::set_builtin_accessor_descriptor(
            b as usize,
            "name".into(),
            acc,
            attrs,
        );
        assert_eq!(kind_of(b), Some(ShapeObjectKind::FunctionDictionary));
    }
}
