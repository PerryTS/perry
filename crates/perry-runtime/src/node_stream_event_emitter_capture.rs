//! Node copies the shared symbol property from EventEmitter's live prototype.
use crate::object::{runtime_layouts::NP_SYMBOL_K_CAPTURE, slot_value::PrototypeSymbol};

pub(super) fn read_default() -> PrototypeSymbol<{ NP_SYMBOL_K_CAPTURE::INDEX }> {
    let prototype = super::super::constructors::event_emitter_prototype_value("EventEmitter");
    PrototypeSymbol::read(prototype)
}

#[cfg(test)]
pub(crate) fn emitter_capture_default() -> bool {
    use crate::object::slot_value::SlotValue;
    crate::value::js_is_truthy(read_default().bits()) != 0
}

#[cfg(test)]
mod tests {
    use crate::closure::{
        js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64, ClosureHeader,
        JsThis,
    };
    use crate::object::runtime_layouts::{runtime_symbol_value, NP_SYMBOL_K_CAPTURE};
    use crate::value::{js_nanbox_pointer, TAG_FALSE, TAG_NULL, TAG_TRUE};
    use std::cell::Cell;

    thread_local! {
        static OPTIONS: Cell<usize> = const { Cell::new(0) };
        static DEFAULTS: Cell<usize> = const { Cell::new(0) };
    }

    extern "C" fn option(c: *const ClosureHeader, _: JsThis) -> f64 {
        let n = OPTIONS.with(|n| n.replace(n.get() + 1));
        if n == 0 {
            crate::runtime_state_key!(b"prototype").write_value(
                js_closure_get_capture_f64(c, 0),
                js_closure_get_capture_f64(c, 1),
            );
            return js_closure_get_capture_f64(c, 2);
        }
        f64::from_bits(TAG_FALSE)
    }

    extern "C" fn default(c: *const ClosureHeader, _: JsThis) -> f64 {
        DEFAULTS.with(|n| n.set(n.get() + 1));
        js_closure_get_capture_f64(c, 0)
    }

    #[test]
    fn options_select_the_live_prototype_read_after_allocation() {
        crate::gc::initialize_runtime_fixture();
        let scope = crate::gc::RuntimeHandleScope::new();
        let ctor = scope.root_nanbox_f64(crate::node_stream::event_emitter_constructor_value(
            "EventEmitter",
        ));
        let original = scope.root_nanbox_f64(crate::node_stream::event_emitter_prototype_value(
            "EventEmitter",
        ));
        let replacement =
            scope.root_nanbox_f64(crate::object::js_object_create(f64::from_bits(TAG_NULL)));
        let marker =
            scope.root_nanbox_f64(crate::object::js_object_create(f64::from_bits(TAG_NULL)));
        let symbol = runtime_symbol_value(&NP_SYMBOL_K_CAPTURE);
        let getter = scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(default, 0), 1));
        getter.with_mut_ptr(|g| js_closure_set_capture_f64(g, 0, marker.get_nanbox_f64()));
        unsafe {
            crate::symbol::set_symbol_accessor_property(
                replacement.get_nanbox_f64(),
                symbol,
                js_nanbox_pointer(getter.get_raw_mut_ptr::<ClosureHeader>() as i64).to_bits(),
                0,
            )
        };
        for enabled in [false, true] {
            OPTIONS.with(|n| n.set(0));
            DEFAULTS.with(|n| n.set(0));
            let opts = scope.root_raw_mut_ptr(crate::object::js_object_alloc_plain(1));
            let read = scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(option, 0), 3));
            read.with_mut_ptr(|g| {
                js_closure_set_capture_f64(g, 0, ctor.get_nanbox_f64());
                js_closure_set_capture_f64(g, 1, replacement.get_nanbox_f64());
                js_closure_set_capture_f64(
                    g,
                    2,
                    f64::from_bits(if enabled { TAG_TRUE } else { TAG_FALSE }),
                );
            });
            crate::object::install_fresh_accessor_property(
                opts.get_raw_mut_ptr::<crate::object::ObjectHeader>() as usize,
                "captureRejections".into(),
                crate::object::AccessorDescriptor {
                    get: js_nanbox_pointer(read.get_raw_mut_ptr::<ClosureHeader>() as i64)
                        .to_bits(),
                    set: 0,
                },
                crate::object::PropertyAttrs::new(true, true, true),
            );
            let value = scope.root_nanbox_f64(crate::node_stream::js_event_emitter_object_new(
                js_nanbox_pointer(opts.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64),
            ));
            crate::runtime_state_key!(b"prototype")
                .write_value(ctor.get_nanbox_f64(), original.get_nanbox_f64());
            let actual = unsafe {
                crate::object::js_object_get_property_key(value.get_nanbox_f64(), symbol)
            };
            assert_eq!(
                actual.to_bits(),
                if enabled {
                    TAG_FALSE
                } else {
                    marker.get_nanbox_u64()
                }
            );
            assert_eq!(OPTIONS.with(Cell::get), if enabled { 3 } else { 1 });
            assert_eq!(DEFAULTS.with(Cell::get), usize::from(!enabled));
        }
    }
}
