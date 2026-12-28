//! Inline `arr.pop()` for a receiver the HIR admits as an Array.
//!
//! `js_array_pop_f64`'s own fast path is a handful of header tests and one
//! length store, but it is reached through a call, a heap-address
//! classification (`try_read_gc_header`) and — for anything it declines — a
//! tower of subclass / plain-object probes. In the wolf-ecs entity cycle the
//! plain-array `packed.pop()` of `SparseSet.remove` and `createEntity` is 8–10%
//! of self time with nothing but that fast path running (Linux `perf`, 10 s
//! twins). This emits that fast path inline and keeps the runtime call as the
//! fallback for everything else. The inline arm needs:
//!
//! * a `POINTER`-tagged heap handle (the receiver may be a claimed, not
//!   proven, Array: a String or a NaN-boxed number takes the call);
//! * `GC_TYPE_ARRAY`, not forwarded (`GC_FLAG_FORWARDED`), none of
//!   `FROZEN | SEALED | NO_EXTEND` in `_reserved` and no named layout
//!   (`ArrayHeader.named`) — a frozen array or a non-writable `length` must
//!   throw, a descriptor-bearing one needs the descriptor-aware `[[Delete]]`;
//! * `PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED == 0` — a polluted
//!   `Array.prototype` can intercept the element read;
//! * `PERRY_GC_SATB_MARKING == 0`: while a cycle marks, the popped word must
//!   reach the SATB log, which `js_array_pop_f64` does
//!   (`array_truncate_length`);
//! * `0 < length <= capacity <= 100_000_000` and the popped slot is not the
//!   hole sentinel (a hole reads through the prototype chain).
//!
//! On the inline arm the element is read, `length` is decremented and the
//! element returned. Nothing is allocated and no pointer is stored (the
//! length word is an `i32`), so it owes no write barrier. An empty array takes
//! the call (it answers `undefined`, and that arm is the runtime's to keep
//! fast).
use crate::types::{DOUBLE, I1, I8, I16, I32, I64};

use super::{FnCtx, unbox_to_i64};

/// `FROZEN | SEALED | NO_EXTEND` in the GcHeader's `_reserved` word (0x007) —
/// the same mask `js_array_pop_f64` tests. Element descriptors (a
/// non-writable `length`) live in the array's named layout, tested beside it.
const POP_BLOCKING_FLAGS_I16: &str = "7";
const POINTER_TAG_HI16: &str = "32765"; // 0x7FFD
const HANDLE_BAND_TOP: &str = crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL;
const GC_FLAG_FORWARDED_I8: &str = "-128"; // 0x80 as i8
const MAX_FAST_LENGTH_I32: &str = "100000000";

/// Lower `recv.pop()` for an Array-admitted receiver: the inline tier above
/// with `js_array_pop_f64` behind it. Returns the popped element (boxed).
pub(crate) fn lower_array_pop_inline(ctx: &mut FnCtx<'_>, recv_box: &str) -> String {
    let meta_offset = crate::target_layout::object_meta_slot_offset_bytes(
        ctx.target_triple,
        crate::target_layout::HeaderForm::Meta,
    )
    .to_string();
    let hdr_idx = ctx.new_block("apop.hdr");
    // An elements-backed Array subclass (`ObjectMeta.elements`, word 12) pops
    // from its store: the header gate resolves the payload and the same
    // length/read/take blocks run on it, so `sub.pop()` stops paying a runtime
    // entry that only re-derives the store (5.1% of the wolf-ecs entity cycle).
    let elem_idx = ctx.new_block("apop.elements");
    let elem_check_idx = ctx.new_block("apop.elements.check");
    let len_idx = ctx.new_block("apop.len");
    let read_idx = ctx.new_block("apop.read");
    let take_idx = ctx.new_block("apop.take");
    let slow_idx = ctx.new_cold_block("apop.slow");
    let merge_idx = ctx.new_block("apop.merge");
    let hdr_label = ctx.block_label(hdr_idx);
    let elem_label = ctx.block_label(elem_idx);
    let elem_check_label = ctx.block_label(elem_check_idx);
    let len_label = ctx.block_label(len_idx);
    let read_label = ctx.block_label(read_idx);
    let take_label = ctx.block_label(take_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);

    let heap_limit =
        crate::target_layout::heap_addr_upper_bound_exclusive(ctx.target_triple).to_string();
    let handle = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        let tag = blk.lshr(I64, &bits, "48");
        let is_ptr = blk.icmp_eq(I64, &tag, POINTER_TAG_HI16);
        let handle = unbox_to_i64(blk, recv_box);
        let above_band = blk.icmp_ugt(I64, &handle, HANDLE_BAND_TOP);
        let below_heap = blk.icmp_ult(I64, &handle, &heap_limit);
        let in_heap = blk.and(I1, &above_band, &below_heap);
        let heap_candidate = blk.and(I1, &is_ptr, &in_heap);
        blk.cond_br(&heap_candidate, &hdr_label, &slow_label);
        handle
    };

    ctx.current_block = hdr_idx;
    {
        let blk = ctx.block();
        // GcHeader precedes the array: obj_type @-8 (i8), gc_flags @-7 (i8),
        // _reserved @-6 (i16).
        let gc_type_addr = blk.sub(I64, &handle, "8");
        let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
        let gc_type = blk.load(I8, &gc_type_ptr);
        let is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type);
        let gc_flags_addr = blk.sub(I64, &handle, "7");
        let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
        let gc_flags = blk.load(I8, &gc_flags_ptr);
        let fwd_bits = blk.and(I8, &gc_flags, GC_FLAG_FORWARDED_I8);
        let not_fwd = blk.icmp_eq(I8, &fwd_bits, "0");
        let reserved_addr = blk.sub(I64, &handle, "6");
        let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
        let reserved = blk.load(I16, &reserved_ptr);
        let blocking = blk.and(I16, &reserved, POP_BLOCKING_FLAGS_I16);
        let unflagged = blk.icmp_eq(I16, &blocking, "0");
        let has_named = crate::expr::array_proto_guard::emit_array_has_named_layout(blk, &handle);
        let no_named = blk.xor(I1, &has_named, "true");
        let plain = blk.and(I1, &unflagged, &no_named);
        // #10593: the process-wide byte AND this array's own custom-proto bit.
        let prototype_clean =
            crate::expr::array_proto_guard::emit_array_method_admission(blk, &reserved);
        let mut ok = blk.and(I1, &not_fwd, &plain);
        ok = blk.and(I1, &ok, &prototype_clean);
        let array_ok = blk.and(I1, &ok, &is_array);
        // A `GC_TYPE_OBJECT` receiver may be an elements-backed Array
        // subclass; anything else keeps the runtime entry.
        let is_object = crate::target_layout::emit_object_has_meta_word(blk, I8, &gc_type);
        blk.cond_br(&array_ok, &len_label, &elem_label);
        let _ = is_object;
    }
    let hdr_end = ctx.block_label(hdr_idx);

    // Each load sits behind the branch that proves its address lies inside a
    // live allocation: only a GC_TYPE_OBJECT receiver reads its meta slot,
    // and `ObjectMeta.elements` (word 12) is read only through a non-null
    // meta pointer. (A `select` substituting the receiver for a null meta
    // pointer still loaded `receiver + 96`, past the end of a small array
    // allocated at the end of a page.)
    ctx.current_block = elem_idx;
    let elem_meta_idx = ctx.new_block("apop.elements.meta");
    let elem_load_idx = ctx.new_block("apop.elements.load");
    let elem_meta_label = ctx.block_label(elem_meta_idx);
    let elem_load_label = ctx.block_label(elem_load_idx);
    {
        let blk = ctx.block();
        let gc_type_addr = blk.sub(I64, &handle, "8");
        let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
        let gc_type = blk.load(I8, &gc_type_ptr);
        let is_object = crate::target_layout::emit_object_has_meta_word(blk, I8, &gc_type);
        blk.cond_br(&is_object, &elem_meta_label, &slow_label);
    }
    ctx.current_block = elem_meta_idx;
    let meta = {
        let blk = ctx.block();
        let meta_addr = blk.add(I64, &handle, &meta_offset);
        let meta_slot = blk.inttoptr(I64, &meta_addr);
        let meta = blk.load(I64, &meta_slot);
        let has_meta = blk.icmp_ne(I64, &meta, "0");
        blk.cond_br(&has_meta, &elem_load_label, &slow_label);
        meta
    };
    ctx.current_block = elem_load_idx;
    let store = {
        let blk = ctx.block();
        let meta_ptr = blk.inttoptr(I64, &meta);
        let store_slot = blk.gep(I64, &meta_ptr, &[(I64, "12")]);
        let store = blk.load(I64, &store_slot);
        let has_store = blk.icmp_ne(I64, &store, "0");
        blk.cond_br(&has_store, &elem_check_label, &slow_label);
        store
    };

    ctx.current_block = elem_check_idx;
    {
        let blk = ctx.block();
        let gc_type_addr = blk.sub(I64, &store, "8");
        let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
        let gc_type = blk.load(I8, &gc_type_ptr);
        let is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type);
        let gc_flags_addr = blk.sub(I64, &store, "7");
        let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
        let gc_flags = blk.load(I8, &gc_flags_ptr);
        let fwd_bits = blk.and(I8, &gc_flags, GC_FLAG_FORWARDED_I8);
        let not_fwd = blk.icmp_eq(I8, &fwd_bits, "0");
        let reserved_addr = blk.sub(I64, &store, "6");
        let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
        let reserved = blk.load(I16, &reserved_ptr);
        let blocking = blk.and(I16, &reserved, POP_BLOCKING_FLAGS_I16);
        let unflagged = blk.icmp_eq(I16, &blocking, "0");
        let has_named = crate::expr::array_proto_guard::emit_array_has_named_layout(blk, &store);
        let no_named = blk.xor(I1, &has_named, "true");
        let plain = blk.and(I1, &unflagged, &no_named);
        let mut ok = blk.and(I1, &is_array, &not_fwd);
        ok = blk.and(I1, &ok, &plain);
        blk.cond_br(&ok, &len_label, &slow_label);
    }
    let elem_end = ctx.block_label(elem_check_idx);

    ctx.current_block = len_idx;
    let payload = ctx
        .block()
        .phi(I64, &[(&handle, &hdr_end), (&store, &elem_end)]);
    let new_length = {
        let blk = ctx.block();
        // ArrayHeader: length @0 (i32), capacity @4 (i32), elements @8.
        let length = blk.safe_load_i32_from_ptr(&payload);
        let cap_addr = blk.add(I64, &payload, "4");
        let cap_ptr = blk.inttoptr(I64, &cap_addr);
        let capacity = blk.load(I32, &cap_ptr);
        let nonempty = blk.icmp_ne(I32, &length, "0");
        let within_capacity = blk.icmp_ule(I32, &length, &capacity);
        let sane = blk.icmp_ule(I32, &length, MAX_FAST_LENGTH_I32);
        let marking = crate::expr::write_barrier::emit_satb_marking_check(blk);
        let not_marking = blk.xor(I1, &marking, "true");
        let mut ok = blk.and(I1, &nonempty, &within_capacity);
        ok = blk.and(I1, &ok, &sane);
        ok = blk.and(I1, &ok, &not_marking);
        let new_length = blk.sub(I32, &length, "1");
        blk.cond_br(&ok, &read_label, &slow_label);
        new_length
    };

    ctx.current_block = read_idx;
    let elem = {
        let blk = ctx.block();
        let new_length_i64 = blk.zext(I32, &new_length, I64);
        let elem_off = blk.shl(I64, &new_length_i64, "3");
        let elements_addr = blk.array_elements_addr(&payload);
        let elem_addr = blk.add(I64, &elements_addr, &elem_off);
        let elem_ptr = blk.inttoptr(I64, &elem_addr);
        let elem = blk.load(DOUBLE, &elem_ptr);
        let elem_bits = blk.bitcast_double_to_i64(&elem);
        let is_hole = blk.icmp_eq(I64, &elem_bits, crate::nanbox::TAG_HOLE_I64);
        blk.cond_br(&is_hole, &slow_label, &take_label);
        (elem, elem_ptr)
    };
    let (elem, elem_ptr) = elem;

    ctx.current_block = take_idx;
    {
        let blk = ctx.block();
        let len_ptr = blk.inttoptr(I64, &payload);
        // `length` is a plain i32 word: no pointer, no barrier, no layout
        // note — exactly the runtime fast path's stores. The vacated slot
        // gets the hole sentinel (`array_truncate_length`): `[length,
        // capacity)` stays hole-filled, which element reads bounded by
        // `capacity` rely on. A hole is not an edge, so no barrier.
        // GC_STORE_AUDIT(POINTER_FREE): TAG_HOLE is not a heap pointer; the
        // store writes no edge.
        blk.store(I64, crate::nanbox::TAG_HOLE_I64, &elem_ptr);
        blk.store(I32, &new_length, &len_ptr);
        // EK §3.1 `pop`: the dense prefix never covers the vacated slot.
        blk.array_lower_ek_prefix(&payload, &new_length);
        blk.br(&merge_label);
    }
    let take_end = take_label.clone();

    ctx.current_block = slow_idx;
    let slow = {
        let blk = ctx.block();
        crate::expr::array_proto_guard::emit_array_pop_call(blk, recv_box, &handle)
    };
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(DOUBLE, &[(&elem, &take_end), (&slow, &slow_end)])
}

#[cfg(test)]
mod tests {
    use crate::compile_module;
    use perry_hir::types::Type;
    use perry_hir::{Class, ClassField, Expr, Function, Module, ModuleInitKind, Stmt};

    fn method(body: Vec<Stmt>) -> Function {
        Function {
            byte_offset: 0,
            id: 720,
            name: "take".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body,
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }
    }

    /// `class Stack { items = []; take() { return this.items.pop() } }` — the
    /// erased-field receiver, which the HIR classifies as
    /// `NativeMethodCall { module: "array", method: "pop" }`.
    fn field_pop_module() -> Module {
        let take = method(vec![Stmt::Return(
            Some(Expr::NativeMethodCall {
                byte_offset: 0,
                module: "array".to_string(),
                class_name: None,
                object: Some(Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::This),
                    property: "items".to_string(),
                    byte_offset: 0,
                })),
                method: "pop".to_string(),
                args: Vec::new(),
            }),
            0,
        )]);
        let class = Class {
            id: 406,
            name: "Stack".to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: vec![ClassField {
                byte_offset: 0,
                origin: perry_hir::ClassFieldOrigin::Definition,
                name: "items".to_string(),
                key_expr: None,
                ty: Type::Array(Box::new(Type::Number)),
                init: None,
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            }],
            constructor: None,
            methods: vec![take],
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            computed_members: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            aliases: Vec::new(),
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
        };
        let mut m = Module::new("array_pop_inline.ts");
        m.classes = vec![class];
        m.init = vec![Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: "Stack".to_string(),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        })];
        m.init_kind = ModuleInitKind::Eager;
        m
    }

    /// `function take(xs: number[]) { return xs.pop() }` — the claimed-array
    /// receiver route (`lower_call/property_get.rs` → `lower_array_method`).
    fn param_pop_module() -> Module {
        const XS: u32 = 5;
        let mut m = Module::new("array_pop_inline_param.ts");
        m.functions = vec![Function {
            byte_offset: 0,
            id: 721,
            name: "take".to_string(),
            type_params: Vec::new(),
            params: vec![perry_hir::Param {
                byte_offset: 0,
                id: XS,
                name: "xs".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            }],
            return_type: Type::Any,
            body: vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(XS)),
                        property: "pop".to_string(),
                        byte_offset: 0,
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }];
        m.init = vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(721)),
            args: vec![Expr::Array(vec![Expr::Number(1.0)], None)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })];
        m.init_kind = ModuleInitKind::Eager;
        m
    }

    fn ir_of(m: Module) -> String {
        String::from_utf8(
            compile_module(&m, super::super::class_field_barrier_tests::ir_opts())
                .expect("module compiles"),
        )
        .expect("LLVM IR should be UTF-8")
    }

    /// The branch that ends `len` goes on to the element read only while no
    /// cycle marks: its condition is a conjunction that holds the negated
    /// marking byte, and its false edge leads to `miss`.
    fn assert_marking_leaves_the_inline_arm(ir: &str, len: &str, miss: &str, what: &str) {
        let defined_by = |rhs: &str| {
            len.lines()
                .filter_map(|l| l.trim().split_once(" = "))
                .find(|(_, def)| def.starts_with(rhs))
                .map(|(reg, _)| reg)
                .unwrap_or_else(|| panic!("{what}: no `{rhs}` in:\n{len}"))
        };
        let byte = defined_by("load i8, ptr @PERRY_GC_SATB_MARKING");
        let marking = defined_by(&format!("icmp ne i8 {byte}, 0"));
        let idle = defined_by(&format!("xor i1 {marking}, true"));
        let branch: Vec<&str> = len
            .lines()
            .rev()
            .find_map(|l| l.trim().strip_prefix("br i1 "))
            .unwrap_or_else(|| panic!("{what}: no conditional branch:\n{len}"))
            .split(", ")
            .collect();
        let mut conjuncts = vec![branch[0]];
        let mut holds_idle = false;
        while let Some(reg) = conjuncts.pop() {
            holds_idle |= reg == idle;
            let and = format!("{reg} = and i1 ");
            if let Some(operands) = len.lines().find_map(|l| l.trim().strip_prefix(&and)) {
                conjuncts.extend(operands.split(", "));
            }
        }
        assert!(
            holds_idle,
            "{what}: the branch must require that no cycle marks:\n{len}"
        );
        let edge = |at: usize| {
            let label = branch[at].trim_start_matches("label %");
            crate::testing::past_stack_guard(ir, label)
        };
        assert!(
            edge(1).starts_with("apop.read.") && edge(2).starts_with(miss),
            "{what}: a marking cycle must lead to `{miss}`:\n{len}"
        );
    }

    fn assert_inline_pop_tier(ir: &str, what: &str) {
        for label in [
            "apop.hdr",
            "apop.len",
            "apop.read",
            "apop.take",
            "apop.slow",
        ] {
            assert!(
                ir.contains(label),
                "{what}: block {label} must exist:\n{ir}"
            );
        }
        let hdr = super::super::class_field_barrier_tests::block_body(ir, "apop.hdr.")
            .expect("header block");
        assert!(
            hdr.lines()
                .any(|l| l.contains("= and i16 ") && l.trim_end().ends_with(", 7"))
                && hdr.contains("icmp eq i8")
                && hdr.contains(", 1\n"),
            "{what}: the header gate must test GC_TYPE_ARRAY and the 0x7 integrity mask:\n{hdr}"
        );
        assert!(
            hdr.contains(", 8\n") && hdr.contains("icmp ne i64"),
            "{what}: the header gate must test the array's named layout (`ArrayHeader.named`):\n{hdr}"
        );
        assert!(
            hdr.contains("@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED"),
            "{what}: the header gate must test the prototype-pollution latch:\n{hdr}"
        );
        let custom_proto_mask = format!(
            ", {}",
            crate::expr::array_proto_guard::GC_ARRAY_CUSTOM_PROTO_I16
        );
        assert!(
            hdr.lines()
                .any(|line| line.contains("and i16")
                    && line.trim_end().ends_with(&custom_proto_mask)),
            "{what}: the header gate must test the receiver's own custom-prototype \
             bit, not only the process-wide latch (#10593):\n{hdr}"
        );
        let len = super::super::class_field_barrier_tests::block_body(ir, "apop.len.")
            .expect("length block");
        assert_marking_leaves_the_inline_arm(ir, &len, "apop.slow.", what);
        let read = super::super::class_field_barrier_tests::block_body(ir, "apop.read.")
            .expect("read block");
        assert!(
            read.contains(crate::nanbox::TAG_HOLE_I64),
            "{what}: a hole must take the runtime route:\n{read}"
        );
        let take = super::super::class_field_barrier_tests::block_body(ir, "apop.take.")
            .expect("take block");
        assert!(
            take.contains("store i32") && !take.contains("call "),
            "{what}: the inline arm is one length store and no call:\n{take}"
        );
        assert!(
            take.contains(&format!("store i64 {}", crate::nanbox::TAG_HOLE_I64)),
            "{what}: the vacated slot must be written with the hole sentinel:\n{take}"
        );
        // EK §3.1 `pop`: the dense prefix (the i32 at payload +16) is clamped
        // to the new length, or a guarded read below it would load the hole.
        let prefix_offset = format!(", {}\n", crate::target_layout::ARRAY_EK_PREFIX_OFFSET_BYTES);
        assert!(
            take.contains(&prefix_offset)
                && take.contains("icmp ult i32")
                && take.contains("select i1")
                && take.matches("store i32").count() == 2,
            "{what}: the inline pop must lower the dense prefix to the new length:\n{take}"
        );
        assert!(
            hdr.contains("@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED")
                && !hdr.contains("perry_intrinsic_proto"),
            "{what}: the header gate's summary byte, whole, proves `Pristine(Array)` \
             (#11915, `ARRAY_METHODS_MODIFIED`) with no load of its own:\n{hdr}"
        );
        let slow = super::super::class_field_barrier_tests::block_body(ir, "apop.slow.")
            .expect("slow block");
        assert!(
            slow.contains("call double @js_array_m_pop0("),
            "{what}: the checked runtime pop (the receiver's own proof, else the real \
             `Get`) must remain the fallback:\n{slow}"
        );
        // An elements-backed Array subclass resolves its payload through the
        // meta record (`ObjectMeta.elements`, word 12) and pops from it with
        // the same length/read/take blocks — no runtime entry for that case.
        let elements =
            super::super::class_field_barrier_tests::block_body(ir, "apop.elements.load.")
                .expect("the elements probe block exists");
        assert!(
            elements.contains("getelementptr i64, ptr %") && elements.contains(", i64 12"),
            "{what}: the probe must load ObjectMeta.elements at word 12:\n{elements}"
        );
        // Every probe load is behind the branch proving its address: the
        // type gate reads no meta, the meta block reads only the meta slot,
        // and no `select` substitutes the receiver for a null meta pointer
        // (that still loaded `receiver + 96`, past a small array's end).
        let gate = super::super::class_field_barrier_tests::block_body(ir, "apop.elements.")
            .expect("the elements type gate exists");
        let meta = super::super::class_field_barrier_tests::block_body(ir, "apop.elements.meta.")
            .expect("the meta block exists");
        assert!(
            gate.matches("load ").count() == 1 && !gate.contains("i64 12"),
            "{what}: the type gate loads only the GC type byte:\n{gate}"
        );
        assert!(
            meta.matches("load i64").count() == 1 && !meta.contains("i64 12"),
            "{what}: the meta block loads only the meta slot:\n{meta}"
        );
        for block in [&gate, &meta, &elements] {
            assert!(
                !block.contains("select "),
                "{what}: no select-guarded probe load:\n{block}"
            );
        }
        let check = super::super::class_field_barrier_tests::block_body(ir, "apop.elements.check.")
            .expect("the store validation block exists");
        assert!(
            check
                .lines()
                .any(|l| l.contains("= and i16 ") && l.trim_end().ends_with(", 7"))
                && check.contains("icmp eq i8")
                && check.contains("icmp ne i64"),
            "{what}: the store must clear the same integrity mask and named-layout \
             test as a plain array:\n{check}"
        );
    }

    /// Both `pop` routes — the erased class-field receiver
    /// (`NativeMethodCall`) and the claimed-array receiver
    /// (`lower_array_method`) — emit the inline tier with the runtime call
    /// behind it, mirroring `js_array_pop_f64`'s own admission exactly.
    #[test]
    fn array_pop_takes_the_inline_tier_with_the_runtime_call_as_fallback() {
        assert_inline_pop_tier(&ir_of(field_pop_module()), "erased field receiver");
        assert_inline_pop_tier(&ir_of(param_pop_module()), "claimed array parameter");
    }

    /// The HIR's own `pop` node (`Expr::ArrayPop`, a local receiver) calls the
    /// checked entry, which proves that `pop` is the builtin on the receiver
    /// or performs the real `Get`; the site entry it replaces tested the
    /// prototype only, so an own `pop` was ignored.
    #[test]
    fn the_folded_pop_node_calls_the_checked_entry() {
        let mut m = param_pop_module();
        m.functions[0].body = vec![Stmt::Return(Some(Expr::ArrayPop(5)), 0)];
        let ir = ir_of(m);
        assert!(
            ir.contains("call double @js_array_m_pop0(")
                && !ir.contains("call double @js_array_pop_f64_site("),
            "Expr::ArrayPop must call the checked pop entry:\n{ir}"
        );
    }
}
