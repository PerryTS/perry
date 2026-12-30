//! A per-evaluation class object is born in its template's final shape.
//!
//! Every evaluation of one class template (`ClassExprFresh`) gives its class
//! object the same own keys, in the same order and with the same attributes:
//! `length` and `name` (or the placeholder a static field of that name stores
//! over), one function object per ClassBody static method
//! ([`define_class_object_own_properties`](super::define_class_object_own_properties)),
//! then its pinned parent when the template has heritage. So the shape the
//! class object is created in is a fact of the template, not of the
//! evaluation. The first evaluation in an agent builds it key by key through
//! the ordinary define path, and the shape it reaches is a real shape record:
//! canonical keys with their attribute entries, the class kind, the prototype
//! identity, the rep. Every later evaluation allocates its class object
//! directly in that shape and fills the slots: no birth shape, no class-kind
//! transition, no key-add transition, no by-name define, no attribute edit.
//! The captured environment, which the evaluation adds next, and the
//! evaluation's prototype object, built at its first use, are each one
//! recorded transition (`class_object_add_internal`).
//!
//! The evaluation's prototype object is born the same way, in the template's
//! final prototype shape: `constructor`, then one function object per method
//! running the method's closure-convention entry (`<method>__eclo`) at home in
//! the evaluation, linked to the evaluation's parent prototype.
//!
//! What the template remembers is ShapeIds and what fills each slot; it holds
//! nothing about any object. It remembers them in its own image record, the
//! template cell ([`TemplateCell`]) codegen emits once per template: no table
//! is keyed by the template. The shape records it names are external carriers
//! for the agent's life, so no id it names can come to name other facts.

use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::native_module::MethodBody;
use std::sync::atomic::{AtomicU64, Ordering};

/// How one slot of a template's final class-object shape is filled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    /// The same non-pointer value in every evaluation (`length`, or the
    /// `undefined` placeholder of a static field named `length` / `name`).
    Bits(u64),
    /// The class's `name` string.
    Name,
    /// A new function object running this ClassBody static method's
    /// closure-convention entry (its `JsFunctionInfo`), at home in the class
    /// object.
    Method(usize),
    /// The pair of this ClassBody static accessor, its halves at home in the
    /// class object. Its raw entries are the class's registration.
    Accessor,
    /// The evaluation's pinned parent (`__perry_parent_class`).
    Parent,
}

/// The most internal-key transitions one template records.
const MAX_TEMPLATE_EDGES: usize = 8;

/// A per-evaluation class template's own record: an image static codegen
/// emits once per template (`@perry_ctpl.<cid>`) and hands to the template's
/// evaluation site, and whose address every class object of the template
/// names in its first own key ([`CLASS_TEMPLATE_KEY`]) for the runtime paths
/// that start from a class object. Codegen gives it its length in words (word 0) and nothing
/// else; this module owns the rest of the layout.
///
/// It memoizes what the template's first evaluation reached: the final
/// ShapeIds of its class object and prototype, how each of their slots is
/// filled, and the internal-key transitions between them. ShapeIds name one
/// agent's own shape records, so the cell answers only the thread that
/// recorded it (its owner token). Any other thread takes the ordinary path,
/// which is correct and only slower.
#[derive(Clone, Copy)]
pub(crate) struct TemplateCell(*const AtomicU64);

/// The cell's length in words, written by codegen.
const W_LEN: usize = 0;
/// The token of the thread that owns the cell's ShapeIds; 0 while unclaimed.
const W_OWNER: usize = 1;
/// The class object's final ShapeId; 0 when not recorded.
const W_CLASS_SHAPE: usize = 2;
/// `field_count | static_field_mask << 32 | has_parent << 40 | fills << 48`.
const W_CLASS_FACTS: usize = 3;
/// Whether the class object's shape was settled (recorded or refused).
const W_CLASS_SETTLED: usize = 4;
/// The prototype object's final ShapeId; 0 when not recorded.
const W_PROTO_SHAPE: usize = 5;
/// `field_count | fills << 32`.
const W_PROTO_FACTS: usize = 6;
/// The [[Prototype]] identity the prototype's final shape names.
const W_PROTO_ID: usize = 7;
/// The instance link the template last recorded ([`record_instance_link`]):
/// `birth | width << 32`, the birth ShapeId of the instance `new` allocated
/// and its allocation width; 0 when none is recorded.
const W_INSTANCE_BIRTH: usize = 8;
/// The [[Prototype]] identity (`MIXED | class | serial`) of that link.
const W_INSTANCE_PROTO_ID: usize = 9;
/// The ShapeId the link moved the instance to: its birth shape's facts at
/// that prototype identity.
const W_INSTANCE_LINKED: usize = 10;
/// `MAX_TEMPLATE_EDGES` pairs: `from | to << 32`, `slot | key << 32` (key is
/// `InternalKey as u64 + 1`, 0 for an empty pair).
const W_EDGES: usize = 11;
/// The class fills (two words each: tag, value), then the prototype fills.
const W_FILLS: usize = W_EDGES + 2 * MAX_TEMPLATE_EDGES;

/// Fill tags.
const TAG_BITS: u64 = 1;
const TAG_NAME: u64 = 2;
const TAG_METHOD: u64 = 3;
const TAG_PARENT: u64 = 4;
const TAG_CONSTRUCTOR: u64 = 5;
const TAG_ACCESSOR: u64 = 6;

#[thread_local]
static THREAD_TOKEN: std::cell::Cell<u64> = std::cell::Cell::new(0);
static NEXT_THREAD_TOKEN: AtomicU64 = AtomicU64::new(1);

/// This thread's token: unique for the process's life, never 0.
#[inline]
fn thread_token() -> u64 {
    let token = THREAD_TOKEN.get();
    if token != 0 {
        return token;
    }
    let token = NEXT_THREAD_TOKEN.fetch_add(1, Ordering::Relaxed);
    THREAD_TOKEN.set(token);
    token
}

impl TemplateCell {
    /// The cell at `ptr`, when it is one: non-null, with a length that holds
    /// its fixed words.
    pub(crate) unsafe fn from_ptr(ptr: *const u64) -> Option<Self> {
        if ptr.is_null() || !(ptr as usize).is_multiple_of(std::mem::align_of::<AtomicU64>()) {
            return None;
        }
        let cell = TemplateCell(ptr as *const AtomicU64);
        (cell.len() >= W_FILLS).then_some(cell)
    }

    #[inline]
    unsafe fn word(self, i: usize) -> &'static AtomicU64 {
        &*self.0.add(i)
    }

    #[inline]
    unsafe fn len(self) -> usize {
        self.word(W_LEN).load(Ordering::Relaxed) as usize
    }

    #[inline]
    unsafe fn get(self, i: usize) -> u64 {
        self.word(i).load(Ordering::Relaxed)
    }

    #[inline]
    unsafe fn set(self, i: usize, v: u64) {
        self.word(i).store(v, Ordering::Relaxed)
    }

    /// Does this thread own the cell's ShapeIds? Every word but the owner is
    /// read and written only by its owner thread.
    #[inline]
    unsafe fn owned(self) -> bool {
        self.word(W_OWNER).load(Ordering::Acquire) == thread_token()
    }

    /// Claim the cell for this thread, or report whether this thread already
    /// owns it.
    unsafe fn claim(self) -> bool {
        let token = thread_token();
        match self
            .word(W_OWNER)
            .compare_exchange(0, token, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => true,
            Err(owner) => owner == token,
        }
    }

    /// The class fill at `i` (of `n` recorded).
    #[inline]
    unsafe fn class_fill(self, i: usize) -> Fill {
        let (tag, value) = (self.get(W_FILLS + 2 * i), self.get(W_FILLS + 2 * i + 1));
        match tag {
            TAG_NAME => Fill::Name,
            TAG_METHOD => Fill::Method(value as usize),
            TAG_PARENT => Fill::Parent,
            TAG_ACCESSOR => Fill::Accessor,
            _ => Fill::Bits(value),
        }
    }

    /// Where the prototype fills start: after the class fills.
    #[inline]
    unsafe fn proto_fills_base(self) -> usize {
        W_FILLS + 2 * ((self.get(W_CLASS_FACTS) >> 48) as usize)
    }

    #[inline]
    unsafe fn proto_fill(self, i: usize) -> ProtoFill {
        let base = self.proto_fills_base();
        match self.get(base + 2 * i) {
            TAG_CONSTRUCTOR => ProtoFill::Constructor,
            _ => ProtoFill::Method(self.get(base + 2 * i + 1) as usize),
        }
    }

    /// The recorded class-object template: final shape, fill count and
    /// whether it has a parent, when this thread owns one recorded for
    /// `field_count` and `static_field_mask`.
    #[inline]
    unsafe fn class_template(
        self,
        field_count: u32,
        static_field_mask: u32,
    ) -> Option<(u32, usize, bool)> {
        if !self.owned() {
            return None;
        }
        let shape = self.get(W_CLASS_SHAPE) as u32;
        let facts = self.get(W_CLASS_FACTS);
        (shape != 0
            && facts as u32 == field_count
            && (facts >> 32) as u8 as u32 == static_field_mask)
            .then_some((shape, (facts >> 48) as usize, facts & (1 << 40) != 0))
    }

    /// The recorded prototype template: field count, final shape, fill count
    /// and [[Prototype]] identity, when this thread owns one.
    #[inline]
    unsafe fn proto_template(self) -> Option<(u32, u32, usize, u64)> {
        if !self.owned() {
            return None;
        }
        let shape = self.get(W_PROTO_SHAPE) as u32;
        let facts = self.get(W_PROTO_FACTS);
        (shape != 0).then(|| {
            (
                facts as u32,
                shape,
                (facts >> 32) as usize,
                self.get(W_PROTO_ID),
            )
        })
    }
}

/// The own key, first of every per-evaluation class object, whose value is
/// its template's cell: the address of `@perry_ctpl.<cid>` as a Number. A
/// path that starts from a class object (its prototype's construction, an
/// internal-key addition, `new`) reads its template from the object itself,
/// like a function object reads its code: no table is keyed by the template.
/// Not reachable from JS (`enumeration::is_internal_key_bytes`).
pub(crate) const CLASS_TEMPLATE_KEY: &[u8] = b"#<perry:class-template>";

/// The value [`CLASS_TEMPLATE_KEY`] holds for `cell`.
#[inline]
fn template_key_bits(cell: TemplateCell) -> u64 {
    (cell.0 as usize as f64).to_bits()
}

/// The template cell of class object `obj`: the value of its first own key
/// when that key is [`CLASS_TEMPLATE_KEY`]. `None` for any other object, and
/// for a class object built without a cell.
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
pub(crate) unsafe fn class_object_template_cell(obj: *const ObjectHeader) -> Option<TemplateCell> {
    if obj.is_null() || !crate::object::shapes::class_object_first_key_is(obj, CLASS_TEMPLATE_KEY) {
        return None;
    }
    let bits = *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64);
    let value = f64::from_bits(bits);
    if !(value >= 1.0 && value < (1u64 << 53) as f64 && value.fract() == 0.0) {
        return None;
    }
    TemplateCell::from_ptr(value as u64 as usize as *const u64)
}

/// Give `obj`, fresh from its allocation and not yet marked a class object,
/// its template key ([`CLASS_TEMPLATE_KEY`]) as its first own key. The caller
/// keeps `class` rooted: the key's allocation may move the object, so it is
/// read back from the handle, never from a pointer held across the call.
unsafe fn add_class_template_key(
    scope: &crate::gc::RuntimeHandleScope,
    class: &crate::gc::RuntimeHandle<'_>,
    cell: TemplateCell,
) {
    let key = crate::string::js_string_from_bytes(
        CLASS_TEMPLATE_KEY.as_ptr(),
        CLASS_TEMPLATE_KEY.len() as u32,
    );
    let key = scope.root_string_ptr(key);
    // Added holding `undefined`, then given the cell: the slot's lane stays
    // `Any` like every other slot of the template's class-object shapes (a
    // Number added as a new key would claim an `F64` lane).
    for value in [crate::value::TAG_UNDEFINED, template_key_bits(cell)] {
        class.with_mut_ptr::<ObjectHeader, _>(|obj| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                crate::object::define_builtin_data_property(
                    obj,
                    key,
                    f64::from_bits(value),
                    String::from_utf8_lossy(CLASS_TEMPLATE_KEY).into_owned(),
                    crate::object::PropertyAttrs::new(true, true, true),
                )
            })
        });
    }
}

/// An own key the runtime adds to a per-evaluation class object after its
/// members: the captured environment (`__perry_ctor_caps`) and the
/// evaluation's prototype object (`#<perry:class-evaluation-prototype>`).
/// Neither is reachable from JS, so adding one never runs user code.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InternalKey {
    CtorCaps,
    EvaluationPrototype,
    /// The names this evaluation's definition gave the class's computed
    /// members (`class_registry::declarations`).
    ComputedNames,
    /// The ShapeId this evaluation's class family instances are born on: the
    /// evaluation's copy of the family layout (`layout_desc::family_desc_of`),
    /// which names the evaluation's prototype and carries its brand
    /// ([`evaluation_instance_layout`]).
    EvaluationInstanceLayout,
}

/// The own-property key of [`InternalKey::EvaluationInstanceLayout`].
pub(crate) const CLASS_EVALUATION_INSTANCE_LAYOUT_KEY: &[u8] =
    b"#<perry:class-evaluation-instance-layout>";

impl InternalKey {
    pub(crate) fn bytes(self) -> &'static [u8] {
        match self {
            InternalKey::CtorCaps => CTOR_CAPS_KEY,
            InternalKey::EvaluationPrototype => {
                super::class_object_props::CLASS_EVALUATION_PROTOTYPE_KEY
            }
            InternalKey::ComputedNames => {
                crate::object::class_registry::declarations::CLASS_COMPUTED_NAMES_KEY
            }
            InternalKey::EvaluationInstanceLayout => CLASS_EVALUATION_INSTANCE_LAYOUT_KEY,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many class objects and prototype objects this thread built from a
    /// template's shapes (tests only).
    static TEMPLATE_HITS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
fn template_hits() -> (u32, u32) {
    TEMPLATE_HITS.with(std::cell::Cell::get)
}

#[cfg(test)]
fn note_template_hit(prototype: bool) {
    TEMPLATE_HITS.with(|c| {
        let (o, p) = c.get();
        c.set(if prototype { (o, p + 1) } else { (o + 1, p) });
    });
}

/// The own-property key of the evaluation's captured environment.
pub(crate) const CTOR_CAPS_KEY: &[u8] = b"__perry_ctor_caps";

/// A static method's own function object for one evaluation: it runs the
/// declaration's closure-convention entry `code`; its one capture, its home
/// class object, is installed next with [`set_static_method_home`].
pub(crate) unsafe fn static_method_value(code: usize) -> *mut crate::closure::ClosureHeader {
    crate::closure::js_closure_alloc(code as *const crate::closure::JsFunctionInfo, 1)
}

/// Give `f`, fresh from [`static_method_value`] with no allocation since,
/// its home class object `home` (NaN-boxed).
pub(crate) unsafe fn set_static_method_home(f: *mut crate::closure::ClosureHeader, home: f64) {
    crate::closure::closure_install_boxed_captures(f, &[home.to_bits()]);
}

/// Is `bits` the function object of static method entry `code` whose home is
/// class object `home`?
pub(crate) unsafe fn static_method_value_runs(
    bits: u64,
    code: usize,
    home: *const ObjectHeader,
) -> bool {
    let value = JSValue::from_bits(bits);
    if !value.is_pointer() {
        return false;
    }
    let closure = value.as_pointer::<crate::closure::ClosureHeader>();
    crate::closure::is_closure_ptr(closure as usize)
        && (*closure).info as usize == code
        && crate::closure::js_closure_get_capture_bits(closure, 0)
            == crate::value::js_nanbox_pointer(home as i64).to_bits()
}

/// One evaluation's class object of template `template_class_id`
/// (`ClassExprFresh`): allocated `field_count` slots wide, a class object, with
/// its own `length`, `name` and static methods and its pinned parent.
/// `static_field_mask` (bit 0 `length`, bit 1 `name`) names the static fields
/// that take over an intrinsic key.
/// `cell` is the template's cell (`@perry_ctpl.<cid>`); null takes the
/// ordinary path.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_evaluation_object(
    template_class_id: u32,
    field_count: u32,
    static_field_mask: u32,
    cell: *const u64,
) -> i64 {
    let cell = unsafe { TemplateCell::from_ptr(cell) };
    let template = cell.and_then(|c| unsafe { c.class_template(field_count, static_field_mask) });
    // The template stash, deliberately: this records the heritage the
    // `RegisterClassParentDynamic` call immediately preceding the evaluation
    // evaluated for THIS evaluation. `js_get_dynamic_parent_value`'s
    // active-replay override would answer with an enclosing constructor
    // replay's parent when a factory is re-entered from inside a constructor
    // body. A template recorded without heritage has none to read.
    let has_parent = template.is_none_or(|t| t.2);
    let parent = if has_parent {
        // #11759 (c′): when the template's class function object is the
        // declaration's first evaluation, this is a later one: it pins the
        // parent its own heritage registered, which the template no longer
        // answers with (its class function object keeps the static heritage).
        crate::object::class_value::class_value_is_first_evaluation(template_class_id)
            .then(|| crate::object::class_registry::stashed_dynamic_parent_value(template_class_id))
            .flatten()
            .unwrap_or_else(|| {
                crate::object::parent_static::template_dynamic_parent_value(template_class_id)
            })
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    class_evaluation_object_impl(
        template_class_id,
        field_count,
        static_field_mask,
        cell,
        template,
        parent,
    )
}

/// [`js_class_evaluation_object_with_prototype`] for a class with computed
/// members: the evaluation's class object, its prototype not built yet. The
/// definition names the computed members on it (or, for a declaration, on
/// the class holder) and [`js_class_evaluation_finish_prototype`] then builds
/// the prototype in ClassBody order.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_evaluation_object_with_parent(
    template_class_id: u32,
    field_count: u32,
    static_field_mask: u32,
    cell: *const u64,
    parent: f64,
) -> i64 {
    let cell = unsafe { TemplateCell::from_ptr(cell) };
    let template = cell.and_then(|c| unsafe { c.class_template(field_count, static_field_mask) });
    class_evaluation_object_impl(
        template_class_id,
        field_count,
        static_field_mask,
        cell,
        template,
        parent,
    )
}

/// Build evaluation class object `obj`'s prototype now that its definition
/// named its computed members. With an evaluated heritage (`has_parent`), it
/// links to `parent_proto`, the value read and validated before the names,
/// exactly as [`js_class_evaluation_object_with_prototype`] links it;
/// otherwise it is built as a first read builds it.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_evaluation_finish_prototype(
    obj: i64,
    has_parent: i32,
    parent: f64,
    parent_proto: f64,
) {
    let obj = obj as *mut ObjectHeader;
    if obj.is_null() {
        return;
    }
    unsafe {
        if has_parent == 0 {
            super::class_object_props::class_object_prototype_value(obj);
            return;
        }
        let prototype = if parent.to_bits() == crate::value::TAG_UNDEFINED {
            None
        } else {
            Some(parent_proto.to_bits())
        };
        super::class_object_props::finish_class_evaluation_prototype(obj, prototype);
    }
}

/// One evaluation, carrying the prototype value already read and validated
/// before computed member names. Its own prototype fixes that edge now.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_evaluation_object_with_prototype(
    template_class_id: u32,
    field_count: u32,
    static_field_mask: u32,
    cell: *const u64,
    parent: f64,
    parent_proto: f64,
) -> i64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let parent = scope.root_nanbox_f64(parent);
    let parent_proto = scope.root_nanbox_f64(parent_proto);
    let cell = unsafe { TemplateCell::from_ptr(cell) };
    let template = cell.and_then(|c| unsafe { c.class_template(field_count, static_field_mask) });
    let obj = class_evaluation_object_impl(
        template_class_id,
        field_count,
        static_field_mask,
        cell,
        template,
        parent.get_nanbox_f64(),
    );
    let class = scope.root_raw_mut_ptr(obj as *mut ObjectHeader);
    let prototype = if parent.get_nanbox_f64().to_bits() == crate::value::TAG_UNDEFINED {
        None
    } else {
        Some(parent_proto.get_nanbox_f64().to_bits())
    };
    unsafe {
        class.with_mut_ptr(|class_ptr| {
            super::class_object_props::finish_class_evaluation_prototype(class_ptr, prototype)
        });
    }
    class.with_mut_ptr::<ObjectHeader, _>(|class_ptr| class_ptr) as i64
}

fn class_evaluation_object_impl(
    template_class_id: u32,
    field_count: u32,
    static_field_mask: u32,
    cell: Option<TemplateCell>,
    template: Option<(u32, usize, bool)>,
    parent: f64,
) -> i64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let parent = scope.root_nanbox_f64(parent);
    if let (Some(cell), Some((final_shape, fills, has_parent))) = (cell, template)
        && has_parent == (parent.get_nanbox_f64().to_bits() != crate::value::TAG_UNDEFINED)
    {
        return unsafe {
            class_object_in_template_shape(
                template_class_id,
                field_count,
                LayoutWord(final_shape),
                cell,
                fills,
                parent.get_nanbox_f64(),
            )
        } as i64;
    }
    let obj = crate::object::js_object_alloc(template_class_id, field_count);
    // Named while still an ordinary object: an own-key add to a class object
    // consults its static accessors, which mints the class value.
    let class = scope.root_raw_mut_ptr(obj);
    if let Some(cell) = cell {
        unsafe { add_class_template_key(&scope, &class, cell) };
    }
    class.with_mut_ptr::<ObjectHeader, _>(|obj| {
        crate::object::class_registry::js_object_mark_class(obj as i64)
    });
    class.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        crate::object::parent_static::class_object_define_members(
            obj,
            template_class_id,
            static_field_mask,
            parent.get_nanbox_f64(),
            &|obj, parent| {
                if let Some(cell) = cell {
                    record_class_object_template(
                        cell,
                        obj,
                        template_class_id,
                        field_count,
                        static_field_mask,
                        parent,
                    )
                }
            },
        ) as i64
    })
}

/// Allocate a class object of template `class_id` directly in the template's
/// `final_shape` and fill its slots.
unsafe fn class_object_in_template_shape(
    class_id: u32,
    field_count: u32,
    final_shape: LayoutWord,
    cell: TemplateCell,
    fills: usize,
    parent: f64,
) -> *mut ObjectHeader {
    #[cfg(test)]
    note_template_hit(false);
    let scope = crate::gc::RuntimeHandleScope::new();
    let parent = scope.root_nanbox_f64(parent);
    // The allocation `js_object_alloc(class_id, field_count)` makes, so the
    // object is exactly as wide as the one the shape was recorded on.
    let obj = crate::object::alloc_basic::object_alloc_unpublished(class_id, field_count);
    // The same non-pointer value in every evaluation is part of the
    // allocation's initialization, like the `undefined` it replaces: written
    // before anything can observe the object, with no store funnel.
    let fields = (obj as *mut u8).add(std::mem::size_of::<ObjectHeader>()) as *mut u64;
    for slot in 0..fills {
        if let Fill::Bits(bits) = cell.class_fill(slot) {
            // GC_STORE_AUDIT(INIT): a non-pointer value into a slot of an
            // unpublished, pointer-free allocation.
            fields.add(slot).write(bits);
        }
    }
    // Born a class object in its final shape (all `Any` lanes, so every slot
    // holds a valid value while still `undefined`).
    // The validated template names a Class shape. Publish its immutable
    // [[Call]] fact before the shape stamp's R6 audit, just as the ordinary
    // class publisher does; this birth skips an intermediate ordinary shape.
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast()).cast_mut();
    (*header)._reserved |= crate::gc::GC_OBJECT_CALLABLE;
    crate::object::shapes::stamp_object_shape_id_with_carrier_note(obj, final_shape);
    // The keys carry non-default attribute entries from birth.
    crate::object::descriptor_state::note_attrs_born_with_keys(obj as usize);
    // `js_object_mark_class`'s bookkeeping for a class object.
    crate::object::field_get_set::note_private_template_evaluated(class_id);
    crate::object::class_registry::class_object_value_root_store(class_id, obj);
    let class = scope.root_raw_mut_ptr(obj);
    let key_name = |slot: usize| {
        class.with_const_ptr::<ObjectHeader, _>(|class| {
            let stored = crate::object::object_keys(class).get(slot as u32);
            let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            crate::string::js_string_key_bytes(stored, &mut short).map(|bytes| bytes.to_vec())
        })
    };
    for slot in 0..fills {
        let bits = match cell.class_fill(slot) {
            // Written with the allocation above.
            Fill::Bits(_) => continue,
            Fill::Name => super::super::class_value::intrinsic_own_data_value(class_id, "name")
                .map_or(crate::value::TAG_UNDEFINED, f64::to_bits),
            Fill::Method(code) => {
                let f = static_method_value(code);
                if f.is_null() {
                    crate::value::TAG_UNDEFINED
                } else {
                    let f = scope.root_raw_mut_ptr(f);
                    let name = key_name(slot);
                    // Home first: the name gives the closure its own-property
                    // bag, ending the fresh pointer-free birth the home install
                    // requires.
                    f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|f| {
                        class.with_mut_ptr::<ObjectHeader, _>(|class| {
                            set_static_method_home(f, crate::value::js_nanbox_pointer(class as i64))
                        })
                    });
                    if let Some(name) = name {
                        let f_value = f.with_const_ptr::<crate::closure::ClosureHeader, _>(|f| {
                            crate::value::js_nanbox_pointer(f as i64)
                        });
                        crate::object::native_module::set_function_name_bytes(f_value, &name);
                    }
                    f.with_const_ptr::<crate::closure::ClosureHeader, _>(|f| {
                        crate::value::js_nanbox_pointer(f as i64).to_bits()
                    })
                }
            }
            Fill::Accessor => {
                use super::super::class_registry as registry;
                let name = key_name(slot).unwrap_or_default();
                let home = class.with_const_ptr::<ObjectHeader, _>(|class| {
                    crate::value::js_nanbox_pointer(class as i64)
                });
                // The declaration is the class's for good: a recorded one is
                // still registered.
                let pair = registry::evaluation_static_accessor(
                    home,
                    &name,
                    registry::class_registered_static_accessor_ptrs_bytes(class_id, &name)
                        .unwrap_or_default(),
                    registry::class_own_setter_length_bytes(class_id, &name, true),
                    crate::object::accessor_pair::Accessor::default(),
                );
                let pair = crate::object::accessor_pair::pair_new(pair);
                crate::value::js_nanbox_pointer(pair as i64).to_bits()
            }
            Fill::Parent => {
                // `js_class_evaluation_object`'s ordering rule: arm before
                // the write it advertises.
                super::super::class_registry::evaluation_heritage::CLASS_OBJECT_HERITAGE_PIN_LATCH
                    .arm();
                parent.get_nanbox_f64().to_bits()
            }
        };
        class.with_mut_ptr::<ObjectHeader, _>(|class| {
            crate::object::slot_store::store_object_field_slot(class, slot, bits)
        });
    }
    class.with_mut_ptr::<ObjectHeader, _>(|class| class)
}

/// After `obj` got its own keys the ordinary way, record the shape it reached
/// as template `class_id`'s, if its keys are exactly the template's, each in
/// its inline slot, and its lanes are all `Any`.
unsafe fn record_class_object_template(
    cell: TemplateCell,
    obj: *mut ObjectHeader,
    class_id: u32,
    field_count: u32,
    static_field_mask: u32,
    parent: f64,
) {
    // The first evaluation on the thread that claims the cell settles it:
    // recorded, or refused for good.
    if !cell.claim() || cell.get(W_CLASS_SETTLED) != 0 {
        return;
    }
    cell.set(W_CLASS_SETTLED, 1);
    let Some(d) = crate::object::shapes::object_shape_descriptor(obj) else {
        return;
    };
    let final_shape = crate::object::shapes::object_layout_stamp(obj);
    let count = d.logical_key_count as usize;
    if final_shape == LayoutWord(0)
        || d.hole_count != 0
        || d.rep != crate::object::field_rep::REP_ANY
        || d.has_tail_constfn()
        || d.live_inline_slot_count < d.logical_key_count
        || count > (field_count as usize).max(crate::object::INLINE_SLOT_FLOOR)
        || count >= 1 << 16
        || W_FILLS + 2 * count > cell.len()
        || static_field_mask > 0xff
        || !crate::object::shapes::shape_kind_of_receiver_is(
            (final_shape).0,
            crate::object::shapes::ShapeObjectKind::Class,
        )
    {
        return;
    }
    let has_parent = parent.to_bits() != crate::value::TAG_UNDEFINED;
    let keys = d.keys_view();
    let statics = super::super::class_registry::class_own_string_member_names(class_id, true);
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    let mut fills = Vec::with_capacity(count);
    let mut saw_parent = false;
    for slot in 0..count {
        let key = keys.get(slot as u32);
        let bits = *fields.add(slot);
        let value = JSValue::from_bits(bits);
        let is = |name: &[u8]| crate::string::js_string_key_matches_bytes(key, name);
        let fill = if slot == 0 && is(CLASS_TEMPLATE_KEY) && bits == template_key_bits(cell) {
            // The same cell in every evaluation.
            Fill::Bits(bits)
        } else if is(crate::object::parent_static::CLASS_OBJECT_PARENT_KEY.as_bytes())
            && has_parent
            && bits == parent.to_bits()
        {
            saw_parent = true;
            Fill::Parent
        } else if let Some(name) = statics.iter().find(|name| is(name)) {
            // A static method's own function object, or an accessor's pair.
            match super::super::class_registry::parent_static::class_own_static_method_code_bytes(
                class_id, name,
            ) {
                Some(code) if static_method_value_runs(bits, code, obj) => Fill::Method(code),
                None if crate::object::key_attrs::object_key_entry(obj, name)
                    & crate::object::key_attrs::ENTRY_ACCESSOR
                    != 0 =>
                {
                    Fill::Accessor
                }
                _ => return,
            }
        } else if (is(b"length") || is(b"name")) && bits == crate::value::TAG_UNDEFINED {
            // The placeholder a static field of this name stores over.
            if static_field_mask == 0 {
                return;
            }
            Fill::Bits(bits)
        } else if is(b"length") && !value.is_pointer() && !value.is_any_string() {
            Fill::Bits(bits)
        } else if is(b"name") && value.is_any_string() {
            Fill::Name
        } else {
            return;
        };
        fills.push(fill);
    }
    // Every class object of the template names it first, so a path that
    // starts from one finds the cell (`class_object_template_cell`).
    if saw_parent != has_parent || fills.first() != Some(&Fill::Bits(template_key_bits(cell))) {
        return;
    }
    // The record stays this agent's for its life, so the template never
    // stamps an id that names other facts.
    crate::object::shapes::note_external_shape_carrier(Some(d));
    for (i, fill) in fills.iter().enumerate() {
        let (tag, value) = match *fill {
            Fill::Bits(bits) => (TAG_BITS, bits),
            Fill::Name => (TAG_NAME, 0),
            Fill::Method(code) => (TAG_METHOD, code as u64),
            Fill::Accessor => (TAG_ACCESSOR, 0),
            Fill::Parent => (TAG_PARENT, 0),
        };
        cell.set(W_FILLS + 2 * i, tag);
        cell.set(W_FILLS + 2 * i + 1, value);
    }
    cell.set(
        W_CLASS_FACTS,
        field_count as u64
            | (static_field_mask as u64) << 32
            | (has_parent as u64) << 40
            | (count as u64) << 48,
    );
    cell.set(W_CLASS_SHAPE, final_shape.0 as u64);
}

/// Add internal own key `key` with `value` to class object `obj`. From a shape
/// the template recorded the addition from, that is one transition: stamp its
/// target, store the slot. Any other object takes the ordinary store, and the
/// template records the transition it made when it appended exactly this key
/// in an inline `Any` slot.
pub(crate) unsafe fn class_object_add_internal(
    obj: *mut ObjectHeader,
    key: InternalKey,
    value: f64,
    cell: Option<TemplateCell>,
) {
    let from = crate::object::shapes::object_layout_stamp(obj);
    let key_word = key as u64 + 1;
    // The recorded transition from `from` by `key`, and the first free pair
    // when there is none, of a cell this thread owns.
    let edge = cell
        .filter(|c| c.owned() && c.get(W_CLASS_SHAPE) != 0)
        .map(|c| {
            let mut free = None;
            for i in 0..MAX_TEMPLATE_EDGES {
                let (ids, at) = (c.get(W_EDGES + 2 * i), c.get(W_EDGES + 2 * i + 1));
                if at >> 32 == 0 {
                    free.get_or_insert(i);
                } else if LayoutWord(ids as u32) == from && at >> 32 == key_word {
                    return (Some(((ids >> 32) as u32, at as u32)), free);
                }
            }
            (None, free)
        });
    if let Some((Some((to, slot)), _)) = edge {
        // `obj` carries the recorded predecessor, so it is exactly as wide as
        // the object the transition was recorded on: `slot` is inline.
        crate::object::shapes::stamp_object_shape_id_with_carrier_note(obj, LayoutWord(to));
        crate::object::slot_store::store_object_field_slot(obj, slot as usize, value.to_bits());
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let class = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let bytes = key.bytes();
    let key_str = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let key_str = scope.root_string_ptr(key_str);
    class.with_mut_ptr::<ObjectHeader, _>(|obj| {
        key_str.with_const_ptr::<crate::StringHeader, _>(|key| {
            crate::object::define_builtin_data_property(
                obj,
                key,
                value.get_nanbox_f64(),
                String::from_utf8_lossy(bytes).into_owned(),
                crate::object::PropertyAttrs::new(true, true, true),
            )
        })
    });
    let (Some(cell), Some((None, Some(free)))) = (cell, edge) else {
        return;
    };
    if from == LayoutWord(0) {
        return;
    }
    class.with_mut_ptr::<ObjectHeader, _>(|obj| {
        let Some(d) = crate::object::shapes::object_shape_descriptor(obj) else {
            return;
        };
        let to = crate::object::shapes::object_layout_stamp(obj);
        let Some(slot) = d.logical_key_count.checked_sub(1) else {
            return;
        };
        let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
        if to == LayoutWord(0)
            || to == from
            || d.hole_count != 0
            || d.rep != crate::object::field_rep::REP_ANY
            || d.has_tail_constfn()
            || d.live_inline_slot_count <= slot
            || !crate::string::js_string_key_matches_bytes(d.keys_view().get(slot), bytes)
            || *fields.add(slot as usize) != value.get_nanbox_f64().to_bits()
        {
            return;
        }
        // `from` is the shape the class carried before the define, not the
        // one it carries now, and nothing pins it until here: a held word,
        // checked.
        crate::object::shapes::note_external_shape_carrier(
            crate::object::shapes::shape_descriptor_for_word(from),
        );
        crate::object::shapes::note_external_shape_carrier(Some(d));
        cell.set(W_EDGES + 2 * free, from.0 as u64 | (to.0 as u64) << 32);
        cell.set(W_EDGES + 2 * free + 1, slot as u64 | key_word << 32);
    });
}

/// `__perry_ctor_caps` of a per-evaluation class object (`ClassExprFresh`):
/// the captured environment its constructor replays with. `cell` is the
/// template's cell.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_object_set_ctor_caps(obj: i64, caps: f64, cell: *const u64) {
    if obj == 0 {
        return;
    }
    unsafe {
        class_object_add_internal(
            obj as *mut ObjectHeader,
            InternalKey::CtorCaps,
            caps,
            TemplateCell::from_ptr(cell),
        )
    }
}

/// [`class_object_add_internal`] for a class object, with the template cell
/// the object names.
pub(crate) unsafe fn class_object_add_internal_for(
    obj: *mut ObjectHeader,
    key: InternalKey,
    value: f64,
) {
    class_object_add_internal(obj, key, value, class_object_template_cell(obj))
}

/// How one slot of a template's final prototype shape is filled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProtoFill {
    /// `constructor`: the evaluation's class object.
    Constructor,
    /// A new function object running this method's closure-convention entry
    /// (its `JsFunctionInfo`), at home in the class object.
    Method(usize),
}

/// The function object one evaluation's prototype holds for method `name` of
/// template `class_id`: it runs the method's closure-convention entry, and its
/// home capture names class object `class`. `None` when the template
/// registered no entry for `name`.
pub(crate) unsafe fn evaluation_method_value_bytes(
    class_id: u32,
    name: &[u8],
    class: f64,
) -> Option<f64> {
    let Some(code) = super::super::class_registry::class_method_entry_bytes(class_id, name) else {
        // A computed member is its body: the function object captures it
        // (at home in, and branded by, this evaluation), never a name to
        // look up again after a later evaluation renamed the member.
        let decl =
            super::super::class_registry::declarations::class_method_decl_bytes(class_id, name)
                .filter(|decl| decl.name.is_null())?;
        return Some(
            crate::object::native_module::class_method_declaration_value_bytes(
                class,
                name,
                MethodBody {
                    body: decl.code as usize,
                    params: decl.param_count,
                    synthetic: decl.has_synthetic_arguments(),
                    rest: decl.has_rest(),
                    entry: 0,
                },
                true,
            ),
        );
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let class = scope.root_nanbox_f64(class);
    Some(
        crate::object::native_module::class_method_entry_declaration_value(
            class_id,
            code,
            class.get_nanbox_f64(),
        ),
    )
}

/// Build the prototype object of class object `class` (template `class_id`)
/// in the template's final prototype shape, linked to `parent_proto`. `None`
/// when the template has no recorded prototype shape or that shape names
/// another [[Prototype]].
pub(crate) unsafe fn prototype_from_template<'s>(
    out: &'s crate::gc::RuntimeHandleScope,
    class: *mut ObjectHeader,
    class_id: u32,
    parent_proto: u64,
) -> Option<crate::gc::RuntimeHandle<'s>> {
    let cell = class_object_template_cell(class)?;
    let (field_count, final_shape, fills, proto_id) = cell.proto_template()?;
    // The prototype object is no instance of the class: its link has the
    // class-less identity.
    if crate::object::shapes::stable_function_link_identity(parent_proto) != Some(proto_id) {
        return None;
    }
    #[cfg(test)]
    note_template_hit(true);
    // Every handle lives in the caller's scope: the prototype handle is
    // returned, and a handle cannot outlive the scope that rooted it.
    let class = out.root_raw_mut_ptr(class);
    let parent = out.root_nanbox_u64(parent_proto);
    let proto = out.root_raw_mut_ptr(crate::object::js_object_alloc(
        crate::object::class_registry::holder_id(class_id),
        field_count,
    ));
    // The links `class_evaluation_prototype_value` makes, written into the
    // prototype's meta record directly: its evaluation (lexical owner) and its
    // [[Prototype]], whose identity the final shape already names.
    let (meta, _) = proto.across_mut::<ObjectHeader, _>(|| {
        proto.with_mut_ptr::<ObjectHeader, _>(|p| {
            crate::object::object_meta_ensure(
                crate::meta_obj_runtime_born!(p),
                crate::object::MetaReason::CtorFnPrototype,
            )
        })
    });
    let owner =
        class.with_const_ptr::<ObjectHeader, _>(|c| crate::value::js_nanbox_pointer(c as i64));
    let parent_bits = parent.get_nanbox_u64();
    crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).private_evaluation_brand));
    (*meta).private_evaluation_brand = owner.to_bits();
    crate::gc::runtime_write_barrier_slot(
        meta as usize,
        &(*meta).private_evaluation_brand as *const u64 as usize,
        owner.to_bits(),
    );
    crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).prototype));
    (*meta).prototype = parent_bits;
    crate::gc::runtime_write_barrier_slot(
        meta as usize,
        &(*meta).prototype as *const u64 as usize,
        parent_bits,
    );
    proto.with_mut_ptr::<ObjectHeader, _>(|proto| {
        crate::object::shapes::stamp_object_shape_id_with_carrier_note(
            proto,
            LayoutWord(final_shape),
        );
        crate::object::descriptor_state::note_attrs_born_with_keys(proto as usize);
    });
    for slot in 0..fills {
        let bits = match cell.proto_fill(slot) {
            ProtoFill::Constructor => class
                .with_const_ptr::<ObjectHeader, _>(|c| crate::value::js_nanbox_pointer(c as i64)),
            ProtoFill::Method(code) => {
                let home = class.with_const_ptr::<ObjectHeader, _>(|c| {
                    crate::value::js_nanbox_pointer(c as i64)
                });
                crate::object::native_module::class_method_entry_declaration_value(
                    class_id, code, home,
                )
            }
        };
        proto.with_mut_ptr::<ObjectHeader, _>(|proto| {
            crate::object::slot_store::store_object_field_slot(proto, slot, bits.to_bits())
        });
    }
    Some(proto)
}

/// After `proto`, the prototype object of class object `class` (template
/// `class_id`), was built the ordinary way and linked to `parent_proto`, record
/// its shape as the template's, if its keys are exactly `constructor` and the
/// template's methods (each an entry-backed function object at home in
/// `class`), each in its inline slot, with all lanes `Any`.
pub(crate) unsafe fn record_prototype_template(
    proto: *mut ObjectHeader,
    class: *const ObjectHeader,
    class_id: u32,
    field_count: u32,
    parent_proto: u64,
) {
    let Some(cell) = class_object_template_cell(class) else {
        return;
    };
    // Only on top of this thread's class-object template: the prototype fills
    // follow its fills in the cell.
    if !cell.owned() || cell.get(W_CLASS_SETTLED) == 0 || cell.get(W_PROTO_SHAPE) != 0 {
        return;
    }
    let Some(proto_id) = crate::object::shapes::stable_function_link_identity(parent_proto) else {
        return;
    };
    let Some(d) = crate::object::shapes::object_shape_descriptor(proto) else {
        return;
    };
    let final_shape = crate::object::shapes::object_layout_stamp(proto);
    let count = d.logical_key_count as usize;
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(proto as *mut _));
    let owner = crate::value::js_nanbox_pointer(class as i64).to_bits();
    if final_shape == LayoutWord(0)
        || d.proto_id != proto_id
        || d.hole_count != 0
        || d.rep != crate::object::field_rep::REP_ANY
        || d.has_tail_constfn()
        || d.live_inline_slot_count < d.logical_key_count
        || count > (field_count as usize).max(crate::object::INLINE_SLOT_FLOOR)
        || meta.is_null()
        || (*meta).prototype != parent_proto
        || (*meta).private_evaluation_brand != owner
        || (*meta).flags != 0
        || (*meta).spill != 0
        || u32::try_from(count).is_err()
        || cell.proto_fills_base() + 2 * count > cell.len()
    {
        return;
    }
    let keys = d.keys_view();
    let fields = (proto as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    let members = super::super::class_registry::class_prototype_member_names(class_id);
    let mut fills = Vec::with_capacity(count);
    for slot in 0..count {
        let key = keys.get(slot as u32);
        let bits = *fields.add(slot);
        let is = |name: &[u8]| crate::string::js_string_key_matches_bytes(key, name);
        let fill = if slot == 0 && is(b"constructor") && bits == owner {
            ProtoFill::Constructor
        } else if let Some(member) = members.iter().find(|m| !m.accessor && is(&m.name)) {
            // Each evaluation names its computed members, so no other one is
            // born with this key.
            let Some(code) = member.at.method_index().and_then(|index| {
                super::super::class_registry::declarations::class_method_decl_at(class_id, index)
                    .filter(|decl| !decl.name.is_null() && !decl.entry.is_null())
                    .map(|decl| decl.entry as usize)
            }) else {
                return;
            };
            if !static_method_value_runs(bits, code, class) {
                return;
            }
            ProtoFill::Method(code)
        } else {
            return;
        };
        fills.push(fill);
    }
    crate::object::shapes::note_external_shape_carrier(Some(d));
    let base = cell.proto_fills_base();
    for (i, fill) in fills.iter().enumerate() {
        let (tag, value) = match *fill {
            ProtoFill::Constructor => (TAG_CONSTRUCTOR, 0),
            ProtoFill::Method(code) => (TAG_METHOD, code as u64),
        };
        cell.set(base + 2 * i, tag);
        cell.set(base + 2 * i + 1, value);
    }
    cell.set(W_PROTO_FACTS, field_count as u64 | (count as u64) << 32);
    cell.set(W_PROTO_ID, proto_id);
    cell.set(W_PROTO_SHAPE, final_shape.0 as u64);
}

/// For an own-key miss on `obj` whose recorded chain was walked and does not
/// carry `key`: was `key` a method of `obj`'s template that the chain's
/// evaluation prototype no longer owns? Only an object linked through a class
/// evaluation (an evaluation prototype, or an instance of one evaluation) can
/// answer yes, and only when that prototype lost a member: while it still
/// carries every key of the template's final prototype shape, every method the
/// template declares is on the chain, so the miss is not one of them.
/// Otherwise the template's method entries decide.
pub(crate) unsafe fn evaluation_chain_lost_method(
    obj: *const ObjectHeader,
    key: *const crate::string::StringHeader,
) -> bool {
    // An instance names its evaluation's prototype through its shape. The
    // evaluation prototype itself owns the same template methods even when
    // its parent is the realm's default; its class object's back-edge proves
    // that ownership independently of the prototype's own parent identity.
    if !crate::object::prototype_chain::object_has_individual_class_prototype(obj as usize)
        && super::class_evaluation_prototype_class_id(obj as usize).is_none()
    {
        return false;
    }
    let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
    // The evaluation's class object names the template: `obj`'s own brand
    // (an evaluation prototype, or an instance of one evaluation).
    let template_cell =
        crate::object::private_evaluation_brand_value(crate::value::js_nanbox_pointer(obj as i64))
            .filter(|class| crate::object::class_registry::is_class_object_value(*class))
            .and_then(|class| {
                class_object_template_cell(
                    JSValue::from_bits(class.to_bits()).as_pointer::<ObjectHeader>(),
                )
            });
    let template_facts = template_cell.and_then(|c| c.proto_template());
    let template =
        template_facts.and_then(|t| crate::object::shapes::shape_descriptor_of_receiver(t.1));
    if let Some(template) = template {
        // The template's prototype keys, all still there: marking the
        // prototype (its first instance) restamps its shape but keeps them.
        // A holder with an overflow (a delete gives one) keeps its layout
        // while its own keys change, so the layout alone proves nothing.
        let intact = |o: *const ObjectHeader| {
            !crate::object::overflow::has_overflow(o)
                && crate::object::shapes::object_shape_descriptor(o).is_some_and(|d| {
                    d.keys == template.keys
                        && d.logical_key_count == template.logical_key_count
                        && d.hole_count == 0
                })
        };
        if intact(obj) {
            return false;
        }
        let proto = JSValue::from_bits(crate::object::shapes::object_prototype_word(obj));
        if proto.is_pointer() {
            let proto = proto.as_pointer::<ObjectHeader>();
            if crate::value::addr_class::try_read_gc_header(proto as usize)
                .is_some_and(|h| crate::gc_type_is_object!(h.obj_type))
                && (*proto).class_id == crate::object::class_registry::holder_id(class_id)
                && intact(proto)
            {
                return false;
            }
        }
    }
    let Some(name) = crate::string::header_str_checked(key) else {
        return false;
    };
    if let (Some(cell), Some(facts), Some(template)) = (template_cell, template_facts, template)
        && let Some(slot) = crate::object::keys_find_slot_by_bytes_resolved(
            template.keys_view(),
            template.logical_key_count,
            name.as_bytes(),
        )
        && (slot as usize) < facts.2
        && matches!(cell.proto_fill(slot as usize), ProtoFill::Method(_))
    {
        return true;
    }
    // Only an existing canonical holder can prove a template-chain method.
    // Building one would re-evaluate a user superclass prototype getter.
    let holder = super::super::class_registry::class_holder_prototype(class_id);
    if holder.is_null() {
        return false;
    }
    let key = crate::object::native_call_method::class_holder::MethodKey::bytes(name.as_bytes());
    matches!(
        crate::object::native_call_method::class_holder::chain_method(holder, &key),
        crate::object::native_call_method::class_holder::ChainMethod::Data { .. }
    )
}

/// The evaluation prototype of class object `obj`, read from the slot the
/// template's recorded `EvaluationPrototype` transition put it in, while
/// `obj` carries that transition's target shape. `None` otherwise (not built
/// yet, or the object's own keys changed since): the caller looks it up by
/// name.
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
pub(crate) unsafe fn recorded_evaluation_prototype(obj: *const ObjectHeader) -> Option<f64> {
    recorded_evaluation_prototype_in(class_object_template_cell(obj)?, obj)
}

/// [`recorded_evaluation_prototype`] of class object `obj`, whose template
/// cell is `cell`.
unsafe fn recorded_evaluation_prototype_in(
    cell: TemplateCell,
    obj: *const ObjectHeader,
) -> Option<f64> {
    if !cell.owned() {
        return None;
    }
    let shape = crate::object::shapes::object_shape_stamp(obj);
    if shape == LayoutWord(0) {
        return None;
    }
    // The evaluation's instance layout is added after its prototype, so a
    // class object one recorded layout edge past the prototype edge's target
    // still holds the prototype in that target's slot.
    let below = recorded_edge_into(cell, shape, InternalKey::EvaluationInstanceLayout)
        .map(|(from, _)| from);
    let key_word = InternalKey::EvaluationPrototype as u64 + 1;
    for i in 0..MAX_TEMPLATE_EDGES {
        let (ids, at) = (cell.get(W_EDGES + 2 * i), cell.get(W_EDGES + 2 * i + 1));
        let to = LayoutWord((ids >> 32) as u32);
        if at >> 32 == key_word && (to == shape || Some(to) == below) {
            // The recorded target carries the key in inline slot `at`.
            let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
            let bits = *fields.add(at as u32 as usize);
            return JSValue::from_bits(bits)
                .is_pointer()
                .then(|| f64::from_bits(bits));
        }
    }
    None
}

/// The template's recorded transition by `key` whose target is `to`:
/// `(from, slot)`.
#[inline]
unsafe fn recorded_edge_into(
    cell: TemplateCell,
    to: LayoutWord,
    key: InternalKey,
) -> Option<(LayoutWord, u32)> {
    let key_word = key as u64 + 1;
    (0..MAX_TEMPLATE_EDGES).find_map(|i| {
        let (ids, at) = (cell.get(W_EDGES + 2 * i), cell.get(W_EDGES + 2 * i + 1));
        (at >> 32 == key_word && LayoutWord((ids >> 32) as u32) == to)
            .then_some((LayoutWord(ids as u32), at as u32))
    })
}

/// Name ShapeId `copy` as the layout class evaluation object `obj`'s family
/// instances are born on ([`InternalKey::EvaluationInstanceLayout`]). The key
/// is added holding `undefined` and then given the id, as the template key
/// is ([`add_class_template_key`]): its slot's lane stays `Any`, like every
/// other internal slot of the template's class-object shapes, so the
/// addition is a transition the template records (a Number added as a new
/// key would claim an `F64` lane, which the template does not record). The
/// caller roots nothing: `obj` is read back from a handle after the add.
///
/// # Safety
/// `obj` is a live class object.
pub(crate) unsafe fn class_object_set_instance_layout(obj: *mut ObjectHeader, copy: u32) {
    let key = InternalKey::EvaluationInstanceLayout;
    let value = f64::from(copy).to_bits();
    let cell = class_object_template_cell(obj).filter(|cell| cell.owned());
    let store = |obj: *mut ObjectHeader| {
        let shape = crate::object::shapes::object_shape_stamp(obj);
        let edge = cell.and_then(|cell| recorded_edge_into(cell, shape, key));
        if let Some((_, slot)) = edge {
            crate::object::slot_store::store_object_field_slot(obj, slot as usize, value);
        }
        edge.is_some()
    };
    if store(obj) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let class = scope.root_raw_mut_ptr(obj);
    class.with_mut_ptr::<ObjectHeader, _>(|obj| {
        class_object_add_internal(obj, key, f64::from_bits(crate::value::TAG_UNDEFINED), cell)
    });
    class.with_mut_ptr::<ObjectHeader, _>(store);
}

/// The ShapeId class object `obj` (template cell `cell`) names for its
/// family instances' births ([`InternalKey::EvaluationInstanceLayout`]),
/// read from the slot the template's recorded transition put it in while
/// `obj` carries that transition's target. `None` otherwise: the birth
/// takes the ordinary link and records it.
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
pub(crate) unsafe fn evaluation_instance_layout(
    cell: TemplateCell,
    obj: *const ObjectHeader,
) -> Option<u32> {
    if !cell.owned() {
        return None;
    }
    let shape = crate::object::shapes::object_shape_stamp(obj);
    if shape == LayoutWord(0) {
        return None;
    }
    let (_, slot) = recorded_edge_into(cell, shape, InternalKey::EvaluationInstanceLayout)?;
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    let value = f64::from_bits(*fields.add(slot as usize));
    (value >= 1.0 && value <= f64::from(u32::MAX) && value.fract() == 0.0).then_some(value as u32)
}

/// What the template offers `new` through one of its class objects.
pub(crate) enum TemplateInstance {
    /// Born in the shape the template's recorded link reached: linked to
    /// this evaluation's prototype, nothing left to do.
    Linked(*mut ObjectHeader),
    /// Born in the class's birth shape the template recorded, as wide as the
    /// recorded instance (the second field); the caller links it.
    Birth(*mut ObjectHeader, u32),
}

/// `new` through class object `class_value` (template `class_id`, cell
/// `cell`): an instance allocated from what the template recorded
/// ([`record_instance_link`]). When the recorded link names this
/// evaluation's prototype, the instance is born in the linked shape: one
/// allocation, one stamp, no birth shape, no prototype mark, no shape
/// intern. Otherwise (a later evaluation's first instance) it is born in
/// the recorded birth shape, for the caller to link. `None` when the
/// template recorded nothing; the caller allocates the ordinary way.
///
/// # Safety
/// `class_value` is a live class object.
pub(crate) unsafe fn template_instance(
    cell: TemplateCell,
    class_value: f64,
    class_id: u32,
) -> Option<TemplateInstance> {
    if crate::object::layout_desc::family_of_class(class_id).is_some() {
        return None;
    }
    let class = JSValue::from_bits(class_value.to_bits()).as_pointer::<ObjectHeader>();
    if !cell.owned() || class_id == 0 || (*class).class_id != class_id {
        return None;
    }
    let (birth_word, linked) = (
        cell.get(W_INSTANCE_BIRTH),
        cell.get(W_INSTANCE_LINKED) as u32,
    );
    let (birth, width) = (birth_word as u32, (birth_word >> 32) as u32);
    // The link was recorded at the width `new` allocated then. Once the
    // class's instances have been learned to grow wider (a spill teaches it),
    // `new` allocates them wider, born in the birth shape of that width: the
    // recorded link names a narrower birth whose later keys would all spill,
    // so the caller allocates the ordinary way and records the wider link.
    // A static family's width is its layout's (`object/layout_desc.rs`): the
    // keys its instances gain live in their overflow, not in learned room.
    if birth == 0
        || linked == 0
        || (crate::object::learned_inline_field_count(class_id) > width
            && crate::object::layout_desc::family_of_class(class_id).is_none())
    {
        return None;
    }
    // The derivation the link was recorded for: this evaluation's
    // prototype identity, which the linked shape names.
    let link = recorded_evaluation_prototype_in(cell, class).and_then(|proto| {
        let proto_id =
            crate::object::shapes::stable_declared_linked_proto_id(class_id, proto.to_bits())?;
        (proto_id == cell.get(W_INSTANCE_PROTO_ID)).then_some((proto, proto_id))
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let link = link.map(|(proto, id)| (scope.root_nanbox_f64(proto), id));
    // As wide as the instance the link was recorded on: its birth shape
    // carries that width as its live inline slots, and so does the linked
    // shape, so the width is part of what was recorded.
    let obj = crate::object::alloc_basic::object_alloc_unpublished(class_id, width);
    let Some((proto, proto_id)) = link else {
        crate::object::shapes::stamp_object_shape_id_with_carrier_note(obj, LayoutWord(birth));
        crate::object::field_rep_store::birth_fill_f64_lanes(obj);
        return Some(TemplateInstance::Birth(obj, width));
    };
    let proto_bits = proto.get_nanbox_f64().to_bits();
    crate::object::shapes::stamp_known_prototype_transition(
        obj,
        LayoutWord(linked),
        proto_id,
        proto_bits,
    );
    crate::object::field_rep_store::birth_fill_f64_lanes(obj);
    // As the ordinary link does: the new edge lives in the shape record.
    crate::gc::runtime_shade_external_edge(proto_bits);
    Some(TemplateInstance::Linked(obj))
}

/// After `inst`, allocated `width` slots wide in `birth` by `new` through
/// class object `class`, was linked the ordinary way to the evaluation's
/// prototype `proto_bits`, record that link as the template's, so the
/// evaluation's next instance is born in its result
/// ([`born_linked_instance`]). Only a link whose result is a function of
/// `birth` and the prototype's identity: a meta-less instance whose shape
/// moved to that identity with the same keys, slots and kind.
///
/// # Safety
/// `class` and `inst` are live `ObjectHeader`s.
pub(crate) unsafe fn record_instance_link(
    class: *const ObjectHeader,
    inst: *const ObjectHeader,
    birth: LayoutWord,
    width: u32,
    proto_bits: u64,
) {
    let Some(cell) = class_object_template_cell(class) else {
        return;
    };
    // A1_UNPROVEN: record-first: inst layout word (kind-A/B question for S0f).
    if !cell.owned()
        || birth == LayoutWord(0)
        || !crate::meta_read!(crate::meta_obj_runtime_born!(inst as *mut _)).is_null()
    {
        return;
    }
    let Some(proto_id) =
        crate::object::shapes::stable_declared_linked_proto_id((*inst).class_id, proto_bits)
    else {
        return;
    };
    let linked = crate::object::shapes::object_shape_stamp(inst);
    let (Some(from), Some(to)) = (
        // `birth` is the shape `inst` was allocated in, not the one it carries
        // now, and nothing pins it until below: a held word, checked.
        crate::object::shapes::shape_descriptor_for_word(birth),
        crate::object::shapes::object_shape_descriptor(inst),
    ) else {
        return;
    };
    if linked == LayoutWord(0)
        || linked == birth
        || to.proto_id != proto_id
        || to.keys != from.keys
        || to.logical_key_count != from.logical_key_count
        || to.live_inline_slot_count != from.live_inline_slot_count
        || to.hole_count != from.hole_count
        || to.object_kind != from.object_kind
    {
        return;
    }
    // Both records stay this agent's for its life (the cell names them).
    crate::object::shapes::note_external_shape_carrier(Some(from));
    crate::object::shapes::note_external_shape_carrier(Some(to));
    cell.set(W_INSTANCE_BIRTH, birth.0 as u64 | (width as u64) << 32);
    cell.set(W_INSTANCE_PROTO_ID, proto_id);
    cell.set(W_INSTANCE_LINKED, linked.0 as u64);
}

#[cfg(test)]
#[path = "class_object_template_tests.rs"]
mod tests;

/// The next class-template thread token (image run).
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) fn snap_image_next_token() -> u64 {
    NEXT_THREAD_TOKEN.load(Ordering::Relaxed)
}
