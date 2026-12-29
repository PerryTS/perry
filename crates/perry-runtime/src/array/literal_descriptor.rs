//! Materialization of constant trees with compiler-authored record layouts.
//! The schema table contains addresses of existing module root slots, never a
//! cached heap pointer. Each keys slot holds a JSValue word. Every invocation
//! creates fresh arrays and objects.

#[cfg(test)]
use crate::codegen_abi::LayoutWord;
use crate::value::JSValue;

/// Keep in sync with perry-codegen::expr::literal_descriptor::SHAPE_TYPE.
#[repr(C)]
pub struct LiteralShape {
    class_id: u32,
    field_count: u32,
    keys_slot: *const u64,
    shape_id_slot: *const u32,
    raw_mask: *const u64,
    raw_mask_len: u32,
    pointer_mask: *const u64,
    pointer_mask_len: u32,
    /// Capacity only; descriptor payload still contains exactly field_count values.
    /// This occupies LP64 padding.
    allocation_width: u32,
    /// The birth rep codegen gave the shape id (charter step 5).
    rep: u64,
    /// The layout descriptor of a class born on a fixed layout, else null.
    /// Its first `field_count` slots are the literal's keys in source order.
    layout: *const crate::object::layout_desc::PerryLayoutDesc,
}

impl LiteralShape {
    /// A record of `field_count` values on `layout`.
    #[cfg(test)]
    pub(crate) fn on_layout(
        layout: *const crate::object::layout_desc::PerryLayoutDesc,
        field_count: u32,
    ) -> Self {
        Self {
            class_id: 0,
            field_count,
            keys_slot: std::ptr::null(),
            shape_id_slot: std::ptr::null(),
            raw_mask: std::ptr::null(),
            raw_mask_len: 0,
            pointer_mask: std::ptr::null(),
            pointer_mask_len: 0,
            allocation_width: field_count,
            rep: 0,
            layout,
        }
    }

    /// One record, before its values: on the class's fixed layout when it has
    /// one, as every other birth of the class is.
    fn bear(&self) -> Option<*mut crate::object::ObjectHeader> {
        if !self.layout.is_null() {
            // SAFETY: codegen names a literal-section descriptor of this program.
            return Some(unsafe { crate::object::layout_desc::alloc_literal_layout(self.layout) });
        }
        if self.keys_slot.is_null() || self.shape_id_slot.is_null() {
            return None;
        }
        Some(
            crate::object::alloc::js_object_alloc_class_inline_keys_stamped(
                self.class_id,
                0,
                self.allocation_width,
                JSValue::from_bits(unsafe { *self.keys_slot }).as_pointer::<super::ArrayHeader>()
                    as *mut super::ArrayHeader,
                unsafe { *self.shape_id_slot },
                self.rep,
            ),
        )
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    shapes: &'a [LiteralShape],
    /// Closure nodes' records and source words (`crate::closure::births`).
    births: &'a [crate::closure::births::ClosureBirth],
    sources: crate::closure::births::BirthSources<'a>,
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, len: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(len)?;
        let bytes = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn value(&mut self, depth: usize) -> Option<JSValue> {
        if depth > 128 {
            return None;
        }
        match self.take(1)?[0] {
            0 => Some(JSValue::number(f64::from_le_bytes(
                self.take(8)?.try_into().ok()?,
            ))),
            1 => {
                let count = self.u32()?;
                if count as usize > self.bytes.len() - self.pos {
                    return None;
                }
                let array = super::js_array_alloc_literal(count);
                let mut numeric = count != 0;
                for i in 0..count {
                    numeric &= self.bytes.get(self.pos) == Some(&0);
                    let value = self.value(depth + 1)?;
                    // The common store maintains string sharing, array element
                    // facts, GC slot layout and write barriers.
                    unsafe { super::store_array_slot(array, i as usize, value.bits()) };
                }
                if numeric {
                    super::js_array_mark_numeric_f64_layout(array);
                }
                Some(JSValue::pointer(array as *const u8))
            }
            2 => Some(JSValue::bool(true)),
            3 => Some(JSValue::bool(false)),
            4 => Some(JSValue::null()),
            5 => Some(JSValue::undefined()),
            6 => {
                let len = self.u32()?;
                let bytes = self.take(len as usize)?;
                let string = crate::string::js_string_from_bytes(bytes.as_ptr(), len);
                Some(JSValue::from_bits(
                    crate::value::js_nanbox_string(string as i64).to_bits(),
                ))
            }
            7 => {
                let index = self.u32()? as usize;
                let shape = self.shapes.get(index)?;
                let object = shape.bear()?;
                for i in 0..shape.field_count {
                    let value = self.value(depth + 1)?;
                    crate::object::js_object_set_field(object, i, value);
                }
                Some(JSValue::pointer(object as *const u8))
            }
            8 => {
                let index = self.u32()? as usize;
                let birth = self.births.get(index)?;
                let closure = crate::closure::births::bear(birth, self.sources)?;
                Some(JSValue::pointer(closure as *const u8))
            }
            _ => None,
        }
    }
}

/// Inputs are compiler-owned static data. GC suppression protects partial
/// trees during recursive allocation, just as for the existing constant-array
/// descriptor and JSON parser. No user code runs in this materializer.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_from_literal_descriptor(
    bytes: *const u8,
    len: u32,
    shapes: *const LiteralShape,
    shape_count: u32,
) -> f64 {
    let sources = unsafe {
        crate::closure::births::BirthSources::from_raw(std::ptr::null(), 0, std::ptr::null(), 0)
    };
    materialize(bytes, len, shapes, shape_count, &[], sources)
}

crate::cteval!(pure);
/// A descriptor whose tree also holds fresh closures (node 8): `births` are
/// their records, `capture_indices`/`words` the caller's capture source words
/// (`crate::closure::births`). The closures are born in tree order, the order
/// the inline evaluation of the same literal bears them.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_from_literal_descriptor_closures(
    bytes: *const u8,
    len: u32,
    shapes: *const LiteralShape,
    shape_count: u32,
    births: *const crate::closure::births::ClosureBirth,
    birth_count: u32,
    capture_indices: *const u32,
    index_count: u32,
    words: *const u64,
    word_count: u32,
) -> f64 {
    let births = if births.is_null() || birth_count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(births, birth_count as usize) }
    };
    let sources = unsafe {
        crate::closure::births::BirthSources::from_raw(
            capture_indices,
            index_count,
            words,
            word_count,
        )
    };
    materialize(bytes, len, shapes, shape_count, births, sources)
}

/// A fresh enum object (an enum IIFE over `E || {}`, codegen
/// `literal_descriptor::lower_enum_image`). The IIFE's stores are ordinary
/// `[[Set]]`s on a new `{}`; while `%Object.prototype%` is pristine none of
/// them can reach an accessor or a read-only key (the compiler refused
/// `__proto__`), so their result is exactly the object the descriptor
/// births: the stores' keys in first-store order, each with its last value.
/// Otherwise (or with no shape) the stores run as written on a new object,
/// in source order and in the IIFE's mode (`strict`), so a program's
/// accessor sees each of them and a failed store throws where it would.
#[unsafe(no_mangle)]
pub extern "C" fn js_enum_from_literal_descriptor(
    bytes: *const u8,
    len: u32,
    shapes: *const LiteralShape,
    shape_count: u32,
    stores: *const u8,
    stores_len: u32,
    strict: i32,
) -> f64 {
    if shape_count != 0
        && crate::object::builtin_proto::pristine(
            crate::object::builtin_proto::BuiltinProto::Object,
        )
    {
        let image = js_value_from_literal_descriptor(bytes, len, shapes, shape_count);
        if image.to_bits() != JSValue::undefined().bits() {
            return image;
        }
    }
    let layout = if shapes.is_null() || shape_count == 0 {
        std::ptr::null()
    } else {
        // SAFETY: codegen passes `shape_count` records.
        unsafe { (*shapes).layout }
    };
    replay_enum_stores(layout, stores, stores_len, strict)
}

/// The enum IIFE's stores on a new `{}`, in source order. Each value and
/// key is built before its store, which may run program code (an accessor
/// on `%Object.prototype%`) and collect. An enum whose class has a fixed
/// layout starts on it, every key absent: each store fills its key's slot.
fn replay_enum_stores(
    layout: *const crate::object::layout_desc::PerryLayoutDesc,
    stores: *const u8,
    stores_len: u32,
    strict: i32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(if layout.is_null() {
        crate::object::js_object_alloc_plain(0)
    } else {
        // SAFETY: a literal-section descriptor of this program.
        unsafe { crate::object::layout_desc::alloc_literal_layout(layout) }
    });
    if stores.is_null() || stores_len == 0 {
        return object.with_const_ptr::<u8, _>(|p| crate::value::js_nanbox_pointer(p as i64));
    }
    let bytes = unsafe { std::slice::from_raw_parts(stores, stores_len as usize) };
    let mut reader = Reader {
        bytes,
        shapes: &[],
        births: &[],
        sources: unsafe {
            crate::closure::births::BirthSources::from_raw(std::ptr::null(), 0, std::ptr::null(), 0)
        },
        pos: 0,
    };
    let count = reader.u32().unwrap_or(0);
    for _ in 0..count {
        let Some(key_len) = reader.u32() else { break };
        let Some(key) = reader.take(key_len as usize) else {
            break;
        };
        let key = scope.root_string_ptr(crate::string::js_string_from_bytes(key.as_ptr(), key_len));
        let Some(value) = reader.value(0) else { break };
        let value = scope.root_nanbox_f64(f64::from_bits(value.bits()));
        // The `P[k] = v` of the IIFE: PutValue with `P` as the receiver.
        let target = object.with_const_ptr::<u8, _>(|p| crate::value::js_nanbox_pointer(p as i64));
        let key = key
            .with_const_ptr::<crate::StringHeader, _>(|p| crate::value::js_nanbox_string(p as i64));
        crate::proxy::js_put_value_set(target, key, value.get_nanbox_f64(), target, strict);
    }
    object.with_const_ptr::<u8, _>(|p| crate::value::js_nanbox_pointer(p as i64))
}

fn materialize(
    bytes: *const u8,
    len: u32,
    shapes: *const LiteralShape,
    shape_count: u32,
    births: &[crate::closure::births::ClosureBirth],
    sources: crate::closure::births::BirthSources<'_>,
) -> f64 {
    if bytes.is_null() || shapes.is_null() || len == 0 || shape_count == 0 {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    let mut reader = Reader {
        bytes: unsafe { std::slice::from_raw_parts(bytes, len as usize) },
        shapes: unsafe { std::slice::from_raw_parts(shapes, shape_count as usize) },
        births,
        sources,
        pos: 0,
    };
    f64::from_bits(reader.value(0).unwrap_or_else(JSValue::undefined).bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn literal_shape_record_has_codegens_lp64_layout() {
        // Codegen emits arrays of these C records.
        assert_eq!(std::mem::size_of::<LiteralShape>(), 72);
        assert_eq!(std::mem::offset_of!(LiteralShape, layout), 64);
        assert_eq!(std::mem::offset_of!(LiteralShape, allocation_width), 52);
        assert_eq!(std::mem::offset_of!(LiteralShape, pointer_mask), 40);
        assert_eq!(std::mem::offset_of!(LiteralShape, rep), 56);
    }

    #[test]
    fn literal_descriptor_preserves_shape_freshness_and_traced_children() {
        let _guard = crate::gc::CopyingNurseryTestGuard::new(0);
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _evacuation = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
        let _verification = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
        crate::gc::register_runtime_handle_root_scanner_for_tests();
        const RAW: &[u64] = &[1];
        const POINTERS: &[u64] = &[2];
        const CLASS_ID: u32 = 1017301;
        let mut keys = JSValue::pointer(crate::object::js_build_class_keys_array(
            CLASS_ID,
            2,
            b"id\0name\0".as_ptr(),
            8,
            0,
        ) as *const u8)
        .bits();
        crate::gc::js_gc_register_global_root(&mut keys as *mut u64 as i64);
        let shape_id = crate::object::shapes::js_object_layout_for_class_keys_live(
            JSValue::from_bits(keys).as_pointer::<crate::array::ArrayHeader>() as u64,
            2,
            3,
            CLASS_ID,
            0,
        );
        let shape = LiteralShape {
            class_id: CLASS_ID,
            field_count: 2,
            keys_slot: &keys,
            shape_id_slot: &shape_id,
            raw_mask: RAW.as_ptr(),
            raw_mask_len: 1,
            pointer_mask: POINTERS.as_ptr(),
            pointer_mask_len: 1,
            allocation_width: 3,
            rep: 0,
            layout: std::ptr::null(),
        };
        // {id:-0, name:"snowman☃"}, using the public compiler/runtime ABI.
        let mut bytes = vec![7, 0, 0, 0, 0, 0];
        bytes.extend_from_slice(&(-0.0_f64).to_le_bytes());
        bytes.push(6);
        let name = "snowman☃".as_bytes();
        bytes.extend_from_slice(&(name.len() as u32).to_le_bytes());
        bytes.extend_from_slice(name);
        let scope = crate::gc::RuntimeHandleScope::new();
        let a = scope.root_nanbox_f64(js_value_from_literal_descriptor(
            bytes.as_ptr(),
            bytes.len() as u32,
            &shape,
            1,
        ));
        let b = scope.root_nanbox_f64(js_value_from_literal_descriptor(
            bytes.as_ptr(),
            bytes.len() as u32,
            &shape,
            1,
        ));
        assert_ne!(a.get_nanbox_f64().to_bits(), b.get_nanbox_f64().to_bits());
        let object = |handle: &crate::gc::RuntimeHandle<'_>| {
            JSValue::from_bits(handle.get_nanbox_f64().to_bits())
                .as_pointer::<crate::object::ObjectHeader>()
        };
        let a_ptr = object(&a);
        assert_eq!(unsafe { (*a_ptr).class_id }, CLASS_ID);
        assert_eq!(
            unsafe { crate::object::shapes::object_shape_stamp(a_ptr) },
            LayoutWord(shape_id)
        );
        assert_eq!(unsafe { crate::object::object_live_slot_count(a_ptr) }, 3);
        assert_eq!(
            crate::object::js_object_get_field(a_ptr, 2).bits(),
            JSValue::undefined().bits()
        );
        let _header = unsafe { crate::value::addr_class::try_read_gc_header(a_ptr as usize) }
            .expect("the descriptor must allocate a managed object");
        assert_eq!(
            crate::object::js_object_get_field(a_ptr, 0).bits(),
            (-0.0_f64).to_bits()
        );
        assert!(crate::object::js_object_get_field(a_ptr, 1).is_string());
        crate::object::js_object_set_field(a_ptr as *mut _, 0, JSValue::number(99.0));
        let cycles = crate::gc::collections_run();
        crate::gc::gc_collect_minor();
        assert!(crate::gc::collections_run() > cycles);
        assert_eq!(keys & crate::value::TAG_MASK, crate::value::POINTER_TAG);
        assert!(
            crate::gc::kept_in_place(object(&a), a_ptr),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            crate::object::js_object_get_field(object(&a), 0).as_number(),
            99.0
        );
        assert_eq!(
            crate::object::js_object_get_field(object(&b), 0).bits(),
            (-0.0_f64).to_bits()
        );
        let expected_name = scope.root_string_ptr(crate::string::js_string_from_bytes(
            name.as_ptr(),
            name.len() as u32,
        ));
        let actual_name = crate::object::js_object_get_field(object(&b), 1);
        assert_eq!(
            crate::value::js_jsvalue_equals(
                f64::from_bits(actual_name.bits()),
                expected_name.with_const_ptr::<crate::StringHeader, _>(|ptr| {
                    crate::value::js_nanbox_string(ptr as i64)
                }),
            ),
            1
        );
    }

    #[test]
    fn literal_descriptor_rejects_truncated_data_and_invalid_shape_indices() {
        let shape = LiteralShape {
            class_id: 0,
            field_count: 0,
            keys_slot: std::ptr::null(),
            shape_id_slot: std::ptr::null(),
            raw_mask: std::ptr::null(),
            raw_mask_len: 0,
            pointer_mask: std::ptr::null(),
            pointer_mask_len: 0,
            allocation_width: 2,
            rep: 0,
            layout: std::ptr::null(),
        };
        for bytes in [
            &[0_u8][..],
            &[6, 10, 0, 0, 0],
            &[7, 1, 0, 0, 0],
            &[1, 255, 255, 255, 255],
        ] {
            assert_eq!(
                js_value_from_literal_descriptor(bytes.as_ptr(), bytes.len() as u32, &shape, 1)
                    .to_bits(),
                JSValue::undefined().bits()
            );
        }
    }
}
