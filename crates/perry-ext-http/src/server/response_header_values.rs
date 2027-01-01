//! Outgoing header directory and values. The dense native directory addresses
//! slots in the response's existing traced private state. On payload release its names move
//! into the private JS state alongside those same values.
use super::super::response_payload::{self as heap, Key};
use super::super::types::{TAG_TRUE, TAG_UNDEFINED, read_string_header};
use super::{
    ResponseState, ServerResponse, is_legacy_response_handle, response_state, response_state_mut,
};
use perry_ffi::{
    ArrayHeader, JsValue, ObjectHeader, StringHeader, TransientRootScope, alloc_string, get_handle,
    get_handle_mut,
};
use std::collections::HashMap;

/// Up to this many names are searched in place; more get the index.
const SCANNED_NAMES: usize = 64;

#[derive(Default)]
pub(crate) struct HeaderFields {
    /// The names as the program wrote them.
    names: Vec<String>,
    /// The slot of each lowercase name. Empty while the names are few: then
    /// `names` is searched.
    positions: HashMap<String, u32>,
    /// The heap bytes of the strings of `names` and `positions`, kept as they
    /// change so the response's retained-byte report is O(1) per `setHeader`,
    /// not a walk.
    name_bytes: usize,
}
impl HeaderFields {
    /// The directory of `names`, whose values are in the same order.
    pub(crate) fn of(names: Vec<String>) -> Self {
        let mut fields = Self::default();
        for (slot, name) in names.iter().enumerate() {
            fields.push(name, slot as u32);
        }
        fields
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.names.capacity() * std::mem::size_of::<String>()
            + self.positions.capacity() * std::mem::size_of::<(String, u32)>()
            + self.name_bytes
    }
    /// The slot of a lowercase name.
    fn position(&self, lower: &str) -> Option<u32> {
        if self.positions.is_empty() {
            self.names
                .iter()
                .position(|name| name.eq_ignore_ascii_case(lower))
                .map(|i| i as u32)
        } else {
            self.positions.get(lower).copied()
        }
    }
    fn push(&mut self, name: &str, slot: u32) {
        if self.names.capacity() == 0 {
            self.names.reserve(8);
        }
        let name = name.to_string();
        self.name_bytes += name.capacity();
        self.names.push(name);
        if !self.positions.is_empty() {
            self.index(slot);
        } else if self.names.len() > SCANNED_NAMES {
            (0..self.names.len() as u32).for_each(|slot| self.index(slot));
        }
    }
    fn index(&mut self, slot: u32) {
        let key = self.names[slot as usize].to_ascii_lowercase();
        self.name_bytes += key.capacity();
        self.positions.insert(key, slot);
    }
    /// Keep the casing of the latest `setHeader` (node keeps the last name).
    fn set_original(&mut self, slot: u32, name: &str) {
        let original = &mut self.names[slot as usize];
        if original != name {
            self.name_bytes -= original.capacity();
            *original = name.to_string();
            self.name_bytes += original.capacity();
        }
    }
    fn remove(&mut self, index: u32) {
        let removed = self.names.remove(index as usize);
        self.name_bytes -= removed.capacity();
        if self.positions.is_empty() {
            return;
        }
        if let Some((key, _)) = self.positions.remove_entry(&removed.to_ascii_lowercase()) {
            self.name_bytes -= key.capacity();
        }
        for (i, name) in self.names.iter().enumerate().skip(index as usize) {
            *self.positions.get_mut(&name.to_ascii_lowercase()).unwrap() = i as u32;
        }
    }
}
unsafe extern "C" {
    fn js_object_alloc_null_proto_entries(
        keys: *const *const u8,
        lengths: *const usize,
        values: *const f64,
        count: u32,
    ) -> *mut ObjectHeader;
    fn js_object_alloc_null_proto(class_id: u32, fields: u32) -> *mut ObjectHeader;
    fn js_object_get_field_by_name(obj: *const ObjectHeader, key: *const StringHeader) -> JsValue;
    fn js_array_is_array(value: f64) -> f64;
    fn js_util_inspect(value: f64, options: f64) -> f64;
    fn js_object_keys_value(value: f64) -> *mut ArrayHeader;
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    /// `${value}`, which throws for a Symbol.
    fn js_template_string_coerce(value: f64) -> *mut StringHeader;
    fn js_array_pop_f64(arr: *mut ArrayHeader) -> f64;
}
fn boxed<T>(p: *mut T) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(p).bits())
}
fn undef() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
fn ptr<T>(v: f64) -> *mut T {
    JsValue::from_bits(v.to_bits()).as_pointer::<T>()
}
pub(crate) fn is_array(v: f64) -> bool {
    unsafe { js_array_is_array(v).to_bits() == TAG_TRUE }
}
pub(crate) fn string(v: f64) -> String {
    if let Some(s) = JsValue::from_bits(v.to_bits()).to_owned_string() {
        return s;
    }
    unsafe { read_string_header(js_jsvalue_to_string(v)).unwrap_or_default() }
}
fn string_value(s: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(alloc_string(s).as_raw()).bits())
}
pub(crate) fn array_get(v: f64, i: u32) -> f64 {
    unsafe { f64::from_bits(perry_ffi::js_array_get(ptr(v), i).bits()) }
}
pub(crate) fn array_len(v: f64) -> u32 {
    unsafe { perry_ffi::js_array_length(ptr(v)) }
}
fn array(values: &[f64]) -> f64 {
    if values.is_empty() {
        return boxed(unsafe { perry_ffi::js_array_alloc(0) });
    }
    let scope = TransientRootScope::enter();
    let values: Vec<_> = values.iter().map(|v| scope.root_nanbox(*v)).collect();
    let mut a = scope.root_nanbox(boxed(unsafe {
        perry_ffi::js_array_alloc(values.len() as u32)
    }));
    for v in values {
        unsafe {
            a = scope.root_nanbox(boxed(perry_ffi::js_array_push(
                ptr(a.get()),
                JsValue::from_bits(v.get().to_bits()),
            )));
        }
    }
    a.get()
}
/// The list a header becomes when `value` is appended to `old`.
pub(crate) fn appended(old: f64, value: f64) -> f64 {
    // An element read of the program's array can run its code.
    let scope = TransientRootScope::enter();
    let mut items = Vec::new();
    for value in [scope.root_nanbox(old), scope.root_nanbox(value)] {
        if is_array(value.get()) {
            for i in 0..array_len(value.get()) {
                items.push(scope.root_nanbox(array_get(value.get(), i)));
            }
        } else {
            items.push(value);
        }
    }
    let items: Vec<f64> = items.iter().map(|item| item.get()).collect();
    array(&items)
}
fn object() -> f64 {
    boxed(unsafe { js_object_alloc_null_proto(0, 0) })
}
pub(crate) fn names(obj: f64) -> f64 {
    boxed(unsafe { js_object_keys_value(obj) })
}

/// This copies only slots/names from state before any allocating operation.
/// Private state and value-array reads do not invoke JS or allocate.
fn data(handle: i64) -> (Option<&'static ResponseState>, f64) {
    if is_legacy_response_handle(handle) {
        get_handle::<ServerResponse>(handle)
            .map_or((None, undef()), |r| (Some(&r.state), r.header_values))
    } else {
        let state = unsafe { heap::state(handle) }.map(|s| &*s);
        (state, heap::existing_state(handle))
    }
}
pub(crate) fn records(handle: i64) -> f64 {
    if is_legacy_response_handle(handle) {
        get_handle::<ServerResponse>(handle).map_or(undef(), |r| r.header_values)
    } else {
        heap::existing_state(handle)
    }
}
fn closed_names(handle: i64) -> f64 {
    if is_legacy_response_handle(handle) {
        undef()
    } else {
        heap::get_existing(handle, Key::HeaderNames)
    }
}
fn offset(handle: i64) -> u32 {
    if is_legacy_response_handle(handle) {
        0
    } else {
        heap::HEADER_VALUES_START
    }
}
fn store_records(handle: i64, values: f64) {
    if is_legacy_response_handle(handle) {
        super::super::ensure_gc_scanner_registered();
        if let Some(r) = get_handle_mut::<ServerResponse>(handle) {
            r.header_values = values;
        }
    } else {
        heap::store_state(handle, values);
    }
}
/// Growth may replace an ArrayHeader; keep the owner's direct edge current.
fn push_record(
    owner: perry_ffi::TransientRootedAddr,
    values: perry_ffi::TransientRootedNanbox,
    value: perry_ffi::TransientRootedNanbox,
) {
    let updated = boxed(unsafe {
        perry_ffi::js_array_push(ptr(values.get()), JsValue::from_bits(value.get().to_bits()))
    });
    if updated.to_bits() != values.get().to_bits() {
        store_records(owner.get(), updated);
    }
}
fn closed_position(names: f64, lower: &str) -> Option<u32> {
    if names.to_bits() == TAG_UNDEFINED {
        return None;
    }
    (0..array_len(names)).find(|i| {
        JsValue::from_bits(array_get(names, *i).to_bits())
            .to_owned_string()
            .is_some_and(|name| name.eq_ignore_ascii_case(lower))
    })
}
pub(crate) fn set(handle: i64, name: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let value = scope.root_nanbox(value);
    // The lowercase name on the stack for the lookup; a `String` only for
    // a new name.
    let mut buf = [0u8; 64];
    let lower_owned;
    let lower: &str = if name.len() <= buf.len() {
        let b = &mut buf[..name.len()];
        b.copy_from_slice(name.as_bytes());
        b.make_ascii_lowercase();
        // SAFETY: ASCII lowercasing keeps valid UTF-8 valid.
        unsafe { std::str::from_utf8_unchecked(b) }
    } else {
        lower_owned = name.to_ascii_lowercase();
        &lower_owned
    };
    let (state, old) = data(owner.get());
    let open_slot = state.map(|s| s.header_fields.as_ref().and_then(|f| f.position(lower)));
    let start = offset(owner.get());
    let values = scope.root_nanbox(if old.to_bits() == TAG_UNDEFINED {
        if is_legacy_response_handle(owner.get()) {
            array(&[])
        } else {
            heap::js_state(owner.get())
        }
    } else {
        old
    });
    if old.to_bits() == TAG_UNDEFINED && is_legacy_response_handle(owner.get()) {
        store_records(owner.get(), values.get());
    }
    if let Some(slot) = open_slot {
        if let Some(slot) = slot {
            unsafe {
                perry_ffi::js_array_set(
                    ptr(values.get()),
                    start + slot,
                    JsValue::from_bits(value.get().to_bits()),
                );
            }
            if let Some(state) = response_state_mut(owner.get()) {
                state
                    .header_fields
                    .as_mut()
                    .unwrap()
                    .set_original(slot, name);
            }
        } else {
            let slot = array_len(values.get()) - start;
            push_record(owner, values, value);
            if let Some(state) = response_state_mut(owner.get()) {
                state
                    .header_fields
                    .get_or_insert_with(HeaderFields::default)
                    .push(name, slot);
            }
        }
        heap::restate(owner.get());
    } else {
        let old_names = closed_names(owner.get());
        let names = scope.root_nanbox(if old_names.to_bits() == TAG_UNDEFINED {
            array(&[])
        } else {
            old_names
        });
        if old_names.to_bits() == TAG_UNDEFINED {
            heap::set(owner.get(), Key::HeaderNames, names.get());
        }
        if let Some(slot) = closed_position(names.get(), lower) {
            unsafe {
                perry_ffi::js_array_set(
                    ptr(values.get()),
                    start + slot,
                    JsValue::from_bits(value.get().to_bits()),
                );
            }
        } else {
            let key = scope.root_nanbox(string_value(name));
            let updated = boxed(unsafe {
                perry_ffi::js_array_push(ptr(names.get()), JsValue::from_bits(key.get().to_bits()))
            });
            if updated.to_bits() != names.get().to_bits() {
                heap::set(owner.get(), Key::HeaderNames, updated);
            }
            push_record(owner, values, value);
        }
    }
}
pub(crate) fn lookup(handle: i64, name: &str) -> f64 {
    if let Some(value) = super::super::response_lean::header(handle, name) {
        return f64::from_bits(value.bits());
    }
    let (state, values) = data(handle);
    let slot = match state {
        Some(s) => s.header_fields.as_ref().and_then(|f| f.position(name)),
        None => closed_position(closed_names(handle), name),
    };
    slot.map_or(undef(), |i| array_get(values, offset(handle) + i))
}
pub(crate) fn has(handle: i64, name: &str) -> bool {
    if let Some(value) = super::super::response_lean::header(handle, name) {
        return !value.is_undefined();
    }
    if let Some(s) = response_state(handle) {
        s.header_fields
            .as_ref()
            .is_some_and(|f| f.position(name).is_some())
    } else {
        closed_position(closed_names(handle), name).is_some()
    }
}
fn erase(array: f64, index: u32) {
    let scope = TransientRootScope::enter();
    let a = scope.root_nanbox(array);
    for i in index..array_len(a.get()).saturating_sub(1) {
        let value = scope.root_nanbox(array_get(a.get(), i + 1));
        unsafe {
            perry_ffi::js_array_set(ptr(a.get()), i, JsValue::from_bits(value.get().to_bits()));
        }
    }
    unsafe {
        js_array_pop_f64(ptr(a.get()));
    }
}
pub(crate) fn remove(handle: i64, name: &str) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let (state, values) = data(owner.get());
    let open = state.map(|s| s.header_fields.as_ref().and_then(|f| f.position(name)));
    let values = scope.root_nanbox(values);
    if let Some(slot) = open {
        if let Some(i) = slot {
            erase(values.get(), offset(owner.get()) + i);
            if let Some(s) = response_state_mut(owner.get()) {
                s.header_fields.as_mut().unwrap().remove(i);
            }
            heap::restate(owner.get());
        }
    } else {
        let names = scope.root_nanbox(closed_names(owner.get()));
        if let Some(i) = closed_position(names.get(), name) {
            erase(values.get(), offset(owner.get()) + i);
            erase(names.get(), i);
        }
    }
}
pub(crate) fn append(handle: i64, name: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let value = scope.root_nanbox(value);
    let lower = name.to_ascii_lowercase();
    let old = scope.root_nanbox(lookup(owner.get(), &lower));
    if old.get().to_bits() == TAG_UNDEFINED {
        set(owner.get(), name, value.get());
        return;
    }
    let target = if is_array(old.get()) {
        old.get()
    } else {
        let spelling = response_state(owner.get())
            .and_then(|s| {
                s.header_fields
                    .as_ref()
                    .and_then(|f| f.position(&lower).map(|i| f.names[i as usize].clone()))
            })
            .unwrap_or_else(|| name.to_string());
        let a = scope.root_nanbox(array(&[old.get()]));
        set(owner.get(), &spelling, a.get());
        a.get()
    };
    let initial_target = scope.root_nanbox(target);
    let mut target = initial_target;
    if is_array(value.get()) {
        let len = array_len(value.get());
        for i in 0..len {
            let item = scope.root_nanbox(array_get(value.get(), i));
            target = scope.root_nanbox(boxed(unsafe {
                perry_ffi::js_array_push(
                    ptr(target.get()),
                    JsValue::from_bits(item.get().to_bits()),
                )
            }));
        }
    } else {
        target = scope.root_nanbox(boxed(unsafe {
            perry_ffi::js_array_push(ptr(target.get()), JsValue::from_bits(value.get().to_bits()))
        }));
    }
    if target.get().to_bits() != initial_target.get().to_bits() {
        let spelling = response_state(owner.get())
            .and_then(|s| {
                s.header_fields
                    .as_ref()
                    .and_then(|f| f.position(&lower).map(|i| f.names[i as usize].clone()))
            })
            .unwrap_or_else(|| name.to_string());
        set(owner.get(), &spelling, target.get());
    }
}
pub(crate) fn key_array(names: &[String]) -> f64 {
    let scope = TransientRootScope::enter();
    let mut keys = scope.root_nanbox(array(&[]));
    for name in names {
        let key = scope.root_nanbox(string_value(name));
        unsafe {
            keys = scope.root_nanbox(boxed(perry_ffi::js_array_push(
                ptr(keys.get()),
                JsValue::from_bits(key.get().to_bits()),
            )));
        }
    }
    keys.get()
}
fn lower_names(handle: i64) -> Vec<String> {
    let mut names = raw_names(handle);
    names
        .iter_mut()
        .for_each(|name| name.make_ascii_lowercase());
    names
}
/// The names as the program wrote them.
fn raw_names(handle: i64) -> Vec<String> {
    if let Some(s) = response_state(handle) {
        return s
            .header_fields
            .as_ref()
            .map(|f| f.names.clone())
            .unwrap_or_default();
    }
    let keys = closed_names(handle);
    if keys.to_bits() == TAG_UNDEFINED {
        Vec::new()
    } else {
        (0..array_len(keys))
            .map(|i| {
                JsValue::from_bits(array_get(keys, i).to_bits())
                    .to_owned_string()
                    .unwrap()
            })
            .collect()
    }
}
pub(crate) fn get_headers(handle: i64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let names = lower_names(owner.get());
    if names.is_empty() {
        return object();
    }
    let values = records(owner.get());
    let start = offset(owner.get());
    let fields: Vec<_> = (0..names.len() as u32)
        .map(|i| array_get(values, start + i))
        .collect();
    header_object(&names, &fields)
}
/// `{ [name]: value }` without a prototype.
pub(crate) fn header_object(names: &[String], fields: &[f64]) -> f64 {
    if names.is_empty() {
        return object();
    }
    let keys: Vec<_> = names.iter().map(|n| n.as_ptr()).collect();
    let lengths: Vec<_> = names.iter().map(String::len).collect();
    // No GC allocation occurs while gathering these native spans and bits.
    // The runtime's callback-free birth retains them under its construction
    // guard, then publishes the whole final layout once.
    boxed(unsafe {
        js_object_alloc_null_proto_entries(
            keys.as_ptr(),
            lengths.as_ptr(),
            fields.as_ptr(),
            fields.len() as u32,
        )
    })
}
fn array_index(name: &str) -> Option<u32> {
    if name.is_empty()
        || !name.bytes().all(|b| b.is_ascii_digit())
        || (name.len() > 1 && name.starts_with('0'))
    {
        return None;
    }
    name.parse::<u32>().ok().filter(|i| *i != u32::MAX)
}
pub(crate) fn get_names(handle: i64) -> f64 {
    let mut names = lower_names(handle);
    names.sort_by(|a, b| match (array_index(a), array_index(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    key_array(&names)
}
pub(crate) fn get_raw_names(handle: i64) -> f64 {
    key_array(&raw_names(handle))
}
/// Native metadata is released; names now become part of the owned JS state.
/// The value array itself, and every original value in it, stay in place.
pub(crate) fn close_headers(handle: i64) {
    if !response_state(handle).is_some_and(|s| s.header_fields.is_some()) {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let keys = key_array(&raw_names(owner.get()));
    heap::set(owner.get(), Key::HeaderNames, keys);
}

/// End consumes the committed wire artifact. Original JS values remain on
/// the response, independently of this transport-owned representation.
pub(crate) fn take_wire_headers(handle: i64) -> Vec<(String, String)> {
    if let Some(headers) = response_state_mut(handle).and_then(|s| s.committed_headers.take()) {
        headers
    } else {
        snapshot(handle)
    }
}

/// The fields of a head that is committed.
#[derive(Default)]
pub(crate) struct Snapshot {
    pub(crate) headers: Vec<(String, String)>,
    /// The last field is a `Date` that the response added itself.
    pub(crate) dated: bool,
}

/// The text of a value that needs no program code and no collected memory.
fn plain_text(value: f64) -> Option<String> {
    let v = JsValue::from_bits(value.to_bits());
    if v.is_string() || v.is_short_string() {
        return v.to_owned_string();
    }
    let n = v.is_number().then(|| v.to_number())?;
    (n.fract() == 0.0 && n.abs() < 9e15).then(|| (n as i64).to_string())
}

/// [`snapshot`] of a response whose headers are all plain: read in place, as
/// nothing here allocates collected memory or calls the program. `None` for
/// any other, before anything was observed.
fn plain_snapshot(handle: i64) -> Option<Snapshot> {
    let state = response_state(handle)?;
    let fields = state.header_fields.as_ref()?;
    if !state.native_headers.is_empty() || fields.names.is_empty() {
        return None;
    }
    let (values, start) = (records(handle), offset(handle));
    let mut result = Vec::with_capacity(fields.names.len() + 3);
    for (i, name) in fields.names.iter().enumerate() {
        // An array-index name sorts before the others.
        if name.bytes().next().is_none_or(|b| b.is_ascii_digit()) {
            return None;
        }
        let value = plain_text(array_get(values, start + i as u32))?;
        result.push((name.clone(), value));
    }
    let dated = state.send_date && fields.position("date").is_none();
    if dated {
        let now = crate::server::http_date::with_now(str::to_string);
        result.push(("Date".to_string(), now));
    }
    Some(Snapshot {
        headers: result,
        dated,
    })
}

/// The `_header` text of a head whose wire fields are `fields`, before a
/// synthesized `Content-Length` (`length`) is appended to them. `None` when
/// it has to be rendered from the response again.
pub(crate) fn header_text(
    state: &ResponseState,
    fields: &mut Snapshot,
    length: Option<&str>,
) -> Option<Vec<u8>> {
    // `native_headers` holds at most the synthesized length itself.
    if state.header_committed
        || state.committed_headers.is_some()
        || state.native_headers.len() != usize::from(length.is_some())
    {
        return None;
    }
    let headers = &mut fields.headers;
    let Some(length) = length else {
        return super::super::response_end::render_fields(state, headers);
    };
    // In `_header` the length stands before the synthesized date.
    let at = headers.len() - usize::from(fields.dated);
    headers.insert(at, ("Content-Length".into(), length.into()));
    let text = super::super::response_end::render_fields(state, headers);
    headers.remove(at);
    text
}

/// Render originals only when committing a head. No stringify/parse roundtrip:
/// array identity and changes made before writeHead are therefore observable.
pub(crate) fn snapshot(handle: i64) -> Vec<(String, String)> {
    dated_snapshot(handle).headers
}

pub(crate) fn dated_snapshot(handle: i64) -> Snapshot {
    if let Some(headers) = response_state(handle).and_then(|s| s.committed_headers.as_ref()) {
        return Snapshot {
            headers: headers.clone(),
            dated: false,
        };
    }
    if let Some(snapshot) = plain_snapshot(handle) {
        return snapshot;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let (mut native, mut dated) = response_state(owner.get())
        .map(|s| {
            let dated = s.send_date && !s.native_headers.contains_key("date");
            (s.snapshot_headers(), dated)
        })
        .unwrap_or_default();
    let entries = response_state(owner.get())
        .and_then(|s| s.header_fields.as_ref())
        .map(|f| f.names.clone())
        .unwrap_or_default();
    if entries.is_empty() {
        return Snapshot {
            headers: native,
            dated,
        };
    }
    let values = scope.root_nanbox(records(owner.get()));
    let mut order: Vec<_> = entries.into_iter().enumerate().collect();
    order.sort_by(|(_, a), (_, b)| match (array_index(a), array_index(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let mut result = Vec::new();
    for (index, name) in order {
        native.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        dated &= !name.eq_ignore_ascii_case("date");
        let value = scope.root_nanbox(array_get(values.get(), offset(owner.get()) + index as u32));
        render_value(&name, value.get(), &mut result);
    }
    result.extend(native);
    Snapshot {
        headers: result,
        dated,
    }
}
/// The program's form of a list of header fields.
pub(crate) enum Fields {
    /// An object, by its own keys.
    Object(perry_ffi::TransientRootedNanbox),
    /// `[name, value, name, value]`
    Flat,
    /// `[[name, value], [name, value]]`
    Pairs,
}
impl Fields {
    pub(crate) fn of(scope: &TransientRootScope, fields: f64) -> Self {
        if !is_array(fields) {
            Self::Object(scope.root_nanbox(names(fields)))
        } else if array_len(fields) > 0 && is_array(array_get(fields, 0)) {
            Self::Pairs
        } else {
            Self::Flat
        }
    }
    pub(crate) fn len(&self, fields: f64) -> u32 {
        match self {
            Self::Object(keys) => array_len(keys.get()),
            Self::Flat => array_len(fields) / 2,
            Self::Pairs => array_len(fields),
        }
    }
    pub(crate) fn get(
        &self,
        scope: &TransientRootScope,
        fields: &perry_ffi::TransientRootedNanbox,
        i: u32,
    ) -> (String, perry_ffi::TransientRootedNanbox) {
        let pair = scope.root_nanbox(match self {
            Self::Pairs => array_get(fields.get(), i),
            _ => fields.get(),
        });
        let element = |j: u32| match is_array(pair.get()) && j < array_len(pair.get()) {
            true => array_get(pair.get(), j),
            false => undef(),
        };
        let key = scope.root_nanbox(match self {
            Self::Object(keys) => array_get(keys.get(), i),
            Self::Flat => element(2 * i),
            Self::Pairs => element(0),
        });
        let key = scope.root_addr(unsafe { js_jsvalue_to_string(key.get()) } as i64);
        let name = read_string_header(key.get() as *mut StringHeader).unwrap_or_default();
        let value = match self {
            Self::Object(_) => f64::from_bits(
                unsafe {
                    js_object_get_field_by_name(ptr(fields.get()), key.get() as *mut StringHeader)
                }
                .bits(),
            ),
            Self::Flat => element(2 * i + 1),
            Self::Pairs => element(1),
        };
        (name, scope.root_nanbox(value))
    }
}
/// The lines of a head whose fields are given as a raw array, checked.
pub(crate) fn raw_fields(fields: f64) -> Vec<(String, String)> {
    let scope = TransientRootScope::enter();
    let fields = scope.root_nanbox(fields);
    let form = Fields::of(&scope, fields.get());
    if matches!(form, Fields::Flat) && array_len(fields.get()) % 2 != 0 {
        throw_invalid_argument("The argument 'headers' is invalid.", fields.get());
    }
    let mut out = Vec::new();
    for i in 0..form.len(fields.get()) {
        let (name, value) = form.get(&scope, &fields, i);
        // Each item is a field of its own, but for the cookies, which are joined.
        let list = is_array(value.get())
            && !(name.eq_ignore_ascii_case("cookie") && array_len(value.get()) > 1);
        if list {
            check_name("Header name", &name);
            for i in 0..array_len(value.get()) {
                validate(0, &name, array_get(value.get(), i));
            }
        } else {
            validate(0, &name, value.get());
        }
        render_value(&name, value.get(), &mut out);
    }
    check_lines(&out);
    out
}

/// Check the text that is sent: an object can give another one each time.
pub(crate) fn check_lines(lines: &[(String, String)]) {
    for (name, value) in lines {
        if !header_value_bytes_valid(value.as_bytes()) {
            throw_invalid_char("header content", name);
        }
    }
}

/// `addTrailers(fields)`: the checked trailers, a list as one value or as one
/// field each.
pub(crate) fn trailers(fields: f64, split: bool) -> Vec<(String, String)> {
    let scope = TransientRootScope::enter();
    let fields = scope.root_nanbox(fields);
    // Node reads every element of an array as a pair.
    let form = match is_array(fields.get()) {
        true => Fields::Pairs,
        false => Fields::of(&scope, fields.get()),
    };
    let mut out = Vec::new();
    for i in 0..form.len(fields.get()) {
        let (name, value) = form.get(&scope, &fields, i);
        check_name("Trailer name", &name);
        let values: Vec<String> = match split && is_array(value.get()) {
            true => (0..array_len(value.get()))
                .map(|i| string(array_get(value.get(), i)))
                .collect(),
            false => vec![joined(value.get(), ", ")],
        };
        for value in values {
            if !header_value_bytes_valid(value.as_bytes()) {
                throw_invalid_char("trailer content", &name);
            }
            out.push((name.clone(), value));
        }
    }
    out
}
/// A list as the one string that carries its values, any other value as itself.
pub(crate) fn joined(value: f64, separator: &str) -> String {
    if !is_array(value) {
        return string(value);
    }
    let scope = TransientRootScope::enter();
    let list = scope.root_nanbox(value);
    let values: Vec<_> = (0..array_len(value))
        .map(|i| string(array_get(list.get(), i)))
        .collect();
    values.join(separator)
}
/// writeHead merges into a previously created outgoing map. With no map, node
/// renders its argument directly and getters continue to report no headers.
pub(crate) fn apply_write_head(handle: i64, headers: f64) -> Option<Vec<(String, String)>> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let headers = scope.root_nanbox(headers);
    let existing = response_state(owner.get()).map_or_else(
        || closed_names(owner.get()).to_bits() != TAG_UNDEFINED,
        |s| s.header_fields.is_some(),
    );
    let mut direct = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let form = match Fields::of(&scope, headers.get()) {
        // Merged into a map, Node takes any array as a flat one.
        Fields::Pairs if existing => Fields::Flat,
        form => form,
    };
    if matches!(form, Fields::Flat) && array_len(headers.get()) % 2 != 0 {
        throw_invalid_argument("The argument 'headers' is invalid.", headers.get());
    }
    for i in 0..form.len(headers.get()) {
        let (name, v) = form.get(&scope, &headers, i);
        validate(owner.get(), &name, v.get());
        if !existing {
            render_value(&name, v.get(), &mut direct);
        } else if matches!(form, Fields::Object(_)) || seen.insert(name.to_ascii_lowercase()) {
            set(owner.get(), &name, v.get());
        } else {
            append(owner.get(), &name, v.get());
        }
    }
    if existing {
        None
    } else {
        let native = response_state(owner.get())
            .map(|s| s.snapshot_headers())
            .unwrap_or_default();
        for (name, value) in native {
            if !direct.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                direct.push((name, value));
            }
        }
        Some(direct)
    }
}
pub(crate) fn render_value(name: &str, value: f64, out: &mut Vec<(String, String)>) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    if is_array(value.get()) {
        let len = array_len(value.get());
        if name.eq_ignore_ascii_case("cookie") && len > 1 {
            let values = (0..len)
                .map(|i| {
                    let v = array_get(value.get(), i);
                    let jsv = JsValue::from_bits(v.to_bits());
                    if jsv.is_null() || jsv.is_undefined() {
                        String::new()
                    } else {
                        string(v)
                    }
                })
                .collect::<Vec<_>>();
            out.push((name.to_string(), values.join("; ")));
        } else {
            for i in 0..len {
                out.push((name.to_string(), string(array_get(value.get(), i))));
            }
        }
    } else {
        out.push((name.to_string(), string(value.get())));
    }
}

/// Whether the field `name: value` of the response `handle` (0 for a head of
/// its own) is one Node takes. HTTP/2 leaves a bad value out of the block.
pub(crate) fn validate(handle: i64, name: &str, value: f64) {
    check_name("Header name", name);
    if value.to_bits() == TAG_UNDEFINED {
        perry_ffi::throw_with_code(
            &format!("Invalid value \"undefined\" for header \"{name}\""),
            "ERR_HTTP_INVALID_HEADER_VALUE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let http2 = || response_state(handle).is_some_and(|sr| sr.http2_compat);
    if !is_valid(value) && !http2() {
        throw_invalid_char("header content", name);
    }
}

pub(crate) fn check_name(label: &str, name: &str) {
    if !crate::validation::is_valid_token(name) {
        perry_ffi::throw_with_code(
            &format!("{label} must be a valid HTTP token [\"{name}\"]"),
            "ERR_INVALID_HTTP_TOKEN",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

pub(crate) fn throw_invalid_char(part: &str, name: &str) -> ! {
    perry_ffi::throw_with_code(
        &format!("Invalid character in {part} [\"{name}\"]"),
        "ERR_INVALID_CHAR",
        perry_ffi::ErrorKind::TypeError,
    )
}

/// `ERR_INVALID_ARG_VALUE`: `problem`, then the value as Node shows it.
pub(crate) fn throw_invalid_argument(problem: &str, value: f64) -> ! {
    let received = string(unsafe { js_util_inspect(value, undef()) });
    perry_ffi::throw_with_code(
        &format!("{problem} Received {received}"),
        "ERR_INVALID_ARG_VALUE",
        perry_ffi::ErrorKind::TypeError,
    )
}

/// Whether a field may carry `value`.
fn is_valid(value: f64) -> bool {
    let v = JsValue::from_bits(value.to_bits());
    if v.is_number() || v.is_bool() || v.is_null() {
        return true;
    }
    // A string is checked in place, on its own bytes; any other value
    // through its string form.
    if v.is_short_string() {
        let mut buf = [0u8; perry_ffi::SHORT_STRING_MAX_LEN];
        let len = v.short_string_to_buf(&mut buf).unwrap_or(0);
        header_value_bytes_valid(&buf[..len])
    } else if v.is_string() {
        // SAFETY: a STRING_TAG value carries a live `StringHeader`; nothing
        // allocates while its bytes are read.
        let handle = unsafe { perry_ffi::JsString::from_raw(v.as_string_ptr()) };
        perry_ffi::read_bytes(handle).is_some_and(header_value_bytes_valid)
    } else {
        let text = unsafe { read_string_header(js_template_string_coerce(value)) };
        header_value_bytes_valid(text.unwrap_or_default().as_bytes())
    }
}

/// [`is_valid`] of a value that was read as JSON.
pub(crate) fn json_is_valid(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(value) => header_value_bytes_valid(value.as_bytes()),
        serde_json::Value::Array(values) => values.iter().all(json_is_valid),
        _ => true,
    }
}

/// node's `checkInvalidHeaderChar` on a value's UTF-8 bytes: every character
/// is a tab or in `' '..='\u{ff}'` except DEL. A character above U+00FF
/// (lead byte `0xC4` and up) or a malformed sequence (which the lossy
/// decoding renders U+FFFD) is invalid.
pub(crate) fn header_value_bytes_valid(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c < 0x80 {
            if (c < b' ' && c != b'\t') || c == 0x7f {
                return false;
            }
            i += 1;
        } else if (c == 0xc2 || c == 0xc3) && bytes.get(i + 1).is_some_and(|b| b & 0xc0 == 0x80) {
            i += 2;
        } else {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod header_value_bytes_tests {
    use super::header_value_bytes_valid as ok;

    #[test]
    fn matches_the_character_rule() {
        assert!(ok(b"text/plain; charset=utf-8\tx"));
        assert!(ok("caf\u{e9} \u{ff}".as_bytes()));
        assert!(!ok(b"a\nb"));
        assert!(!ok(b"a\x7fb"));
        assert!(!ok("\u{100}".as_bytes()));
        assert!(!ok("\u{20ac}".as_bytes()));
        assert!(!ok(b"\xc3"));
        assert!(!ok(b"\xc3a"));
        assert!(!ok(b"\x80"));
    }
}

#[cfg(test)]
mod raw_field_tests {
    use super::*;
    use perry_runtime::{closure, fn_info, object, string, value};
    use std::sync::atomic::{AtomicU32, Ordering};

    static CALLS: AtomicU32 = AtomicU32::new(0);

    /// `"ok"` the first time, a second header line from then on.
    extern "C" fn changing_text(
        _closure: *const closure::ClosureHeader,
        _this: closure::JsThis,
    ) -> f64 {
        match CALLS.fetch_add(1, Ordering::Relaxed) {
            0 => string_value("ok"),
            _ => string_value("bad\r\nX-Injected: 1"),
        }
    }

    #[test]
    fn a_raw_value_is_checked_as_it_is_sent() {
        crate::client_payloads::tests::on_mutator(|| {
            for pairs in [false, true] {
                CALLS.store(0, Ordering::Relaxed);
                let scope = TransientRootScope::enter();
                let object = scope.root_nanbox(boxed(object::js_object_alloc(0, 0)));
                let method = closure::js_closure_alloc(fn_info!(changing_text, 0), 0);
                let method = scope.root_nanbox(value::js_nanbox_pointer(method as i64));
                let key = string::js_string_from_bytes(b"toString".as_ptr(), 8);
                object::js_object_set_field_by_name(ptr(object.get()), key, method.get());
                let name = string_value("X-A");
                let mut fields = array(&[name, object.get()]);
                if pairs {
                    fields = array(&[fields]);
                }
                let fields = scope.root_nanbox(fields);
                let refused = perry_ffi::catch_throw(|| {
                    raw_fields(fields.get());
                    undef()
                });
                assert!(refused.is_err());
                assert_eq!(CALLS.load(Ordering::Relaxed), 2);
            }
        });
    }
}

#[cfg(test)]
mod header_fields_tests {
    use super::HeaderFields;

    fn check(f: &HeaderFields, names: &[String]) {
        assert_eq!(f.names, names);
        for (i, name) in names.iter().enumerate() {
            assert_eq!(f.position(&name.to_ascii_lowercase()), Some(i as u32));
        }
        assert_eq!(f.position("x-absent"), None);
        let held = f.names.iter().chain(f.positions.keys());
        assert_eq!(f.name_bytes, held.map(String::capacity).sum::<usize>());
    }

    #[test]
    fn few_and_many_names_are_found() {
        for count in [1, 40, 64, 65, 90] {
            let mut fields = HeaderFields::default();
            let mut names: Vec<String> = (0..count).map(|i| format!("X-Name-{i}")).collect();
            for (i, name) in names.iter().enumerate() {
                fields.push(name, i as u32);
            }
            check(&fields, &names);
            names[0] = "x-NAME-0".to_string();
            fields.set_original(0, &names[0]);
            check(&fields, &names);
            while !names.is_empty() {
                let i = names.len() / 2;
                names.remove(i);
                fields.remove(i as u32);
                check(&fields, &names);
            }
        }
    }
}
