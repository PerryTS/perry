//! `util.inspect` of the objects perry-stdlib implements natively (`Response`,
//! `Blob`, `Headers`, `ReadableStream`). Their state lives in the provider, so
//! the provider names the object and lists its fields; the layout is here.

use super::settings::user_options;
use super::{
    InspectCustomHook, InspectSettings, InspectSettingsGuard, closure_ptr, format_jsvalue_for_json,
    inherited_inspect_custom_closure, inspect_settings, layout_object_parts,
    run_inspect_custom_hook, styled_property_key,
};
use crate::feature_hooks::Hook;

/// Calls back with each field of a value.
pub type NativeInspectFields = fn(f64, &mut dyn FnMut(&str, f64));

/// What Node's own `[util.inspect.custom]` of a native class prints.
pub struct NativeInspect {
    /// The class name, which a subclass instance prints too.
    pub name: &'static str,
    /// What prints past the depth limit. `None`: the class formats its fields
    /// with a fresh depth, so the limit never hides it.
    pub past_depth: Option<&'static str>,
    /// Passes each field and its value to the callback, in print order. The
    /// callback allocates, so no raw value is held over it.
    pub fields: NativeInspectFields,
}

/// Describes a value its provider owns, without allocating on the GC heap.
type Describe = fn(f64) -> Option<NativeInspect>;

/// Filled by perry-stdlib's `web-fetch` install.
pub static INSPECT_FETCH_OBJECT: Hook<Describe> = Hook::empty();
/// Filled by perry-stdlib's `web-fetch` and `bundled-streams` installs.
pub static INSPECT_WEB_STREAM: Hook<Describe> = Hook::empty();

fn describe(value: f64) -> Option<NativeInspect> {
    [&INSPECT_FETCH_OBJECT, &INSPECT_WEB_STREAM]
        .into_iter()
        .find_map(|describe| describe.get()?(value))
}

/// Node's `%s` inspects a native object unless the program gave it a `toString`.
pub(super) fn percent_s_inspects(handle: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    let key = crate::value::js_nanbox_string(key as i64);
    let own = crate::object::js_object_has_own(handle.get_nanbox_f64(), key);
    crate::value::js_is_truthy(own) == 0 && describe(handle.get_nanbox_f64()).is_some()
}

/// The text of the `[util.inspect.custom]` a program put on a native handle.
/// `this` is the Proxy shown in its place, if any. A heap object's hook is
/// found by `inspect_custom_hook`.
pub(super) fn run_own_hook(handle: f64, this: Option<f64>, depth: usize) -> Option<String> {
    let is_handle = crate::value::JSValue::from_bits(handle.to_bits()).is_handle();
    if !is_handle || !inspect_settings().custom_inspect {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = this.map(|this| scope.root_nanbox_f64(this));
    // SAFETY: the symbol read classifies the handle, and `closure_ptr` checks
    // the GC type of what it returned.
    unsafe {
        let hook = InspectCustomHook::Own(closure_ptr(inherited_inspect_custom_closure(handle))?);
        let this = this.map(|this| this.get_nanbox_f64());
        let mut object = handle;
        Some(
            run_inspect_custom_hook(hook, this, &mut object, depth).unwrap_or_else(|| {
                // The hook returned its context: show the object without it.
                let settings = InspectSettings {
                    custom_inspect: false,
                    ..inspect_settings()
                };
                let _plain = InspectSettingsGuard::with_options(settings, user_options());
                format_native_object(object, depth).unwrap_or_default()
            }),
        )
    }
}

/// Node's text for `value` when a provider owns it or a program's hook prints it.
pub(super) fn format_native_object(value: f64, depth: usize) -> Option<String> {
    if let Some(text) = run_own_hook(value, None, depth) {
        return Some(text);
    }
    // An object holds its native state, or a subclass its handle, in a private
    // element, or has the class of a stream's reader or transform: any other
    // object is no provider's.
    if crate::native_payload::any_object(value).is_some_and(|object| {
        // SAFETY: a live ordinary object.
        let summary = unsafe { crate::object::key_attrs::object_summary(object) };
        summary & crate::object::key_attrs::SUMMARY_PRIVATE == 0 && !has_stream_class(object)
    }) {
        return None;
    }
    let value = subclass_handle(value).unwrap_or(value);
    let native = describe(value)?;
    Some(format_described(value, depth, native))
}

/// Whether the object is a reader or a transform that perry-stdlib names by
/// its class id alone.
fn has_stream_class(object: *const crate::object::ObjectHeader) -> bool {
    use crate::native_class_ids::{WEB_RS_BYOB_READER, WEB_RS_DEFAULT_READER};
    use crate::object;
    // SAFETY: a live ordinary object.
    let class_id = object::member_class_id(unsafe { (*object).class_id });
    matches!(
        class_id,
        WEB_RS_DEFAULT_READER
            | WEB_RS_BYOB_READER
            | object::CLASS_ID_COMPRESSION_STREAM
            | object::CLASS_ID_DECOMPRESSION_STREAM
            | object::CLASS_ID_TEXT_ENCODER_STREAM
            | object::CLASS_ID_TEXT_DECODER_STREAM
    )
}

/// The text of `value` with the name and the fields of `native`.
pub(super) fn format_described(value: f64, depth: usize, native: NativeInspect) -> String {
    let name = native.name;
    let settings = inspect_settings();
    let past_limit = super::past_depth(depth);
    if !settings.custom_inspect {
        return if past_limit {
            super::special(format!("[{name}]"))
        } else {
            format!("{name} {{}}")
        };
    }
    let depth = match native.past_depth {
        Some(text) if past_limit => return super::special(text),
        // Node formats these fields afresh with a limit one lower.
        Some(_) if settings.depth == 0 => {
            return format!("{name} {}", super::special("[Object]"));
        }
        Some(_) => 1,
        None => 0,
    };

    // A heap object can hold itself in a field that the program defined.
    let kind = crate::value::JSValue::from_bits(value.to_bits());
    let is_heap_object = kind.is_reference() && !kind.is_handle();
    if is_heap_object
        && let Err(back_edge) =
            super::circular::enter(crate::value::js_nanbox_get_pointer(value) as usize)
    {
        return back_edge;
    }
    let text = format_fields(value, depth, native);
    if is_heap_object {
        super::circular::finish(text)
    } else {
        text
    }
}

/// The name and the fields of `native`. Node reads them all before it prints
/// the first one, whose hook can change the others.
fn format_fields(value: f64, depth: usize, native: NativeInspect) -> String {
    let name = native.name;
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let fields = crate::array::js_array_alloc(8);
    let fields = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(fields as i64));
    let mut keys: Vec<String> = Vec::new();
    (native.fields)(value.get_nanbox_f64(), &mut |key, field| {
        let _no_move = crate::gc::GcSuppressScope::new();
        let array = super::value_repr::rooted_array(&fields).cast_mut();
        let array = crate::array::js_array_push_f64(array, field);
        fields.set_nanbox_f64(crate::value::js_nanbox_pointer(array as i64));
        keys.push(key.to_string());
    });
    if keys.is_empty() {
        return format!("{name} {{}}");
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    for (index, key) in keys.into_iter().enumerate() {
        let fields = super::value_repr::rooted_array(&fields);
        let field = crate::array::js_array_get_f64(fields, index as u32);
        let text = format_jsvalue_for_json(field, depth + 1);
        let line = format!("{}: {text}", styled_property_key(&key));
        entries.push((key, line));
    }
    crate::cold_sort::sort_by_key(&mut entries, |(key, _)| {
        crate::object::canonical_array_index(key).map_or(u64::MAX, u64::from)
    });
    let parts: Vec<String> = entries.into_iter().map(|(_, line)| line).collect();
    // Node measures the fields as a plain object and puts the name before it.
    format!("{name} {}", layout_object_parts(parts, None, None, 0))
}

/// The handle a `class X extends Response` or `WritableStream` instance keeps
/// its state in.
fn subclass_handle(value: f64) -> Option<f64> {
    let obj = crate::value::js_nanbox_get_pointer(value) as usize;
    // SAFETY: the probe classifies the address before it reads it.
    if let Some(id) = unsafe { crate::object::fetch_subclass_handle_id(obj) } {
        return Some(crate::value::js_nanbox_handle(id));
    }
    let stream = crate::object::js_stream_subclass_handle_get(value);
    (stream.to_bits() != crate::value::TAG_UNDEFINED).then_some(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static DESCRIBED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn describe_thing(value: f64) -> Option<NativeInspect> {
        DESCRIBED.with(|n| n.set(n.get() + 1));
        (value == 1.0 || value == 2.0).then_some(NativeInspect {
            name: "Thing",
            past_depth: (value == 1.0).then_some("[Thing]"),
            fields: |_, emit| {
                emit("b-c", 1.0);
                emit("7", 2.0);
                emit("a", 3.0);
            },
        })
    }

    fn text(value: f64, depth: usize, settings: InspectSettings) -> Option<String> {
        let _guard = InspectSettingsGuard::new(settings);
        format_native_object(value, depth)
    }

    #[test]
    fn a_field_that_holds_its_object_is_a_back_edge() {
        let _live = crate::gc::GcSuppressScope::new();
        let object = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64);
        let native = NativeInspect {
            name: "Thing",
            past_depth: Some("undefined"),
            fields: |value, emit| emit("self", value),
        };
        let _run = super::super::circular::InspectRun::begin(object);
        assert_eq!(
            format_described(object, 0, native),
            "<ref *1> Thing { self: [Circular *1] }"
        );
    }

    #[test]
    fn a_provider_names_the_object_and_the_layout_orders_its_fields() {
        INSPECT_FETCH_OBJECT.set(describe_thing);
        let default = InspectSettings::DEFAULT;
        let full = Some("Thing { '7': 2, 'b-c': 1, a: 3 }".to_string());
        assert_eq!(text(1.0, 2, default), full);
        assert_eq!(text(1.0, 3, default).as_deref(), Some("[Thing]"));
        assert_eq!(text(2.0, 3, default), full);
        assert_eq!(text(3.0, 0, default), None);

        let shallow = InspectSettings {
            depth: 0,
            ..default
        };
        assert_eq!(text(1.0, 0, shallow).as_deref(), Some("Thing [Object]"));
        assert_eq!(text(2.0, 0, shallow), full);

        let sorted = InspectSettings {
            sorted: super::super::Sorted::ByText,
            ..default
        };
        assert_eq!(
            text(1.0, 0, sorted).as_deref(),
            Some("Thing { '7': 2, 'b-c': 1, a: 3 }")
        );

        let plain = InspectSettings {
            custom_inspect: false,
            ..default
        };
        assert_eq!(text(2.0, 0, plain).as_deref(), Some("Thing {}"));
        assert_eq!(text(2.0, 3, plain).as_deref(), Some("[Thing]"));
    }

    /// #18821: the runtime itself creates the hook's symbol for
    /// `URLSearchParams.prototype`, and a provider is there once a program used
    /// `Headers`. A plain object then costs one scan of its own keys more, and
    /// no question to a provider.
    #[test]
    fn a_plain_object_is_neither_walked_nor_described() {
        INSPECT_FETCH_OBJECT.set(describe_thing);
        let _live = crate::gc::GcSuppressScope::new();
        let text =
            |text: &str| crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        let hook = crate::value::js_nanbox_string(text("nodejs.util.inspect.custom") as i64);
        let hook = unsafe { crate::symbol::js_symbol_for(hook) };
        // Codegen gives the objects of a literal an anonymous class id.
        const LITERAL: u32 = 0x5A00_1882;
        unsafe { crate::object::declarations::test_declare_anonymous(LITERAL) };
        for class_id in [0, LITERAL] {
            let object = crate::object::js_object_alloc(class_id, 2);
            crate::object::js_object_set_field_by_name(object, text("x"), 1.0);
            crate::object::js_object_set_field_by_name(object, text("y"), 2.0);
            let value = crate::value::js_nanbox_pointer(object as i64);

            let scanned = || crate::object::shaped_symbols::SCANNED.with(|n| n.get());
            let before = scanned();
            let found = unsafe { inherited_inspect_custom_closure(value) };
            assert_eq!(found.to_bits(), crate::value::TAG_UNDEFINED);
            assert_eq!(scanned() - before, 2, "the two own keys, once");

            let before = DESCRIBED.with(|n| n.get());
            assert_eq!(format_native_object(value, 0), None);
            assert_eq!(DESCRIBED.with(|n| n.get()), before);

            // An own hook is still found.
            unsafe { crate::symbol::js_object_set_symbol_property(value, hook, 3.0) };
            assert_eq!(unsafe { inherited_inspect_custom_closure(value) }, 3.0);
        }
    }
}
