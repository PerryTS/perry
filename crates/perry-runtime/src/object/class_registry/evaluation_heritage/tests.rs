//! #9364: heritage resolution when one class template is evaluated more than
//! once — the self-edge the VALUE stash must reject, and the per-evaluation
//! override that keeps a `super()` chain walking instead of looping.

use super::super::{js_get_dynamic_parent_value, js_register_class_parent_dynamic};
use super::{active_class_evaluation_parent, push_active_class_evaluation};

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

/// The constructor function object a shared-template `class X {}` evaluates to.
fn class_ref(class_id: u32) -> f64 {
    crate::object::class_value::class_value(class_id)
}

fn register(class_id: u32) {
    unsafe { crate::object::class_registry::js_register_class_id(class_id) };
}

#[test]
fn a_self_heritage_class_ref_does_not_displace_an_earlier_evaluations_parent() {
    let _lock = crate::gc::global_side_table_test_lock();
    const PARENT: u32 = 0x0936_4001;
    const CHILD: u32 = 0x0936_4002;
    register(PARENT);
    register(CHILD);

    // First evaluation of the shared template records a real heritage.
    js_register_class_parent_dynamic(CHILD, class_ref(PARENT));
    assert_eq!(
        js_get_dynamic_parent_value(CHILD).to_bits(),
        class_ref(PARENT).to_bits(),
        "fixture must start with a stashed heritage, or the verdict below is vacuous",
    );

    // A later evaluation extends the earlier one — which, sharing the template
    // id, IS `ClassRef(CHILD)`.
    js_register_class_parent_dynamic(CHILD, class_ref(CHILD));
    assert_eq!(
        js_get_dynamic_parent_value(CHILD).to_bits(),
        class_ref(PARENT).to_bits(),
        "a self-heritage ClassRef must not displace the recorded parent",
    );
}

#[test]
fn a_self_heritage_class_ref_is_not_recorded_at_all() {
    let _lock = crate::gc::global_side_table_test_lock();
    const SOLO: u32 = 0x0936_4003;
    register(SOLO);

    js_register_class_parent_dynamic(SOLO, class_ref(SOLO));
    assert_eq!(
        js_get_dynamic_parent_value(SOLO).to_bits(),
        TAG_UNDEFINED,
        "a class is never its own superclass, so nothing may be stashed",
    );
}

/// The guard reads the constructor's class identity, not merely its value kind.
#[test]
fn a_class_ref_to_a_different_class_is_still_recorded() {
    let _lock = crate::gc::global_side_table_test_lock();
    const PARENT: u32 = 0x0936_4004;
    const CHILD: u32 = 0x0936_4005;
    register(PARENT);
    register(CHILD);

    js_register_class_parent_dynamic(CHILD, class_ref(PARENT));
    assert_eq!(
        js_get_dynamic_parent_value(CHILD).to_bits(),
        class_ref(PARENT).to_bits(),
    );
    assert_eq!(
        crate::object::class_registry::get_parent_class_id(CHILD),
        Some(PARENT),
        "the registry edge is unaffected by the stash guard",
    );
}

/// A per-evaluation class object under replay answers with ITS OWN pinned
/// heritage, not the template's last-wins stash. This is what stops a chained
/// factory's `super()` from resolving to the same parent at every level.
#[test]
fn an_active_replay_resolves_this_evaluations_pinned_heritage() {
    let _lock = crate::gc::global_side_table_test_lock();
    const TEMPLATE: u32 = 0x0936_4006;
    const FIRST_PARENT: u32 = 0x0936_4007;
    const LAST_PARENT: u32 = 0x0936_4008;
    register(TEMPLATE);
    register(FIRST_PARENT);
    register(LAST_PARENT);

    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let class_handle = scope.root_raw_mut_ptr(crate::object::js_object_alloc(TEMPLATE, 0));
        class_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
            crate::object::class_registry::js_object_mark_class(class as i64)
        });
        let class_value = class_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
            crate::value::js_nanbox_pointer(class as i64)
        });
        assert!(
            crate::object::class_registry::is_class_object_value(class_value),
            "fixture must be a per-evaluation class object, or the override cannot apply",
        );

        // This evaluation's heritage, pinned onto its own class object exactly
        // as codegen does right after `RegisterClassParentDynamic`.
        js_register_class_parent_dynamic(TEMPLATE, class_ref(FIRST_PARENT));
        class_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| unsafe {
            super::super::parent_static::class_object_define_members(
                class,
                TEMPLATE,
                0,
                super::super::parent_static::template_dynamic_parent_value(TEMPLATE),
                &|_, _| {},
            );
        });

        // A LATER evaluation of the same template overwrites the shared stash.
        js_register_class_parent_dynamic(TEMPLATE, class_ref(LAST_PARENT));
        assert_eq!(
            js_get_dynamic_parent_value(TEMPLATE).to_bits(),
            class_ref(LAST_PARENT).to_bits(),
            "without an active replay the template stash is still last-wins",
        );

        {
            let _active =
                push_active_class_evaluation(class_handle.with_mut_ptr::<crate::ObjectHeader, _>(
                    |class| crate::value::js_nanbox_pointer(class as i64),
                ));
            assert_eq!(
                js_get_dynamic_parent_value(TEMPLATE).to_bits(),
                class_ref(FIRST_PARENT).to_bits(),
                "a replay must resolve the replaying evaluation's own heritage",
            );
        }

        assert_eq!(
            js_get_dynamic_parent_value(TEMPLATE).to_bits(),
            class_ref(LAST_PARENT).to_bits(),
            "the frame must pop, restoring the template stash for other callers",
        );
        assert!(
            active_class_evaluation_parent(TEMPLATE).is_none(),
            "no frame is active once the guard has dropped",
        );
    }
}

/// The override is scoped to the replaying class's OWN template id: an
/// unrelated class asking for its heritage during someone else's replay still
/// reads the stash.
#[test]
fn an_active_replay_does_not_answer_for_another_class_id() {
    let _lock = crate::gc::global_side_table_test_lock();
    const TEMPLATE: u32 = 0x0936_4009;
    const OTHER: u32 = 0x0936_400A;
    const OTHER_PARENT: u32 = 0x0936_400B;
    register(TEMPLATE);
    register(OTHER);
    register(OTHER_PARENT);

    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let class_handle = scope.root_raw_mut_ptr(crate::object::js_object_alloc(TEMPLATE, 0));
        class_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
            crate::object::class_registry::js_object_mark_class(class as i64)
        });
        js_register_class_parent_dynamic(OTHER, class_ref(OTHER_PARENT));

        let _active =
            push_active_class_evaluation(class_handle.with_mut_ptr::<crate::ObjectHeader, _>(
                |class| crate::value::js_nanbox_pointer(class as i64),
            ));
        assert!(active_class_evaluation_parent(OTHER).is_none());
        assert_eq!(
            js_get_dynamic_parent_value(OTHER).to_bits(),
            class_ref(OTHER_PARENT).to_bits(),
        );
    }
}

#[test]
fn sibling_class_objects_of_the_same_template_keep_distinct_pins() {
    let _lock = crate::gc::global_side_table_test_lock();
    const TEMPLATE: u32 = 0x0936_40C0;
    const FIRST_PARENT: u32 = 0x0936_40C1;
    const LAST_PARENT: u32 = 0x0936_40C2;
    register(TEMPLATE);
    register(FIRST_PARENT);
    register(LAST_PARENT);

    let scope = crate::gc::RuntimeHandleScope::new();

    // First evaluation: pins FIRST_PARENT onto its own class object.
    let first_handle = scope.root_raw_mut_ptr(crate::object::js_object_alloc(TEMPLATE, 0));
    first_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        crate::object::class_registry::js_object_mark_class(class as i64)
    });
    js_register_class_parent_dynamic(TEMPLATE, class_ref(FIRST_PARENT));
    first_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| unsafe {
        super::super::parent_static::class_object_define_members(
            class,
            TEMPLATE,
            0,
            super::super::parent_static::template_dynamic_parent_value(TEMPLATE),
            &|_, _| {},
        );
    });
    let first_pin = first_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        super::super::parent_static::class_object_pinned_parent(class as *const crate::ObjectHeader)
    });
    assert_eq!(
        first_pin.map(|v| v.to_bits()),
        Some(class_ref(FIRST_PARENT).to_bits()),
        "first evaluation's own pin must be readable immediately after being written",
    );

    // Second evaluation of the SAME template: pins LAST_PARENT onto a
    // DIFFERENT class object, overwriting the shared CLASS_DYNAMIC_PARENT_VALUE
    // stash for TEMPLATE.
    let last_handle = scope.root_raw_mut_ptr(crate::object::js_object_alloc(TEMPLATE, 0));
    last_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        crate::object::class_registry::js_object_mark_class(class as i64)
    });
    js_register_class_parent_dynamic(TEMPLATE, class_ref(LAST_PARENT));
    last_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| unsafe {
        super::super::parent_static::class_object_define_members(
            class,
            TEMPLATE,
            0,
            super::super::parent_static::template_dynamic_parent_value(TEMPLATE),
            &|_, _| {},
        );
    });

    // The EARLIER evaluation's own pin must be UNCHANGED by the later one.
    let first_pin_again = first_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        super::super::parent_static::class_object_pinned_parent(class as *const crate::ObjectHeader)
    });
    assert_eq!(
        first_pin_again.map(|v| v.to_bits()),
        Some(class_ref(FIRST_PARENT).to_bits()),
        "an earlier evaluation's pin must survive a LATER sibling evaluation's pin write",
    );
    let last_pin = last_handle.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        super::super::parent_static::class_object_pinned_parent(class as *const crate::ObjectHeader)
    });
    assert_eq!(
        last_pin.map(|v| v.to_bits()),
        Some(class_ref(LAST_PARENT).to_bits()),
    );
}

/// The template's own constructor (a class value, not a class object)
/// replayed inside a later evaluation's replay resolves the template's
/// heritage: the later evaluation's pin names that very constructor as its
/// parent, and answering it would re-enter the constructor forever.
#[test]
fn a_class_value_replay_inside_an_evaluation_replay_ignores_the_outer_pin() {
    let _lock = crate::gc::global_side_table_test_lock();
    const TEMPLATE: u32 = 0x0936_40D0;
    const BASE: u32 = 0x0936_40D1;
    register(TEMPLATE);
    register(BASE);

    let scope = crate::gc::RuntimeHandleScope::new();
    let later = scope.root_raw_mut_ptr(crate::object::js_object_alloc(TEMPLATE, 0));
    later.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        crate::object::class_registry::js_object_mark_class(class as i64)
    });
    js_register_class_parent_dynamic(TEMPLATE, class_ref(BASE));
    later.with_mut_ptr::<crate::ObjectHeader, _>(|class| unsafe {
        super::super::parent_static::class_object_define_members(
            class,
            TEMPLATE,
            0,
            class_ref(TEMPLATE),
            &|_, _| {},
        );
    });
    let later_value = later.with_mut_ptr::<crate::ObjectHeader, _>(|class| {
        crate::value::js_nanbox_pointer(class as i64)
    });
    let _outer = push_active_class_evaluation(later_value);
    assert_eq!(
        js_get_dynamic_parent_value(TEMPLATE).to_bits(),
        class_ref(TEMPLATE).to_bits(),
        "fixture: the outer replay answers with its own pin",
    );
    let _inner = push_active_class_evaluation(class_ref(TEMPLATE));
    assert_eq!(
        js_get_dynamic_parent_value(TEMPLATE).to_bits(),
        class_ref(BASE).to_bits(),
    );
}

/// A class object of template `template` whose own pin names `parent`.
fn class_object_with_heritage(template: u32, parent: u32) -> *mut crate::ObjectHeader {
    let class = crate::object::js_object_alloc(template, 0);
    crate::object::class_registry::js_object_mark_class(class as i64);
    js_register_class_parent_dynamic(template, class_ref(parent));
    unsafe {
        super::super::parent_static::class_object_define_members(
            class,
            template,
            0,
            super::super::parent_static::template_dynamic_parent_value(template),
            &|_, _| {},
        );
    }
    assert!(super::super::parent_static::class_object_pinned_parent(class).is_some());
    class
}

fn own_key_count(obj: *const crate::ObjectHeader) -> u32 {
    unsafe { crate::object::object_keys(obj).count() }
}

fn store(obj: *mut crate::ObjectHeader, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key, value);
}

/// ECMA-262 10.1.12/10.1.13: the instance a class evaluation constructs has
/// no own properties. The evaluation that built it is its evaluation brand,
/// so the first key the constructor stores owns the first slot.
#[test]
fn the_constructing_class_of_an_instance_is_its_brand_not_a_property() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    const TEMPLATE: u32 = 0x0936_41C0;
    const PARENT: u32 = 0x0936_41C1;
    register(TEMPLATE);
    register(PARENT);
    let class = class_object_with_heritage(TEMPLATE, PARENT);
    let class_bits = crate::value::js_nanbox_pointer(class as i64).to_bits();

    let inst = crate::object::js_object_alloc(TEMPLATE, 0);
    assert!(!unsafe { crate::object::layout_desc::is_family_object(inst) });
    assert_eq!(super::instance_pinned_constructing_class(inst), None);
    super::pin_instance_constructing_class(inst, f64::from_bits(class_bits));

    assert_eq!(own_key_count(inst), 0, "the pin adds no own key");
    assert_eq!(
        super::instance_pinned_constructing_class(inst).map(f64::to_bits),
        Some(class_bits)
    );
    assert_eq!(
        unsafe { crate::object::shapes::object_evaluation_brand(inst) },
        class_bits
    );
    store(inst, "isNode", 7.0);
    assert_eq!(own_key_count(inst), 1);
    assert_eq!(
        unsafe { crate::object::key_attrs::object_slot_data(inst, 0) }.bits(),
        7.0f64.to_bits(),
        "the constructor's first store owns slot 0"
    );
    assert_eq!(
        super::instance_pinned_constructing_class(inst).map(f64::to_bits),
        Some(class_bits),
        "the record survives the instance's own key transitions"
    );
}

/// The first (most derived) constructing class object stays: a later
/// `super()` leg into an ancestor evaluation does not replace it.
#[test]
fn a_deeper_ancestor_evaluation_does_not_replace_the_instances_brand() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    const DERIVED: u32 = 0x0936_42C0;
    const MIDDLE: u32 = 0x0936_42C1;
    const BASE: u32 = 0x0936_42C2;
    register(DERIVED);
    register(MIDDLE);
    register(BASE);
    let derived = class_object_with_heritage(DERIVED, MIDDLE);
    let middle = class_object_with_heritage(MIDDLE, BASE);
    let derived_bits = crate::value::js_nanbox_pointer(derived as i64).to_bits();
    let middle_bits = crate::value::js_nanbox_pointer(middle as i64).to_bits();

    let inst = crate::object::js_object_alloc(DERIVED, 0);
    super::pin_instance_constructing_class(inst, f64::from_bits(derived_bits));
    super::pin_instance_constructing_class(inst, f64::from_bits(middle_bits));
    assert_eq!(own_key_count(inst), 0);
    assert_eq!(
        super::instance_pinned_constructing_class(inst).map(f64::to_bits),
        Some(derived_bits)
    );
}

/// A heritage-less class object has nothing to disambiguate: its instance
/// is branded by the construct path and still answers `None` here.
#[test]
fn a_heritage_less_class_object_records_no_constructing_class() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    const TEMPLATE: u32 = 0x0936_43C0;
    register(TEMPLATE);
    super::CLASS_OBJECT_HERITAGE_PIN_LATCH.arm();
    let class = crate::object::js_object_alloc(TEMPLATE, 0);
    crate::object::class_registry::js_object_mark_class(class as i64);
    let class_bits = crate::value::js_nanbox_pointer(class as i64).to_bits();
    assert!(super::super::parent_static::class_object_pinned_parent(class).is_none());

    let inst = crate::object::js_object_alloc(TEMPLATE, 0);
    super::pin_instance_constructing_class(inst, f64::from_bits(class_bits));
    assert_eq!(own_key_count(inst), 0);
    assert_eq!(
        unsafe { crate::object::shapes::object_evaluation_brand(inst) },
        0,
        "the pin of a heritage-less class object is a no-op"
    );
    unsafe {
        crate::object::field_get_set::stamp_private_birth_evaluation_brand(
            inst,
            f64::from_bits(class_bits),
        );
        assert_eq!(
            crate::object::shapes::object_evaluation_brand(inst),
            class_bits
        );
    }
    assert_eq!(super::instance_pinned_constructing_class(inst), None);
}
