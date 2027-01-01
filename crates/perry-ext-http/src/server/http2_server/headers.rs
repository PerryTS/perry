//! Header blocks between JS objects and the wire, by the rules of Node's
//! `lib/internal/http2/util.js`.

use perry_ffi::{ArrayHeader, ErrorKind, JsValue, js_array_get, js_array_length};
use perry_ffi::{TransientRootScope, TransientRootedNanbox, throw_with_code};
use turnloop_http::http1::Header;

use super::server_stream::{is_array, throw_invalid_type, truthy};
use super::*;

unsafe extern "C-unwind" {
    fn js_object_assign_one(target: f64, source: f64) -> f64;
}
unsafe extern "C" {
    fn js_dyn_index_get(object: f64, key: f64) -> f64;
    fn js_object_is_plain_data(value: f64) -> i32;
    fn js_object_keys_value(value: f64) -> *mut ArrayHeader;
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    fn js_number_coerce(value: f64) -> f64;
    fn js_object_alloc_null_proto_entries(
        keys: *const *const u8,
        key_lengths: *const usize,
        values: *const f64,
        count: u32,
    ) -> *mut ObjectHeader;
}

/// The names in lowercase and the values of a block, in the program's order.
pub(crate) type Fields = Vec<(String, Vec<String>)>;

/// A header of a [`headers_object`].
pub(super) enum Value {
    Number(f64),
    Text(String),
    List(Vec<String>),
}

/// Node's `toHeaderObject`: what a program gets for a block it received.
pub(crate) fn headers_object(block: &[(String, String)]) -> f64 {
    let mut out: Vec<(&str, Value)> = Vec::with_capacity(block.len());
    for (name, value) in block {
        let known = out.iter_mut().find(|(key, _)| key == name);
        match known.map(|(_, known)| known) {
            None => {
                let value = match name.as_str() {
                    ":status" => Value::Number(value.parse().unwrap_or(0.0)),
                    "set-cookie" => Value::List(vec![value.clone()]),
                    _ => Value::Text(value.clone()),
                };
                out.push((name, value));
            }
            Some(Value::List(list)) => list.push(value.clone()),
            Some(Value::Text(text)) if !is_single_value(name) => {
                text.push_str(if name == "cookie" { "; " } else { ", " });
                text.push_str(value);
            }
            Some(_) => {}
        }
    }
    object_of(&out)
}

fn object_of<K: AsRef<str>>(entries: &[(K, Value)]) -> f64 {
    let scope = TransientRootScope::enter();
    let values: Vec<_> = entries
        .iter()
        .map(|(_, value)| {
            scope.root_nanbox(match value {
                Value::Number(number) => *number,
                Value::Text(text) => string_value(text),
                Value::List(list) => string_array(list),
            })
        })
        .collect();
    let keys: Vec<*const u8> = entries
        .iter()
        .map(|(key, _)| key.as_ref().as_ptr())
        .collect();
    let lengths: Vec<usize> = entries.iter().map(|(key, _)| key.as_ref().len()).collect();
    let values: Vec<f64> = values.iter().map(|value| value.get()).collect();
    // SAFETY: The keys are distinct UTF-8, and nothing collects between the
    // values' last read from their roots and the birth.
    let object = unsafe {
        js_object_alloc_null_proto_entries(
            keys.as_ptr(),
            lengths.as_ptr(),
            values.as_ptr(),
            keys.len() as u32,
        )
    };
    f64::from_bits(JsValue::from_object_ptr(object).bits())
}

/// `[name, value, ...]`: the `rawHeaders` of a block.
pub(crate) fn raw_headers(block: &[(String, String)]) -> f64 {
    let flat: Vec<String> = block
        .iter()
        .flat_map(|(name, value)| [name.clone(), value.clone()])
        .collect();
    string_array(&flat)
}

fn string_array(items: &[String]) -> f64 {
    let scope = TransientRootScope::enter();
    let items: Vec<_> = items
        .iter()
        .map(|item| scope.root_nanbox(string_value(item)))
        .collect();
    array(&items)
}

/// An array of rooted values.
pub(crate) fn array(items: &[TransientRootedNanbox]) -> f64 {
    let scope = TransientRootScope::enter();
    let array = scope.root_addr(unsafe { perry_ffi::js_array_alloc(items.len() as u32) } as i64);
    for item in items {
        let item = JsValue::from_bits(item.get().to_bits());
        // Born with the room it needs, the array stays where it is.
        unsafe { perry_ffi::js_array_push(array.get() as *mut ArrayHeader, item) };
    }
    f64::from_bits(JsValue::from_object_ptr(array.get() as *mut u8).bits())
}

/// Node's `kSingleValueFields`.
fn is_single_value(name: &str) -> bool {
    name.starts_with(':')
        || matches!(
            name,
            "access-control-allow-credentials"
                | "access-control-max-age"
                | "access-control-request-method"
                | "age"
                | "authorization"
                | "content-encoding"
                | "content-language"
                | "content-length"
                | "content-location"
                | "content-md5"
                | "content-range"
                | "content-type"
                | "date"
                | "dnt"
                | "etag"
                | "expires"
                | "from"
                | "host"
                | "if-match"
                | "if-modified-since"
                | "if-none-match"
                | "if-range"
                | "if-unmodified-since"
                | "last-modified"
                | "location"
                | "max-forwards"
                | "proxy-authorization"
                | "range"
                | "referer"
                | "retry-after"
                | "tk"
                | "upgrade-insecure-requests"
                | "user-agent"
                | "x-content-type-options"
        )
}

/// What `sentHeaders` answers with, which few programs ask for: an object is
/// made at once only for a value that has an identity, such as an array.
pub(super) enum Sent {
    Object(TransientRootedNanbox),
    Entries(SentEntries),
}

pub(crate) struct SentEntries(Vec<(String, Value)>);

impl SentEntries {
    pub(super) fn object(&self) -> f64 {
        object_of(&self.0)
    }
}

impl Sent {
    pub(super) fn into_object(self) -> f64 {
        match self {
            Self::Object(object) => object.get(),
            Self::Entries(entries) => entries.object(),
        }
    }

    pub(super) fn set(&mut self, name: &'static str, value: Value) {
        match self {
            Self::Entries(SentEntries(entries)) => {
                match entries.iter_mut().find(|(key, _)| key == name) {
                    Some((_, known)) => *known = value,
                    None => entries.push((name.to_string(), value)),
                }
            }
            Self::Object(object) => {
                let value = match value {
                    Value::Number(number) => number,
                    Value::Text(text) => string_value(&text),
                    Value::List(list) => string_array(&list),
                };
                // SAFETY: a live object, and the value was just made.
                unsafe { perry_ffi::runtime_set(object.get(), name.as_bytes(), value) };
            }
        }
    }
}

/// `Object.assign({ __proto__: null }, source)`, and the fields of `source`,
/// an object or a flat array.
pub(super) fn read(scope: &TransientRootScope, source: f64) -> (Sent, Fields) {
    let source = scope.root_nanbox(source);
    if is_array(source.get()) {
        let fields = read_flat(source.get());
        let entries = fields.iter().map(|(name, values)| {
            let value = match &values[..] {
                [one] => Value::Text(one.clone()),
                all => Value::List(all.to_vec()),
            };
            (name.clone(), value)
        });
        return (Sent::Entries(SentEntries(entries.collect())), fields);
    }
    let (mut entries, mut fields) = (Vec::new(), Fields::new());
    if source.get().to_bits() == TAG_UNDEFINED {
        return (Sent::Entries(SentEntries(entries)), fields);
    }
    // A getter or a trap must answer once, so only a source without one is read
    // before it is known whether a copy is due.
    let quick = unsafe { js_object_is_plain_data(source.get()) } != 0;
    if quick
        && each_property(source.get(), |key, value| {
            let plain = JsValue::from_bits(value.to_bits());
            let entry = if crate::is_string_value(value) {
                Value::Text(text(value))
            } else if plain.is_number()
                || plain.is_undefined()
                || plain.is_null()
                || plain.is_bool()
            {
                Value::Number(value)
            } else {
                // It lives in the heap, where the entries keep nothing alive.
                return false;
            };
            entries.push((key.clone(), entry));
            push_field(&mut fields, key, value);
            true
        })
    {
        return (Sent::Entries(SentEntries(entries)), fields);
    }
    let copy = scope.root_nanbox(object_of::<&str>(&[]));
    unsafe { js_object_assign_one(copy.get(), source.get()) };
    fields.clear();
    each_property(copy.get(), |key, value| {
        push_field(&mut fields, key, value);
        true
    });
    (Sent::Object(copy), fields)
}

/// Visit the own properties of `object` until `visit` answers `false`, and
/// return whether it never did.
fn each_property(object: f64, mut visit: impl FnMut(String, f64) -> bool) -> bool {
    let scope = TransientRootScope::enter();
    let object = scope.root_nanbox(object);
    let keys = scope.root_addr(unsafe { js_object_keys_value(object.get()) } as i64);
    let length = unsafe { js_array_length(keys.get() as *const ArrayHeader) };
    (0..length).all(|index| {
        let key = unsafe { js_array_get(keys.get() as *const ArrayHeader, index) };
        let name = key.to_owned_string().unwrap_or_default();
        let value = unsafe { js_dyn_index_get(object.get(), f64::from_bits(key.bits())) };
        visit(name, value)
    })
}

fn read_flat(source: f64) -> Fields {
    let scope = TransientRootScope::enter();
    let source = scope.root_nanbox(source);
    let item = |index| {
        let array = JsValue::from_bits(source.get().to_bits()).as_pointer::<ArrayHeader>();
        match index < unsafe { js_array_length(array) } {
            true => f64::from_bits(unsafe { js_array_get(array, index) }.bits()),
            false => f64::from_bits(TAG_UNDEFINED),
        }
    };
    let length = unsafe {
        js_array_length(JsValue::from_bits(source.get().to_bits()).as_pointer::<ArrayHeader>())
    };
    let mut fields = Fields::new();
    for index in (0..length).step_by(2) {
        let name = text(item(index));
        let known = fields.len();
        push_field(&mut fields, name, item(index + 1));
        // A repeated name is one field of several values.
        if let Some((name, values)) = fields.get(known).cloned()
            && let Some(first) = fields[..known].iter().position(|(key, _)| *key == name)
        {
            fields[first].1.extend(values);
            fields.pop();
        }
    }
    fields
}

fn push_field(fields: &mut Fields, name: String, value: f64) {
    if name.is_empty() || value.to_bits() == TAG_UNDEFINED {
        return;
    }
    let values = if is_array(value) {
        let scope = TransientRootScope::enter();
        let value = scope.root_nanbox(value);
        let array = || JsValue::from_bits(value.get().to_bits()).as_pointer::<ArrayHeader>();
        let length = unsafe { js_array_length(array()) };
        let item = |index| f64::from_bits(unsafe { js_array_get(array(), index) }.bits());
        (0..length).map(|index| text(item(index))).collect()
    } else {
        vec![text(value)]
    };
    if !values.is_empty() {
        fields.push((name.to_ascii_lowercase(), values));
    }
}

/// `String(value)`.
fn text(value: f64) -> String {
    let text = unsafe { js_jsvalue_to_string(value) };
    crate::server::types::read_string_header(text).unwrap_or_default()
}

/// The checks of Node's `buildNgHeaderString`, which throw.
pub(super) fn validate(fields: &Fields, pseudo_headers: &[&str]) {
    for (at, (name, values)) in fields.iter().enumerate() {
        // An object may have one name in several spellings.
        let repeats = || values.len() > 1 || fields[..at].iter().any(|(key, _)| key == name);
        let (message, code) = if name.starts_with(':') && !pseudo_headers.contains(&name.as_str()) {
            (
                format!("\"{name}\" is an invalid pseudoheader or is used incorrectly"),
                "ERR_HTTP2_INVALID_PSEUDOHEADER",
            )
        } else if is_single_value(name) && repeats() {
            (
                format!("Header field \"{name}\" must only have a single value"),
                "ERR_HTTP2_HEADER_SINGLE_VALUE",
            )
        } else if !name.starts_with(':') && !crate::validation::is_valid_token(name) {
            (
                format!("Header name must be a valid HTTP token [\"{name}\"]"),
                "ERR_INVALID_HTTP_TOKEN",
            )
        } else if CONNECTION_HEADERS.contains(&name.as_str())
            || (name == "te" && *values != ["trailers"])
        {
            (
                format!("HTTP/1 Connection specific headers are forbidden: \"{name}\""),
                "ERR_HTTP2_INVALID_CONNECTION_HEADERS",
            )
        } else {
            continue;
        };
        throw_with_code(&message, code, ErrorKind::TypeError);
    }
}

const CONNECTION_HEADERS: [&str; 6] = [
    "connection",
    "upgrade",
    "http2-settings",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
];

/// What `session.request(headers, options)` sends.
pub(super) struct RequestHead {
    /// `stream.sentHeaders`.
    pub(super) sent: Sent,
    pub(super) block: Vec<Header>,
    pub(super) method: String,
}

/// Node's `prepareRequestHeadersObject` and `prepareRequestHeadersArray`, which
/// add the pseudo-headers the program left out.
pub(super) fn request_head(
    scope: &TransientRootScope,
    source: f64,
    authority: &str,
    secure: bool,
) -> RequestHead {
    let undefined = source.to_bits() == TAG_UNDEFINED;
    if !undefined
        && (!JsValue::from_bits(source.to_bits()).is_pointer() || closure_arg(Some(source)) != 0)
    {
        throw_invalid_type("headers", "an instance of Object or Array", source);
    }
    let (mut sent, mut fields) = read(scope, source);
    let find = |fields: &Fields, name: &str| {
        let field = fields.iter().find(|(key, _)| key == name);
        field.map(|(_, values)| values.join(", "))
    };
    let mut add = |fields: &mut Fields, name: &'static str, value: &str| {
        sent.set(name, Value::Text(value.to_string()));
        fields.push((name.to_string(), vec![value.to_string()]));
    };
    if find(&fields, ":method").is_none() {
        add(&mut fields, ":method", "GET");
    }
    let method = find(&fields, ":method").unwrap_or_default();
    if method != "CONNECT" || find(&fields, ":protocol").is_some() {
        if find(&fields, ":authority").is_none() && find(&fields, "host").is_none() {
            add(&mut fields, ":authority", authority);
        }
        if find(&fields, ":scheme").is_none() {
            add(
                &mut fields,
                ":scheme",
                if secure { "https" } else { "http" },
            );
        }
        if find(&fields, ":path").is_none() {
            add(&mut fields, ":path", "/");
        }
    } else {
        for (name, present, message, code) in [
            (
                ":authority",
                true,
                ":authority header is required for CONNECT requests",
                "ERR_HTTP2_CONNECT_AUTHORITY",
            ),
            (
                ":scheme",
                false,
                "The :scheme header is forbidden for CONNECT requests",
                "ERR_HTTP2_CONNECT_SCHEME",
            ),
            (
                ":path",
                false,
                "The :path header is forbidden for CONNECT requests",
                "ERR_HTTP2_CONNECT_PATH",
            ),
        ] {
            if find(&fields, name).is_some() != present {
                throw_with_code(message, code, ErrorKind::Error);
            }
        }
    }
    let pseudo_headers = [
        ":status",
        ":method",
        ":authority",
        ":scheme",
        ":path",
        ":protocol",
    ];
    validate(&fields, &pseudo_headers);
    RequestHead {
        sent,
        block: block(&fields),
        method,
    }
}

/// `fields` as they go on the wire, the pseudo-headers first.
pub(super) fn block(fields: &Fields) -> Vec<Header> {
    let mut block = Vec::with_capacity(fields.len());
    for pseudo in [true, false] {
        for (name, values) in fields
            .iter()
            .filter(|(name, _)| name.starts_with(':') == pseudo)
        {
            block.extend(values.iter().filter_map(|value| {
                let value = crate::latin1::encode_h2_field(name, value)?;
                Some(Header::new(name, value))
            }));
        }
    }
    block
}

/// `value | 0` of a field, where an array is its items with commas between.
pub(super) fn int32(values: &[String]) -> i32 {
    let text = values.join(",");
    if let Ok(status) = text.parse::<u16>() {
        return i32::from(status);
    }
    let number = match text.as_str() {
        "true" => 1.0,
        text => unsafe { js_number_coerce(string_value(text)) },
    };
    (number % 4_294_967_296.0) as i64 as i32
}

/// `options.endStream` of `session.request(headers, options)`: unset, it is
/// true for the methods without a payload (`isPayloadMeaningless`).
pub(super) fn ends_stream(method: &str, options: f64) -> bool {
    let explicit =
        perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "endStream");
    if explicit.is_undefined() {
        return matches!(
            method,
            "GET" | "HEAD" | "DELETE" | "OPTIONS" | "CONNECT" | "TRACE"
        );
    }
    if !explicit.is_bool() {
        let value = f64::from_bits(explicit.bits());
        throw_invalid_type("options.endStream", "of type boolean", value);
    }
    truthy(f64::from_bits(explicit.bits()))
}

/// What `stream.respond(headers)` sends, once it is [`ResponseHead::validated`].
pub(super) struct ResponseHead {
    pub(super) sent: Sent,
    pub(super) status: u16,
    /// Without the status.
    pub(super) fields: Fields,
}

impl ResponseHead {
    /// The fields may go on the wire, or it throws.
    pub(super) fn validated(self) -> Self {
        validate(&self.fields, &[]);
        self
    }
}

/// The option `sendDate`: a response has a date unless the program says no.
pub(super) fn sends_date(options: f64) -> bool {
    let value = perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "sendDate");
    let value = f64::from_bits(value.bits());
    super::controls::is_nullish(value) || truthy(value)
}

/// Node's `prepareResponseHeadersObject`: the status and the date it adds.
pub(super) fn prepare_head(
    scope: &TransientRootScope,
    source: f64,
    send_date: bool,
) -> ResponseHead {
    let (mut sent, mut fields) = read(scope, source);
    let status = match fields.iter().position(|(name, _)| name == ":status") {
        Some(at) => int32(&fields.remove(at).1),
        None => 0,
    };
    let status = if status == 0 { 200 } else { status };
    sent.set(":status", Value::Number(f64::from(status)));
    if send_date && !fields.iter().any(|(name, _)| name == "date") {
        let date = httpdate::fmt_http_date(std::time::SystemTime::now());
        sent.set("date", Value::Text(date.clone()));
        fields.push(("date".to_string(), vec![date]));
    }
    if !(200..=599).contains(&status) {
        throw_with_code(
            &format!("Invalid status code: {status}"),
            "ERR_HTTP2_STATUS_INVALID",
            ErrorKind::RangeError,
        );
    }
    ResponseHead {
        sent,
        status: status as u16,
        fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(block: &[(&str, &str)]) -> Vec<(String, String)> {
        let pair = |(name, value): &(&str, &str)| (name.to_string(), value.to_string());
        block.iter().map(pair).collect()
    }

    fn json(value: f64) -> String {
        perry_ffi::json_stringify(JsValue::from_bits(value.to_bits())).unwrap_or_default()
    }

    #[test]
    fn a_received_block_keeps_its_order_and_its_repeated_fields() {
        crate::test_runtime::initialize();
        let block = pairs(&[
            (":status", "201"),
            ("set-cookie", "a=1"),
            ("x-a", "1"),
            ("cookie", "c=1"),
            ("content-type", "text/plain"),
            ("set-cookie", "b=2"),
            ("x-a", "2"),
            ("cookie", "d=2"),
            ("content-type", "text/html"),
        ]);
        assert_eq!(
            json(headers_object(&block)),
            r#"{":status":201,"set-cookie":["a=1","b=2"],"x-a":"1, 2","cookie":"c=1; d=2","content-type":"text/plain"}"#
        );
    }

    #[test]
    fn a_request_gets_the_pseudo_headers_it_left_out_first_on_the_wire() {
        crate::test_runtime::initialize();
        let scope = TransientRootScope::enter();
        let source = object_of(&[
            ("X-Many", Value::List(vec!["1".into(), "2".into()])),
            (":path", Value::Text("/a".into())),
            ("x-n", Value::Number(5.0)),
        ]);
        let head = request_head(&scope, source, "host:1", true);
        let block: Vec<String> = head
            .block
            .iter()
            .map(|h| format!("{}={}", h.name, String::from_utf8_lossy(&h.value)))
            .collect();
        assert_eq!(
            block,
            [
                ":path=/a",
                ":method=GET",
                ":authority=host:1",
                ":scheme=https",
                "x-many=1",
                "x-many=2",
                "x-n=5"
            ]
        );
        assert_eq!(
            json(match head.sent {
                Sent::Object(object) => object.get(),
                Sent::Entries(entries) => entries.object(),
            }),
            r#"{"X-Many":["1","2"],":path":"/a","x-n":5,":method":"GET",":authority":"host:1",":scheme":"https"}"#
        );
    }

    #[test]
    fn plain_values_make_an_object_only_when_asked() {
        crate::test_runtime::initialize();
        let scope = TransientRootScope::enter();
        let source = object_of(&[
            (":status", Value::Number(201.0)),
            ("X-A", Value::Text("1".into())),
            ("date", Value::Text("now".into())),
        ]);
        let Sent::Entries(sent) = prepare_head(&scope, source, true).sent else {
            panic!("no value here has an identity");
        };
        assert_eq!(
            json(sent.object()),
            r#"{":status":201,"X-A":"1","date":"now"}"#
        );

        let big = perry_ffi::bigint_value(perry_ffi::alloc_bigint_from_str("7"));
        let source = object_of(&[("x-n", Value::Number(f64::from_bits(big.bits())))]);
        let (sent, fields) = read(&scope, source);
        assert!(matches!(sent, Sent::Object(_)));
        assert_eq!(fields, [("x-n".to_string(), vec!["7".to_string()])]);
    }

    #[test]
    fn only_methods_without_a_payload_end_the_stream_by_default() {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        for method in ["GET", "HEAD", "DELETE", "OPTIONS", "CONNECT", "TRACE"] {
            assert!(ends_stream(method, undefined), "{method}");
        }
        for method in ["POST", "PUT", "PATCH"] {
            assert!(!ends_stream(method, undefined), "{method}");
        }
    }
}
