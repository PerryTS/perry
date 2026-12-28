use super::*;

thread_local! {
    static PULLS: Cell<usize> = const { Cell::new(0) };
    static COMPLETIONS: Cell<usize> = const { Cell::new(0) };
}

struct DisabledConservativeScan(Option<crate::gc::ConservativeStackScanMode>);

impl DisabledConservativeScan {
    fn new() -> Self {
        Self(crate::gc::set_conservative_stack_scan_override(Some(
            crate::gc::ConservativeStackScanMode::Disabled,
        )))
    }
}

impl Drop for DisabledConservativeScan {
    fn drop(&mut self) {
        crate::gc::set_conservative_stack_scan_override(self.0);
    }
}

fn promise_value(promise: *mut crate::promise::Promise) -> f64 {
    crate::value::js_nanbox_pointer(promise as i64)
}

fn result_value(done: bool, bytes: Option<&[u8]>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
    set_object_field_rooted(&scope, &result, b"done", bool_value(done));
    let chunk = scope.root_nanbox_f64(bytes.map_or_else(undefined_value, buffer_value_from_bytes));
    set_object_field_rooted(&scope, &result, b"value", chunk.get_nanbox_f64());
    result.get_nanbox_f64()
}

extern "C" fn controlled_next(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let pull = PULLS.with(|pulls| {
        let pull = pulls.get() + 1;
        pulls.set(pull);
        pull
    });
    if pull == 1 {
        promise_value(crate::promise::js_promise_new())
    } else {
        assert_eq!(pull, 2, "only the data result and real EOF may be pulled");
        let scope = crate::gc::RuntimeHandleScope::new();
        let done = scope.root_nanbox_f64(result_value(true, None));
        promise_value(crate::promise::js_promise_resolved(done.get_nanbox_f64()))
    }
}

extern "C" fn completed(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    COMPLETIONS.with(|count| count.set(count.get() + 1));
    undefined_value()
}

extern "C" fn controlled_iterator(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    this.as_f64()
}

fn tick() {
    crate::timer::js_callback_timer_tick();
    crate::promise::js_promise_run_microtasks();
}

fn pending_operation() -> (usize, [u64; 2]) {
    OPERATIONS.with(|operations| {
        let operations = operations.borrow();
        assert_eq!(operations.len(), 1, "a live deferred operation is required");
        let (&id, operation) = operations.iter().next().unwrap();
        assert!(operation.phase == Phase::WaitingNext);
        assert_ne!(
            operation.roots[PENDING].to_bits(),
            crate::value::TAG_UNDEFINED
        );
        (
            id,
            [
                operation.roots[ITERATOR].to_bits(),
                operation.roots[PENDING].to_bits(),
            ],
        )
    })
}
