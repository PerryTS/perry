//! Deep equality of `util.isDeepStrictEqual` and the deep `assert` functions:
//! the walk of Node's `lib/internal/util/comparisons.js`.
//!
//! A getter or a Proxy trap can run at any property read and move every
//! object of the walk, so values are held in handles and read again through
//! them after each read.

use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::JSValue;

mod collections;
mod prototype;

/// Which differences count.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// `assert.deepEqual`: primitives compare with `==`; symbol keys and
    /// prototypes are ignored.
    Loose,
    /// `assert.partialDeepStrictEqual`: `right` may be a subset of `left`.
    Partial,
    Strict,
    /// `Strict` that ignores prototypes (`skipPrototype`).
    SkipPrototype,
}

/// A pair of objects whose comparison is still running, innermost first.
struct Open<'a> {
    left: RuntimeHandle<'a>,
    right: RuntimeHandle<'a>,
    outer: Option<&'a Open<'a>>,
}

#[derive(Clone, Copy)]
struct Walk<'a> {
    mode: Mode,
    open: Option<&'a Open<'a>>,
}

pub(crate) fn deep_equal(left: f64, right: f64, mode: Mode) -> bool {
    Walk { mode, open: None }.equal_values(left, right)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_is_deep_strict_equal(left: f64, right: f64) -> f64 {
    f64::from_bits(JSValue::bool(deep_equal(left, right, Mode::Strict)).bits())
}

/// What a value is, as far as the walk treats it apart. `Opaque` values equal
/// only themselves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Array,
    Map,
    Set,
    View,
    ArrayBuffer,
    Date,
    RegExp,
    Error,
    Boxed,
    Url,
    CryptoKey,
    Opaque,
    Arguments,
    Object,
}

/// What a collection holds besides its properties.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Members {
    None,
    Array,
    Map,
    Set,
}

fn is_true(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_TRUE
}

fn is_undefined(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_UNDEFINED
}

fn is_null(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_NULL
}

/// `===`
fn identical(left: f64, right: f64) -> bool {
    crate::value::js_jsvalue_equals(left, right) != 0
}

/// `typeof value === 'object' && value !== null`
fn is_object(value: f64) -> bool {
    !is_null(value)
        && crate::builtins::arithmetic::classify_value_typeof(value)
            == crate::builtins::arithmetic::ValueTypeofTag::Object
}

fn is_nan(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_number() && value.is_nan()
}

fn address(value: f64) -> usize {
    crate::value::addr_class::object_ref_addr(value)
}

fn heap_type(value: f64) -> Option<u8> {
    crate::value::addr_class::pointer_value_header(value.to_bits()).map(|header| header.obj_type)
}

/// A cell of an ordinary array, whose elements and length are read directly;
/// an Array subclass or a Proxy goes through its properties.
fn is_array_cell(value: f64) -> bool {
    heap_type(value).is_some_and(|ty| crate::gc_type_is_array!(ty))
}

fn string(text: &str) -> f64 {
    let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(text as i64)
}

fn get(object: &RuntimeHandle<'_>, name: &str) -> f64 {
    let key = string(name);
    crate::value::js_dyn_index_get(object.get_nanbox_f64(), key)
}

fn has_own(object: &RuntimeHandle<'_>, key: f64) -> bool {
    is_true(crate::object::js_object_has_own(
        object.get_nanbox_f64(),
        key,
    ))
}

fn has_enumerable(object: &RuntimeHandle<'_>, key: f64) -> bool {
    is_true(crate::object::js_object_property_is_enumerable(
        object.get_nanbox_f64(),
        key,
    ))
}

fn to_string_tag(object: &RuntimeHandle<'_>) -> f64 {
    let symbol = crate::symbol::well_known_symbol("toStringTag");
    let symbol = crate::value::js_nanbox_pointer(symbol as i64);
    // SAFETY: a live object and a symbol cell.
    unsafe { crate::symbol::js_object_get_symbol_property(object.get_nanbox_f64(), symbol) }
}

fn kind(object: &RuntimeHandle<'_>) -> Kind {
    let value = object.get_nanbox_f64();
    match heap_type(value) {
        Some(ty) if crate::gc_type_is_array!(ty) => {
            return if is_true(crate::object::js_util_types_is_arguments_object(value)) {
                Kind::Arguments
            } else {
                Kind::Array
            }
        }
        Some(crate::gc::GC_TYPE_MAP) => return Kind::Map,
        Some(crate::gc::GC_TYPE_SET) => return Kind::Set,
        _ => {}
    }
    use crate::object::map_set_subclass::{subclass_backing_of, CollectionBacking};
    if is_true(crate::array::js_array_is_array(value)) {
        return Kind::Array;
    }
    match subclass_backing_of(value) {
        Some(CollectionBacking::Map(_)) => return Kind::Map,
        Some(CollectionBacking::Set(_)) => return Kind::Set,
        None => {}
    }
    if crate::object::view_brand::view_brand(value).is_some() {
        Kind::View
    } else if crate::date::is_date_value(value) {
        Kind::Date
    } else if is_true(crate::object::js_util_types_is_reg_exp(value)) {
        Kind::RegExp
    } else if crate::buffer::is_any_array_buffer(address(value)) {
        Kind::ArrayBuffer
    } else if is_true(crate::error::js_error_is_error(value)) {
        Kind::Error
    } else if crate::builtins::boxed_primitive_payload(value).is_some() {
        Kind::Boxed
    } else if !is_undefined(crate::url::url_class::js_url_href_if_url(value)) {
        Kind::Url
    } else if crate::buffer::crypto_key_meta(address(value)).is_some() {
        Kind::CryptoKey
    } else if is_true(crate::object::js_util_types_is_promise(value))
        || is_true(crate::object::js_util_types_is_weak_map(value))
        || is_true(crate::object::js_util_types_is_weak_set(value))
    {
        Kind::Opaque
    } else if is_true(crate::object::js_util_types_is_arguments_object(value)) {
        Kind::Arguments
    } else {
        Kind::Object
    }
}

/// Whether `a[Symbol.toStringTag] === b[Symbol.toStringTag]`.
fn same_tag(a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
    prototype::inherit_one_tag(a, b) || read_both(a, b, to_string_tag, identical)
}

/// Whether `Object.prototype.toString` gives one text for two values that no
/// internal slot told apart, and if so whether `a` has a tag of its own.
fn same_class(
    (a, a_kind): (&RuntimeHandle<'_>, Kind),
    (b, b_kind): (&RuntimeHandle<'_>, Kind),
) -> Option<bool> {
    if a_kind == Kind::Object && b_kind == Kind::Object && prototype::inherit_one_tag(a, b) {
        return Some(false);
    }
    let scope = RuntimeHandleScope::new();
    let left = scope.root_nanbox_f64(to_string_tag(a));
    let right = to_string_tag(b);
    let tagged = !is_undefined(left.get_nanbox_f64());
    let same = match (tagged, !is_undefined(right)) {
        (true, true) => identical(left.get_nanbox_f64(), right),
        (false, false) => builtin_tag(a_kind, a) == builtin_tag(b_kind, b),
        _ => {
            let text = |object: &RuntimeHandle<'_>| {
                // SAFETY: a live object.
                unsafe { crate::object::object_prototype_to_string(object.get_nanbox_f64()) }
            };
            read_both(a, b, text, identical)
        }
    };
    same.then_some(tagged)
}

/// The `builtinTag` of Object.prototype.toString (ECMA-262 20.1.3.6).
fn builtin_tag(kind: Kind, object: &RuntimeHandle<'_>) -> &'static str {
    match kind {
        Kind::Array => "Array",
        Kind::Arguments => "Arguments",
        Kind::Error => "Error",
        Kind::Date => "Date",
        Kind::RegExp => "RegExp",
        Kind::Boxed => crate::builtins::boxed_primitive_to_string_tag(object.get_nanbox_f64())
            .unwrap_or("Object"),
        _ => "Object",
    }
}

impl Walk<'_> {
    /// Node's `innerDeepEqual`. Not named `values`: the identity audit
    /// (perry-runtime-manifest) follows method calls by name, and would read
    /// every `.values()` as this comparison.
    fn equal_values(self, left: f64, right: f64) -> bool {
        if identical(left, right) {
            // `0 === -0`, but only `Loose` takes them for equal. A KeyObject
            // is a branded string: the brand tells it from its text.
            return (left != 0.0 || left.to_bits() == right.to_bits() || self.mode == Mode::Loose)
                && crate::string::asymmetric_key_meta(left)
                    == crate::string::asymmetric_key_meta(right);
        }
        match (is_object(left), is_object(right)) {
            (true, true) => self.objects(left, right),
            (false, false) => {
                (is_nan(left) && is_nan(right))
                    || (self.mode == Mode::Loose
                        && crate::builtins::js_loose_eq(
                            JSValue::from_bits(left.to_bits()),
                            JSValue::from_bits(right.to_bits()),
                        )
                        .as_bool())
            }
            _ => false,
        }
    }

    /// Node's `objectComparisonStart`, for two different objects.
    fn objects(self, left: f64, right: f64) -> bool {
        crate::stack_guard::check_native_stack();
        let key = |value| {
            (crate::string::asymmetric_key_meta(value).is_some()
                || crate::buffer::is_secret_key(address(value)))
            .then_some(value)
        };
        match (key(left), key(right)) {
            // Asymmetric keys with one text were identical.
            (Some(_), Some(_)) => return same_secret(left, right),
            (None, None) => {}
            _ => return false,
        }
        let scope = RuntimeHandleScope::new();
        let a = scope.root_nanbox_f64(left);
        let b = scope.root_nanbox_f64(right);
        if self.mode == Mode::Strict && prototype::differs(&a, &b) {
            return false;
        }
        let (a_kind, b_kind) = (kind(&a), kind(&b));
        let members = match a_kind {
            Kind::Array => {
                if b_kind != Kind::Array
                    || !self.sizes_match(length(&a), length(&b))
                    || !same_tag(&a, &b)
                {
                    return false;
                }
                Members::Array
            }
            Kind::Map | Kind::Set => {
                if b_kind != a_kind
                    || !self.sizes_match(collections::size(&a), collections::size(&b))
                    || !same_tag(&a, &b)
                {
                    return false;
                }
                if a_kind == Kind::Map {
                    Members::Map
                } else {
                    Members::Set
                }
            }
            Kind::View => {
                if !self.views_match(&a, &b) {
                    return false;
                }
                Members::None
            }
            Kind::Date => {
                if b_kind != Kind::Date || !same_tag(&a, &b) {
                    return false;
                }
                let time = |date: &RuntimeHandle<'_>| {
                    crate::date_hook_slots::js_date_get_time(date.get_nanbox_f64())
                };
                let (left, right) = (time(&a), time(&b));
                if left != right && !(left.is_nan() && right.is_nan()) {
                    return false;
                }
                Members::None
            }
            Kind::RegExp => {
                if b_kind != Kind::RegExp
                    || !["source", "flags", "lastIndex"]
                        .into_iter()
                        .all(|name| read_both(&a, &b, |object| get(object, name), identical))
                    || !same_tag(&a, &b)
                {
                    return false;
                }
                Members::None
            }
            Kind::ArrayBuffer => {
                if b_kind != Kind::ArrayBuffer || !same_tag(&a, &b) || !self.bytes_match(&a, &b) {
                    return false;
                }
                Members::None
            }
            _ => {
                let (left, right) = ((&a, a_kind), (&b, b_kind));
                let Some(tagged) = same_class(left, right) else {
                    return false;
                };
                if !self.slots_match(left, right, tagged) {
                    return false;
                }
                Members::None
            }
        };
        self.properties(&a, &b, members)
    }

    /// Whether two sizes allow their collections to be equal.
    fn sizes_match(self, left: u32, right: u32) -> bool {
        left == right || (self.mode == Mode::Partial && left > right)
    }

    /// The internal state of the values that are neither a list nor bytes.
    fn slots_match(
        self,
        (a, a_kind): (&RuntimeHandle<'_>, Kind),
        (b, b_kind): (&RuntimeHandle<'_>, Kind),
        tagged: bool,
    ) -> bool {
        if matches!(
            b_kind,
            Kind::Array
                | Kind::View
                | Kind::Set
                | Kind::Map
                | Kind::Date
                | Kind::RegExp
                | Kind::ArrayBuffer
        ) {
            return false;
        }
        match a_kind {
            Kind::Error => {
                // The stack may differ in errors that are otherwise equal.
                crate::error::is_error_like(b.get_nanbox_f64())
                    && ["message", "name", "cause", "errors"]
                        .into_iter()
                        .all(|name| self.hidden_property_matches(a, b, name))
                    && match (has_own(a, string("cause")), has_own(b, string("cause"))) {
                        (left, right) if left == right => true,
                        (_, right) => self.mode == Mode::Partial && !right,
                    }
            }
            Kind::Boxed => {
                let payload = |boxed: &RuntimeHandle<'_>| {
                    crate::builtins::boxed_primitive_payload(boxed.get_nanbox_f64())
                };
                match (payload(a), payload(b)) {
                    (Some((left_class, left)), Some((right_class, right))) => {
                        left_class == right_class && deep_equal(left, right, Mode::Strict)
                    }
                    _ => false,
                }
            }
            Kind::Url => {
                b_kind == Kind::Url
                    && read_both(
                        a,
                        b,
                        |url| crate::url::url_class::js_url_href_if_url(url.get_nanbox_f64()),
                        identical,
                    )
            }
            Kind::CryptoKey => {
                let meta = |key: &RuntimeHandle<'_>| {
                    crate::buffer::crypto_key_meta(address(key.get_nanbox_f64()))
                };
                meta(a) == meta(b) && same_secret(a.get_nanbox_f64(), b.get_nanbox_f64())
            }
            Kind::Opaque => false,
            Kind::Object if !tagged => true,
            _ => {
                !matches!(b_kind, Kind::Boxed | Kind::Error)
                    && !crate::error::is_error_like(b.get_nanbox_f64())
            }
        }
    }

    /// Node's `isEnumerableOrIdentical`: an enumerable property is compared
    /// with the others.
    fn hidden_property_matches(
        self,
        a: &RuntimeHandle<'_>,
        b: &RuntimeHandle<'_>,
        name: &str,
    ) -> bool {
        if has_enumerable(b, string(name)) {
            return true;
        }
        if self.mode == Mode::Partial {
            let expected = get(b, name);
            if is_undefined(expected)
                || (name == "message"
                    && crate::builtins::jsvalue_string_content(expected)
                        .is_some_and(|text| text.is_empty()))
            {
                return true;
            }
        }
        read_both(
            a,
            b,
            |object| get(object, name),
            |left, right| self.equal_values(left, right),
        )
    }

    fn views_match(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        use crate::object::view_brand::view_brand;
        let (Some(left), Some(right)) = (
            view_brand(a.get_nanbox_f64()),
            view_brand(b.get_nanbox_f64()),
        ) else {
            return false;
        };
        if left.typed_array_kind() != right.typed_array_kind()
            || left.is_data_view() != right.is_data_view()
        {
            return false;
        }
        let is_float = matches!(
            left.typed_array_kind(),
            Some(
                crate::typedarray_hook_slots::KIND_FLOAT16
                    | crate::typedarray_hook_slots::KIND_FLOAT32
                    | crate::typedarray_hook_slots::KIND_FLOAT64
            )
        );
        if self.mode == Mode::Loose && is_float {
            // By `===`: the zeros are equal and NaN is not.
            let len = length(a);
            let element = |view: &RuntimeHandle<'_>, i: u32| {
                crate::value::js_dyn_index_get(view.get_nanbox_f64(), f64::from(i))
            };
            return len == length(b) && (0..len).all(|i| identical(element(a, i), element(b, i)));
        }
        self.bytes_match(a, b)
    }

    /// The bytes of two views or buffers; for `Partial`, those of `b` in
    /// order anywhere in `a`.
    fn bytes_match(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        crate::buffer::bytes::no_gc(|scope| {
            let left = crate::buffer::bytes::bytes(a.get_nanbox_f64(), scope).unwrap_or(&[]);
            let right = crate::buffer::bytes::bytes(b.get_nanbox_f64(), scope).unwrap_or(&[]);
            if self.mode == Mode::Partial && left.len() != right.len() {
                let mut left = left.iter();
                right.iter().all(|byte| left.any(|other| other == byte))
            } else {
                left == right
            }
        })
    }

    /// Node's `keyCheck` and `objEquiv`: the own enumerable properties and
    /// then the members, unless the pair is already being compared.
    fn properties(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>, members: Members) -> bool {
        let scope = RuntimeHandleScope::new();
        let b_keys = Keys::of(&scope, b, self.mode);
        let a_keys = (self.mode != Mode::Partial).then(|| Keys::of(&scope, a, self.mode));
        if let Some(a_keys) = &a_keys {
            if a_keys.names.len != b_keys.names.len || a_keys.len() != b_keys.len() {
                return false;
            }
        }
        if b_keys.len() == 0
            && match members {
                Members::None => true,
                Members::Array => length(b) == 0,
                Members::Map | Members::Set => collections::size(b) == 0,
            }
        {
            return true;
        }

        // A cycle: equal when both sides came back to an object they are in.
        let (mut left_open, mut right_open) = (false, false);
        let mut open = self.open;
        while let Some(pair) = open {
            left_open |= identical(pair.left.get_nanbox_f64(), a.get_nanbox_f64());
            right_open |= identical(pair.right.get_nanbox_f64(), b.get_nanbox_f64());
            open = pair.outer;
        }
        if left_open || right_open {
            return left_open && right_open;
        }
        let pair = Open {
            left: *a,
            right: *b,
            outer: self.open,
        };
        let inner = Walk {
            mode: self.mode,
            open: Some(&pair),
        };

        let mut in_order = a_keys.is_some();
        for i in 0..b_keys.len() {
            // With both key lists in one order `a` is known to own the key.
            in_order = in_order
                && a_keys
                    .as_ref()
                    .is_some_and(|keys| identical(keys.at(i), b_keys.at(i)));
            if !in_order && !has_enumerable(a, b_keys.at(i)) {
                return false;
            }
            if !read_both(
                a,
                b,
                |object| crate::value::js_dyn_index_get(object.get_nanbox_f64(), b_keys.at(i)),
                |left, right| inner.equal_values(left, right),
            ) {
                return false;
            }
        }
        match members {
            Members::None => true,
            Members::Array if self.mode == Mode::Partial => inner.partial_elements(a, b),
            Members::Array => inner.elements(a, b),
            Members::Map => inner.map_entries(a, b),
            Members::Set => inner.set_members(a, b),
        }
    }

    fn elements(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let loose = self.mode == Mode::Loose;
        let mut i = 0;
        while i < length(a) {
            let scope = RuntimeHandleScope::new();
            let left = element(a, i);
            // Only a boxed value, a NaN by its bits, needs a root.
            let (left, right) = if left.is_nan() {
                let left_handle = scope.root_nanbox_f64(left);
                let right = element(b, i);
                (left_handle.get_nanbox_f64(), right)
            } else {
                (left, element(b, i))
            };
            if left == right && left != 0.0 {
                i += 1;
                continue;
            }
            let equal = if is_undefined(right) {
                if !has_own(b, f64::from(i)) {
                    return self.sparse_elements(a, b, i);
                }
                (is_undefined(left) && has_own(a, f64::from(i))) || (loose && is_null(left))
            } else {
                // In `Loose` Node takes anything for equal to a null element.
                (loose && is_null(right)) || (!is_undefined(left) && self.equal_values(left, right))
            };
            if !equal {
                return false;
            }
            i += 1;
        }
        true
    }

    /// Node's `sparseArrayEquiv`: the elements from the `start`th key on, by
    /// their keys.
    fn sparse_elements(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>, start: u32) -> bool {
        let scope = RuntimeHandleScope::new();
        let a_keys = List::object_keys(&scope, a);
        let b_keys = List::object_keys(&scope, b);
        a_keys.len == b_keys.len
            && (start..b_keys.len).all(|i| {
                has_own(a, b_keys.at(i))
                    && read_both(
                        a,
                        b,
                        |array| {
                            crate::value::js_dyn_index_get(array.get_nanbox_f64(), b_keys.at(i))
                        },
                        |left, right| self.equal_values(left, right),
                    )
            })
    }

    /// Node's `partialArrayEquiv`: the elements of `b` in order anywhere in
    /// `a`.
    fn partial_elements(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let is_hole = |array: &RuntimeHandle<'_>, i: u32| {
            is_undefined(element(array, i)) && !has_own(array, f64::from(i))
        };
        let mut at = 0;
        for i in 0..length(b) {
            if is_hole(b, i) {
                return self.partial_sparse_elements(a, b, at, i);
            }
            loop {
                if is_hole(a, at) {
                    return self.partial_sparse_elements(a, b, at, i);
                }
                let scope = RuntimeHandleScope::new();
                let left = scope.root_nanbox_f64(element(a, at));
                let right = element(b, i);
                let found = self.equal_values(left.get_nanbox_f64(), right);
                at += 1;
                if found {
                    break;
                }
                if at + length(b) > length(a) + i {
                    return false;
                }
            }
        }
        true
    }

    fn partial_sparse_elements(
        self,
        a: &RuntimeHandle<'_>,
        b: &RuntimeHandle<'_>,
        a_start: u32,
        b_start: u32,
    ) -> bool {
        let scope = RuntimeHandleScope::new();
        let a_keys = List::object_keys(&scope, a);
        let b_keys = List::object_keys(&scope, b);
        let mut at = a_start;
        (b_start..b_keys.len).all(|i| {
            // Enough of `a` is left for the rest of `b`.
            while at + (b_keys.len - i) <= a_keys.len {
                let left = crate::value::js_dyn_index_get(a.get_nanbox_f64(), a_keys.at(at));
                at += 1;
                let scope = RuntimeHandleScope::new();
                let left = scope.root_nanbox_f64(left);
                let right = crate::value::js_dyn_index_get(b.get_nanbox_f64(), b_keys.at(i));
                if self.equal_values(left.get_nanbox_f64(), right) {
                    return true;
                }
            }
            false
        })
    }
}

/// `compare(read(a), read(b))`, the first value rooted across the second read.
fn read_both<'s>(
    a: &RuntimeHandle<'s>,
    b: &RuntimeHandle<'s>,
    read: impl Fn(&RuntimeHandle<'s>) -> f64,
    compare: impl FnOnce(f64, f64) -> bool,
) -> bool {
    let scope = RuntimeHandleScope::new();
    let left = scope.root_nanbox_f64(read(a));
    let right = read(b);
    compare(left.get_nanbox_f64(), right)
}

fn length(array: &RuntimeHandle<'_>) -> u32 {
    if is_array_cell(array.get_nanbox_f64()) {
        crate::array::js_array_length(crate::builtins::rooted_array(array))
    } else {
        get(array, "length") as u32
    }
}

fn element(array: &RuntimeHandle<'_>, i: u32) -> f64 {
    if is_array_cell(array.get_nanbox_f64()) {
        crate::array::js_array_get_f64(crate::builtins::rooted_array(array), i)
    } else {
        crate::value::js_dyn_index_get(array.get_nanbox_f64(), f64::from(i))
    }
}

fn same_secret(left: f64, right: f64) -> bool {
    let secret = |value| {
        crate::string::asymmetric_key_meta(value)
            .is_none()
            .then(|| address(value) as *const crate::buffer::BufferHeader)
    };
    match (secret(left), secret(right)) {
        (Some(left), Some(right)) => {
            crate::buffer::is_secret_key(left as usize)
                == crate::buffer::is_secret_key(right as usize)
                && crate::buffer::js_buffer_equals(left, right) != 0
        }
        _ => false,
    }
}

/// A JS array of keys.
struct List<'s> {
    keys: RuntimeHandle<'s>,
    len: u32,
}

impl<'s> List<'s> {
    fn new(scope: &'s RuntimeHandleScope, keys: *const crate::array::ArrayHeader) -> Self {
        let keys = scope.root_raw_const_ptr(keys);
        let len = keys.with_const_ptr(|keys| crate::array::js_array_length(keys));
        Self { keys, len }
    }

    fn object_keys(scope: &'s RuntimeHandleScope, object: &RuntimeHandle<'_>) -> Self {
        let keys = crate::object::js_object_keys_value(object.get_nanbox_f64());
        Self::new(scope, keys)
    }

    fn at(&self, i: u32) -> f64 {
        self.keys
            .with_const_ptr(|keys| crate::array::js_array_get_f64(keys, i))
    }

    fn filter(self, scope: &'s RuntimeHandleScope, keep: impl Fn(f64) -> bool) -> Self {
        let kept: Vec<_> = (0..self.len)
            .filter(|&i| keep(self.at(i)))
            .map(|i| scope.root_nanbox_f64(self.at(i)))
            .collect();
        if kept.len() as u32 == self.len {
            return self;
        }
        let list = scope.root_raw_mut_ptr(crate::array::js_array_alloc(kept.len() as u32));
        for key in &kept {
            let key = key.get_nanbox_f64();
            list.set_raw_mut_ptr(
                list.with_mut_ptr(|array| crate::array::js_array_push_f64(array, key)),
            );
        }
        Self {
            keys: list,
            len: kept.len() as u32,
        }
    }
}

/// The own enumerable keys that count as properties: not the indices of a
/// list, and symbols unless the walk is `Loose`.
struct Keys<'s> {
    names: List<'s>,
    symbols: Option<List<'s>>,
}

impl<'s> Keys<'s> {
    fn of(scope: &'s RuntimeHandleScope, object: &RuntimeHandle<'_>, mode: Mode) -> Self {
        let value = object.get_nanbox_f64();
        let is_view = crate::object::view_brand::view_brand(value).is_some();
        // The added properties of an array or a view are in its bag.
        // SAFETY: the cells the two tests prove.
        let without_bag = unsafe {
            if is_array_cell(value) {
                crate::array::array_property_bag(crate::builtins::rooted_array(object)).is_null()
            } else {
                is_view
                    && heap_type(value).is_some_and(|ty| crate::gc_type_is_not_object!(ty))
                    && crate::buffer::store::bag(address(value)).is_null()
            }
        };
        if without_bag {
            return Self {
                names: List::new(scope, std::ptr::null()),
                symbols: None,
            };
        }
        let mut names = List::object_keys(scope, object);
        if is_view || is_true(crate::array::js_array_is_array(object.get_nanbox_f64())) {
            names = names.filter(scope, |key| {
                crate::builtins::jsvalue_string_content(key)
                    .is_none_or(|key| crate::object::canonical_array_index(&key).is_none())
            });
        }
        let symbols = (mode != Mode::Loose).then(|| {
            // SAFETY: a live object.
            let symbols = unsafe {
                crate::symbol::js_object_get_own_property_symbols(object.get_nanbox_f64())
            };
            List::new(scope, symbols as *const _).filter(scope, |key| has_enumerable(object, key))
        });
        Self { names, symbols }
    }

    fn len(&self) -> u32 {
        self.names.len + self.symbols.as_ref().map_or(0, |symbols| symbols.len)
    }

    fn at(&self, i: u32) -> f64 {
        match &self.symbols {
            Some(symbols) if i >= self.names.len => symbols.at(i - self.names.len),
            _ => self.names.at(i),
        }
    }
}
