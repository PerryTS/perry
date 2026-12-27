//! GCCONC slice 3, phase 2: every runtime path that drops a heap reference
//! logs it first while a cycle marks. One lost-object fixture per dropper
//! family, each with a sabotage twin (the log dropped): a white `x` is moved
//! from an unscanned holder into an already-scanned object by a raw store (no
//! barrier), then the holder's runtime path cuts its own reference. Only the
//! dropper's log can keep `x`.
use super::super::barrier::satb::SATB_LOG_SABOTAGED;
use super::super::*;
use super::support::*;

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0
const KEY: f64 = 7.0;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

/// A dropper family: `make` builds an old holder that references `x` (its
/// address returned), `cut` runs the runtime path that drops that reference.
struct Dropper {
    name: &'static str,
    make: unsafe fn(u64) -> usize,
    cut: unsafe fn(usize, u64),
}

unsafe fn array_with_x_at(x: u64, at: usize) -> usize {
    let (arr, elements) = alloc_old_test_array(3);
    for i in 0..3 {
        elements.add(i).write(if i == at { x } else { NUMBER });
    }
    arr as usize
}
unsafe fn make_array_last(x: u64) -> usize {
    array_with_x_at(x, 2)
}
unsafe fn make_array_first(x: u64) -> usize {
    array_with_x_at(x, 0)
}
unsafe fn make_array_middle(x: u64) -> usize {
    array_with_x_at(x, 1)
}
unsafe fn cut_pop(h: usize, _x: u64) {
    let _ = crate::array::js_array_pop_f64(h as *mut crate::array::ArrayHeader);
}
unsafe fn cut_length(h: usize, _x: u64) {
    crate::array::js_array_set_length(h as *mut crate::array::ArrayHeader, 1.0);
}
unsafe fn cut_length_zero(h: usize, _x: u64) {
    crate::array::js_array_set_length(h as *mut crate::array::ArrayHeader, 0.0);
}
unsafe fn cut_shift(h: usize, _x: u64) {
    let _ = crate::array::js_array_shift_f64(h as *mut crate::array::ArrayHeader);
}
unsafe fn cut_copy_within(h: usize, _x: u64) {
    // [N, x, N].copyWithin(1, 2): x is overwritten by the last element.
    let _ =
        crate::array::js_array_copy_within(h as *mut crate::array::ArrayHeader, 1.0, 2.0, 0, 0.0);
}
unsafe fn cut_fill(h: usize, _x: u64) {
    // [N, x, N].fill(N): x is overwritten by the fill value.
    let _ =
        crate::array::js_array_fill(h as *mut crate::array::ArrayHeader, f64::from_bits(NUMBER));
}
unsafe fn cut_fill_const(h: usize, _x: u64) {
    crate::array::js_array_fill_f64_const_extend(h as *mut crate::array::ArrayHeader, 3, 1.0);
}
unsafe fn cut_fill_iota(h: usize, _x: u64) {
    crate::array::js_array_fill_f64_iota_extend(h as *mut crate::array::ArrayHeader, 3);
}
unsafe fn make_map(x: u64) -> usize {
    let (map, _, _) = alloc_old_test_map(8);
    let map = crate::map::js_map_set(map, KEY, f64::from_bits(x));
    map as usize
}
unsafe fn cut_map_delete(h: usize, _x: u64) {
    assert_eq!(
        crate::map::js_map_delete(h as *mut crate::map::MapHeader, KEY),
        1
    );
}
unsafe fn cut_map_clear(h: usize, _x: u64) {
    crate::map::js_map_clear(h as *mut crate::map::MapHeader);
}
unsafe fn make_set(x: u64) -> usize {
    let (set, _, _) = alloc_old_test_set(8);
    let set = crate::set::js_set_add(set, f64::from_bits(x));
    set as usize
}
unsafe fn cut_set_delete(h: usize, x: u64) {
    assert_eq!(
        crate::set::js_set_delete(h as *mut crate::set::SetHeader, f64::from_bits(x)),
        1
    );
}
unsafe fn cut_set_clear(h: usize, _x: u64) {
    crate::set::js_set_clear(h as *mut crate::set::SetHeader);
}

unsafe fn delete_key(name: &str) -> *const crate::StringHeader {
    crate::string::intern_ascii_literal(name.as_bytes()) as *const _
}
/// A real shaped old object `{ [first]: x, sdel_b: 42 }`.
unsafe fn make_shaped_with_first_key(first: &str, x: u64) -> usize {
    let _no_move = GcSuppressScope::new();
    let header_size = std::mem::size_of::<crate::object::ObjectHeader>();
    let obj = crate::arena::arena_alloc_gc_old(header_size + 2 * 8, 8, GC_TYPE_OBJECT)
        as *mut crate::object::ObjectHeader;
    (*obj).class_id = 0;
    (*obj).parent_class_id = 0;
    (*obj).meta = std::ptr::null_mut();
    let fields = (obj as *mut u8).add(header_size) as *mut u64;
    for i in 0..2 {
        // GC_STORE_AUDIT(INIT): fresh unpublished storage, pointer-free.
        std::ptr::write(fields.add(i), crate::value::TAG_UNDEFINED);
    }
    crate::gc::layout_init_pointer_free(obj as *mut u8);
    crate::object::shapes::birth_publish_object_shape(obj, 2);
    crate::object::js_object_set_field_by_name(obj, delete_key(first) as *mut _, f64::from_bits(x));
    crate::object::js_object_set_field_by_name(
        obj,
        delete_key("sdel_b") as *mut _,
        f64::from_bits(NUMBER),
    );
    assert!(
        !crate::arena::pointer_in_nursery(obj as usize),
        "premise: old"
    );
    obj as usize
}
unsafe fn make_shaped(x: u64) -> usize {
    make_shaped_with_first_key("sdel_a", x)
}
unsafe fn cut_property_delete(h: usize, _x: u64) {
    assert_eq!(
        crate::object::js_object_delete_field(h as *mut _, delete_key("sdel_a")),
        1
    );
}
/// The static-key store site's complete store (`perry_store_or_put`, the
/// site an l2s/l2i store leaves for while a cycle marks): a Number into the
/// `Any` slot that holds `x` (the probe's own-slot hit stores it directly).
unsafe fn cut_numeric_store_site(h: usize, _x: u64) {
    let name = "sdel_a";
    let key = crate::JSValue::string_ptr(delete_key(name) as *mut _).bits();
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let dir = crate::object::shapes::ordinary_dir_addr();
    let stored = crate::object::layout_probe::perry_store_or_put(
        dir,
        ptr_bits(h),
        key,
        hash,
        f64::from_bits(NUMBER),
        1,
    );
    assert_eq!(stored.to_bits(), NUMBER);
}
/// [`make_shaped`]'s object with the birth mark of a program's own `{}`: the
/// store probe refuses a class-less receiver without it.
unsafe fn make_plain(x: u64) -> usize {
    let obj = make_shaped(x);
    crate::object::mark_object_plain_ordinary(obj as *mut _);
    obj
}
/// The computed-key store's complete probe. While a cycle marks, the atom index
/// answers no lookup, so `o[key] = n` with a short computed key comes here and
/// not to `own_set`.
unsafe fn store_number_by_atom(h: usize, key: u64, name: &str) {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let stored = crate::object::layout_probe::probe_store_atom(
        crate::object::shapes::ordinary_dir_addr(),
        ptr_bits(h),
        key,
        hash,
        f64::from_bits(NUMBER),
    );
    use crate::object::layout_probe::KeyedStore;
    let answer = match stored {
        KeyedStore::Stored => "Stored",
        KeyedStore::Append(..) => "Append",
        KeyedStore::Complete(_) => "Complete",
        KeyedStore::Unresolved => "Unresolved",
    };
    assert_eq!(answer, "Stored", "the store probe's answer for `{name}`");
}
unsafe fn cut_numeric_computed_store(h: usize, _x: u64) {
    let key = crate::JSValue::string_ptr(delete_key("sdel_a") as *mut _).bits();
    store_number_by_atom(h, key, "sdel_a");
}
/// A key short enough to be stored in its value: a computed store finds its
/// atom through the atom index.
const SHORT_KEY: &str = "sk_a";
unsafe fn make_plain_short_key(x: u64) -> usize {
    let obj = make_shaped_with_first_key(SHORT_KEY, x);
    crate::object::mark_object_plain_ordinary(obj as *mut _);
    obj
}
/// `o[key] = 42` from the entry that compiled code calls.
unsafe fn cut_numeric_short_key_store(h: usize, _x: u64) {
    let key = crate::JSValue::try_short_string(SHORT_KEY.as_bytes())
        .expect("premise: the key is a short string")
        .bits();
    let dir = crate::object::shapes::ordinary_dir_addr();
    assert!(
        crate::object::layout_probe::keyed_leaf(dir, key).is_none(),
        "premise: the atom index answers no lookup while a cycle marks"
    );
    let stored = crate::object::property_ops::put_value::js_put_value_set_dynamic(
        dir,
        f64::from_bits(ptr_bits(h)),
        f64::from_bits(key),
        f64::from_bits(NUMBER),
        1,
    );
    assert_eq!(stored.to_bits(), NUMBER);
}
unsafe fn cut_numeric_own_store(h: usize, _x: u64) {
    assert!(crate::object::shape_store::try_own_store(
        h as *mut _,
        delete_key("sdel_a"),
        f64::from_bits(NUMBER),
    ));
}
/// [`make_plain`]'s object with `x` in an overflow entry only.
unsafe fn make_overflowed(x: u64) -> usize {
    let obj = make_plain(NUMBER) as *mut crate::object::ObjectHeader;
    crate::object::overflow::insert(obj, delete_key("sdel_c"), x, 0);
    let holder = promote_holder(ptr_bits(obj as usize));
    let table = crate::object::overflow::table(holder as *const _);
    assert!(
        !table.is_null() && !crate::arena::pointer_in_nursery(table as usize),
        "premise: the overflow table is old"
    );
    holder
}
unsafe fn cut_numeric_overflow_store(h: usize, _x: u64) {
    let table = crate::object::overflow::table(h as *const _);
    let key = *crate::object::overflow::key_at(table, (*table).length - 1);
    store_number_by_atom(h, key, "sdel_c");
}
/// Ages the holder and its storage into the old space, the only space a
/// budgeted full marks (R-YOUNG-OUT): a young holder is never white. Only the
/// fixture's chain may reach the holder afterwards, so the root is emptied.
unsafe fn promote_holder(bits: u64) -> usize {
    let root = Box::into_raw(Box::new(bits));
    js_gc_register_global_root(root as i64);
    promote_young_space_for_tests();
    let holder = (*root & POINTER_MASK) as usize;
    *root = NUMBER;
    holder
}
thread_local! {
    /// The live WeakMap key of the current fixture (rooted for its run).
    static WEAK_KEY: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
unsafe fn make_weakmap(x: u64) -> usize {
    let (k, _) = alloc_old_test_object(0);
    let k = ptr_bits(k as usize);
    js_gc_register_global_root(Box::into_raw(Box::new(k)) as i64);
    WEAK_KEY.with(|c| c.set(k));
    let map = crate::weakref::js_weakmap_new();
    let map_bits = ptr_bits(map as usize);
    let _ = crate::weakref::js_weakmap_set(
        f64::from_bits(map_bits),
        f64::from_bits(k),
        f64::from_bits(x),
    );
    let map = promote_holder(map_bits);
    assert!(
        !crate::arena::pointer_in_nursery(map),
        "premise: the WeakMap is old"
    );
    map
}
unsafe fn cut_weakmap_delete(h: usize, _x: u64) {
    let k = WEAK_KEY.with(std::cell::Cell::get);
    let _ = crate::weakref::js_weakmap_delete(f64::from_bits(ptr_bits(h)), f64::from_bits(k));
}
unsafe fn cut_weakmap_replace(h: usize, _x: u64) {
    let k = WEAK_KEY.with(std::cell::Cell::get);
    let _ = crate::weakref::js_weakmap_set(
        f64::from_bits(ptr_bits(h)),
        f64::from_bits(k),
        f64::from_bits(NUMBER),
    );
}

const DROPPERS: &[Dropper] = &[
    Dropper {
        name: "array pop",
        make: make_array_last,
        cut: cut_pop,
    },
    Dropper {
        name: "array length = 1",
        make: make_array_last,
        cut: cut_length,
    },
    Dropper {
        name: "array length = 0",
        make: make_array_middle,
        cut: cut_length_zero,
    },
    Dropper {
        name: "array shift",
        make: make_array_first,
        cut: cut_shift,
    },
    Dropper {
        name: "array copyWithin",
        make: make_array_middle,
        cut: cut_copy_within,
    },
    Dropper {
        name: "array fill",
        make: make_array_middle,
        cut: cut_fill,
    },
    Dropper {
        name: "array fill loop, one number",
        make: make_array_middle,
        cut: cut_fill_const,
    },
    Dropper {
        name: "array fill loop, the index",
        make: make_array_middle,
        cut: cut_fill_iota,
    },
    Dropper {
        name: "Map delete",
        make: make_map,
        cut: cut_map_delete,
    },
    Dropper {
        name: "Map clear",
        make: make_map,
        cut: cut_map_clear,
    },
    Dropper {
        name: "Set delete",
        make: make_set,
        cut: cut_set_delete,
    },
    Dropper {
        name: "Set clear",
        make: make_set,
        cut: cut_set_clear,
    },
    Dropper {
        name: "property delete",
        make: make_shaped,
        cut: cut_property_delete,
    },
    Dropper {
        name: "numeric store site",
        make: make_shaped,
        cut: cut_numeric_store_site,
    },
    Dropper {
        name: "numeric computed-key store",
        make: make_plain,
        cut: cut_numeric_computed_store,
    },
    Dropper {
        name: "numeric short-key store",
        make: make_plain_short_key,
        cut: cut_numeric_short_key_store,
    },
    Dropper {
        name: "numeric own-slot store",
        make: make_plain,
        cut: cut_numeric_own_store,
    },
    Dropper {
        name: "numeric overflow store",
        make: make_overflowed,
        cut: cut_numeric_overflow_store,
    },
    Dropper {
        name: "WeakMap delete",
        make: make_weakmap,
        cut: cut_weakmap_delete,
    },
    Dropper {
        name: "WeakMap value replace",
        make: make_weakmap,
        cut: cut_weakmap_replace,
    },
];

/// (x kept, verifier missing edges) for one dropper.
fn drop_during_mark(dropper: &'static Dropper, sabotaged: bool) -> (bool, usize) {
    std::thread::spawn(move || unsafe {
        // Copying nursery: the WeakMap fixture promotes its young-born holder
        // with minors (`make_weakmap`).
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        const CHAIN: usize = 64;
        let (x, _) = alloc_old_test_object(0);
        let (y, _) = alloc_old_test_object(0);
        let holder = (dropper.make)(ptr_bits(x as usize));
        let mut next = ptr_bits(holder);
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let chain_root = Box::into_raw(Box::new(next));
        let (a, a_fields) = alloc_old_test_object(2);
        a_fields.write(ptr_bits(y as usize));
        a_fields.add(1).write(NUMBER);
        let a_root = Box::into_raw(Box::new(ptr_bits(a as usize)));
        js_gc_register_global_root(chain_root as i64);
        js_gc_register_global_root(a_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        let mut window = false;
        for _ in 0..100_000 {
            if is_marked(y as usize) && !is_marked(holder) {
                window = true;
                break;
            }
            if !matches!(
                state.phase(),
                GcCyclePhase::RootScan
                    | GcCyclePhase::MarkPropagation
                    | GcCyclePhase::BuildValidPointerSet
            ) {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        let name = dropper.name;
        assert!(
            window,
            "{name}: premise: `a` is traced while the holder is still white \
             (holder marked {}, y marked {}, phase {:?}, storage young {})",
            is_marked(holder),
            is_marked(y as usize),
            state.phase(),
            name.starts_with("WeakMap")
                && crate::arena::pointer_in_nursery(crate::weakref::storage::owned_storage(
                    holder as *const crate::ObjectHeader
                ) as usize),
        );
        assert!(!is_marked(x as usize), "{name}: premise: `x` is white");
        assert!(satb_marking());

        SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
        a_fields.add(1).write(ptr_bits(x as usize));
        (dropper.cut)(holder, ptr_bits(x as usize));
        SATB_LOG_SABOTAGED.with(|s| s.set(false));

        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep, "{name}");
        let kept = is_marked(x as usize);
        let mut stats = crate::gc::verify::MarkInvariantVerifyStats::default();
        crate::gc::verify::verify_marked_object_child_marks(
            &mut stats,
            header_from_user_ptr(a as *const u8),
        );
        a_fields.add(1).write(NUMBER);
        let _ = state.run_to_completion();
        drop(Box::from_raw(chain_root));
        drop(Box::from_raw(a_root));
        (kept, stats.missing_edges)
    })
    .join()
    .unwrap_or_else(|_| panic!("{}: fixture thread must not panic", dropper.name))
}

#[test]
fn every_dropper_logs_the_reference_it_drops() {
    for dropper in DROPPERS {
        let (kept, missing) = drop_during_mark(dropper, false);
        assert!(
            kept,
            "{}: the SATB log must keep the moved object",
            dropper.name
        );
        assert_eq!(missing, 0, "{}", dropper.name);
    }
}

#[test]
fn every_dropper_with_the_log_sabotaged_loses_the_object() {
    for dropper in DROPPERS {
        let (kept, missing) = drop_during_mark(dropper, true);
        assert!(
            !kept,
            "{}: with the log dropped nothing else keeps x",
            dropper.name
        );
        assert!(
            missing > 0,
            "{}: the mark verifier must report the edge",
            dropper.name
        );
    }
}
