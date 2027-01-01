//! The calls from the core of the runtime into the part that works on objects.
//!
//! The core is what every program needs: start-up, the collector, strings,
//! numbers, the console and the exit. The object part (property access,
//! coercion of objects, inspection, classes, errors) is one strongly connected
//! group, so one direct call from the core links all of it.
//!
//! The wasm link proves from the entries a program's compiled code names that
//! the program holds only primitives, and then leaves
//! `js_runtime_install_object_values` out. A door that is not filled takes the
//! path that is right when no object exists. Native code calls the bodies
//! directly: a native link always carries the object part.

/// `Some(body)` where the object part is linked.
macro_rules! object_door {
    ($slot:ident, $body:expr) => {
        $crate::object_value_doors::object_door!(in crate::object_value_doors, $slot, $body)
    };
    (in $($module:ident)::+, $slot:ident, $body:expr) => {{
        #[cfg(target_family = "wasm")]
        {
            $($module)::+::$slot.get()
        }
        #[cfg(not(target_family = "wasm"))]
        {
            Some($body)
        }
    }};
}
pub(crate) use object_door;

#[cfg(target_family = "wasm")]
mod slots {
    use crate::array::ArrayHeader;
    use crate::builtins::InspectSettingsGuard;
    use crate::error::ErrorHeader;
    use crate::feature_hooks::Hook;
    use crate::gc::RuntimeHandle;
    use crate::object::runtime_layouts::atom_list::AtomRef;
    use crate::string::StringHeader;
    use crate::weakref::{RegistryIdentity, RegistryScan};

    type AllocError = unsafe fn(u32, &[u8], *mut StringHeader, bool) -> *mut ErrorHeader;

    type SymbolCall =
        fn(&str, &RuntimeHandle<'_>, &RuntimeHandle<'_>, &RuntimeHandle<'_>) -> Option<f64>;
    type Redirect = unsafe fn(bool, &mut f64, &'static [u8], &mut [f64]) -> Option<f64>;

    pub(crate) static CONSOLE_PRINT: Hook<fn(&str, *const ArrayHeader, bool)> = Hook::empty();
    pub(crate) static BEGIN_DEFAULT_LENGTHS: Hook<fn() -> Option<InspectSettingsGuard>> =
        Hook::empty();
    pub(crate) static STYLIZE_TEXT: Hook<fn(&str, &str) -> String> = Hook::empty();
    pub(crate) static RUNTIME_ATOMS: Hook<fn() -> &'static [AtomRef]> = Hook::empty();
    pub(crate) static SHAPE_SEED: Hook<fn()> = Hook::empty();
    pub(crate) static SETTLE_SHAPES: Hook<fn(bool)> = Hook::empty();
    /// The rows only a table of spread copies names (`pheap::cmark::begin_end`).
    pub(crate) static SHRINK_SHAPES: Hook<fn()> = Hook::empty();
    pub(crate) static REPORT_SHAPES: Hook<fn(&str)> = Hook::empty();
    pub(crate) static PRUNE_WEAK_HOLDERS: Hook<fn(&dyn Fn(usize) -> bool)> = Hook::empty();
    pub(crate) static EXIT_SEQUENCE: Hook<fn()> = Hook::empty();
    pub(crate) static FINALIZATION_EXIT: Hook<fn()> = Hook::empty();
    pub(crate) static ALLOC_ERROR: Hook<AllocError> = Hook::empty();
    pub(crate) static PRINT_UNCAUGHT: Hook<fn(f64)> = Hook::empty();
    pub(crate) static REGISTRY_IDENTITY: Hook<RegistryIdentity> = Hook::empty();
    pub(crate) static REGISTRY_SCAN: Hook<RegistryScan> = Hook::empty();

    // Conversions and reads of a value that may be an object.
    pub(crate) static COERCE_NUMBER: Hook<fn(f64, bool) -> f64> = Hook::empty();
    pub(crate) static REFERENCE_TO_STRING: Hook<fn(f64, bool, bool) -> *mut StringHeader> =
        Hook::empty();
    pub(crate) static REL_PRIMITIVE: Hook<unsafe fn(f64) -> f64> = Hook::empty();
    pub(crate) static DEFAULT_STRING: Hook<fn(f64) -> bool> = Hook::empty();
    pub(crate) static NUMBER_RECEIVER: Hook<fn(f64) -> f64> = Hook::empty();
    pub(crate) static ADD_PRIMITIVE: Hook<unsafe fn(f64) -> f64> = Hook::empty();
    pub(crate) static TO_NUMERIC: Hook<unsafe fn(f64) -> f64> = Hook::empty();
    pub(crate) static LENGTH_GET: Hook<fn(f64) -> f64> = Hook::empty();
    pub(crate) static NUMBER_OBJECT_RADIX: Hook<fn(f64, f64) -> *mut StringHeader> = Hook::empty();
    pub(crate) static TO_STRING_CALL: Hook<fn(f64, f64) -> f64> = Hook::empty();
    pub(crate) static STRING_INDEX_GET: Hook<fn(f64, f64) -> f64> = Hook::empty();

    // Calls of a method or a function.
    pub(crate) static SYMBOL_CALL: Hook<SymbolCall> = Hook::empty();
    pub(crate) static TEXT_PRIMITIVE: Hook<fn(&RuntimeHandle<'_>) -> f64> = Hook::empty();
    pub(crate) static IS_CALLABLE: Hook<fn(&RuntimeHandle<'_>) -> bool> = Hook::empty();
    pub(crate) static CALL_FUNCTION: Hook<fn(&RuntimeHandle<'_>, f64, &[f64]) -> f64> =
        Hook::empty();
    pub(crate) static STRING_BY_NAME: Hook<unsafe fn(f64, &[u8], &[f64]) -> f64> = Hook::empty();
    pub(crate) static BUILTIN_REDIRECT: Hook<Redirect> = Hook::empty();
}
#[cfg(target_family = "wasm")]
pub(crate) use slots::*;

/// Fill every door.
pub(crate) fn install() {
    #[cfg(target_family = "wasm")]
    {
        // First: it publishes the function layouts the other parts may read.
        let _ = crate::state::state();
        crate::gc::object_support::install();
        CONSOLE_PRINT.set(crate::builtins::console::print_with_object_support);
        BEGIN_DEFAULT_LENGTHS.set(crate::builtins::begin_default_lengths);
        STYLIZE_TEXT.set(crate::builtins::stylize_text);
        RUNTIME_ATOMS.set(crate::object::runtime_layouts::atom_list::runtime_atoms);
        SHAPE_SEED.set(crate::object::static_shapes::run_static_seed);
        SETTLE_SHAPES.set(crate::gc::settle_shapes_after_full_trace);
        SHRINK_SHAPES.set(crate::object::shapes::shrink_shape_tables);
        REPORT_SHAPES.set(crate::object::shapes::report_dynamic_rows);
        PRUNE_WEAK_HOLDERS.set(crate::weakref::prune_dead_weak_holders);
        EXIT_SEQUENCE.set(crate::process::run_exit_sequence_with_listeners);
        FINALIZATION_EXIT.set(crate::process::finalization::run_finalization_exit);
        ALLOC_ERROR.set(crate::error::alloc_error_object);
        PRINT_UNCAUGHT.set(crate::exception::print_uncaught_value);
        REGISTRY_IDENTITY.set(crate::weakref::finreg_entries_identity_body);
        REGISTRY_SCAN.set(crate::weakref::process_finreg_record_range_body);
        COERCE_NUMBER.set(crate::builtins::numbers::object_to_number);
        REFERENCE_TO_STRING.set(crate::value::to_string::reference_to_string);
        REL_PRIMITIVE.set(crate::builtins::arithmetic::object_rel_to_primitive);
        DEFAULT_STRING.set(crate::builtins::arithmetic::instance_is_default_string);
        NUMBER_RECEIVER.set(crate::string::format::number_object_receiver);
        ADD_PRIMITIVE.set(crate::value::dynamic_arith::object_to_primitive_for_add);
        TO_NUMERIC.set(crate::value::dynamic_arith::object_to_numeric);
        LENGTH_GET.set(crate::value::dynamic_object::object_length_property);
        NUMBER_OBJECT_RADIX.set(crate::value::to_string_radix::numeric_object_to_radix);
        TO_STRING_CALL.set(crate::value::to_string_radix::call_to_string);
        STRING_INDEX_GET.set(crate::string::char_ops::property_get::index_get_boxed);
        SYMBOL_CALL.set(crate::regex::hooked::object_symbol_call);
        TEXT_PRIMITIVE.set(crate::string::literal_replace::text_primitive);
        IS_CALLABLE.set(crate::string::literal_replace::callable);
        CALL_FUNCTION.set(crate::string::literal_replace::call);
        STRING_BY_NAME.set(crate::object::builtin_proto_entries::string_by_name);
        BUILTIN_REDIRECT.set(crate::object::builtin_proto_entries::redirect_by_name);
    }
}

/// An error raised by the runtime itself in a program without objects. Such a
/// program has no handler, so the error is uncaught where it is raised.
#[cfg(target_family = "wasm")]
pub(crate) unsafe fn exit_with_error(name: &[u8], message: *mut crate::string::StringHeader) -> ! {
    use std::io::Write;
    let name = String::from_utf8_lossy(name);
    let text = if message.is_null() {
        String::new()
    } else {
        let bytes = std::slice::from_raw_parts(
            crate::string::string_data(message),
            (*message).byte_len as usize,
        );
        crate::util_usv::printable_text(bytes).into_owned()
    };
    let _ = crate::agent_state::stdio::stdout().flush();
    let separator = if text.is_empty() { "" } else { ": " };
    let _ = writeln!(
        crate::agent_state::stdio::stderr(),
        "{name}{separator}{text}"
    );
    std::process::exit(1)
}
