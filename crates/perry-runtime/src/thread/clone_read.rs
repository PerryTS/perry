//! Reader half of the thread clone: a [`SerializedValue`] becomes JS values
//! in the current thread's heap.
//!
//! Every object the reader creates is rooted in one handle scope for the
//! whole read, in creation order, because a later `Ref` may name it and any
//! allocation may move it. Only one scope is used: a nested scope would drop
//! its handles before the outer read is done.

use std::ptr;

use super::{BIGINT_TAG, POINTER_MASK, TAG_UNDEFINED};
use super::{CloneMessage, CloneNode, CloneSlot, SerializedValue, VIEW_KIND_DATA_VIEW};
use super::{
    fs_thread_codec, key_thread_codec, store_thread_array_slot, store_thread_object_field,
};
use crate::codegen_abi::LayoutWord;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::{JSValue, POINTER_TAG};

/// Deserialize a SerializedValue into a NaN-boxed JSValue.
///
/// Allocates any needed objects in the **current thread's** arena: the
/// caller picks the arena by calling this on the receiving thread.
///
/// # Safety
/// `sv` must come from the writer in `clone_write.rs` (or keep its rules).
#[optimize(size)]
pub unsafe fn deserialize_nanbox_on_current_thread(sv: &SerializedValue) -> u64 {
    deserialize_message(sv, false).0
}

unsafe fn unreadable_message() -> crate::error::CoreError {
    crate::error::CoreError::error(heap_string(b"Unable to deserialize cloned data."))
}

/// Asynchronous receivers deliver a failed read as `messageerror`.
///
/// # Safety
/// `sv` must satisfy the writer's rules, as in `deserialize_nanbox_on_current_thread`.
pub unsafe fn deserialize_message_event(
    sv: &SerializedValue,
    include_ports: bool,
) -> (&'static str, f64, f64) {
    if matches!(sv, SerializedValue::UnreadableMessage(_)) {
        return (
            "messageerror",
            unreadable_message().value(),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    let (data, ports) = deserialize_message(sv, include_ports);
    ("message", f64::from_bits(data), f64::from_bits(ports))
}

/// # Safety
/// `sv` must satisfy the writer's rules, as in `deserialize_nanbox_on_current_thread`.
pub unsafe fn deserialize_message(sv: &SerializedValue, include_ports: bool) -> (u64, u64) {
    if matches!(sv, SerializedValue::UnreadableMessage(_)) {
        crate::exception::throw_core(unreadable_message());
    }
    #[cfg(perry_gc_instruments)]
    let _timer = super::clone_timing::CloneTimer::new("deserialize");
    let scope = RuntimeHandleScope::new();
    let mut reader = Reader {
        scope: &scope,
        made: crate::gc::RootedSlice::new(),
        kinds: Vec::new(),
        keep: crate::gc::RootedSlice::new(),
        ports: Vec::new(),
        message: None,
        shapes: Vec::new(),
        strings: Vec::new(),
    };
    let data = scope.root_nanbox_u64(reader.value(sv));
    let ports = include_ports.then(|| scope.root_raw_mut_ptr(crate::array::js_array_alloc(0)));
    if let SerializedValue::Message { data, .. } = sv {
        for index in 0..data.ports.len() {
            let value = reader.port(index);
            if let Some(ports) = &ports {
                // The push may reallocate; keep the array it returns.
                let grown = ports
                    .with_mut_ptr(|p| crate::array::js_array_push_f64(p, f64::from_bits(value)));
                ports.set_raw_mut_ptr(grown);
            }
        }
    }
    (
        data.get_nanbox_u64(),
        ports.map_or(TAG_UNDEFINED, |ports| {
            ports.with_mut_ptr::<u8, _>(|p| JSValue::pointer(p).bits())
        }),
    )
}

/// Whether the writer gave this value an index (`Writer::begin`). The reader
/// must make a slot for exactly these, in the same order.
#[optimize(size)]
fn remembers(sv: &SerializedValue) -> bool {
    matches!(
        sv,
        SerializedValue::MessagePort(_)
            | SerializedValue::RawArray(_)
            | SerializedValue::SlotArray { .. }
            | SerializedValue::ShapeObject { .. }
            | SerializedValue::Array(_)
            | SerializedValue::Object { .. }
            | SerializedValue::Closure { .. }
            | SerializedValue::Class { .. }
            | SerializedValue::ClassEvaluation { .. }
            | SerializedValue::Date(_)
            | SerializedValue::Uint8Array(_)
            | SerializedValue::ArrayBuffer(_)
            | SerializedValue::ResizableArrayBuffer(..)
            | SerializedValue::TransferredArrayBuffer(_)
            | SerializedValue::View { .. }
            | SerializedValue::Map(_)
            | SerializedValue::Set(_)
            | SerializedValue::Error { .. }
            | SerializedValue::RegExp { .. }
            | SerializedValue::Key(_)
    )
}

/// What a slot holds. A view that owns its bytes stands in for the
/// ArrayBuffer it was cloned from: that buffer is made only if a later
/// `Ref` asks for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    Value,
    BytesOfUint8Array,
    BytesOfTypedArray,
}

enum ArrayElements<'m> {
    Values(&'m [SerializedValue]),
    Slots(&'m [CloneSlot]),
}
impl ArrayElements<'_> {
    #[optimize(size)]
    fn len(&self) -> usize {
        match self {
            Self::Values(v) => v.len(),
            Self::Slots(v) => v.len(),
        }
    }
    #[optimize(size)]
    fn holes(&self) -> bool {
        match self {
            Self::Values(v) => v.iter().any(|e| matches!(e, SerializedValue::Hole)),
            Self::Slots(v) => v.iter().any(|e| e.is_hole()),
        }
    }
}

struct Reader<'s, 'm> {
    message: Option<&'m CloneMessage>,
    ports: Vec<Option<RuntimeHandle<'s>>>,
    shapes: Vec<(RuntimeHandle<'s>, u32)>,
    strings: Vec<Option<RuntimeHandle<'s>>>,
    scope: &'s RuntimeHandleScope,
    // `fill` sets these handles: they are the rooted cells themselves.
    made: crate::gc::RootedSlice<'s>,
    kinds: Vec<Made>,
    // Names the handles `ports`, `shapes` and `strings` hold.
    keep: crate::gc::RootedSlice<'s>,
}

impl<'s, 'm> Reader<'s, 'm> {
    fn port(&mut self, index: usize) -> u64 {
        if let Some(root) = &self.ports[index] {
            return root.get_nanbox_u64();
        }
        let value = crate::messaging::port_transport::adopt(&self.message.unwrap().ports[index])
            .map(crate::messaging::port_transfer::adopt)
            .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED));
        let root = self.scope.root_nanbox_f64(value).held(&mut self.keep);
        let bits = root.get_nanbox_u64();
        self.ports[index] = Some(root);
        bits
    }

    #[inline(never)]
    #[optimize(size)]
    fn reserve(&mut self) -> usize {
        let handle = self.scope.root_nanbox_u64(TAG_UNDEFINED);
        self.made.push(handle);
        self.kinds.push(Made::Value);
        self.made.len() - 1
    }

    #[inline(never)]
    #[optimize(size)]
    fn fill(&mut self, slot: usize, bits: u64, made: Made) {
        self.made[slot].set_nanbox_u64(bits);
        self.kinds[slot] = made;
    }

    #[inline(never)]
    #[optimize(size)]
    fn get(&self, slot: usize) -> u64 {
        self.made[slot].get_nanbox_u64()
    }

    #[optimize(size)]
    fn ptr<T>(&self, slot: usize) -> *mut T {
        (self.get(slot) & POINTER_MASK) as *mut T
    }

    /// The value a `Ref` names. For a view that owns its bytes, make its
    /// ArrayBuffer now and remember it.
    #[optimize(size)]
    unsafe fn resolve(&mut self, slot: usize) -> u64 {
        if let Made::Value = self.kinds[slot] {
            return self.get(slot);
        }
        self.view_backing(slot)
    }

    /// The ArrayBuffer of the view in `slot`, which owns its bytes.
    #[inline(never)]
    #[optimize(size)]
    unsafe fn view_backing(&mut self, slot: usize) -> u64 {
        let buffer = match self.kinds[slot] {
            Made::Value => return self.get(slot),
            Made::BytesOfUint8Array => {
                crate::buffer::ensure_buffer_ab_alias(self.ptr::<u8>(slot) as usize)
            }
            Made::BytesOfTypedArray => {
                crate::typedarray_view::js_typed_array_backing_buffer(self.ptr(slot)) as usize
            }
        };
        let bits = JSValue::pointer(buffer as *const u8).bits();
        self.fill(slot, bits, Made::Value);
        bits
    }

    #[optimize(size)]
    unsafe fn value(&mut self, sv: &'m SerializedValue) -> u64 {
        crate::stack_guard::check_native_stack();
        if let SerializedValue::Message { root, data } = sv {
            self.prepare_message(data);
            return self.value(root);
        }
        let slot = if remembers(sv) {
            Some(self.reserve())
        } else {
            None
        };
        let bits = match sv {
            SerializedValue::MessagePort(index) => self.port(*index as usize),
            SerializedValue::RawArray(bits) => JSValue::pointer(
                crate::array::js_array_from_f64(bits.as_ptr().cast(), bits.len() as u32).cast(),
            )
            .bits(),
            SerializedValue::Message { .. } | SerializedValue::UnreadableMessage(_) => {
                unreachable!()
            }
            SerializedValue::StringRef(index) => self.string(*index as usize),
            SerializedValue::ShapeObject { shape, start } => {
                return self.shape_object(slot.unwrap(), *shape as usize, *start as usize);
            }
            SerializedValue::SlotArray {
                start,
                len,
                properties,
            } => {
                return self.slot_array(slot.unwrap(), *start as usize, *len as usize, *properties);
            }
            SerializedValue::Inline(bits) => *bits,
            SerializedValue::Hole => crate::value::TAG_HOLE,
            SerializedValue::Ref(index) => self.resolve(*index as usize),
            SerializedValue::String(bytes) => string_bits(bytes),
            SerializedValue::BigInt(limbs) => {
                let ptr = crate::bigint_hooks::bigint_alloc_with_limbs(limbs);
                BIGINT_TAG | (ptr as u64 & POINTER_MASK)
            }
            // #2089: a fresh DateCell in this thread's arena.
            SerializedValue::Date(ts) => crate::date_hook_slots::alloc_date_cell(*ts).to_bits(),
            SerializedValue::Array(elements) => {
                return self.array(slot.unwrap(), ArrayElements::Values(elements));
            }
            SerializedValue::Object {
                final_constfn,
                class_id,
                parent_class_id,
                fields,
                keys,
            } => {
                return self.object(
                    slot.unwrap(),
                    final_constfn.as_ref(),
                    *class_id,
                    *parent_class_id,
                    fields,
                    keys.as_deref(),
                );
            }
            SerializedValue::Closure {
                info,
                capture_count,
                captures,
            } => return self.closure(slot.unwrap(), *info, *capture_count, captures),
            SerializedValue::Class {
                class_id,
                state,
                parent,
            } => return self.class(slot.unwrap(), *class_id, *state, parent.as_deref()),
            SerializedValue::ClassEvaluation {
                class_id,
                parent,
                captures,
                fields,
            } => {
                return self.class_evaluation(
                    slot.unwrap(),
                    *class_id,
                    parent.as_deref(),
                    captures.as_deref(),
                    fields,
                );
            }
            SerializedValue::BoxedCapture(inner) => {
                // The allocator roots its input; the closure's slot owns the box.
                let value = self.value(inner);
                return POINTER_TAG | crate::r#box::js_box_alloc_bits(value as i64) as u64;
            }
            SerializedValue::ScopeCapture(slots) => return self.scope_capture(slots),
            SerializedValue::Uint8Array(_)
            | SerializedValue::ArrayBuffer(_)
            | SerializedValue::ResizableArrayBuffer(..)
            | SerializedValue::TransferredArrayBuffer(_)
            | SerializedValue::SharedArrayBuffer { .. } => rebuilt_byte_cell(sv),
            SerializedValue::View {
                kind,
                buffer,
                byte_offset,
                length,
            } => return self.view(slot.unwrap(), *kind, buffer, *byte_offset, *length),
            SerializedValue::Map(entries) => return self.map(slot.unwrap(), entries),
            SerializedValue::Set(values) => return self.set(slot.unwrap(), values),
            SerializedValue::Error {
                name,
                message,
                stack,
                cause,
            } => {
                return self.error(
                    slot.unwrap(),
                    name,
                    message.as_deref(),
                    stack.as_deref(),
                    cause.as_deref(),
                );
            }
            SerializedValue::RegExp { source, flags } => self.regexp(source, flags),
            SerializedValue::DetachedFileHandle => match fs_thread_codec() {
                Some(codec) => (codec.build_detached)().to_bits(),
                // Only an armed writer makes this variant, and arming is
                // process-wide.
                None => TAG_UNDEFINED,
            },
            SerializedValue::Key(key) => match key_thread_codec() {
                Some(codec) => (codec.build)(key.clone()).to_bits(),
                // Set before the first key exists, process-wide.
                None => TAG_UNDEFINED,
            },
            // The boundary rejects these before anything is read.
            SerializedValue::Unsupported(_) => TAG_UNDEFINED,
        };
        if let Some(slot) = slot {
            self.fill(slot, bits, Made::Value);
        }
        bits
    }

    #[cold]
    #[optimize(size)]
    unsafe fn prepare_message(&mut self, data: &'m CloneMessage) {
        self.message = Some(data);
        self.ports.resize_with(data.ports.len(), || None);
        self.strings.resize_with(data.strings.len(), || None);
        for shape in &data.shapes {
            let names = &shape.keys;
            let keys = self.keys(names);
            let seed = keys.with_mut_ptr(|keys| {
                crate::object::alloc_plain::alloc_plain_record_with_keys(
                    names.len() as u32,
                    crate::object::ObjectKeys::new(keys, names.len() as u32),
                )
            });
            let id = crate::object::shapes::object_shape_stamp(seed);
            self.shapes
                .push((self.scope.root_raw_mut_ptr(seed).held(&mut self.keep), id.0));
        }
    }

    #[cold]
    #[optimize(size)]
    unsafe fn keys(&self, names: &[Vec<u8>]) -> RuntimeHandle<'s> {
        let keys = self
            .scope
            .root_raw_mut_ptr(crate::array::js_array_alloc(names.len() as u32));
        for (i, name) in names.iter().enumerate() {
            let bits = string_bits(name);
            keys.with_mut_ptr(|keys| store_thread_array_slot(keys, i, bits));
        }
        keys
    }

    #[optimize(size)]
    unsafe fn string(&mut self, index: usize) -> u64 {
        if let Some(handle) = &self.strings[index] {
            return handle.get_nanbox_u64();
        }
        let bits = string_bits(&self.message.unwrap().strings[index]);
        self.strings[index] = Some(self.scope.root_nanbox_u64(bits).held(&mut self.keep));
        bits
    }

    #[optimize(size)]
    unsafe fn read_slot(&mut self, slot: CloneSlot) -> u64 {
        match slot.0 & super::TAG_MASK {
            super::STRING_TAG => self.string((slot.0 & super::POINTER_MASK) as usize),
            super::POINTER_TAG => {
                match &self.message.unwrap().nodes[(slot.0 & super::POINTER_MASK) as usize] {
                    CloneNode::Object { shape, start } => {
                        let slot = self.reserve();
                        self.shape_object(slot, *shape as usize, *start as usize)
                    }
                    CloneNode::Array {
                        start,
                        len,
                        properties,
                    } => {
                        let slot = self.reserve();
                        self.slot_array(slot, *start as usize, *len as usize, *properties)
                    }
                    CloneNode::Ref(index) => self.resolve(*index as usize),
                    CloneNode::Value(value) => self.value(value),
                }
            }
            _ => slot.0,
        }
    }

    #[optimize(size)]
    unsafe fn shape_object(&mut self, slot: usize, shape: usize, start: usize) -> u64 {
        let count = self.message.unwrap().shapes[shape].keys.len();
        let (seed, id) = &self.shapes[shape];
        let obj = seed.with_const_ptr(|seed| {
            crate::object::alloc_plain::alloc_plain_record_inline_keys_stamped(
                count as u32,
                crate::object::object_keys(seed).arr(),
                LayoutWord(*id),
            )
        });
        self.fill(slot, JSValue::pointer(obj.cast()).bits(), Made::Value);
        for i in 0..count {
            let bits = self.read_slot(self.message.unwrap().slots[start + i]);
            store_thread_object_field(self.ptr(slot), i, bits);
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn slot_array(
        &mut self,
        slot: usize,
        start: usize,
        len: usize,
        properties: Option<(u32, u32)>,
    ) -> u64 {
        let elements = &self.message.unwrap().slots[start..start + len];
        self.array(slot, ArrayElements::Slots(elements));
        if let Some((shape, start)) = properties {
            for i in 0..self.message.unwrap().shapes[shape as usize].keys.len() {
                let bits = self.read_slot(self.message.unwrap().slots[start as usize + i]);
                let value = self.scope.root_nanbox_u64(bits);
                let name = &self.message.unwrap().shapes[shape as usize].keys[i];
                let key = heap_string(name);
                let arr = crate::array::array_named_property_set(
                    self.ptr(slot),
                    key,
                    value.get_nanbox_f64(),
                );
                self.fill(slot, JSValue::pointer(arr.cast()).bits(), Made::Value);
            }
        }
        self.get(slot)
    }

    #[inline(never)]
    #[optimize(size)]
    unsafe fn array(&mut self, slot: usize, elements: ArrayElements<'m>) -> u64 {
        let len = elements.len();
        let arr = crate::array::js_array_alloc(len as u32);
        self.fill(slot, JSValue::pointer(arr.cast()).bits(), Made::Value);
        let holes = elements.holes();
        for i in 0..len {
            let bits = match &elements {
                ArrayElements::Values(values) => self.value(&values[i]),
                ArrayElements::Slots(slots) => self.read_slot(slots[i]),
            };
            if holes {
                let arr = crate::array::js_array_push_f64(self.ptr(slot), f64::from_bits(bits));
                self.fill(slot, JSValue::pointer(arr.cast()).bits(), Made::Value);
            } else {
                store_thread_array_slot(self.ptr(slot), i, bits);
            }
        }
        (*self.ptr::<crate::array::ArrayHeader>(slot)).length = len as u32;
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn object(
        &mut self,
        slot: usize,
        final_constfn: Option<&super::constfn_transfer::ConstFnTransferFacts>,
        class_id: u32,
        parent_class_id: u32,
        fields: &'m [SerializedValue],
        keys: Option<&[Vec<u8>]>,
    ) -> u64 {
        let obj = crate::object::js_object_alloc_with_parent(
            class_id,
            parent_class_id,
            fields.len() as u32,
        );
        if class_id == 0 {
            // A class-less object is data only (keys and values, like
            // `JSON.parse` output). Marked before the first stamp so its
            // layout is minted `Ordinary`, the kind a `{}` literal names.
            // SAFETY: `obj` is the unpublished newborn just allocated.
            crate::object::shapes::store_kind::premark_plain_ordinary(obj);
        }
        self.fill(slot, JSValue::pointer(obj as *const u8).bits(), Made::Value);
        for (i, field) in fields.iter().enumerate() {
            let bits = self.value(field);
            // GC_STORE_AUDIT(BARRIERED): deserialized thread object field uses the shared object slot-store helper.
            store_thread_object_field(self.ptr(slot), i, bits);
        }
        if let Some(names) = keys {
            let keys = self.keys(names);
            keys.with_mut_ptr(|keys| crate::object::js_object_set_keys(self.ptr(slot), keys));
        }
        if let (Some(facts), Some(names)) = (final_constfn, keys) {
            let obj = super::constfn_transfer::restore(
                self.ptr(slot),
                class_id,
                fields.len(),
                names,
                facts,
            );
            self.fill(slot, JSValue::pointer(obj as *const u8).bits(), Made::Value);
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn closure(
        &mut self,
        slot: usize,
        info: usize,
        capture_count: u32,
        captures: &'m [SerializedValue],
    ) -> u64 {
        let closure = match crate::object::BuiltinConstructorIdentity::from_header(capture_count) {
            Some(identity) => {
                assert_eq!(info, identity.declaration().info as *const _ as usize);
                assert_eq!(crate::closure::real_capture_count(capture_count), 1);
                crate::object::alloc_builtin_constructor(identity)
            }
            None => crate::closure::js_closure_alloc(
                info as *const crate::closure::JsFunctionInfo,
                capture_count,
            ),
        };
        self.fill(
            slot,
            JSValue::pointer(closure as *const u8).bits(),
            Made::Value,
        );
        for (i, capture) in captures.iter().enumerate() {
            // Reading a capture allocates; the store does not.
            let bits = self.value(capture);
            crate::closure::js_closure_set_capture_f64(
                self.ptr(slot),
                i as u32,
                f64::from_bits(bits),
            );
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn class(
        &mut self,
        slot: usize,
        class_id: u32,
        state: u64,
        parent: Option<&'m SerializedValue>,
    ) -> u64 {
        // Born old and pinned: the address holds across the parent's read.
        let class = crate::object::class_value::class_value_in_state(class_id, state);
        self.fill(slot, JSValue::pointer(class.cast()).bits(), Made::Value);
        if let Some(parent) = parent {
            let parent = self.value(parent);
            crate::object::class_value::constructor_parent_store(class, parent);
        }
        self.get(slot)
    }

    /// Evaluate a class as `ClassExprFresh` does, in its order: the object, the
    /// captured variables, the static fields.
    #[cold]
    #[optimize(size)]
    unsafe fn class_evaluation(
        &mut self,
        slot: usize,
        class_id: u32,
        parent: Option<&'m SerializedValue>,
        captures: Option<&'m [SerializedValue]>,
        fields: &'m [(Vec<u8>, bool, SerializedValue)],
    ) -> u64 {
        use crate::object::field_get_set as class;
        let parent = parent.map_or(TAG_UNDEFINED, |parent| self.value(parent));
        let takes = |name: &[u8]| u32::from(fields.iter().any(|(known, ..)| known == name));
        let obj = class::js_class_evaluation_object_with_parent(
            class_id,
            fields.len() as u32,
            takes(b"length") | takes(b"name") << 1,
            std::ptr::null(),
            f64::from_bits(parent),
        );
        self.fill(slot, JSValue::pointer(obj as *const u8).bits(), Made::Value);
        if let Some(captures) = captures {
            let array = crate::array::js_array_alloc(captures.len() as u32);
            let array = self.scope.root_raw_mut_ptr(array);
            for capture in captures {
                let value = f64::from_bits(self.value(capture));
                let grown = array.with_mut_ptr(|array: *mut crate::array::ArrayHeader| {
                    crate::array::js_array_push_f64(array, value)
                });
                array.set_raw_mut_ptr(grown);
            }
            let caps = || {
                array.with_mut_ptr(|array: *mut crate::array::ArrayHeader| {
                    crate::value::js_nanbox_pointer(array as i64)
                })
            };
            let object = self.ptr::<u8>(slot) as i64;
            class::js_class_object_set_ctor_caps(object, caps(), std::ptr::null());
            crate::object::class_env::adopt_evaluation(
                class_id,
                f64::from_bits(self.get(slot)),
                caps(),
            );
        }
        for (name, private, value) in fields {
            let value = self.scope.root_nanbox_u64(self.value(value));
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let object = self.ptr::<crate::object::ObjectHeader>(slot);
            if *private {
                crate::object::js_class_object_define_static_private(
                    object,
                    key,
                    value.get_nanbox_f64(),
                );
            } else {
                crate::object::js_object_set_field_by_name(object, key, value.get_nanbox_f64());
            }
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn scope_capture(&mut self, slots: &'m [SerializedValue]) -> u64 {
        let base = crate::r#box::scope::js_scope_alloc(slots.len() as i32, TAG_UNDEFINED as i64)
            as usize as *mut u8;
        let rooted = self.scope.root_raw_mut_ptr(base);
        for (i, word) in slots.iter().enumerate() {
            let bits = self.value(word);
            rooted.with_mut_ptr(|base: *mut u8| {
                crate::r#box::scope::js_scope_set(base as i64, i as i32, bits as i64)
            });
        }
        rooted.with_mut_ptr(|base: *mut u8| POINTER_TAG | base as u64)
    }

    #[inline(never)]
    #[optimize(size)]
    unsafe fn view(
        &mut self,
        slot: usize,
        kind: u8,
        buffer: &'m SerializedValue,
        byte_offset: u32,
        length: Option<u32>,
    ) -> u64 {
        let (brand, elem) = if kind == VIEW_KIND_DATA_VIEW {
            (crate::gc::GC_TYPE_BUFFER_DATA_VIEW, 1)
        } else {
            (
                crate::typedarray_hook_slots::type_for_kind(kind),
                crate::typedarray_hook_slots::elem_size_for_kind(kind),
            )
        };
        // Only a fixed-length buffer can collapse into its first full view.
        if let (SerializedValue::ArrayBuffer(bytes), Some(length)) = (buffer, length)
            && kind != VIEW_KIND_DATA_VIEW
            && byte_offset == 0
            && length as usize * elem == bytes.len()
        {
            let buffer_slot = self.reserve();
            let (bits, made) = if kind == crate::typedarray_hook_slots::KIND_UINT8 {
                (owned_uint8array(bytes), Made::BytesOfUint8Array)
            } else {
                (
                    owned_typed_array(kind, length, bytes),
                    Made::BytesOfTypedArray,
                )
            };
            self.fill(slot, bits, Made::Value);
            self.fill(buffer_slot, bits, made);
            return bits;
        }
        let buffer = (self.value(buffer) & POINTER_MASK) as usize;
        let available = crate::buffer::store::length(buffer);
        debug_assert!(byte_offset as usize + length.unwrap_or(0) as usize * elem <= available);
        let count = length.unwrap_or_else(|| ((available - byte_offset as usize) / elem) as u32);
        let view =
            crate::buffer::store::new_view(brand, buffer, byte_offset, count, length.is_none());
        let bits = JSValue::pointer(view.cast()).bits();
        self.fill(slot, bits, Made::Value);
        bits
    }

    #[cfg(feature = "regex-engine")]
    #[optimize(size)]
    unsafe fn regexp(&mut self, source: &[u8], flags: &[u8]) -> u64 {
        let source = self.scope.root_nanbox_u64(string_bits(source));
        let flags = string_bits(flags);
        let re = crate::regex::hooked::new(
            (source.get_nanbox_u64() & POINTER_MASK) as *const _,
            (flags & POINTER_MASK) as *const _,
        );
        JSValue::pointer(re as *const u8).bits()
    }

    /// Without the regex engine no RegExp can exist to be sent.
    #[cfg(not(feature = "regex-engine"))]
    #[optimize(size)]
    unsafe fn regexp(&mut self, _source: &[u8], _flags: &[u8]) -> u64 {
        TAG_UNDEFINED
    }

    #[optimize(size)]
    unsafe fn map(
        &mut self,
        slot: usize,
        entries: &'m [(SerializedValue, SerializedValue)],
    ) -> u64 {
        let map = crate::map::js_map_alloc((entries.len() as u32).max(8));
        self.fill(slot, JSValue::pointer(map as *const u8).bits(), Made::Value);
        for (key, value) in entries {
            // Reading the value allocates, so the key waits in a root.
            let key = self.value(key);
            let key = self.scope.root_nanbox_u64(key);
            let value = self.value(value);
            let map =
                crate::map::js_map_set(self.ptr(slot), key.get_nanbox_f64(), f64::from_bits(value));
            self.fill(slot, JSValue::pointer(map as *const u8).bits(), Made::Value);
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn set(&mut self, slot: usize, values: &'m [SerializedValue]) -> u64 {
        let set = crate::set::js_set_alloc((values.len() as u32).max(8));
        self.fill(slot, JSValue::pointer(set as *const u8).bits(), Made::Value);
        for value in values {
            let value = self.value(value);
            let set = crate::set::js_set_add(self.ptr(slot), f64::from_bits(value));
            self.fill(slot, JSValue::pointer(set as *const u8).bits(), Made::Value);
        }
        self.get(slot)
    }

    #[optimize(size)]
    unsafe fn error(
        &mut self,
        slot: usize,
        name: &[u8],
        message: Option<&[u8]>,
        stack: Option<&[u8]>,
        cause: Option<&'m SerializedValue>,
    ) -> u64 {
        let kind = crate::error::error_kind_for_name(name);
        let message = message.map_or(ptr::null_mut(), |bytes| heap_string(bytes));
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let err = crate::error::js_error_new_kind_with_options(kind, message, undefined);
        self.fill(slot, JSValue::pointer(err as *const u8).bits(), Made::Value);
        if let Some(stack) = stack {
            let text = heap_string(stack);
            crate::error::error_set_stack(self.ptr(slot), text);
        } else {
            // A missing serialized stack must shadow the receiver's freshly
            // captured native stack, not expose a new diagnostic.
            let descriptor = self
                .scope
                .root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            let value_key = heap_string(b"value");
            descriptor.with_mut_ptr(|descriptor| {
                crate::object::js_object_set_field_by_name(descriptor, value_key, undefined)
            });
            let stack_key = string_bits(b"stack");
            let descriptor = descriptor.with_mut_ptr::<u8, _>(|d| JSValue::pointer(d).bits());
            crate::object::js_object_define_property(
                f64::from_bits(self.get(slot)),
                f64::from_bits(stack_key),
                f64::from_bits(descriptor),
            );
        }
        if let Some(cause) = cause {
            let cause = self.value(cause);
            crate::error::error_set_cause(self.ptr(slot), f64::from_bits(cause));
        }
        self.get(slot)
    }
}

#[optimize(size)]
unsafe fn string_bits(bytes: &[u8]) -> u64 {
    JSValue::string_ptr(heap_string(bytes)).bits()
}

#[optimize(size)]
unsafe fn heap_string(bytes: &[u8]) -> *mut crate::string::StringHeader {
    crate::string::js_string_from_bytes(
        if bytes.is_empty() {
            ptr::null()
        } else {
            bytes.as_ptr()
        },
        bytes.len() as u32,
    )
}

/// The byte cell a message holds, in this thread's arena. The writer makes
/// these forms only from a byte cell (`clone_write.rs`), so one exists.
///
/// This function, [`Reader::view`] and [`Reader::view_backing`] hold every
/// allocation of a byte cell the reader makes. Never inlined: the byte-cell
/// births check cuts its walk at the three
/// (`scripts/gc_call_effects/byte_cell_births.txt`).
#[inline(never)]
#[optimize(size)]
unsafe fn rebuilt_byte_cell(sv: &SerializedValue) -> u64 {
    match sv {
        SerializedValue::Uint8Array(bytes) => owned_uint8array(bytes),
        SerializedValue::ArrayBuffer(bytes) => array_buffer(bytes),
        SerializedValue::ResizableArrayBuffer(bytes, max) => {
            let buffer =
                crate::buffer::alloc_resizable_array_buffer(bytes.len() as i32, *max as i32);
            fill_bytes(buffer.cast(), bytes)
        }
        SerializedValue::TransferredArrayBuffer(store) => {
            JSValue::pointer(store.take_buffer().cast()).bits()
        }
        SerializedValue::SharedArrayBuffer { addr } => {
            // Same process-global store (#4913), no copy. Its header
            // carries the SharedArrayBuffer brand (#10694), so this
            // thread's checks recognise it without registering it.
            JSValue::pointer(crate::shared_sab::wrap_shared_sab(*addr).cast::<u8>()).bits()
        }
        _ => unreachable!(),
    }
}

/// Perry's Uint8Array is a `BufferHeader` plus a brand; restore both (#10103).
#[optimize(size)]
unsafe fn owned_uint8array(bytes: &[u8]) -> u64 {
    let buffer = new_buffer(crate::buffer::bytes::Brand::Uint8Array, bytes);
    JSValue::pointer(buffer as *const u8).bits()
}

#[optimize(size)]
unsafe fn array_buffer(bytes: &[u8]) -> u64 {
    let buffer = new_buffer(crate::buffer::bytes::Brand::ArrayBuffer, bytes);
    JSValue::pointer(buffer as *const u8).bits()
}

#[optimize(size)]
unsafe fn new_buffer(
    brand: crate::buffer::bytes::Brand,
    bytes: &[u8],
) -> *mut crate::buffer::BufferHeader {
    JSValue::from_bits(crate::buffer::bytes::from_slice(brand, bytes).to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

#[optimize(size)]
unsafe fn owned_typed_array(kind: u8, length: u32, bytes: &[u8]) -> u64 {
    let ta = crate::typedarray_hook_slots::typed_array_alloc(kind, length);
    fill_bytes(ta.cast(), bytes)
}

unsafe fn fill_bytes(ptr: *mut u8, bytes: &[u8]) -> u64 {
    if !bytes.is_empty() {
        crate::buffer::bytes::no_gc(|scope| {
            let value = crate::value::js_nanbox_pointer(ptr as i64);
            let destination = crate::buffer::bytes::bytes_mut(value, scope)
                .expect("fresh byte store must expose its bytes");
            destination[..bytes.len()].copy_from_slice(bytes);
        });
    }
    JSValue::pointer(ptr).bits()
}
