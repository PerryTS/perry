//! `PutValue` whose base is a primitive (6.2.5.6 step 5): the write asks the
//! primitive's prototype chain with the primitive as Receiver. A setter there
//! runs; nothing can be stored on the primitive itself, so every other write is
//! refused, and strict code throws.
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

/// A primitive that has a prototype, by the name V8 gives it in an error text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum PrimitiveBase {
    String,
    Number,
    Boolean,
    BigInt,
    Symbol,
}

impl PrimitiveBase {
    /// `None` for an object, a function, `null`, `undefined` and every word that
    /// is no JavaScript value.
    #[inline]
    pub(crate) fn of(value: f64) -> Option<Self> {
        let word = crate::JSValue::from_bits(value.to_bits());
        if word.is_pointer() {
            // SAFETY: a pointer word; the probe checks the cell's magic.
            return (unsafe { crate::symbol::js_is_symbol(value) } != 0).then_some(Self::Symbol);
        }
        if word.is_any_string() {
            Some(Self::String)
        } else if word.is_number() {
            Some(Self::Number)
        } else if word.is_bool() {
            Some(Self::Boolean)
        } else if word.is_bigint() {
            Some(Self::BigInt)
        } else {
            None
        }
    }

    fn type_name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::BigInt => "bigint",
            Self::Symbol => "symbol",
        }
    }
}

/// Why a write to a primitive was refused.
#[derive(Clone, Copy)]
enum Refusal {
    /// A read-only data property, own (a string's index or `length`) or
    /// inherited.
    ReadOnly,
    /// An inherited accessor without a setter.
    GetterOnly,
    /// No such property: the primitive cannot hold one.
    Create,
}

/// `base[key] = value` for the primitive `base`: the assigned value, or strict
/// code's TypeError when the write is refused.
#[inline(never)]
pub(crate) fn put_on_primitive(
    kind: PrimitiveBase,
    base: f64,
    key: f64,
    value: f64,
    strict: i32,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let base = scope.root_nanbox_f64(base);
    let value = scope.root_nanbox_f64(value);
    // SAFETY: any value is a valid operand of ToPropertyKey.
    let key = scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(key) });

    let refusal = if kind == PrimitiveBase::String && is_own_string_key(&base, &key) {
        Refusal::ReadOnly
    } else {
        let prototype = crate::object::js_object_get_prototype_of(base.get_nanbox_f64());
        let prototype = scope.root_nanbox_f64(prototype);
        if ordinary_set_with_receiver(
            prototype.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
            base.get_nanbox_f64(),
        ) || strict == 0
        {
            return value.get_nanbox_f64();
        }
        inherited_refusal(prototype, &key)
    };
    if strict == 0 {
        return value.get_nanbox_f64();
    }
    throw_type_error(&refusal_text(kind, &base, &key, refusal))
}

/// A String exotic object's own keys: `length` and each index in range.
fn is_own_string_key(base: &RuntimeHandle<'_>, key: &RuntimeHandle<'_>) -> bool {
    let Some(name) = key_to_rust_string(key.get_nanbox_f64()) else {
        return false;
    };
    if name == "length" {
        return true;
    }
    let Some(index) = name.parse::<u32>().ok().filter(|i| i.to_string() == name) else {
        return false;
    };
    // SAFETY: `base` is a string value.
    unsafe { crate::object::descriptors::string_value_utf16_len(base.get_nanbox_f64()) }
        .is_some_and(|length| index < length)
}

/// Which property of the chain at `prototype` refused the write.
fn inherited_refusal(prototype: RuntimeHandle<'_>, key: &RuntimeHandle<'_>) -> Refusal {
    let mut hops = crate::object::prototype_chain::ChainCycle::new();
    loop {
        let current = prototype.get_nanbox_f64();
        if lookup(current).is_some() || hops.repeats(current.to_bits() as usize) {
            return Refusal::Create;
        }
        match own_set_descriptor(current, key.get_nanbox_f64()) {
            Some(OwnSetDescriptor::Data { writable: false }) => return Refusal::ReadOnly,
            Some(OwnSetDescriptor::Accessor { setter_bits: 0 }) => return Refusal::GetterOnly,
            Some(_) => return Refusal::Create,
            None => {}
        }
        let Some(next) = prototype_of_for_set(prototype.get_nanbox_f64()) else {
            return Refusal::Create;
        };
        prototype.set_nanbox_f64(next);
    }
}

fn text_of(value: f64) -> String {
    // SAFETY: the probe checks the cell; a symbol has a descriptive string.
    let text = unsafe {
        if crate::symbol::js_is_symbol(value) != 0 {
            crate::symbol::js_symbol_to_string(value)
        } else {
            crate::value::js_jsvalue_to_string(value) as i64
        }
    };
    crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(text))
}

/// V8's text for the refused write.
fn refusal_text(
    kind: PrimitiveBase,
    base: &RuntimeHandle<'_>,
    key: &RuntimeHandle<'_>,
    refusal: Refusal,
) -> String {
    let key = text_of(key.get_nanbox_f64());
    let name = kind.type_name();
    match refusal {
        Refusal::GetterOnly => {
            format!("Cannot set property {key} of [object {kind:?}] which has only a getter")
        }
        Refusal::ReadOnly => {
            let base = text_of(base.get_nanbox_f64());
            format!("Cannot assign to read only property '{key}' of {name} '{base}'")
        }
        Refusal::Create => {
            let base = text_of(base.get_nanbox_f64());
            format!("Cannot create property '{key}' on {name} '{base}'")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> f64 {
        crate::value::boxed_text::create_string_f64(value)
    }

    #[test]
    fn only_a_primitive_with_a_prototype_is_a_base() {
        let word = |bits| PrimitiveBase::of(f64::from_bits(bits));
        assert_eq!(PrimitiveBase::of(0.0), Some(PrimitiveBase::Number));
        assert_eq!(PrimitiveBase::of(-1.5), Some(PrimitiveBase::Number));
        assert_eq!(word(TAG_TRUE), Some(PrimitiveBase::Boolean));
        assert_eq!(PrimitiveBase::of(text("abc")), Some(PrimitiveBase::String));
        assert_eq!(
            PrimitiveBase::of(text("a longer string")),
            Some(PrimitiveBase::String)
        );
        assert_eq!(word(TAG_NULL), None);
        assert_eq!(word(TAG_UNDEFINED), None);
        let object = crate::object::js_object_alloc(0, 0);
        assert_eq!(
            PrimitiveBase::of(crate::value::js_nanbox_pointer(object as i64)),
            None
        );
    }

    #[test]
    fn a_refused_write_is_named_as_v8_names_it() {
        let scope = RuntimeHandleScope::new();
        let base = scope.root_nanbox_f64(text("abc"));
        let key = |name: &str| scope.root_nanbox_f64(text(name));
        for (name, own) in [
            ("0", true),
            ("2", true),
            ("3", false),
            ("01", false),
            ("length", true),
        ] {
            assert_eq!(is_own_string_key(&base, &key(name)), own, "{name}");
        }
        let string = PrimitiveBase::String;
        assert_eq!(
            refusal_text(string, &base, &key("1"), Refusal::ReadOnly),
            "Cannot assign to read only property '1' of string 'abc'"
        );
        let zero = scope.root_nanbox_f64(0.0);
        assert_eq!(
            refusal_text(PrimitiveBase::Number, &zero, &key("p"), Refusal::Create),
            "Cannot create property 'p' on number '0'"
        );
        assert_eq!(
            refusal_text(string, &base, &key("p"), Refusal::GetterOnly),
            "Cannot set property p of [object String] which has only a getter"
        );
    }

    #[test]
    fn a_sloppy_write_answers_the_assigned_value() {
        let abc = text("abc");
        assert_eq!(crate::value::js_dyn_index_set_strict(abc, 0.0, 7.0, 0), 7.0);
        assert_eq!(js_put_value_set(5.0, text("p"), 7.0, 5.0, 0), 7.0);
    }
}
