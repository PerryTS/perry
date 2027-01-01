use perry_ffi::TransientRootScope;
use perry_ffi::native_payload::{self as np, PayloadFamily, PayloadMiss};
use perry_ffi::{ArrayHeader, JsValue, StringHeader, alloc_string, js_array_alloc, js_array_push};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
#[path = "classes_prototype.rs"]
mod prototype;

const BLOCK_LIST_ID: u32 = perry_ffi::native_class_ids::NET_BLOCK_LIST;
const SOCKET_ADDRESS_ID: u32 = perry_ffi::native_class_ids::NET_SOCKET_ADDRESS;
/// A list of addresses.
impl perry_ffi::native_stream::Payload for BlockListState {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Leaf;
}
static BLOCK_LIST_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<BlockListState>(None);
static BLOCK_LIST: PayloadFamily =
    PayloadFamily::new::<BlockListState>(BLOCK_LIST_ID, "BlockList", false, &BLOCK_LIST_VTABLE)
        .with_constructor_length(0)
        .with_installer(prototype::install_block_list);
/// An address.
impl perry_ffi::native_stream::Payload for SocketAddressState {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Leaf;
}
static SOCKET_ADDRESS_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<SocketAddressState>(None);
static SOCKET_ADDRESS: PayloadFamily = PayloadFamily::new::<SocketAddressState>(
    SOCKET_ADDRESS_ID,
    "SocketAddress",
    false,
    &SOCKET_ADDRESS_VTABLE,
)
.with_constructor_length(0)
.with_installer(prototype::install_socket_address);

use crate::{get_object_value_field, jsvalue_to_owned_string, string_from_header_i64};

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

pub(crate) fn prepare_block_list_prototype() {
    np::prototype(&BLOCK_LIST, "net");
}

#[derive(Clone)]
struct BlockListState {
    rules: Vec<BlockRule>,
}

#[derive(Clone)]
enum BlockRule {
    Address(IpAddr),
    Range(IpAddr, IpAddr),
    Subnet(IpAddr, u8),
}

#[derive(Clone)]
struct SocketAddressState {
    address: IpAddr,
    port: u16,
    flowlabel: u32,
}

// The static native-call ABI passes a raw object address. State is reached
// through that ordinary object's class-checked cell, never through an id.
unsafe fn block_list<'a>(handle: i64) -> &'a mut BlockListState {
    unsafe { np::payload_mut(boxed_handle(handle), &BLOCK_LIST).unwrap_or_else(throw_miss) }
}

fn throw_miss<T>(miss: PayloadMiss) -> T {
    #[cfg(panic = "abort")]
    unsafe extern "C" {
        fn js_throw_error_with_code(
            msg: *const u8,
            msg_len: usize,
            code: *const u8,
            code_len: usize,
            kind: i32,
        ) -> !;
    }
    #[cfg(not(panic = "abort"))]
    unsafe extern "C-unwind" {
        fn js_throw_error_with_code(
            msg: *const u8,
            msg_len: usize,
            code: *const u8,
            code_len: usize,
            kind: i32,
        ) -> !;
    }
    let text = match miss {
        PayloadMiss::Foreign => "Illegal receiver",
        PayloadMiss::Closed => "Native payload is closed",
    };
    unsafe { js_throw_error_with_code(text.as_ptr(), text.len(), std::ptr::null(), 0, 1) }
}

unsafe extern "C" {
    fn js_get_string_pointer_unified(value: f64) -> i64;
    fn js_array_is_array(value: f64) -> f64;
    fn js_json_parse(text: *const StringHeader) -> JsValue;
    fn js_object_get_property_key(object: f64, key: f64) -> f64;
    fn js_runtime_describe_received(value: f64) -> f64;
    fn js_net_throw_invalid_address() -> !;
    fn js_net_validate_block_list_prefix(prefix: f64, max: f64) -> i32;
    fn js_net_validate_listen_port(value: f64);
    fn js_net_validate_socket_address_options(value: f64);
    fn js_net_validate_socket_address_family(value: f64) -> i32;
    fn js_net_validate_socket_address_flowlabel(value: f64) -> u32;
    fn js_runtime_validate_string_arg(value: f64, name_ptr: *const u8, name_len: u32);
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn js_bool(value: bool) -> f64 {
    f64::from_bits(JsValue::from_bool(value).bits())
}

fn boxed_handle(handle: i64) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}

fn handle_from_value(value: f64) -> Option<i64> {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_pointer() {
        Some(value.as_pointer::<u8>() as i64)
    } else {
        None
    }
}

fn optional_string(ptr: i64) -> Option<String> {
    if ptr == 0 {
        None
    } else {
        unsafe { string_from_header_i64(ptr) }
    }
}

fn family_name(ip: &IpAddr) -> &'static str {
    if ip.is_ipv4() { "IPv4" } else { "IPv6" }
}

/// As in Node, the zone of an IPv6 address (`%lo0`) is no part of it.
fn parse_address(text: &str) -> Option<IpAddr> {
    match text.split_once('%') {
        Some((ip, _)) => ip.parse().ok().map(IpAddr::V6),
        None => text.parse().ok(),
    }
}

fn family_matches(ip: &IpAddr, family: Option<&str>) -> bool {
    match family {
        Some("ipv4") => ip.is_ipv4(),
        Some("ipv6") => ip.is_ipv6(),
        Some(_) => unsafe { js_net_throw_invalid_address() },
        None => ip.is_ipv4(),
    }
}

fn parse_ip(ptr: i64, family_ptr: i64) -> IpAddr {
    let Some(s) = optional_string(ptr) else {
        unsafe { js_net_throw_invalid_address() }
    };
    let family = optional_string(family_ptr).map(|s| s.to_ascii_lowercase());
    let Some(ip) = parse_address(&s) else {
        unsafe { js_net_throw_invalid_address() }
    };
    if !family_matches(&ip, family.as_deref()) {
        unsafe { js_net_throw_invalid_address() }
    }
    ip
}

fn rule_to_string(rule: &BlockRule) -> String {
    match rule {
        BlockRule::Address(ip) => format!("Address: {} {}", family_name(ip), ip),
        BlockRule::Range(start, end) => {
            format!("Range: {} {}-{}", family_name(start), start, end)
        }
        BlockRule::Subnet(ip, prefix) => format!("Subnet: {} {}/{}", family_name(ip), ip, prefix),
    }
}

fn rules_array(rules: &[BlockRule]) -> *mut ArrayHeader {
    let scope = TransientRootScope::enter();
    let mut arr = scope.root_addr(unsafe { js_array_alloc(rules.len() as u32) } as i64);
    // Node's ListRules emits addresses, subnet metadata, then ranges.
    // Preserve the existing order and duplicates within each category;
    // this does not model native address-map traversal or alias deduplication.
    let addresses = rules
        .iter()
        .rev()
        .filter(|rule| matches!(rule, BlockRule::Address(_)));
    let subnets = rules
        .iter()
        .rev()
        .filter(|rule| matches!(rule, BlockRule::Subnet(_, _)));
    let ranges = rules
        .iter()
        .rev()
        .filter(|rule| matches!(rule, BlockRule::Range(_, _)));
    for rule in addresses.chain(subnets).chain(ranges) {
        let s = alloc_string(&rule_to_string(rule));
        let next = unsafe {
            js_array_push(
                arr.get() as *mut ArrayHeader,
                JsValue::from_string_ptr(s.as_raw()),
            )
        };
        arr = scope.root_addr(next as i64);
    }
    arr.get() as *mut ArrayHeader
}

fn block_list_rules_array(handle: i64) -> *mut ArrayHeader {
    // Snapshot Rust-only data before allocating; no payload borrow crosses GC.
    let rules = unsafe { block_list(handle).rules.clone() };
    rules_array(&rules)
}

fn addr_to_u128(ip: IpAddr) -> u128 {
    match ip {
        IpAddr::V4(v4) => u32::from(v4) as u128,
        IpAddr::V6(v6) => u128::from(v6),
    }
}

/// An IPv4 address in its IPv4-mapped IPv6 form, `::ffff:a.b.c.d`.
fn mapped(ip: IpAddr) -> u128 {
    match ip {
        IpAddr::V4(v4) => u128::from(v4.to_ipv6_mapped()),
        IpAddr::V6(v6) => u128::from(v6),
    }
}

/// The order of two addresses. An IPv4 address has none with an IPv6 address
/// that is not IPv4-mapped.
fn compare(a: IpAddr, b: IpAddr) -> Option<std::cmp::Ordering> {
    let unmapped = |ip: IpAddr| matches!(ip, IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none());
    if a.is_ipv4() != b.is_ipv4() && (unmapped(a) || unmapped(b)) {
        return None;
    }
    Some(mapped(a).cmp(&mapped(b)))
}

fn rule_contains(rule: &BlockRule, ip: IpAddr) -> bool {
    match *rule {
        BlockRule::Address(addr) => mapped(addr) == mapped(ip),
        BlockRule::Range(start, end) => {
            compare(start, ip).is_some_and(|order| order.is_le())
                && compare(ip, end).is_some_and(|order| order.is_le())
        }
        BlockRule::Subnet(base, prefix) => {
            let prefix = u32::from(prefix) + if base.is_ipv4() { 96 } else { 0 };
            prefix == 0 || (mapped(base) ^ mapped(ip)) >> (128 - prefix) == 0
        }
    }
}

fn throw_reversed_range(start: IpAddr) -> ! {
    let family = if start.is_ipv4() { "ipv4" } else { "ipv6" };
    perry_ffi::throw_with_code(
        &format!(
            "The argument 'start' must come before end. Received SocketAddress {{ address: '{start}', port: 0, family: '{family}', flowlabel: 0 }}"
        ),
        "ERR_INVALID_ARG_VALUE",
        perry_ffi::ErrorKind::TypeError,
    )
}

// Node's JSON importer searches these unanchored textual patterns in order;
// unmatched strings are ignored, but matched invalid addresses/rules throw.
fn json_ip_span(text: &str, ipv6: bool) -> Option<usize> {
    if ipv6 {
        let len = text
            .bytes()
            .take(45)
            .take_while(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
            .count();
        return (len > 0).then_some(len);
    }
    let mut offset = 0;
    for part in 0..4 {
        let count = text[offset..]
            .bytes()
            .take(3)
            .take_while(u8::is_ascii_digit)
            .count();
        if count == 0 {
            return None;
        }
        offset += count;
        if part < 3 {
            if text.as_bytes().get(offset) != Some(&b'.') {
                return None;
            }
            offset += 1;
        }
    }
    Some(offset)
}

fn parse_rule_string(rule: &str) -> Option<BlockRule> {
    for (family, ipv6) in [("IPv4", false), ("IPv6", true)] {
        if !rule.contains(family) {
            continue;
        }
        for kind in ["Subnet", "Address", "Range"] {
            let marker = format!("{kind}: {family} ");
            // IPv6 patterns are case insensitive after the case-sensitive
            // includes('IPv6') admission, matching the pinned Node parser.
            let search = if ipv6 {
                rule.to_ascii_lowercase()
            } else {
                rule.to_owned()
            };
            let needle = if ipv6 {
                marker.to_ascii_lowercase()
            } else {
                marker
            };
            for (offset, _) in search.match_indices(&needle) {
                let rest = &rule[offset + needle.len()..];
                let Some(len) = json_ip_span(rest, ipv6) else {
                    continue;
                };
                let first = &rest[..len];
                let tail = &rest[len..];
                let suffix = match kind {
                    "Subnet" => {
                        let Some(prefix) = tail.strip_prefix('/') else {
                            continue;
                        };
                        let len = prefix
                            .bytes()
                            .take(if ipv6 { 3 } else { 2 })
                            .take_while(u8::is_ascii_digit)
                            .count();
                        if len == 0 {
                            continue;
                        }
                        &prefix[..len]
                    }
                    "Range" => {
                        let Some(end) = tail.strip_prefix('-') else {
                            continue;
                        };
                        let Some(len) = json_ip_span(end, ipv6) else {
                            continue;
                        };
                        &end[..len]
                    }
                    _ => "",
                };
                let family = if ipv6 { "ipv6" } else { "ipv4" };
                let parse = |text| {
                    parse_ip_string(text, Some(family))
                        .unwrap_or_else(|| unsafe { js_net_throw_invalid_address() })
                };
                let start = parse(first);
                return Some(match kind {
                    "Subnet" => {
                        let prefix = suffix.parse::<u32>().ok()? as f64;
                        let prefix = unsafe {
                            js_net_validate_block_list_prefix(
                                prefix,
                                if ipv6 { 128.0 } else { 32.0 },
                            )
                        };
                        BlockRule::Subnet(start, prefix as u8)
                    }
                    "Range" => {
                        let end = parse(suffix);
                        if addr_to_u128(start) > addr_to_u128(end) {
                            throw_reversed_range(start);
                        }
                        BlockRule::Range(start, end)
                    }
                    _ => BlockRule::Address(start),
                });
            }
        }
    }
    None
}

fn parse_ip_string(value: &str, family: Option<&str>) -> Option<IpAddr> {
    let ip = value.parse::<IpAddr>().ok()?;
    if family_matches(&ip, family) {
        Some(ip)
    } else {
        None
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_new() -> i64 {
    handle_from_value(unsafe {
        np::alloc_in(
            &BLOCK_LIST,
            "net",
            BlockListState { rules: Vec::new() },
            0,
            &[],
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_net_is_block_list_handle(handle: i64) -> i32 {
    np::lifecycle(boxed_handle(handle), &BLOCK_LIST).is_ok() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_block_list_is_block_list(value: f64) -> f64 {
    js_bool(np::lifecycle(value, &BLOCK_LIST).is_ok())
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_add_address(
    handle: i64,
    address_ptr: i64,
    family_ptr: i64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_addr(handle);
        let ip = parse_ip(address_ptr, family_ptr);
        block_list_insert(owner.get(), BlockRule::Address(ip))
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_add_range(
    handle: i64,
    start_ptr: i64,
    end_ptr: i64,
    family_ptr: i64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_addr(handle);
        let start = parse_ip(start_ptr, family_ptr);
        let end = parse_ip(end_ptr, family_ptr);
        block_list_add_range_ip(owner.get(), start, end)
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_add_subnet(
    handle: i64,
    address_ptr: i64,
    prefix: f64,
    family_ptr: i64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_addr(handle);
        let ip = parse_ip(address_ptr, family_ptr);
        block_list_add_subnet_ip(owner.get(), ip, prefix)
    }
}

unsafe fn block_list_insert(handle: i64, rule: BlockRule) -> f64 {
    unsafe {
        let state = block_list(handle);
        state.rules.push(rule);
        let bytes = state.rules.capacity() * std::mem::size_of::<BlockRule>();
        np::set_external_bytes(boxed_handle(handle), &BLOCK_LIST_VTABLE, bytes);
        undefined()
    }
}

unsafe fn block_list_add_range_ip(handle: i64, start: IpAddr, end: IpAddr) -> f64 {
    unsafe {
        if compare(start, end).is_some_and(|order| order.is_gt()) {
            throw_reversed_range(start);
        }
        block_list_insert(handle, BlockRule::Range(start, end))
    }
}

unsafe fn block_list_add_subnet_ip(handle: i64, ip: IpAddr, prefix: f64) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_addr(handle);
        let max = if ip.is_ipv4() { 32.0 } else { 128.0 };
        let prefix = js_net_validate_block_list_prefix(prefix, max) as u8;
        block_list_insert(owner.get(), BlockRule::Subnet(ip, prefix))
    }
}

unsafe fn socket_address_ip(value: f64) -> Option<IpAddr> {
    if np::lifecycle(value, &SOCKET_ADDRESS).is_err() {
        return None;
    }
    Some(with_socket_address(
        handle_from_value(value).unwrap_or(0),
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        |state| state.address,
    ))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_check(
    handle: i64,
    address_ptr: i64,
    family_ptr: i64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_addr(handle);
        let Some(address) = optional_string(address_ptr) else {
            js_net_throw_invalid_address()
        };
        let family = optional_string(family_ptr);
        match checked_ip(&address, family.as_deref().unwrap_or("ipv4")) {
            Some(ip) => block_list_check_ip(owner.get(), ip),
            None => js_bool(false),
        }
    }
}

/// The address `check` is asked about. As in Node, every family but `ipv4`
/// counts as IPv6.
fn checked_ip(address: &str, family: &str) -> Option<IpAddr> {
    parse_address(address).filter(|ip| ip.is_ipv4() == family.eq_ignore_ascii_case("ipv4"))
}

unsafe fn block_list_check_ip(handle: i64, ip: IpAddr) -> f64 {
    unsafe {
        let contains = block_list(handle)
            .rules
            .iter()
            .any(|rule| rule_contains(rule, ip));
        js_bool(contains)
    }
}

unsafe fn block_list_check_boxed(receiver: f64, address: f64, family: f64) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let receiver = scope.root_nanbox(receiver);
        let address = scope.root_nanbox(address);
        let family = scope.root_nanbox(family);
        let ip = if let Some(ip) = socket_address_ip(address.get()) {
            ip
        } else {
            js_runtime_validate_string_arg(address.get(), b"address".as_ptr(), 7);
            let default_family = JsValue::from_bits(family.get().to_bits()).is_undefined();
            if !default_family {
                js_runtime_validate_string_arg(family.get(), b"family".as_ptr(), 6);
            }
            let Some(address) = crate::jsvalue_to_owned_string(address.get()) else {
                return js_bool(false);
            };
            let family = if default_family {
                "ipv4".to_owned()
            } else {
                let Some(family) = crate::jsvalue_to_owned_string(family.get()) else {
                    return js_bool(false);
                };
                family
            };
            let Some(ip) = checked_ip(&address, &family) else {
                return js_bool(false);
            };
            ip
        };
        block_list_check_ip(handle_from_value(receiver.get()).unwrap_or(0), ip)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_block_list_to_json(handle: i64) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(block_list_rules_array(handle)).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_block_list_rules(handle: i64) -> *mut ArrayHeader {
    block_list_rules_array(handle)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_block_list_from_json(handle: i64, value: f64) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let receiver = scope.root_addr(handle);
        let mut data = scope.root_nanbox(value);
        if !JsValue::from_bits(js_array_is_array(data.get()).to_bits()).to_bool() {
            if !JsValue::from_bits(data.get().to_bits()).is_any_string() {
                throw_json_data(data.get());
            }
            let text = scope.root_addr(js_get_string_pointer_unified(data.get()));
            data = scope.root_nanbox(f64::from_bits(
                js_json_parse(text.get() as *const StringHeader).bits(),
            ));
            if !JsValue::from_bits(js_array_is_array(data.get()).to_bits()).to_bool() {
                throw_json_data(data.get());
            }
        }
        // Array.isArray includes proxies, lazy JSON arrays and Array subclasses.
        // Use the existing boxed property path, never cast their carrier to an
        // ArrayHeader. Every receiver/key is rooted across getters and allocation.
        let length_key = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string("length").as_raw()).bits(),
        ));
        let length = || {
            let value = JsValue::from_bits(
                js_object_get_property_key(data.get(), length_key.get()).to_bits(),
            );
            value.to_number() as u32
        };
        let element = |index: u32| js_object_get_property_key(data.get(), index as f64);
        let mut index = 0;
        while index < length() {
            if !JsValue::from_bits(element(index).to_bits()).is_any_string() {
                throw_json_data(data.get());
            }
            index += 1;
        }
        // Node validates input before checking its private receiver brand. Once
        // admitted, rules append in order, and an invalid later rule leaves earlier
        // insertions visible; element-type rejection above leaves state untouched.
        block_list(receiver.get());
        let mut index = 0;
        while index < length() {
            let value = scope.root_nanbox(element(index));
            if let Some(text) = JsValue::from_bits(value.get().to_bits()).to_owned_string()
                && let Some(rule) = parse_rule_string(&text)
            {
                block_list_insert(receiver.get(), rule);
            }
            index += 1;
        }
        undefined()
    }
}

unsafe fn throw_json_data(value: f64) -> ! {
    unsafe {
        let received = JsValue::from_bits(js_runtime_describe_received(value).to_bits())
            .to_owned_string()
            .unwrap_or_default();
        perry_ffi::throw_with_code(
            &format!(
                "The \"data\" argument must be of type string or an instance of string[]. Received {received}"
            ),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        )
    }
}

fn socket_address_new(address: IpAddr, port: u16, flowlabel: u32) -> f64 {
    unsafe {
        np::alloc_in(
            &SOCKET_ADDRESS,
            "net",
            SocketAddressState {
                address,
                port,
                flowlabel,
            },
            0,
            &[],
        )
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_socket_address_new(options: f64) -> i64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        js_net_validate_socket_address_options(options.get());
        // Destructure once, in Node's order, before validating any field. Each
        // getter may allocate, so retain raw values in moving-GC-aware roots.
        let family = scope
            .root_nanbox(get_object_value_field(options.get(), "family").unwrap_or_else(undefined));
        let address = scope.root_nanbox(
            get_object_value_field(options.get(), "address").unwrap_or_else(undefined),
        );
        let port = scope
            .root_nanbox(get_object_value_field(options.get(), "port").unwrap_or_else(undefined));
        let flowlabel = scope.root_nanbox(
            get_object_value_field(options.get(), "flowlabel").unwrap_or_else(undefined),
        );
        let family_text = jsvalue_to_owned_string(family.get());
        // Node chooses the default BEFORE lowercasing the family.
        let default_address = if JsValue::from_bits(family.get().to_bits()).is_undefined()
            || family_text.as_deref() == Some("ipv4")
        {
            "127.0.0.1"
        } else {
            "::"
        };
        let ipv6 = js_net_validate_socket_address_family(family.get()) != 0;
        let address_text = if JsValue::from_bits(address.get().to_bits()).is_undefined() {
            default_address.to_owned()
        } else {
            js_runtime_validate_string_arg(address.get(), b"options.address".as_ptr(), 15);
            jsvalue_to_owned_string(address.get()).unwrap()
        };
        // Keep the existing numeric/string port acceptance without rereading it.
        let port_value = JsValue::from_bits(port.get().to_bits());
        let port = if port_value.is_number() {
            port_value.to_number()
        } else {
            jsvalue_to_owned_string(port.get())
                .and_then(|text| text.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        js_net_validate_listen_port(port);
        let flowlabel = js_net_validate_socket_address_flowlabel(flowlabel.get());
        let Some(ip) = parse_address(&address_text) else {
            js_net_throw_invalid_address()
        };
        if ip.is_ipv6() != ipv6 {
            js_net_throw_invalid_address();
        }
        handle_from_value(socket_address_new(ip, port as u16, flowlabel)).unwrap_or(0)
    }
}

// Check the boxed JS value before touching its payload; numbers must never
// be converted into addresses. This shares the family/lifecycle admission
// used by BlockList without changing the internal raw-handle ABI.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_is_socket_address(value: f64) -> f64 {
    js_bool(np::lifecycle(value, &SOCKET_ADDRESS).is_ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_net_is_socket_address_handle(handle: i64) -> i32 {
    np::lifecycle(boxed_handle(handle), &SOCKET_ADDRESS).is_ok() as i32
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_socket_address_parse(input_ptr: i64) -> f64 {
    unsafe {
        let Some(input) = string_from_header_i64(input_ptr) else {
            return undefined();
        };
        let parsed = if let Some(rest) = input.strip_prefix('[') {
            let Some((addr, port_part)) = rest.split_once("]:") else {
                return undefined();
            };
            let Ok(ip) = addr.parse::<Ipv6Addr>() else {
                return undefined();
            };
            port_part
                .parse::<u16>()
                .ok()
                .map(|port| (IpAddr::V6(ip), port))
        } else {
            let Some((addr, port_part)) = input.rsplit_once(':') else {
                return undefined();
            };
            if addr.contains(':') {
                return undefined();
            }
            let Ok(ip) = addr.parse::<Ipv4Addr>() else {
                return undefined();
            };
            port_part
                .parse::<u16>()
                .ok()
                .map(|port| (IpAddr::V4(ip), port))
        };
        match parsed {
            Some((ip, port)) => {
                let port = if port == 80 { 0 } else { port };
                socket_address_new(ip, port, 0)
            }
            None => undefined(),
        }
    }
}

fn with_socket_address<T>(handle: i64, _default: T, f: impl FnOnce(&SocketAddressState) -> T) -> T {
    let state =
        unsafe { np::payload_mut::<SocketAddressState>(boxed_handle(handle), &SOCKET_ADDRESS) }
            .unwrap_or_else(throw_miss);
    f(state)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_get_address(handle: i64) -> *mut StringHeader {
    alloc_string(&with_socket_address(handle, String::new(), |s| {
        s.address.to_string()
    }))
    .as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_get_family(handle: i64) -> *mut StringHeader {
    let family = with_socket_address(handle, "ipv4", |s| {
        if s.address.is_ipv6() { "ipv6" } else { "ipv4" }
    });
    alloc_string(family).as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_get_port(handle: i64) -> f64 {
    with_socket_address(handle, 0, |s| s.port) as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_get_flowlabel(handle: i64) -> f64 {
    with_socket_address(handle, 0, |s| s.flowlabel) as f64
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_net_socket_address_parse_value(input: f64) -> f64 {
    unsafe {
        unsafe extern "C" {
            fn js_net_validate_socket_address_parse_input(input: f64) -> i64;
        }
        js_net_socket_address_parse(js_net_validate_socket_address_parse_input(input))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_socket_address_to_json(handle: i64) -> f64 {
    let state = with_socket_address(handle, None, |s| Some(s.clone())).unwrap();
    let scope = TransientRootScope::enter();
    let address = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string(&state.address.to_string()).as_raw()).bits(),
    ));
    let family = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(
            alloc_string(if state.address.is_ipv6() {
                "ipv6"
            } else {
                "ipv4"
            })
            .as_raw(),
        )
        .bits(),
    ));

    let object = scope.root_addr(perry_ffi::runtime_layouts::RECORD_F20_0.alloc_record() as i64);
    for (i, value) in [
        address.get(),
        state.port as f64,
        family.get(),
        state.flowlabel as f64,
    ]
    .into_iter()
    .enumerate()
    {
        unsafe {
            perry_ffi::js_object_set_field(
                object.get() as *mut perry_ffi::ObjectHeader,
                i as u32,
                JsValue::from_bits(value.to_bits()),
            );
        }
    }
    boxed_handle(object.get())
}

#[cfg(test)]
mod tests {
    use super::{BlockRule, rule_contains};

    fn contains(rule: BlockRule, ip: &str) -> bool {
        rule_contains(&rule, ip.parse().unwrap())
    }

    #[test]
    fn a_rule_of_one_family_holds_for_the_mapped_address_of_the_other() {
        let ip = |text: &str| text.parse().unwrap();
        for (rule, address, expected) in [
            (BlockRule::Address(ip("1.2.3.4")), "::ffff:1.2.3.4", true),
            (BlockRule::Address(ip("::ffff:1.2.3.4")), "1.2.3.4", true),
            (BlockRule::Address(ip("1.2.3.4")), "::1.2.3.4", false),
            (BlockRule::Subnet(ip("1.2.3.0"), 24), "::ffff:1.2.3.9", true),
            (BlockRule::Subnet(ip("0.0.0.0"), 0), "::1", false),
            (BlockRule::Subnet(ip("::"), 0), "1.2.3.4", true),
            (
                BlockRule::Subnet(ip("::ffff:1.2.3.0"), 120),
                "1.2.4.0",
                false,
            ),
            (
                BlockRule::Range(ip("1.2.3.4"), ip("1.2.3.9")),
                "::ffff:1.2.3.5",
                true,
            ),
            (BlockRule::Range(ip("1.2.3.4"), ip("1.2.3.9")), "::1", false),
            (
                BlockRule::Range(ip("::1"), ip("2001:db8::")),
                "1.2.3.4",
                false,
            ),
            (
                BlockRule::Range(ip("::1"), ip("2001:db8::")),
                "::ffff:1.2.3.4",
                true,
            ),
        ] {
            assert_eq!(contains(rule.clone(), address), expected, "{address}");
        }
    }
}
