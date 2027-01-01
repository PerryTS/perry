//! #4973: util.inherits-era construction over native-module classes.
//!
//! The classic pre-class Node subclass pattern constructs through an
//! explicit-`this` parent call:
//!
//! ```js
//! function testServer() {
//!   http.Server.call(this, () => {});
//!   this.on('connection', ...);
//! }
//! Object.setPrototypeOf(testServer.prototype, http.Server.prototype);
//! const server = new testServer();
//! server.listen(0, cb);
//! ```
//!
//! HTTP and HTTPS initialize the receiver through the extension's constructor
//! dispatch. Handle-backed classes such as Agent still need forwarding.
//!
//! Storage: `ObjectMeta.native_state` names a traced two-slot alias record
//! (forwarding value, composite flag). A runtime stream keeps that same record
//! in its NativeAlias slot. The forwarding value may be a small native handle
//! or an ordinary payload-backed response. These are child edges, never roots;
//! the alias, target, listeners and captured receiver can die as one cycle.

use crate::value::JSValue;

/// The heap address that `value` names, 0 for any other value. A word with no
/// tag is a Number, also when its bits look like an address.
fn object_addr_of(value: f64) -> usize {
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return 0;
    }
    let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    if crate::value::addr_class::is_above_handle_band(addr) {
        addr
    } else {
        0
    }
}

/// `object_addr_of`, narrowed to a real heap object that is not a closure —
/// the only receivers an explicit-`this` construction can alias.
fn plain_object_addr_of(value: f64) -> Option<usize> {
    let addr = object_addr_of(value);
    (addr != 0
        && super::is_valid_obj_ptr(addr as *const u8)
        && !crate::closure::is_closure_ptr(addr))
    .then_some(addr)
}

/// A native-this alias is one traced two-slot record: forwarding value and
/// composite-dispatch boolean. Both small handles and ordinary payload owners
/// use this encoding. Unlike an id word, it can retain a payload owner without
/// making the owner a global root. Stream records have their own fixed layout.
const ALIAS_SLOTS: u32 = 2;

#[inline]
fn decode_alias_word(word: u64) -> Option<(f64, bool)> {
    if !crate::native_payload::is_payload_state_word(word) {
        return None;
    }
    let addr = (word & crate::value::POINTER_MASK) as usize;
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let record = addr as *const crate::array::ArrayHeader;
    unsafe {
        if (*record).length != ALIAS_SLOTS {
            return None;
        }
        let slots = crate::array::array_elements_ptr(record);
        Some((
            f64::from_bits(*slots),
            *slots.add(1) == crate::value::TAG_TRUE,
        ))
    }
}

#[inline]
pub(crate) fn is_alias_word(word: u64) -> bool {
    decode_alias_word(word).is_some()
}

/// The alias an object carries, read from the object itself: its
/// `native_state` word, or, when the runtime also keeps stream state for the
/// object, the alias slot of that state record (`node_stream::state_record`;
/// one word, one owner).
///
/// # Safety
/// `obj` must be a live `GC_TYPE_OBJECT` header (the caller has classified
/// it).
#[inline]
pub(crate) unsafe fn object_alias(obj: *const super::ObjectHeader) -> Option<(f64, bool)> {
    // A1_UNPROVEN: record-first: caller classification (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() {
        return None;
    }
    let word = (*meta).native_state;
    decode_alias_word(word)
        .or_else(|| decode_alias_word(crate::stream_hooks::record_alias_word(word)))
}

/// Look up the forwarding handle for an arbitrary receiver, and whether to
/// dispatch it through the composite dispatcher. None for anything that is not a live ordinary object carrying
/// an alias.
pub(crate) fn alias_handle_for_object(receiver: f64) -> Option<(f64, bool)> {
    let header = crate::value::addr_class::pointer_value_header(receiver.to_bits())?;
    let addr = (receiver.to_bits() & crate::value::POINTER_MASK) as usize;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    unsafe { object_alias(addr as *const super::ObjectHeader) }
}

/// The native value an instance forwards to (`class X extends http.Agent`),
/// `undefined` for any other value.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_this_alias(value: f64) -> f64 {
    alias_handle_for_object(value).map_or(
        f64::from_bits(crate::value::TAG_UNDEFINED),
        |(native, _)| native,
    )
}

/// #10454: native classes whose explicit-`this` construction
/// (`Base.call(this, …)`, `super(…)`) must run the constructor through the
/// http dispatcher up front instead of the ordinary call of the bound
/// export. `https` has no distinct `ServerResponse` in Node. `Agent` joins
/// them: `class HttpAgent extends http.Agent` (agentkeepalive, proxy agents)
/// reaches `super(options)` with the bound export as its parent, and the
/// ordinary call built a handle that `new` then returned in place of the
/// subclass instance, so the subclass lost its own prototype and fields.
fn is_construct_before_call_native_class(module: &str, method: &str) -> bool {
    (module == "http"
        && matches!(
            method,
            "ClientRequest" | "ServerResponse" | "OutgoingMessage" | "IncomingMessage"
        ))
        || (matches!(module, "http" | "https") && method == "Agent")
}

/// Alias `this_arg` to `result` using one traced record on the receiver, when
/// `result` is a NaN-boxed native forwarding value and
/// `this_arg` is a real heap object (not a closure, not another handle).
pub(crate) fn register_this_to_handle_alias(this_arg: f64, result: f64, composite: bool) {
    let result_jv = JSValue::from_bits(result.to_bits());
    if !result_jv.is_reference() {
        return;
    }
    let Some(obj_addr) = plain_object_addr_of(this_arg) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(obj_addr as *mut super::ObjectHeader);
    let result = scope.root_nanbox_f64(result);
    // A1_UNPROVEN: plain_object_addr_of(this_arg): a JS value (kind-A/B question for S0b-S0e).
    object.with_mut_ptr(|obj: *mut super::ObjectHeader| unsafe {
        super::object_meta_ensure(
            crate::meta_obj_runtime_born!(obj),
            super::MetaReason::NativeThisAlias,
        )
    });
    let record = crate::array::js_array_alloc_with_length_exact(ALIAS_SLOTS);
    let record = scope.root_raw_mut_ptr(record);
    record.with_mut_ptr(|r| {
        crate::array::js_array_set_f64(r, 0, result.get_nanbox_f64());
        crate::array::js_array_set_f64(
            r,
            1,
            f64::from_bits(if composite {
                crate::value::TAG_TRUE
            } else {
                crate::value::TAG_FALSE
            }),
        );
    });
    let installed = object.with_mut_ptr(|obj: *mut super::ObjectHeader| unsafe {
        // A1_UNPROVEN: record-first: this_arg heap object (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        let word = (*meta).native_state;
        let alias = record
            .with_mut_ptr(|r: *mut crate::array::ArrayHeader| {
                crate::value::js_nanbox_pointer(r as i64)
            })
            .to_bits();
        if crate::stream_hooks::store_record_alias_word(word, alias) {
            return true;
        }
        if word != 0 && !is_alias_word(word) {
            return false;
        }
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).native_state));
        (*meta).native_state = alias;
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            &(*meta).native_state as *const _ as usize,
            alias,
        );
        true
    });
    if !installed {
        return;
    }
    // Alias installation changes the receiver kind and therefore its shape.
    // Pre-alias absence entries cannot survive construction (#11725). Own
    // ordinary slots remain describable; undefined still forwards natively.
    object.with_mut_ptr(|obj: *mut super::ObjectHeader| unsafe {
        // A1_UNPROVEN: record-first: this_arg heap object (kind-A/B question for S0f).
        (*crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _))).flags |=
            super::OBJECT_META_FLAG_NATIVE_ALIAS;
        super::shapes::restamp_object_proto_id(obj);
    });
}

/// Initialize a native HTTP class on an explicit receiver.
/// Shared by the explicit-`this` call path (`Base.call(this, req)`, below)
/// and `super()`'s dynamic-parent path (`js_fetch_or_value_super`, for
/// `class X extends http.ServerResponse` in any heritage shape — http
/// classes are never recognized at HIR-lowering time). Both must construct
/// here rather than invoke the bound export: that ordinary call builds a
/// handle and drops it (#10454).
pub(crate) fn construct_aliased_native_class(
    module: &str,
    method: &str,
    this_val: f64,
    args: &[f64],
) -> Option<f64> {
    let module = super::native_module::normalize_native_module_alias(module);
    if !(matches!(module, "http" | "https") && method == "Server")
        && !is_construct_before_call_native_class(module, method)
    {
        return None;
    }
    plain_object_addr_of(this_val)?;
    Some(unsafe { construct_native_http_class_with_this(module, method, this_val, args) })
}

/// #10454: `http.ServerResponse.call(this, req)` / `.apply(this, [req])` —
/// light-my-request's `lib/response.js` shape. Called from the
/// `Function.prototype.call` / `.apply` arms BEFORE the ordinary call.
///
/// # Safety
/// `rest_ptr`/`rest_len` must describe a valid NaN-boxed argument slice (the
/// arguments after the explicit `this`).
pub(crate) unsafe fn maybe_construct_http_class_with_this(
    callee: f64,
    this_arg: f64,
    rest_ptr: *const f64,
    rest_len: usize,
) -> Option<f64> {
    let (module, method) = super::native_module::bound_native_callable_module_and_method(callee)?;
    let args: &[f64] = if rest_ptr.is_null() || rest_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(rest_ptr, rest_len)
    };
    if matches!(module.as_str(), "http" | "https") && method == "Server" {
        return Some(construct_native_http_class_with_this(
            &module, "Server", this_arg, args,
        ));
    }
    construct_aliased_native_class(&module, &method, this_arg, args)
        .map(|_| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Run the node:stream subclass-init shim for the base named `method`
/// (`Readable`/`Writable`/`Duplex`/`Transform`/`PassThrough`/`Stream`) on
/// `this`, mutating it in place. Shared by `super()`'s dynamic-parent path
/// (`js_fetch_or_value_super`, #10448/#10798) and the explicit-`this`
/// `Base.call(this, opts)` path below (#10454), so every construction shape
/// installs the identical surface. False when `method` is no stream base.
///
/// The node_stream shims are reached through the stream bucket's install
/// (`js_nm_install_stream`), never directly: this runs on the always-linked
/// `Function.prototype.call`/`.apply` path, and a direct call would link all of
/// node_stream into every program. A stream base callee only exists in a
/// program that imports `stream`, which emits that install.
pub(crate) fn run_node_stream_subclass_init(method: &str, this: f64, opts: f64) -> bool {
    super::native_module_registry::nm_stream_subclass_init(method, this, opts)
}

/// The stream bucket's subclass-init entry, installed by `js_nm_install_stream`.
pub(crate) fn node_stream_subclass_init(method: &str, this: f64, opts: f64) -> bool {
    use crate::node_stream as ns;
    match method {
        "Readable" => ns::js_node_stream_readable_subclass_init(this, opts),
        "Writable" => ns::js_node_stream_writable_subclass_init(this, opts),
        "Duplex" => ns::js_node_stream_duplex_subclass_init(this, opts),
        "Transform" => ns::js_node_stream_transform_subclass_init(this, opts),
        "PassThrough" => ns::js_node_stream_passthrough_subclass_init(this, opts),
        "Stream" => ns::js_node_stream_legacy_subclass_init(this),
        _ => return false,
    };
    true
}

/// `StringDecoder.call(this, encoding)`: the decoder goes onto `this_arg`, as
/// `super(encoding)` does.
pub(crate) unsafe fn init_string_decoder_with_this(
    callee: f64,
    this_arg: f64,
    args: &[f64],
) -> Option<f64> {
    let (module, method) = super::native_module::bound_native_callable_module_and_method(callee)?;
    if module != "string_decoder" || method != "StringDecoder" {
        return None;
    }
    plain_object_addr_of(this_arg)?;
    let init = crate::value::JS_NATIVE_SUBCLASS_INIT.load(std::sync::atomic::Ordering::SeqCst);
    if init.is_null() {
        return None;
    }
    let init: crate::value::JsNativeSubclassInitFn = std::mem::transmute(init);
    init(
        module.as_ptr(),
        module.len(),
        method.as_ptr(),
        method.len(),
        this_arg,
        args.as_ptr(),
        args.len(),
    );
    Some(f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// #10454: `util.inherits(Fn, Readable)` + `Readable.call(this, opts)` — the
/// pre-class stream subclass shape (light-my-request's `lib/request.js`).
/// Stream bases are not handle factories: their surface is installed as own
/// properties on the instance, so there is no handle to alias `this` to. The
/// ordinary call built a fresh, unrelated stream and discarded it, leaving
/// `this` with no `push`/`pipe`. Run the same subclass-init shim `super()`
/// uses directly on the explicit `this` instead.
///
/// Called from the `Function.prototype.call` / `.apply` arms BEFORE the
/// ordinary call; returns `None` (caller proceeds as before) for every other
/// callee or a `this` that is not a plain heap object.
///
/// # Safety
/// `rest_ptr`/`rest_len` must describe a valid NaN-boxed argument slice (the
/// arguments after the explicit `this`, i.e. `opts`).
pub(crate) unsafe fn maybe_run_stream_subclass_init_via_this(
    callee: f64,
    this_arg: f64,
    rest_ptr: *const f64,
    rest_len: usize,
) -> Option<f64> {
    let (module, method) = super::native_module::bound_native_callable_module_and_method(callee)?;
    if super::native_module::normalize_native_module_alias(&module) != "stream" {
        return None;
    }
    plain_object_addr_of(this_arg)?;
    if !matches!(
        method.as_str(),
        "Readable" | "Writable" | "Duplex" | "Transform" | "PassThrough" | "Stream"
    ) {
        return None;
    }
    let args = if rest_len == 0 || rest_ptr.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(rest_ptr, rest_len)
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(callee);
    let receiver = scope.root_nanbox_f64(this_arg);
    let arguments = scope.root_nanbox_f64_slice(args);
    // Node's stream constructors allocate a fresh instance when called on
    // an object outside their prototype chain. Stream itself is the legacy
    // EventEmitter initializer, which initializes any object in place.
    // @@hasInstance can run code, so retain and refresh all call operands.
    let fresh = method != "Stream"
        && super::js_instanceof_dynamic(receiver.get_nanbox_f64(), callee.get_nanbox_f64())
            .to_bits()
            != crate::value::TAG_TRUE;
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arguments);
    if fresh {
        return Some(crate::closure::native_call_value_this(
            callee.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        ));
    }
    let opts = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    run_node_stream_subclass_init(&method, receiver.get_nanbox_f64(), opts)
        .then(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Look through the alias when a by-name read on the receiver missed.
pub(crate) fn alias_forward_property_read(receiver: f64, key: &str) -> Option<f64> {
    let (handle_val, composite) = alias_handle_for_object(receiver)?;
    let handle = (handle_val.to_bits() & crate::value::POINTER_MASK) as i64;
    let dispatch = if composite {
        super::class_handles::handle_property_dispatch()?
    } else {
        super::class_handles::handle_property_dispatch_primary()?
    };
    let value = unsafe { dispatch(handle, key.as_ptr(), key.len()) };
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        None
    } else {
        Some(value)
    }
}

/// Is `method_name` no method of the handle `receiver` forwards to?
pub(crate) fn alias_lacks_method(receiver: f64, method_name: &str) -> bool {
    alias_handle_for_object(receiver).is_some_and(|(handle, _)| {
        let handle = (handle.to_bits() & crate::value::POINTER_MASK) as i64;
        unsafe { super::class_handles::handle_lacks_method(handle, method_name) }
    })
}

/// Preserve the receiver for chainable methods that return the aliased value.
/// `HANDLE_METHOD_NOT_RUN` when the native object ran no method of that name.
pub(crate) fn alias_forward_method_call(
    receiver: f64,
    method_name: &str,
    args: &[f64],
) -> Option<f64> {
    let (handle_val, composite) = alias_handle_for_object(receiver)?;
    // Keep the dispatcher chosen by the native class at construction.
    let dispatch = if composite {
        super::class_handles::handle_method_dispatch()
    } else {
        super::class_handles::handle_method_dispatch_primary()
    }?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let target = handle_val.to_bits() & crate::value::POINTER_MASK;
    let result = unsafe {
        dispatch(
            target as i64,
            method_name.as_ptr(),
            method_name.len(),
            args.as_ptr(),
            args.len(),
        )
    };
    Some(
        if JSValue::from_bits(result.to_bits()).is_reference()
            && result.to_bits() & crate::value::POINTER_MASK == target
        {
            receiver.get_nanbox_f64()
        } else {
            result
        },
    )
}

/// The request behind an instance of a program's subclass of
/// `http.ClientRequest`.
pub(super) fn client_request_of(receiver: f64) -> Option<f64> {
    const CLIENT_REQUEST: u8 = 3;
    let (handle, _) = alias_handle_for_object(receiver)?;
    let probe = super::class_registry::http_client_handle_kind_probe()?;
    // SAFETY: the probe only looks the id up.
    let kind = unsafe { probe((handle.to_bits() & crate::value::POINTER_MASK) as i64) };
    (kind == CLIENT_REQUEST).then_some(handle)
}

/// An emitter method on an instance of a program's subclass of
/// `http.ClientRequest`: the listeners are those of the request behind it.
pub(crate) fn on_client_request(receiver: f64, method: &str, args: &[f64]) -> Option<f64> {
    let handle = client_request_of(receiver)?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    // The whole method call: some of these the request inherits.
    // SAFETY: live values, which the call roots.
    let result = unsafe {
        super::js_native_call_method(
            handle,
            method.as_ptr().cast(),
            method.len(),
            args.as_ptr(),
            args.len(),
        )
    };
    Some(if result.to_bits() == handle.to_bits() {
        receiver.get_nanbox_f64()
    } else {
        result
    })
}

/// The receiver a prototype method dispatches on: a live server's numeric
/// handle, or a heap object carrying a native response or request payload.
pub(super) fn native_receiver(receiver: f64) -> Option<f64> {
    let v = JSValue::from_bits(receiver.to_bits());
    if v.is_handle() {
        return Some(receiver);
    }
    // An instance of a program's subclass of `ClientRequest`.
    if let Some((handle, _)) = alias_handle_for_object(receiver) {
        return Some(handle);
    }
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(receiver)?;
    // SAFETY: a live ordinary object.
    let attached = unsafe { crate::native_payload::payload_cell_of_object(obj) }.is_some();
    (attached
        || response_state_without_payload(obj).is_some()
        || crate::node_stream::js_node_http_request_lean_flags(receiver).to_bits()
            != crate::value::TAG_UNDEFINED)
        .then_some(receiver)
}

/// The caller already ruled out an attached payload on this live receiver.
pub(super) fn response_state_without_payload(obj: *mut crate::ObjectHeader) -> Option<u64> {
    crate::node_stream::response_own_state(obj)
        .filter(|bits| !matches!(*bits, crate::value::TAG_HOLE | crate::value::TAG_UNDEFINED))
}

type ConstructHttp = unsafe fn(&str, &str, f64, &[f64]) -> f64;
static CONSTRUCT_HTTP: crate::feature_hooks::Hook<ConstructHttp> =
    crate::feature_hooks::Hook::empty();

/// Called with the HTTP extension's dispatcher, without which no native HTTP
/// class has a constructor to run.
pub(crate) fn install_native_http_construct() {
    CONSTRUCT_HTTP.set(construct_registered_http_class);
}

unsafe fn construct_native_http_class_with_this(
    module: &str,
    method: &str,
    this_val: f64,
    args: &[f64],
) -> f64 {
    match CONSTRUCT_HTTP.peek() {
        Some(construct) => construct(module, method, this_val, args),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// Run the registered extension constructor with a rooted receiver.
unsafe fn construct_registered_http_class(
    module: &str,
    method: &str,
    this_val: f64,
    args: &[f64],
) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let ptr = crate::value::JS_NATIVE_HTTP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return undefined;
    }
    let dispatch: unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const f64,
        usize,
    ) -> f64 = std::mem::transmute(ptr);
    // Trim trailing undefined padding so the dispatcher's arg
    // classification sees the same arity the source call had.
    let mut len = args.len();
    while len > 0 && args[len - 1].to_bits() == crate::value::TAG_UNDEFINED {
        len -= 1;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_root = scope.root_nanbox_f64(this_val);
    if matches!(module, "http" | "https") && method == "Server" {
        let with_this = [
            this_root.get_nanbox_f64(),
            args.first().copied().unwrap_or(undefined),
            args.get(1).copied().unwrap_or(undefined),
        ];
        let op = b"#Server.call";
        return dispatch(
            module.as_ptr(),
            module.len(),
            op.as_ptr(),
            op.len(),
            with_this.as_ptr(),
            with_this.len(),
        );
    }
    if matches!(
        method,
        "ServerResponse" | "OutgoingMessage" | "IncomingMessage"
    ) {
        // node's `ServerResponse.call(this, req)` initializes `this`: the
        // native response is attached to `this` itself and node's fields are
        // stored on it (`node_http_prototypes::js_node_http_server_response_init`),
        // so there is one object, as in node, and no alias.
        // `OutgoingMessage.call(this)` likewise stores the message's fields
        // on `this` (`js_node_http_outgoing_message_init`); it has no native
        // state of its own.
        let mut with_this = Vec::with_capacity(len + 1);
        with_this.push(this_root.get_nanbox_f64());
        with_this.extend_from_slice(&args[..len]);
        let attach = match method {
            "ServerResponse" => "#ServerResponse.call",
            "IncomingMessage" => "#IncomingMessage.call",
            _ => "#OutgoingMessage.call",
        };
        dispatch(
            module.as_ptr(),
            module.len(),
            attach.as_ptr(),
            attach.len(),
            with_this.as_ptr(),
            with_this.len(),
        );
        return this_root.get_nanbox_f64();
    }
    // The listeners of an Agent go on the instance, once it is an emitter.
    let op = if method == "Agent" {
        "#Agent.new"
    } else {
        method
    };
    let result = dispatch(
        module.as_ptr(),
        module.len(),
        op.as_ptr(),
        op.len(),
        args.as_ptr(),
        len,
    );
    let result = scope.root_nanbox_f64(result);
    // The properties of a client request are the extension's.
    let composite = method == "ClientRequest";
    register_this_to_handle_alias(
        this_root.get_nanbox_f64(),
        result.get_nanbox_f64(),
        composite,
    );
    if method == "Agent" {
        crate::node_stream::init_event_emitter_state(this_root.get_nanbox_f64());
        install_agent_fields(&scope, this_root.get_nanbox_f64());
        listen_on_agent(module, this_root.get_nanbox_f64());
    }
    result.get_nanbox_f64()
}

/// Give `agent` the listeners Node's `Agent` constructor adds, through its own
/// `on`. The HTTP extension has them; without it there are no requests either.
pub(crate) unsafe fn listen_on_agent(module: &str, agent: f64) {
    let ptr = crate::value::JS_NATIVE_HTTP_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return;
    }
    let dispatch: unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const f64,
        usize,
    ) -> f64 = std::mem::transmute(ptr);
    let op = "#Agent.listen";
    dispatch(
        module.as_ptr(),
        module.len(),
        op.as_ptr(),
        op.len(),
        &agent,
        1,
    );
}

/// What Node's `Agent` constructor stores on `this`, in its order.
const AGENT_FIELDS: [&str; 16] = [
    "options",
    "defaultPort",
    "protocol",
    "requests",
    "sockets",
    "freeSockets",
    "keepAliveMsecs",
    "keepAlive",
    "maxSockets",
    "maxFreeSockets",
    "scheduling",
    "maxTotalSockets",
    "totalSocketCount",
    "agentKeepAliveTimeoutBuffer",
    "maxCachedSessions",
    "_sessionCache",
];

/// Store the native agent's fields on the instance, as Node's constructor does.
/// An alias answers for its own object only, so an object that inherits from
/// the instance finds its pool through these. The lists and `options` are the
/// native agent's own objects.
unsafe fn install_agent_fields(scope: &crate::gc::RuntimeHandleScope, this_val: f64) {
    let this = scope.root_nanbox_f64(this_val);
    for name in AGENT_FIELDS {
        // An http.Agent has no session cache.
        let Some(value) = alias_forward_property_read(this.get_nanbox_f64(), name) else {
            continue;
        };
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = scope.root_string_ptr(key);
        key.with_const_ptr::<crate::string::StringHeader, _>(|key| {
            crate::object::js_object_set_field_by_name(
                (this.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK)
                    as *mut crate::object::ObjectHeader,
                key,
                value.get_nanbox_f64(),
            )
        });
    }
}

unsafe fn construct_native_server_with_this(module: &str, this_val: f64, a0: f64, a1: f64) -> f64 {
    construct_native_http_class_with_this(module, "Server", this_val, &[a0, a1])
}

/// Initialize an HTTP server on the HIR-supplied receiver.
///
/// # Safety
/// FFI entry from generated code; args are NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_server_construct_with_this(
    this_val: f64,
    a0: f64,
    a1: f64,
) -> f64 {
    construct_native_server_with_this("http", this_val, a0, a1)
}

/// #4973: `https.Server.call(this, ...)` twin of the above.
///
/// # Safety
/// FFI entry from generated code; args are NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_server_construct_with_this(
    this_val: f64,
    a0: f64,
    a1: f64,
) -> f64 {
    construct_native_server_with_this("https", this_val, a0, a1)
}

/// Keepalive anchors: the auto-optimize whole-program LLVM rebuild
/// dead-strips `#[unsafe(no_mangle)]` fns referenced only from generated `.o`
/// files. See the `KEEP_JS_FUNCTION_BIND` precedent in closure/dispatch.rs.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_HTTP_SERVER_CONSTRUCT_WITH_THIS: unsafe extern "C" fn(f64, f64, f64) -> f64 =
    js_http_server_construct_with_this;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_HTTPS_SERVER_CONSTRUCT_WITH_THIS: unsafe extern "C" fn(f64, f64, f64) -> f64 =
    js_https_server_construct_with_this;

#[cfg(test)]
mod tests;
