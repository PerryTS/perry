//! A server response whose object is its only state, as node's is: born with
//! no native payload, its head rendered once into `_header`, its body sent
//! behind that same text. Whatever these entries do not cover attaches the
//! native state first ([`materialize`]) and takes the general path.
use super::response::ResponseState;
use super::response_payload::{self as heap, Key};
use super::turnloop_serve;
use super::types::{PTR_MASK, TAG_UNDEFINED};
use perry_ext_net::native_transport::{self, RootedSocket};
use perry_ffi::{JsValue, TransientRootScope};
use std::borrow::Cow;

unsafe extern "C" {
    fn js_node_http_response_lean_state(response: f64) -> f64;
    fn js_node_http_response_head_fields(response: f64, out: *mut u64) -> bool;
    fn js_node_http_response_inherits_unchanged(response: f64) -> bool;
    fn js_node_http_response_set_content_length(response: f64, n: f64);
    fn js_node_http_plain_fields(value: f64, out: *mut u64, cap: u32) -> i32;
    fn js_node_http_response_set_status(response: f64, code: f64, message: f64);
    fn js_node_http_response_store_header(response: f64, head: f64);
    fn js_node_http_response_mark_ended(response: f64);
}

const MAX_FIELDS: usize = 32;
/// The most headers `setHeader` keeps on a response without a native state.
const MAX_HEADERS: u32 = 16;

/// `js_node_http_response_head_fields`' words.
#[repr(usize)]
enum Field {
    Header,
    StatusCode,
    StatusMessage,
    SendDate,
    StrictContentLength,
    Finished,
    MaxRequests,
    Req,
    ShouldKeepAlive,
}
const FIELDS: usize = Field::ShouldKeepAlive as usize + 1;

fn value(handle: i64) -> f64 {
    super::request::handle_to_pointer_f64(handle)
}
fn state(handle: i64) -> Option<f64> {
    if (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let state = unsafe { js_node_http_response_lean_state(value(handle)) };
    (state.to_bits() != TAG_UNDEFINED).then_some(state)
}
pub(crate) fn is_lean(handle: i64) -> bool {
    state(handle).is_some()
}
/// The fields, and whether the response is still on its exact layout.
fn fields(handle: i64) -> ([JsValue; FIELDS], bool) {
    let mut out = [TAG_UNDEFINED; FIELDS];
    let on_layout = unsafe { js_node_http_response_head_fields(value(handle), out.as_mut_ptr()) };
    (out.map(JsValue::from_bits), on_layout)
}
fn state_slot(state: f64, key: Key) -> JsValue {
    unsafe {
        perry_ffi::js_array_get(
            (state.to_bits() & PTR_MASK) as *const perry_ffi::ArrayHeader,
            key as u32,
        )
    }
}

pub(crate) fn birth(socket: f64, seq: u64, req: f64) -> i64 {
    let Some(incarnation) = native_transport::incarnation(socket) else {
        return 0;
    };
    let mut state = [TAG_UNDEFINED; heap::KEYS];
    state[Key::Seq as usize] = JsValue::from_number(seq as f64).bits();
    state[Key::Incarnation as usize] = JsValue::from_number(incarnation).bits();
    unsafe { heap::alloc_lean(&state, socket, req) }
}

/// Whether the response's connection is gone; `None` when it has a native state.
pub(crate) fn receiver_gone(handle: i64) -> Option<bool> {
    state(handle).map(connection_gone)
}
fn connection_gone(state: f64) -> bool {
    let socket = f64::from_bits(state_slot(state, Key::Socket).bits());
    native_transport::incarnation(socket) != Some(state_slot(state, Key::Incarnation).to_number())
}

/// Whether the response ended; `None` when it has a native state.
pub(crate) fn ended(handle: i64) -> Option<bool> {
    state(handle)?;
    let (fields, _) = fields(handle);
    Some(is_true(fields[Field::Finished as usize]))
}

fn is_true(v: JsValue) -> bool {
    v.bits() == super::types::TAG_TRUE
}

/// The text of a string value, with `short` as the storage of an inline one.
/// `None` for one that the wire takes in other bytes: half a surrogate pair.
/// Nothing may allocate while it is borrowed.
fn text(v: JsValue, short: &mut [u8; perry_ffi::SHORT_STRING_MAX_LEN]) -> Option<&[u8]> {
    if v.is_short_string() {
        let len = v.short_string_to_buf(short)?;
        return matches!(perry_ffi::to_utf8(&short[..len]), Cow::Borrowed(_))
            .then(|| &short[..len]);
    }
    if !v.is_string() {
        return None;
    }
    let raw = unsafe { perry_ffi::JsString::from_raw(v.as_string_ptr()) };
    match perry_ffi::read_utf8(raw)? {
        Cow::Borrowed(text) => Some(text),
        Cow::Owned(_) => None,
    }
}

/// `writeHead(status, headers)` of a head whose length the program declares,
/// on a connection that stays open: the response's address after the head's
/// allocations. `None`, having changed nothing, otherwise.
pub(crate) fn write_head(handle: i64, status: f64, arg2: i64, arg3: i64) -> Option<i64> {
    let state = state(handle)?;
    let (fields, true) = fields(handle) else {
        return None;
    };
    // The two sets of headers are merged by the general path.
    if !state_slot(state, Key::HeaderNames).is_undefined() {
        return None;
    }
    let (headers, extra) = (
        JsValue::from_bits(arg2 as u64),
        JsValue::from_bits(arg3 as u64),
    );
    let max = fields[Field::MaxRequests as usize];
    if !fields[Field::Header as usize].is_null()
        || is_true(fields[Field::StrictContentLength as usize])
        || !is_true(fields[Field::SendDate as usize])
        || !is_true(fields[Field::ShouldKeepAlive as usize])
        || !(max.is_undefined() || (max.is_number() && max.to_number() == 0.0))
        || !(200.0..1000.0).contains(&status)
        || status.fract() != 0.0
        || status == 204.0
        || status == 304.0
        || !headers.is_pointer()
        || !extra.is_undefined()
    {
        return None;
    }
    let code = status as u16;
    let mut pairs = [0u64; 2 * MAX_FIELDS];
    let count = unsafe {
        js_node_http_plain_fields(
            f64::from_bits(headers.bits()),
            pairs.as_mut_ptr(),
            MAX_FIELDS as u32,
        )
    };
    if count <= 0 {
        return None;
    }
    let mut head = Vec::with_capacity(320);
    let (mut k, mut v) = (
        [0; perry_ffi::SHORT_STRING_MAX_LEN],
        [0; perry_ffi::SHORT_STRING_MAX_LEN],
    );
    let message = match fields[Field::StatusMessage as usize] {
        m if m.is_undefined() => super::response::status_text(code),
        _ => return None,
    };
    head.extend_from_slice(b"HTTP/1.1 ");
    push_number(&mut head, code as u64);
    head.push(b' ');
    head.extend_from_slice(message.as_bytes());
    head.extend_from_slice(b"\r\n");
    let (mut length, mut date) = (None, false);
    for pair in pairs[..2 * count as usize].as_chunks::<2>().0 {
        let name = text(JsValue::from_bits(pair[0]), &mut k)?;
        let value = JsValue::from_bits(pair[1]);
        if value.is_number() && name.eq_ignore_ascii_case(b"content-length") {
            // Only safe integers have the same decimal spelling in both paths.
            let n = value.to_number();
            if !(0.0..=9_007_199_254_740_991.0).contains(&n) || n.fract() != 0.0 {
                return None;
            }
            let n = n as u64;
            if length.replace(n).is_some() {
                return None;
            }
            head.extend_from_slice(name);
            head.extend_from_slice(b": ");
            push_number(&mut head, n);
            head.extend_from_slice(b"\r\n");
            continue;
        }
        let text = text(value, &mut v)?;
        if name.is_empty()
            || name[0].is_ascii_digit()
            || !name.iter().all(|b| is_token(*b))
            || !text.iter().all(|b| (b' '..0x7f).contains(b) || *b == b'\t')
        {
            return None;
        }
        match name.len() {
            14 if name.eq_ignore_ascii_case(b"content-length") => {
                let n = std::str::from_utf8(text)
                    .ok()
                    .and_then(|t| t.parse().ok())?;
                if length.replace(n).is_some() {
                    return None;
                }
            }
            4 if name.eq_ignore_ascii_case(b"date") => date = true,
            10 if name.eq_ignore_ascii_case(b"connection")
                || name.eq_ignore_ascii_case(b"keep-alive") =>
            {
                return None;
            }
            17 if name.eq_ignore_ascii_case(b"transfer-encoding") => return None,
            7 if name.eq_ignore_ascii_case(b"trailer") => return None,
            _ => {}
        }
        head.extend_from_slice(name);
        head.extend_from_slice(b": ");
        head.extend_from_slice(text);
        head.extend_from_slice(b"\r\n");
    }
    let length = length?;
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let seq = state_slot(state, Key::Seq).to_number() as u64;
    let socket_value = f64::from_bits(state_slot(state, Key::Socket).bits());
    let (_socket, timeout) = turnloop_serve::commit_sized_head(socket_value, seq, length)?;
    if !date {
        push_date(&mut head);
    }
    push_connection(&mut head, timeout);
    head.extend_from_slice(b"\r\n");
    store_head(&owner, code, message, &head);
    Some(owner.get())
}

fn push_date(head: &mut Vec<u8>) {
    head.extend_from_slice(b"Date: ");
    super::http_date::with_now(|text| head.extend_from_slice(text.as_bytes()));
    head.extend_from_slice(b"\r\n");
}

fn push_connection(head: &mut Vec<u8>, timeout: f64) {
    head.extend_from_slice(b"Connection: keep-alive\r\n");
    if timeout > 0.0 {
        head.extend_from_slice(b"Keep-Alive: timeout=");
        push_number(head, (timeout / 1000.0) as u64);
        head.extend_from_slice(b"\r\n");
    }
}

/// The fields `writeHead` leaves on the response. `head` is ASCII. Allocates.
fn store_head(owner: &perry_ffi::TransientRootedAddr, code: u16, message: &str, head: &[u8]) {
    let scope = TransientRootScope::enter();
    // SAFETY: every byte written above is ASCII.
    let head = unsafe { std::str::from_utf8_unchecked(head) };
    let string = |s: &str| {
        f64::from_bits(JsValue::from_string_ptr(perry_ffi::alloc_string(s).as_raw()).bits())
    };
    let message = scope.root_nanbox(string(message));
    let head = string(head);
    let head = scope.root_nanbox(head);
    unsafe {
        js_node_http_response_set_status(value(owner.get()), f64::from(code), message.get());
        js_node_http_response_store_header(value(owner.get()), head.get());
    }
}

/// The array a state slot names, and its length.
fn array(v: JsValue) -> Option<(*mut perry_ffi::ArrayHeader, u32)> {
    let array = v
        .is_pointer()
        .then(|| v.as_pointer::<perry_ffi::ArrayHeader>())?;
    Some((array, unsafe { perry_ffi::js_array_length(array) }))
}

fn state_array(state: f64) -> *mut perry_ffi::ArrayHeader {
    (state.to_bits() & PTR_MASK) as *mut perry_ffi::ArrayHeader
}

/// The headers `setHeader` left on the object: the name as last written, and
/// the value. The names are in [`Key::HeaderNames`], and the values where the
/// general path keeps them too, behind the fixed slots.
fn own_headers(state: f64) -> impl Iterator<Item = (JsValue, JsValue)> {
    let (names, count) =
        array(state_slot(state, Key::HeaderNames)).unwrap_or((std::ptr::null_mut(), 0));
    (0..count).map(move |i| unsafe {
        (
            perry_ffi::js_array_get(names, i),
            perry_ffi::js_array_get(state_array(state), heap::HEADER_VALUES_START + i),
        )
    })
}

/// The place of the header `name`, in any case, among the response's own.
fn own_position(state: f64, name: &[u8]) -> Option<u32> {
    let mut short = [0; perry_ffi::SHORT_STRING_MAX_LEN];
    own_headers(state)
        .position(|(own, _)| {
            text(own, &mut short).is_some_and(|own| own.eq_ignore_ascii_case(name))
        })
        .map(|i| i as u32)
}

/// `setHeader(name, value)` with a number or a text of ASCII, before the
/// head: kept on the object as they are. False, having changed nothing, for
/// any other call, and for each that throws.
pub(crate) fn set_header(handle: i64, name: JsValue, new: f64) -> bool {
    let Some(state) = state(handle) else {
        return false;
    };
    let (fields, true) = fields(handle) else {
        return false;
    };
    let new = JsValue::from_bits(new.to_bits());
    let mut short = [0; perry_ffi::SHORT_STRING_MAX_LEN];
    if !fields[Field::Header as usize].is_null()
        || !(new.is_number() || text(new, &mut short).is_some_and(is_plain))
    {
        return false;
    }
    let Some(name_text) = text(name, &mut short) else {
        return false;
    };
    if name_text.is_empty() || !name_text.iter().all(|b| is_token(*b)) {
        return false;
    }
    let names = array(state_slot(state, Key::HeaderNames));
    if let Some(i) = own_position(state, name_text) {
        // Node keeps the last spelling of the name, in the first one's place.
        if let Some((names, _)) = names {
            unsafe {
                perry_ffi::js_array_set(names, i, name);
                perry_ffi::js_array_set(state_array(state), heap::HEADER_VALUES_START + i, new);
            }
        }
        return true;
    }
    if names.is_some_and(|(_, count)| count >= MAX_HEADERS) {
        return false;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let name = scope.root_nanbox(f64::from_bits(name.bits()));
    let new = scope.root_nanbox(f64::from_bits(new.bits()));
    let names = match names {
        Some((names, _)) => names,
        None => unsafe { perry_ffi::js_array_alloc(8) },
    };
    unsafe {
        let names = perry_ffi::js_array_push(names, JsValue::from_bits(name.get().to_bits()));
        let state = heap::existing_state(owner.get());
        perry_ffi::js_array_set(
            state_array(state),
            Key::HeaderNames as u32,
            JsValue::from_object_ptr(names),
        );
        let grown =
            perry_ffi::js_array_push(state_array(state), JsValue::from_bits(new.get().to_bits()));
        heap::store_state(
            owner.get(),
            f64::from_bits(JsValue::from_object_ptr(grown).bits()),
        );
    }
    true
}

/// The value `setHeader` left for `name`, `undefined` for none; `None` when
/// the response has a native state.
pub(crate) fn header(handle: i64, name: &str) -> Option<JsValue> {
    let state = state(handle)?;
    Some(match own_position(state, name.as_bytes()) {
        Some(i) => unsafe {
            perry_ffi::js_array_get(state_array(state), heap::HEADER_VALUES_START + i)
        },
        None => JsValue::UNDEFINED,
    })
}

/// Printable ASCII and tabs: the same bytes in every encoding of a head.
fn is_plain(text: &[u8]) -> bool {
    text.iter().all(|b| (b' '..0x7f).contains(b) || *b == b'\t')
}

/// The lines of the response's own headers behind `head`, for a body of `len`
/// bytes: whether they have a date and the length. `None` for a header that
/// has a say in the framing or the connection.
fn push_own_headers(head: &mut Vec<u8>, state: f64, len: u64) -> Option<(bool, bool)> {
    let (mut date, mut length) = (false, false);
    for (name, value) in own_headers(state) {
        let (mut k, mut v) = (
            [0; perry_ffi::SHORT_STRING_MAX_LEN],
            [0; perry_ffi::SHORT_STRING_MAX_LEN],
        );
        let name = text(name, &mut k)?;
        head.extend_from_slice(name);
        head.extend_from_slice(b": ");
        let start = head.len();
        if value.is_number() {
            let n = value.to_number();
            if !(0.0..=9_007_199_254_740_991.0).contains(&n) || n.fract() != 0.0 {
                return None;
            }
            push_number(head, n as u64);
        } else {
            head.extend_from_slice(text(value, &mut v)?);
        }
        if name.eq_ignore_ascii_case(b"content-length") {
            let mut same = Vec::with_capacity(20);
            push_number(&mut same, len);
            if head[start..] != same {
                return None;
            }
            length = true;
        } else if name.eq_ignore_ascii_case(b"date") {
            date = true;
        } else if [
            &b"connection"[..],
            b"keep-alive",
            b"transfer-encoding",
            b"trailer",
            b"upgrade",
        ]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
        {
            return None;
        }
        head.extend_from_slice(b"\r\n");
    }
    Some((date, length))
}

/// The head of `end(body)` without `writeHead`: the status, the headers of
/// [`set_header`], node's `Date`, `Connection` and `Keep-Alive`, and the
/// length of the body.
/// Node calls `this.writeHead(this.statusCode)` here, so this is only for a
/// response whose `writeHead` is the runtime's. `None`, having changed
/// nothing, when the general path has to answer.
fn implicit_head(
    owner: &perry_ffi::TransientRootedAddr,
    fields: &[JsValue; FIELDS],
    socket: f64,
    seq: u64,
    len: u64,
) -> Option<RootedSocket> {
    let status = fields[Field::StatusCode as usize];
    let max = fields[Field::MaxRequests as usize];
    if !fields[Field::Header as usize].is_null()
        || !fields[Field::StatusMessage as usize].is_undefined()
        || !is_true(fields[Field::SendDate as usize])
        || !is_true(fields[Field::ShouldKeepAlive as usize])
        || !(max.is_undefined() || (max.is_number() && max.to_number() == 0.0))
        || !status.is_number()
    {
        return None;
    }
    // The last check below proves the prototype's `statusCode` unchanged.
    let status = status.to_number();
    if !(200.0..1000.0).contains(&status)
        || status.fract() != 0.0
        || status == 204.0
        || status == 304.0
        || !unsafe { js_node_http_response_inherits_unchanged(value(owner.get())) }
    {
        return None;
    }
    let code = status as u16;
    let message = super::response::status_text(code);
    let mut head = Vec::with_capacity(320);
    head.extend_from_slice(b"HTTP/1.1 ");
    push_number(&mut head, u64::from(code));
    head.push(b' ');
    head.extend_from_slice(message.as_bytes());
    head.extend_from_slice(b"\r\n");
    let (date, length) = push_own_headers(&mut head, state(owner.get())?, len)?;
    let (socket, timeout) = turnloop_serve::commit_sized_head(socket, seq, len)?;
    if !date {
        push_date(&mut head);
    }
    push_connection(&mut head, timeout);
    if !length {
        head.extend_from_slice(b"Content-Length: ");
        push_number(&mut head, len);
        head.extend_from_slice(b"\r\n");
    }
    head.extend_from_slice(b"\r\n");
    store_head(owner, code, message, &head);
    unsafe { js_node_http_response_set_content_length(value(owner.get()), len as f64) };
    Some(socket)
}

fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

fn push_number(out: &mut Vec<u8>, mut n: u64) {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[at..]);
}

/// The body of an answer: text, or bytes that stay where they are.
enum Body {
    None,
    Text(perry_ffi::TransientRootedNanbox),
    Bytes(perry_ffi::bytes::Pinned),
}

/// `end(body, encoding, callback)` of a response whose head [`write_head`]
/// committed and whose body has the declared length, or that has no head yet
/// ([`implicit_head`]). False, having changed
/// nothing, otherwise. It comes before the general path's checks of the
/// chunk, which work on the native state: it takes only what passes them.
pub(crate) fn end(handle: i64, chunk: f64, encoding: f64, callback: i64) -> bool {
    let Some(state) = state(handle) else {
        return false;
    };
    let (fields, true) = fields(handle) else {
        return false;
    };
    let body = JsValue::from_bits(chunk.to_bits());
    if is_true(fields[Field::Finished as usize])
        || !(fields[Field::Header as usize].is_string() || fields[Field::Header as usize].is_null())
        || !state_slot(state, Key::WriteCallbacks).is_undefined()
        || body.is_any_string() && !super::response::is_utf8(encoding)
    {
        return false;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let callback = scope.root_addr(callback);
    let seq = state_slot(state, Key::Seq).to_number() as u64;
    let req = scope.root_nanbox(f64::from_bits(fields[Field::Req as usize].bits()));
    let socket_value = f64::from_bits(state_slot(state, Key::Socket).bits());
    let mut short = [0; perry_ffi::SHORT_STRING_MAX_LEN];
    let (body, len) = if body.is_undefined() {
        (Body::None, 0)
    } else if body.is_any_string() {
        let Some(len) = text(body, &mut short).map(<[u8]>::len) else {
            return false;
        };
        (Body::Text(scope.root_nanbox(chunk)), len)
    } else if is_bytes(chunk) {
        let Some(bytes) = perry_ffi::bytes::pin(body) else {
            return false;
        };
        let len = bytes.len();
        (Body::Bytes(bytes), len)
    } else {
        return false;
    };
    let len = len as u64;
    let socket = if fields[Field::Header as usize].is_string() {
        match turnloop_serve::committed_length(socket_value, seq) {
            // The long way refuses another length when `strictContentLength`
            // is set.
            Some((socket, committed)) if committed == len => socket,
            _ => return false,
        }
    } else {
        // Reads its fields before it allocates.
        match implicit_head(&owner, &fields, socket_value, seq, len) {
            Some(socket) => socket,
            None => return false,
        }
    };
    let (fields, _) = self::fields(owner.get());
    let head = scope.root_nanbox(f64::from_bits(fields[Field::Header as usize].bits()));
    super::request::mark_connection_written((req.get().to_bits() & PTR_MASK) as i64);
    unsafe { js_node_http_response_mark_ended(value(owner.get())) };
    turnloop_serve::send_committed(
        &socket,
        seq,
        len,
        &mut || super::response_end::lean_flush_callback(value(owner.get()), callback.get()),
        &mut |send| {
            // The callback above may have moved the strings: they are read now,
            // and nothing allocates on the heap before the socket has them.
            let (head, chunk) = (
                JsValue::from_bits(head.get().to_bits()),
                match &body {
                    Body::Text(text) => JsValue::from_bits(text.get().to_bits()),
                    Body::None | Body::Bytes(_) => JsValue::UNDEFINED,
                },
            );
            let mut unused = [0; perry_ffi::SHORT_STRING_MAX_LEN];
            let head = text(head, &mut unused).unwrap_or_default();
            let body = match &body {
                Body::Text(_) => text(chunk, &mut short).unwrap_or_default(),
                // SAFETY: pinned until `body` is dropped; no program runs before.
                Body::Bytes(bytes) if !bytes.is_empty() => unsafe {
                    std::slice::from_raw_parts(bytes.as_ptr(), bytes.len())
                },
                Body::None | Body::Bytes(_) => &[],
            };
            let len = head.len() + body.len();
            let mut inline = [0u8; 512];
            if len <= inline.len() {
                let packet = &mut inline[..len];
                packet[..head.len()].copy_from_slice(head);
                packet[head.len()..].copy_from_slice(body);
                send(&[], packet)
            } else {
                send(head, body)
            }
        },
    );
    true
}

/// A `Buffer` or another `Uint8Array`, which is what a body may be besides text.
fn is_bytes(chunk: f64) -> bool {
    unsafe extern "C" {
        fn js_util_types_is_uint8_array(value: f64) -> f64;
    }
    is_true(JsValue::from_bits(
        unsafe { js_util_types_is_uint8_array(chunk) }.to_bits(),
    )) && !crate::client_incoming_emitter::is_key(chunk)
}

/// Give the response the native state the general path works on, read from
/// its object.
#[cold]
pub(crate) fn materialize(handle: i64) {
    let Some(state) = state(handle) else {
        return;
    };
    let (fields, _) = fields(handle);
    let mut native = ResponseState::new();
    let seq = state_slot(state, Key::Seq).to_number() as u64;
    let socket = f64::from_bits(state_slot(state, Key::Socket).bits());
    native.turnloop = (!connection_gone(state))
        .then(|| super::response::response_route(socket, seq))
        .flatten()
        .or(Some((
            super::turnloop_route::ResponseConnection::Closed,
            seq,
        )));
    let code = fields[Field::StatusCode as usize];
    if code.is_number() && code.to_number() > 0.0 {
        native.status_code = code.to_number() as u16;
    }
    native.status_message = fields[Field::StatusMessage as usize].to_owned_string();
    native.send_date = is_true(fields[Field::SendDate as usize]);
    native.strict_content_length = is_true(fields[Field::StrictContentLength as usize]);
    if let Some(head) = fields[Field::Header as usize].to_owned_string() {
        native.header_committed = true;
        // The status line is the committed one: the fields may have been
        // written since.
        let line = head.split("\r\n").next().unwrap_or_default();
        let mut parts = line.splitn(3, ' ').skip(1);
        if let Some(code) = parts.next().and_then(|code| code.parse().ok()) {
            native.status_code = code;
            native.status_message = parts.next().map(str::to_string);
        }
        native.committed_headers = Some(
            head.split("\r\n")
                .skip(1)
                .filter_map(|line| line.split_once(": "))
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
        );
    }
    let ended = is_true(fields[Field::Finished as usize]);
    native.headers_sent = ended;
    native.writable_ended = ended;
    native.writable_finished = ended;
    if let Some((_, count @ 1..)) = array(state_slot(state, Key::HeaderNames)) {
        let mut names = Vec::with_capacity(count as usize);
        names
            .extend(own_headers(state).map(|(name, _)| name.to_owned_string().unwrap_or_default()));
        native.header_fields = Some(super::response::header_values::HeaderFields::of(names));
        // The values stay where they are; the names have moved.
        unsafe {
            perry_ffi::js_array_set(
                state_array(state),
                Key::HeaderNames as u32,
                JsValue::UNDEFINED,
            );
        }
    }
    super::request_payload::holding_collection(|| {
        heap::attach_state(handle, native);
    });
}
