//! What a folded builtin-method node is a call of.
//!
//! HIR folds `m.get(k)`, `s.has(v)`, `a.push(x)` on a proven receiver into
//! dedicated nodes (`Expr::MapGet`, `Expr::SetHas`, `Expr::ArrayPush`, ...).
//! A user can still shadow the method with an own property or a modified
//! prototype (#10943), and the compiled code then runs that method, so each
//! node in [`folded_call`] IS the call `receiver.method(...args)`: codegen
//! guards it and wpfacts models it from this one table.

use crate::Expr;

/// Where a folded node's receiver comes from.
pub enum Receiver<'a> {
    /// A receiver expression, which may be effectful and is therefore
    /// materialised once.
    Expr(&'a Expr),
    /// A local the fold captured. Re-reading a local is free and cannot be
    /// observed, so it needs no materialisation.
    Local(u32),
}

pub struct FoldedCall<'a> {
    pub receiver: Receiver<'a>,
    /// The name a user property would have to carry to shadow this call.
    pub method: &'static str,
    pub args: Vec<&'a Expr>,
}

/// The identity of a by-name method site, shared by the whole-program facts
/// (which judge the site) and codegen (which asks for the verdict).
///
/// A call the HIR keeps as `Call { callee: PropertyGet }` is named by its
/// callee read's offset ([`Site::Callee`]). A folded node carries no source
/// offset of its own, so it is named by its receiver: the local it reads
/// ([`Site::Local`]; a local's value set is one node, so every `a.m()` on
/// the same local has the same verdict) or the receiver expression's offset
/// ([`Site::Recv`]). The method name completes the key on both sides. The
/// kinds never share a key (a member chain `x.m().m()` starts its callee
/// read and its receiver at one offset), and the facts hold a verdict for a
/// key only when every site recorded under it has that verdict.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Site {
    /// The byte offset of the callee `PropertyGet` of an unfolded call.
    Callee(u32),
    /// The byte offset of a folded node's receiver expression.
    Recv(u32),
    /// The local a folded node's receiver reads.
    Local(u32),
}

/// A method site's receiver holds only typed arrays the realm bore, at
/// every copy of the site (wpfacts `method_sites`).
pub const SITE_TYPED_ARRAY: u16 = 1;

/// A method site's receiver holds only Array exotic objects and the member
/// it names is the realm's `Array.prototype` built-in on each of them, at
/// every copy of the site: the solver's `NativeMember` verdict over the
/// Array family (wpfacts `method_sites`).
pub const SITE_ARRAY_MEMBER: u16 = 2;

/// [`SITE_ARRAY_MEMBER`] over the receiver values that are not `null` or
/// `undefined`: a call through the site runs the realm's `Array.prototype`
/// built-in, or throws a TypeError at the member read (GetValue on a
/// nullish base, ECMA-262 13.3.2.1), before its argument list is evaluated
/// (13.3.6.1). It runs no other code with its arguments. The receiver may be
/// nullish, so no dispatch may rely on it (wpfacts `method_sites`).
pub const SITE_ARRAY_MEMBER_OR_NULLISH: u16 = 128;

/// [`SITE_ARRAY_MEMBER_OR_NULLISH`] over the `Map` family: every receiver
/// value is `null`, `undefined` or a realm-born Map whose member is the
/// realm's `Map.prototype` built-in. Beside [`SITE_MAP`] no receiver is
/// nullish.
pub const SITE_MAP_MEMBER_OR_NULLISH: u16 = 512;

/// [`SITE_MAP_MEMBER_OR_NULLISH`] for `Set` (beside [`SITE_SET`]).
pub const SITE_SET_MEMBER_OR_NULLISH: u16 = 1024;

/// Every receiver value is a primitive string and the member is the realm's
/// `String.prototype` built-in, at every copy of the site (the solver's
/// `NativeMember` verdict over the String family). Unlike
/// [`SITE_DIRECT_STRING`] nothing is claimed about the arguments.
pub const SITE_STRING_MEMBER: u16 = 2048;

/// [`SITE_STRING_MEMBER`] over the receiver values that are not `null` or
/// `undefined` (whose member read throws before the arguments).
pub const SITE_STRING_MEMBER_OR_NULLISH: u16 = 4096;

/// Every receiver value is `null`, `undefined` or a typed array the realm
/// bore whose member is the method `%TypedArray%.prototype` owns under the
/// name, at every copy of the site (R-TA-MEMBER). It names the function
/// called and nothing else: no index, length or buffer is claimed valid.
/// Beside [`SITE_TYPED_ARRAY`] no receiver is nullish.
pub const SITE_TYPED_ARRAY_MEMBER_OR_NULLISH: u16 = 8192;

/// Every value reaching the receiver is a `Map` the realm bore (`new Map`),
/// at every copy of the site (wpfacts `method_sites`). Nothing about the
/// member: an own or prototype `get` is the own-override guard's question.
pub const SITE_MAP: u16 = 4;

/// [`SITE_MAP`] for `Set` (`new Set`).
pub const SITE_SET: u16 = 8;

/// A named call whose receiver, member lookup and call form admit the direct Map entry.
pub const SITE_DIRECT_MAP: u16 = 16;

/// A named primitive String operation whose operand protocols have been discharged.
pub const SITE_DIRECT_STRING: u16 = 32;

/// The builtin lookup and indexed element accesses are both quiet.
pub const SITE_DIRECT_ARRAY: u16 = 64;

/// MAPMIXED R-KIND-ARM: a named Map call (`direct_map_call`) whose receiver
/// holds, at every copy, realm-born Maps whose member is the intrinsic
/// `Map.prototype` method (no own key, no relinked chain) and, beside them,
/// only primitives and program objects the runtime allocates as ordinary
/// cells (object literals, `Object.create`, instances of classes with no
/// builtin parent): of the receiver kinds the method site already tells
/// apart, a heap object whose cell kind is not an ordinary object is one of
/// those Maps. That arm calls the kind-typed entry; the ordinary and the
/// primitive arms keep the generic call (wpfacts `certify`).
pub const SITE_DIRECT_MAP_ARM: u16 = 256;

/// Does the callee read name its site in the source (its offset is the
/// facts' key)?
pub fn named_callee(callee: &Expr) -> bool {
    matches!(callee, Expr::PropertyGet { byte_offset, byte_end, .. }
        if *byte_offset != 0 && byte_end > byte_offset)
}

pub fn direct_array_call(callee: &Expr, arity: usize) -> bool {
    matches!(callee, Expr::PropertyGet { byte_offset, byte_end, property, .. }
        if *byte_offset != 0 && byte_end > byte_offset && matches!((property.as_str(), arity),
            ("fill" | "includes", 1) | ("pop", 0)))
}

pub fn direct_string_call(callee: &Expr, arity: usize) -> bool {
    matches!(callee, Expr::PropertyGet { byte_offset, byte_end, property, .. }
        if *byte_offset != 0 && byte_end > byte_offset && matches!((property.as_str(), arity),
            ("charAt" | "charCodeAt" | "indexOf", 1) | ("trim" | "toUpperCase" | "toLowerCase", 0)))
}

/// A named Map call the facts may certify direct (`SITE_DIRECT_MAP`). The
/// receiver may be any expression: the proof is the receiver's values
/// (`SITE_MAP`) and the member (`NativeMember`), and both lowerings
/// evaluate the receiver once, before the arguments.
pub fn direct_map_call(callee: &Expr, arity: usize) -> bool {
    matches!(callee, Expr::PropertyGet { property, byte_offset, byte_end, .. }
        if *byte_offset != 0 && byte_end > byte_offset
            && matches!((property.as_str(), arity),
                ("clear", 0) | ("get" | "has" | "delete", 1) | ("set", 2)))
}

/// The fill operand when this call can realize the published allocation length.
pub fn fill_birth_value(call: &Expr, len: u32) -> Result<&Expr, &'static str> {
    let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = call else {
        return Err("shape");
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return Err("shape");
    };
    let Expr::New {
        class_name,
        args: ctor,
        ..
    } = object.as_ref()
    else {
        return Err("shape");
    };
    let [value] = args.as_slice() else {
        return Err("shape");
    };
    if class_name != "Array" || property != "fill" || ctor.len() != 1 {
        return Err("shape");
    }
    let length_matches = match ctor.as_slice() {
        [Expr::Integer(k)] => *k == i64::from(len),
        [Expr::Number(n)] => *n == f64::from(len),
        _ => false,
    };
    length_matches.then_some(value).ok_or("length")
}

/// The site of the unfolded call whose callee is `callee`, when it has a
/// source offset.
pub fn callee_site(callee: &Expr) -> Option<Site> {
    match callee {
        Expr::PropertyGet { byte_offset, .. } if *byte_offset != 0 => {
            Some(Site::Callee(*byte_offset))
        }
        _ => None,
    }
}

/// The site of a folded node whose receiver is `receiver`; `None` for a
/// receiver with no identity (a synthesized expression, a nested fold): such
/// a site has no verdict.
pub fn receiver_site(receiver: &Receiver<'_>) -> Option<Site> {
    match receiver {
        Receiver::Local(id) => Some(Site::Local(*id)),
        Receiver::Expr(Expr::LocalGet(id)) => Some(Site::Local(*id)),
        Receiver::Expr(
            Expr::PropertyGet { byte_offset, .. }
            | Expr::IndexGet {
                element_offset: byte_offset,
                ..
            }
            | Expr::Call { byte_offset, .. },
        ) if *byte_offset != 0 => Some(Site::Recv(*byte_offset)),
        Receiver::Expr(_) => None,
    }
}

/// The methods codegen lowers to a host fs stream operation when the HIR
/// folds `recv.m(..)` into `NativeMethodCall { module: "fs", object: Some(recv) }`
/// (`perry-codegen lower_call/native/native_fs_branch.rs` matches only these
/// names). Any other method of such a node runs the runtime method dispatch
/// on the receiver value (`js_native_call_method_nullsafe`): the node is the
/// call `recv.m(..args)` ([`fs_receiver_dispatch`]).
pub const FS_STREAM_METHODS: &[&str] = &[
    "write",
    "flush",
    "flushSync",
    "end",
    "destroy",
    "close",
    "reopen",
    "on",
    "addListener",
    "once",
    "off",
    "removeListener",
    "removeAllListeners",
    "listenerCount",
    "emit",
    "append",
    "contentMode",
    "fd",
    "file",
    "fsync",
    "maxLength",
    "minLength",
    "mkdir",
    "mode",
    "periodicFlush",
    "sync",
    "writing",
    "destroyed",
];

/// Is `NativeMethodCall { module, object: Some(recv), method }` lowered to
/// the runtime method dispatch on `recv` (no fs stream arm takes it)?
pub fn fs_receiver_dispatch(module: &str, method: &str) -> bool {
    matches!(module, "fs" | "node:fs") && !FS_STREAM_METHODS.contains(&method)
}

/// Is `NativeMethodCall { module, object: Some(recv), method }` lowered to
/// the runtime method dispatch on `recv` (`js_native_call_method_nullsafe`:
/// the call `recv.method(..args)`, whose callee the receiver's chain gives)?
/// So is every fs method no stream arm takes ([`fs_receiver_dispatch`]) and
/// every receiver method of node:async_hooks: codegen's async_hooks table has
/// no receiver row and no arm takes the module (an AsyncLocalStorage
/// instance is an ordinary object whose methods its prototype holds;
/// `perry-codegen native_table::async_hooks` asserts the empty rows).
pub fn native_receiver_dispatch(module: &str, method: &str) -> bool {
    fs_receiver_dispatch(module, method) || matches!(module, "async_hooks" | "node:async_hooks")
}

/// The test that a receiver under a native class tag is a value of that class.
/// The tag follows the variable, not the value it holds: another assignment or
/// another caller may give an object of the program, which runs its own member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRowReceiver {
    /// The class's values are registry ids.
    Handle,
    /// The class's values are registry ids or `net` and `http` payload objects.
    Transport,
    /// The class's values are the classic stream objects of the runtime.
    Stream,
    /// The class's values are the runtime's Worker objects.
    Worker,
    /// The class's values are ordinary objects that hold their own methods.
    Object,
}

/// The receiver test of the codegen table row that `NativeMethodCall { module,
/// object: Some(_), method }` selects, for the modules whose rows trust it.
/// `iterator` is no member of the program: `for await` asks for it.
pub fn native_row_receiver(
    module: &str,
    class: Option<&str>,
    method: &str,
) -> Option<NativeRowReceiver> {
    if method == "iterator" {
        return None;
    }
    Some(match module.strip_prefix("node:").unwrap_or(module) {
        "http2" | "tls" | "readline" => NativeRowReceiver::Handle,
        "http" | "https" | "net" => match class {
            Some("IncomingMessage" | "ServerResponse" | "Socket") => NativeRowReceiver::Transport,
            _ => NativeRowReceiver::Handle,
        },
        "stream" => NativeRowReceiver::Stream,
        "worker_threads" => NativeRowReceiver::Worker,
        "dns" | "dns/promises" => NativeRowReceiver::Object,
        _ => return None,
    })
}

/// What the program wrote for a `NativeMethodCall` that has a receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRowMember<'a> {
    Get(&'a str),
    Set(&'a str),
    Call(&'a str),
}

/// A property read of a native class is lowered to a call without arguments of
/// its getter's row, and a property write to one of `__set_<name>`.
pub fn native_row_member<'a>(module: &str, method: &'a str, argc: usize) -> NativeRowMember<'a> {
    if let Some(name) = method.strip_prefix("__get_") {
        return NativeRowMember::Get(name);
    }
    if let Some(name) = method.strip_prefix("__set_") {
        return NativeRowMember::Set(name);
    }
    let getter = argc == 0
        && match module.strip_prefix("node:").unwrap_or(module) {
            "stream" => crate::lower::is_classic_stream_getter_name(method),
            "readline" => matches!(method, "line" | "terminal"),
            "http" | "https" => {
                crate::lower::is_http_incoming_message_runtime_property_name(method)
                    || crate::lower::is_http_server_response_runtime_property_name(method)
            }
            _ => false,
        };
    if getter {
        NativeRowMember::Get(method)
    } else {
        NativeRowMember::Call(method)
    }
}

/// Is `NativeMethodCall { module, object: None, method }` the HIR's fold of
/// `new <module>.<method>(..args)`, `new` of the realm constructor
/// `node:<module>.<method>`? Both lowering sites (`new inspector.Session()`
/// over a module alias, `new Session()` over a named import) fold exactly
/// when this holds, and wpfacts models such a node as that construct. Codegen
/// calls the constructor's runtime function directly, whatever the program
/// stored under the name.
pub fn native_construct_fold(module: &str, method: &str) -> bool {
    matches!(
        (module, method),
        ("inspector" | "inspector/promises", "Session")
    )
}

/// The realm constructor `C` and the key `k` of its static when
/// `NativeMethodCall { module, object: None, method }` is the HIR's fold of
/// the static call `C.k(..args)`: `URL.createObjectURL(blob)` lowers to
/// `{ module: "url", method: "createObjectURL" }`, `Response.json(data,
/// init)` (or `json(..)` of `const { json } = Response`) to `{ module:
/// "fetch", method: "static_json" }` (expr_call/module_static.rs,
/// post_args_dispatch.rs). Codegen calls the static's runtime function
/// directly, whatever the program stored under the name, and wpfacts models
/// the node as a call of the static `C.k`.
pub fn native_static_fold(module: &str, method: &str) -> Option<(&'static str, &'static str)> {
    match (module, method) {
        ("url", "createObjectURL") => Some(("URL", "createObjectURL")),
        ("fetch", "static_json") => Some(("Response", "json")),
        ("fetch", "static_redirect") => Some(("Response", "redirect")),
        ("fetch", "static_error") => Some(("Response", "error")),
        // `Buffer.allocUnsafeSlow(n)`, `Buffer.copyBytesFrom(view, ..)`,
        // `Buffer.compare(a, b)`
        // (expr_call/native_module/buffer_statics.rs).
        ("buffer", "allocUnsafeSlow") => Some(("Buffer", "allocUnsafeSlow")),
        ("buffer", "copyBytesFrom") => Some(("Buffer", "copyBytesFrom")),
        ("buffer", "compare") => Some(("Buffer", "compare")),
        _ => None,
    }
}

/// The realm class `C` when `NativeMethodCall { module, object: Some(recv),
/// method: k, args: [] }` is the HIR's fold of the read `recv.k` of the data
/// getter `C.prototype.k` on an instance of `C`: a Response the HIR knows
/// (`fetch(..)`, `new Response(..)`, `Response.json(..)`) reads `res.body`,
/// `res.status`, `res.headers`, ... as `{ module: "fetch", method: "body" }`
/// (lower/expr_member.rs, `is_fetch_response_getter_name`). Codegen calls the
/// getter's runtime body on the receiver (lower_call/options/fetch.rs),
/// whatever the program stored under the key, and wpfacts models the node as
/// a call of the declared getter `C.prototype.k.<get>`.
pub fn native_getter_fold(module: &str, method: &str) -> Option<&'static str> {
    match module {
        "fetch" => crate::lower::is_fetch_response_getter_name(method).then_some("Response"),
        _ => None,
    }
}

/// The realm class `C` when `NativeMethodCall { module, object: Some(recv),
/// method: k, .. }` is the HIR's fold of the call `recv.k(..)` of the body
/// method `C.prototype.k` on a value the HIR knows is an instance of `C`: a
/// Response (`fetch(..)`, `new Response(..)`, a `Response` annotation) calls
/// `res.arrayBuffer()`, `res.text()`, ... as `{ module: "fetch", method:
/// "arrayBuffer" }`. Codegen calls the method's runtime body on the receiver
/// (`perry-codegen lower_call/options/fetch.rs`, the Response arm: one runtime
/// call per name below), whatever the program stored under the key, and
/// wpfacts models the node as a call of the declared method
/// `C.prototype.k` with the receiver as `this`.
pub fn native_method_fold(module: &str, method: &str) -> Option<&'static str> {
    match (module, method) {
        (
            "fetch",
            "text" | "json" | "arrayBuffer" | "blob" | "bytes" | "formData" | "clone"
            | "textStream",
        ) => Some("Response"),
        _ => None,
    }
}

/// `recv.push(..args)` as the HIR folds it for a receiver that is no local:
/// `NativeMethodCall { module: "array", method: "push_single" | "push" }`
/// (`this.items.push(v)` in value position or in a constructor, `o.list.push(v)`).
/// The fold rests on the receiver's declared type, so the node is the call
/// `recv.push(..args)` like every row of [`folded_call`]: an Array that owns
/// `push`, an Array with its own prototype, an Array subclass or an object
/// behind the annotation runs the method the receiver holds. It is a function
/// of its own (not a row of [`folded_call`]) because both readers keep an arm
/// the table has no say in: a fill push of a push-filled birth (wpfacts
/// `push_fills`) is an append to an Array nothing else has seen, and
/// `PERRY_PUSH_METHOD_TIERS=0` keeps the unguarded append.
pub fn native_array_push(expr: &Expr) -> Option<FoldedCall<'_>> {
    match expr {
        Expr::NativeMethodCall {
            module,
            method,
            object: Some(object),
            args,
            ..
        } if module == "array" && matches!(method.as_str(), "push_single" | "push") => {
            Some(FoldedCall {
                receiver: Receiver::Expr(object),
                method: "push",
                args: args.iter().collect(),
            })
        }
        _ => None,
    }
}

/// The folded builtin-method nodes that are calls, and what each one is a
/// call of: codegen guards each (`perry-codegen expr/folded_builtin_override.rs`,
/// `Expr::ArrayPush` through its own slow arms) so an own or inherited user
/// method runs, and wpfacts models each as that method call. A node absent
/// from this table runs its builtin even when an own property shadows it,
/// which is #10943 for that spelling and is why the table is meant to grow
/// to every folded method.
pub fn folded_call(expr: &Expr) -> Option<FoldedCall<'_>> {
    let call = match expr {
        Expr::MapGet { map, key } => FoldedCall {
            receiver: Receiver::Expr(map),
            method: "get",
            args: vec![key],
        },
        Expr::MapSet { map, key, value } => FoldedCall {
            receiver: Receiver::Expr(map),
            method: "set",
            args: vec![key, value],
        },
        Expr::MapHas { map, key } => FoldedCall {
            receiver: Receiver::Expr(map),
            method: "has",
            args: vec![key],
        },
        Expr::MapDelete { map, key } => FoldedCall {
            receiver: Receiver::Expr(map),
            method: "delete",
            args: vec![key],
        },
        Expr::SetHas { set, value } => FoldedCall {
            receiver: Receiver::Expr(set),
            method: "has",
            args: vec![value],
        },
        Expr::SetDelete { set, value } => FoldedCall {
            receiver: Receiver::Expr(set),
            method: "delete",
            args: vec![value],
        },
        Expr::SetAdd { set_id, value } => FoldedCall {
            receiver: Receiver::Local(*set_id),
            method: "add",
            args: vec![value],
        },
        // `Expr::ArrayPush` is a call of `push`: codegen does not guard it with
        // the diamond (it would cost the inline store) but honours an own
        // `push` in its slow arms (#11021, `expr/array_push_own.rs`).
        Expr::ArrayPush {
            array_id, value, ..
        } => FoldedCall {
            receiver: Receiver::Local(*array_id),
            method: "push",
            args: vec![value],
        },
        // `a.push()` with NO arguments is not an `ArrayPush`: HIR folds it to
        // this native call so `Set(O, "length", …)` still throws on a frozen
        // array. It is a call on both arms either way, so unlike `ArrayPush`
        // a diamond here costs no inline store (#11021).
        Expr::NativeMethodCall {
            module,
            method,
            object: Some(object),
            args,
            ..
        } if module == "array" && method == "push" && args.is_empty() => FoldedCall {
            receiver: Receiver::Expr(object),
            method: "push",
            args: Vec::new(),
        },
        Expr::ArrayIndexOf {
            array,
            value,
            from_index,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "indexOf",
            args: match from_index {
                Some(from) => vec![value, from],
                None => vec![value],
            },
        },
        Expr::ArraySlice {
            array, start, end, ..
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "slice",
            args: match end {
                Some(end) => vec![start, end],
                None => vec![start],
            },
        },
        // Date. HIR folds every Date accessor into its own variant, and they
        // reach `js_date_apply_setter` / the getter helpers without passing
        // the property chain at all — which is why `d.setHours = () => 1`
        // emitted no guard and ran the builtin. A getter carries the receiver
        // alone; a setter carries its argument list.
        // #11915: every folded Array method reads `%Array.prototype%`, so it
        // takes the same guard: an own property OR a modified prototype goes
        // to the dispatcher, whose runtime entry performs the real `Get`.
        Expr::ArrayForEach { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "forEach",
            args: vec![callback],
        },
        Expr::ArrayMap { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "map",
            args: vec![callback],
        },
        Expr::ArrayFilter { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "filter",
            args: vec![callback],
        },
        Expr::ArrayFind { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "find",
            args: vec![callback],
        },
        Expr::ArrayFindIndex { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "findIndex",
            args: vec![callback],
        },
        Expr::ArrayFindLast { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "findLast",
            args: vec![callback],
        },
        Expr::ArrayFindLastIndex { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "findLastIndex",
            args: vec![callback],
        },
        Expr::ArraySome { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "some",
            args: vec![callback],
        },
        Expr::ArrayEvery { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "every",
            args: vec![callback],
        },
        Expr::ArrayFlatMap { array, callback } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "flatMap",
            args: vec![callback],
        },
        Expr::ArraySort { array, comparator } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "sort",
            args: vec![comparator],
        },
        Expr::ArrayReduce {
            array,
            callback,
            initial,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "reduce",
            args: std::iter::once(callback.as_ref())
                .chain(initial.as_deref())
                .collect(),
        },
        Expr::ArrayReduceRight {
            array,
            callback,
            initial,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "reduceRight",
            args: std::iter::once(callback.as_ref())
                .chain(initial.as_deref())
                .collect(),
        },
        Expr::ArrayLastIndexOf {
            array,
            value,
            from_index,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "lastIndexOf",
            args: std::iter::once(value.as_ref())
                .chain(from_index.as_deref())
                .collect(),
        },
        Expr::ArrayIncludes {
            array,
            value,
            from_index,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "includes",
            args: std::iter::once(value.as_ref())
                .chain(from_index.as_deref())
                .collect(),
        },
        Expr::ArrayAt { array, index } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "at",
            args: vec![index],
        },
        Expr::ArrayJoin { array, separator } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "join",
            args: separator.as_deref().into_iter().collect(),
        },
        Expr::ArrayFlat { array } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "flat",
            args: Vec::new(),
        },
        Expr::ArrayToReversed { array } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "toReversed",
            args: Vec::new(),
        },
        Expr::ArrayToSorted { array, comparator } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "toSorted",
            args: comparator.as_deref().into_iter().collect(),
        },
        Expr::ArrayToSpliced {
            array,
            start,
            delete_count,
            items,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "toSpliced",
            args: [start.as_ref(), delete_count.as_ref()]
                .into_iter()
                .chain(items.iter())
                .collect(),
        },
        Expr::ArrayWith {
            array,
            index,
            value,
        } => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "with",
            args: vec![index, value],
        },
        Expr::ArrayEntries(array) => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "entries",
            args: Vec::new(),
        },
        Expr::ArrayKeys(array) => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "keys",
            args: Vec::new(),
        },
        Expr::ArrayValues(array) => FoldedCall {
            receiver: Receiver::Expr(array),
            method: "values",
            args: Vec::new(),
        },
        Expr::ArrayShift(array_id) => FoldedCall {
            receiver: Receiver::Local(*array_id),
            method: "shift",
            args: Vec::new(),
        },
        Expr::ArrayUnshift { array_id, value } => FoldedCall {
            receiver: Receiver::Local(*array_id),
            method: "unshift",
            args: vec![value],
        },
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => FoldedCall {
            receiver: Receiver::Local(*array_id),
            method: "splice",
            args: std::iter::once(start.as_ref())
                .chain(delete_count.as_deref())
                .chain(items.iter())
                .collect(),
        },
        Expr::ArrayCopyWithin {
            array_id,
            target,
            start,
            end,
        } => FoldedCall {
            receiver: Receiver::Local(*array_id),
            method: "copyWithin",
            args: [target.as_ref(), start.as_ref()]
                .into_iter()
                .chain(end.as_deref())
                .collect(),
        },
        Expr::DateGetTime(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getTime",
            args: Vec::new(),
        },
        Expr::DateToISOString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toISOString",
            args: Vec::new(),
        },
        Expr::DateGetFullYear(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getFullYear",
            args: Vec::new(),
        },
        Expr::DateGetMonth(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getMonth",
            args: Vec::new(),
        },
        Expr::DateGetDate(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getDate",
            args: Vec::new(),
        },
        Expr::DateGetDay(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getDay",
            args: Vec::new(),
        },
        Expr::DateGetHours(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getHours",
            args: Vec::new(),
        },
        Expr::DateGetMinutes(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getMinutes",
            args: Vec::new(),
        },
        Expr::DateGetSeconds(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getSeconds",
            args: Vec::new(),
        },
        Expr::DateGetMilliseconds(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getMilliseconds",
            args: Vec::new(),
        },
        Expr::DateGetUtcDay(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCDay",
            args: Vec::new(),
        },
        Expr::DateGetUtcFullYear(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCFullYear",
            args: Vec::new(),
        },
        Expr::DateGetUtcMonth(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCMonth",
            args: Vec::new(),
        },
        Expr::DateGetUtcDate(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCDate",
            args: Vec::new(),
        },
        Expr::DateGetUtcHours(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCHours",
            args: Vec::new(),
        },
        Expr::DateGetUtcMinutes(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCMinutes",
            args: Vec::new(),
        },
        Expr::DateGetUtcSeconds(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCSeconds",
            args: Vec::new(),
        },
        Expr::DateGetUtcMilliseconds(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getUTCMilliseconds",
            args: Vec::new(),
        },
        // The remaining zero-argument Date folds (#11493). They reach their
        // formatters exactly as the getters above do, and were simply missing
        // from this table: `d.toDateString = () => 1` ran the builtin.
        // `toGMTString` is not folded: a node has one name.
        Expr::DateToUTCString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toUTCString",
            args: Vec::new(),
        },
        Expr::DateGetTimezoneOffset(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "getTimezoneOffset",
            args: Vec::new(),
        },
        Expr::DateToJSON(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toJSON",
            args: Vec::new(),
        },
        Expr::DateToDateString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toDateString",
            args: Vec::new(),
        },
        Expr::DateToTimeString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toTimeString",
            args: Vec::new(),
        },
        Expr::DateToLocaleDateString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toLocaleDateString",
            args: Vec::new(),
        },
        Expr::DateToLocaleTimeString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toLocaleTimeString",
            args: Vec::new(),
        },
        Expr::DateToLocaleString(date) => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "toLocaleString",
            args: Vec::new(),
        },
        Expr::DateSetFullYear { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setFullYear",
            args: args.iter().collect(),
        },
        Expr::DateSetMonth { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setMonth",
            args: args.iter().collect(),
        },
        Expr::DateSetDate { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setDate",
            args: args.iter().collect(),
        },
        Expr::DateSetHours { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setHours",
            args: args.iter().collect(),
        },
        Expr::DateSetMinutes { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setMinutes",
            args: args.iter().collect(),
        },
        Expr::DateSetSeconds { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setSeconds",
            args: args.iter().collect(),
        },
        Expr::DateSetMilliseconds { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setMilliseconds",
            args: args.iter().collect(),
        },
        Expr::DateSetTime { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setTime",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcFullYear { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCFullYear",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcMonth { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCMonth",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcDate { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCDate",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcHours { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCHours",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcMinutes { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCMinutes",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcSeconds { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCSeconds",
            args: args.iter().collect(),
        },
        Expr::DateSetUtcMilliseconds { date, args } => FoldedCall {
            receiver: Receiver::Expr(date),
            method: "setUTCMilliseconds",
            args: args.iter().collect(),
        },
        _ => return None,
    };
    Some(call)
}

/// How a folded node uses the member it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberUse {
    /// `recv.name` or `recv.name(..)`: GetValue of the member reference.
    Get,
    /// `recv.name = value`: PutValue of it, after `value` is evaluated.
    Set,
}

/// The member reference a node folds away on the word of its receiver's
/// STATIC type alone.
pub struct FoldedMember<'a> {
    pub receiver: Receiver<'a>,
    /// The member's name in the source.
    pub name: &'a str,
    pub access: MemberUse,
    /// The value a [`MemberUse::Set`] stores.
    pub value: Option<&'a Expr>,
}

/// The member reference `recv.name` of a node whose lowering takes the
/// receiver's static type as given (`d.getTime()` on a `let d = new Date()`,
/// `u.href`, `sock.address()` as a `NativeMethodCall`).
///
/// A static type does not exclude `undefined` and `null`, and GetValue /
/// PutValue of a member reference start with ToObject of the base value,
/// which throws a TypeError for both (ECMA-262 6.2.5.5 step 3.a, 6.2.5.6
/// step 3.a, 7.1.18). For a call that is before the arguments are evaluated
/// (13.3.6.1). Codegen performs that step for every node named here at one
/// place (`expr/member_base.rs`).
///
/// `None` for a node without a member reference in the source, and for the
/// rows of [`folded_call`], which name their receiver and method there.
pub fn folded_member<'a>(expr: &'a Expr) -> Option<FoldedMember<'a>> {
    let get = |receiver: &'a Expr, name| {
        Some(FoldedMember {
            receiver: Receiver::Expr(receiver),
            name,
            access: MemberUse::Get,
            value: None,
        })
    };
    let set = |receiver: &'a Expr, name, value| {
        Some(FoldedMember {
            receiver: Receiver::Expr(receiver),
            name,
            access: MemberUse::Set,
            value: Some(value),
        })
    };
    match expr {
        Expr::NativeMethodCall {
            module,
            method,
            object: Some(object),
            args,
            ..
        } => {
            // The array folds as above; `readline`'s `iterator` is the
            // for-await head of an interface, no member of the source; the
            // `__perry_*` modules are the compiler's own nodes.
            if module == "array"
                || module.starts_with("__perry_")
                || (module == "readline" && method == "iterator")
            {
                return None;
            }
            // `__set_x` / `__get_x`: the accessor `x` of the native class.
            if let (Some(name), [value]) = (method.strip_prefix("__set_"), args.as_slice()) {
                return set(object, name, value);
            }
            get(object, method.strip_prefix("__get_").unwrap_or(method))
        }
        Expr::DateValueOf(date) => get(date, "valueOf"),
        Expr::WeakRefDeref(target) => get(target, "deref"),
        Expr::FinalizationRegistryRegister { registry, .. } => get(registry, "register"),
        Expr::FinalizationRegistryUnregister { registry, .. } => get(registry, "unregister"),
        Expr::TextDecoderDecode { decoder, .. } => get(decoder, "decode"),
        Expr::TextDecoderEncoding(decoder) => get(decoder, "encoding"),
        Expr::TextDecoderFatal(decoder) => get(decoder, "fatal"),
        Expr::TextDecoderIgnoreBom(decoder) => get(decoder, "ignoreBOM"),
        Expr::UrlGetHref(url) => get(url, "href"),
        Expr::UrlGetPathname(url) => get(url, "pathname"),
        Expr::UrlGetProtocol(url) => get(url, "protocol"),
        Expr::UrlGetHost(url) => get(url, "host"),
        Expr::UrlGetHostname(url) => get(url, "hostname"),
        Expr::UrlGetPort(url) => get(url, "port"),
        Expr::UrlGetSearch(url) => get(url, "search"),
        Expr::UrlGetHash(url) => get(url, "hash"),
        Expr::UrlGetOrigin(url) => get(url, "origin"),
        Expr::UrlGetSearchParams(url) => get(url, "searchParams"),
        Expr::UrlInstanceToString(url) => get(url, "toString"),
        Expr::UrlInstanceToJSON(url) => get(url, "toJSON"),
        Expr::UrlSetPathname { url, value } => set(url, "pathname", value),
        Expr::UrlSetSearch { url, value } => set(url, "search", value),
        Expr::UrlSetHash { url, value } => set(url, "hash", value),
        Expr::UrlSetProtocol { url, value } => set(url, "protocol", value),
        Expr::UrlSetHostname { url, value } => set(url, "hostname", value),
        Expr::UrlSetPort { url, value } => set(url, "port", value),
        Expr::UrlSetUsername { url, value } => set(url, "username", value),
        Expr::UrlSetPassword { url, value } => set(url, "password", value),
        Expr::UrlSetHref { url, value } => set(url, "href", value),
        Expr::UrlSearchParamsGet { params, .. } => get(params, "get"),
        Expr::UrlSearchParamsHas { params, .. } => get(params, "has"),
        Expr::UrlSearchParamsSet { params, .. } => get(params, "set"),
        Expr::UrlSearchParamsAppend { params, .. } => get(params, "append"),
        Expr::UrlSearchParamsDelete { params, .. } => get(params, "delete"),
        Expr::UrlSearchParamsGetAll { params, .. } => get(params, "getAll"),
        Expr::UrlSearchParamsToString(params) => get(params, "toString"),
        Expr::UrlSearchParamsSort(params) => get(params, "sort"),
        Expr::UrlSearchParamsForEach { params, .. } => get(params, "forEach"),
        _ => None,
    }
}

/// `performance.now()` on the unshadowed global with no arguments: the one
/// use of `performance` that names only the clock. When no module of the
/// program reads `performance` any other way and the perf_hooks family is not
/// linked, nothing can observe or replace the object's members, so the call is
/// the monotonic clock (`js_performance_now`). Feature detection counts these
/// sites and codegen lowers them from this one predicate.
pub fn global_performance_now(callee: &Expr, args: &[Expr]) -> bool {
    args.is_empty()
        && matches!(callee, Expr::PropertyGet { object, property, .. }
            if property == "now"
                && matches!(object.as_ref(), Expr::PropertyGet { object, property, .. }
                    if property == "performance" && matches!(object.as_ref(), Expr::GlobalGet(0))))
}

#[cfg(test)]
mod tests {
    use super::{MemberUse, Receiver, folded_call, folded_member, native_array_push};
    use crate::Expr;

    fn lit(n: f64) -> Expr {
        Expr::Number(n)
    }

    /// A row that trusts its receiver names the test of it, and the member
    /// another object runs is the one the program wrote.
    #[test]
    fn a_native_row_names_its_receiver_and_its_member() {
        use super::{NativeRowMember, NativeRowReceiver, native_row_member, native_row_receiver};
        for (module, class, kind) in [
            ("http2", None, NativeRowReceiver::Handle),
            ("node:readline", None, NativeRowReceiver::Handle),
            ("http", Some("Agent"), NativeRowReceiver::Handle),
            (
                "node:https",
                Some("ServerResponse"),
                NativeRowReceiver::Transport,
            ),
            ("net", Some("Socket"), NativeRowReceiver::Transport),
        ] {
            assert_eq!(native_row_receiver(module, class, "x"), Some(kind));
        }
        assert_eq!(native_row_receiver("readline", None, "iterator"), None);
        assert_eq!(native_row_receiver("events", None, "on"), None);
        for (module, method, argc, member) in [
            ("http", "end", 0, NativeRowMember::Call("end")),
            ("http", "statusCode", 0, NativeRowMember::Get("statusCode")),
            ("http", "__get_method", 0, NativeRowMember::Get("method")),
            (
                "http",
                "__set_statusCode",
                1,
                NativeRowMember::Set("statusCode"),
            ),
            ("readline", "line", 0, NativeRowMember::Get("line")),
            ("readline", "line", 1, NativeRowMember::Call("line")),
        ] {
            assert_eq!(native_row_member(module, method, argc), member);
        }
    }

    /// Every entry answers the three things the diamond needs, and the method
    /// name is the one a user would have to write to shadow the call.
    #[test]
    fn the_table_answers_receiver_method_and_arguments() {
        let map_get = Expr::MapGet {
            map: Box::new(Expr::LocalGet(1)),
            key: Box::new(lit(1.0)),
        };
        let call = folded_call(&map_get).expect("MapGet is a folded `get`");
        assert_eq!(call.method, "get");
        assert_eq!(call.args.len(), 1);
        assert!(matches!(call.receiver, Receiver::Expr(_)));

        let map_set = Expr::MapSet {
            map: Box::new(Expr::LocalGet(1)),
            key: Box::new(lit(1.0)),
            value: Box::new(lit(2.0)),
        };
        let call = folded_call(&map_set).expect("MapSet is a folded `set`");
        assert_eq!((call.method, call.args.len()), ("set", 2));
    }

    /// A fold that captured the receiver as a LOCAL needs no materialisation:
    /// re-reading a local is free and cannot be observed. `ArrayIndexOf`
    /// carries its receiver as an expression, so the local case is pinned on
    /// the node that still has one.
    #[test]
    fn a_local_receiver_is_not_materialized() {
        let indexof = Expr::ArrayIndexOf {
            array: Box::new(Expr::LocalGet(7)),
            value: Box::new(lit(1.0)),
            from_index: None,
        };
        let call = folded_call(&indexof).expect("a folded indexOf");
        assert_eq!(call.method, "indexOf");
        assert!(matches!(call.receiver, Receiver::Expr(Expr::LocalGet(7))));
    }

    /// `push` is a call of `push` on the local array (codegen honours an own
    /// `push` in the node's own slow arms, #11021).
    #[test]
    fn array_push_is_a_call_of_push() {
        let push = Expr::ArrayPush {
            array_id: 7,
            value: Box::new(lit(1.0)),
            field_writeback: None,
        };
        let call = folded_call(&push).expect("ArrayPush is a folded `push`");
        assert_eq!((call.method, call.args.len()), ("push", 1));
        assert!(matches!(call.receiver, Receiver::Local(7)));
    }

    /// A zero-argument `a.push()` is a native call, not an `ArrayPush`, and is
    /// guarded like the other call-only folds (#11021). The single-argument
    /// `push_single` spelling is left alone: it is not this node's shape.
    #[test]
    fn a_zero_argument_push_is_a_folded_guard_target() {
        let zero = Expr::NativeMethodCall {
            byte_offset: 0,
            module: "array".to_string(),
            class_name: None,
            object: Some(Box::new(Expr::LocalGet(7))),
            method: "push".to_string(),
            args: Vec::new(),
        };
        let call = folded_call(&zero).expect("a zero-argument push is guarded");
        assert_eq!((call.method, call.args.len()), ("push", 0));
        assert!(matches!(call.receiver, Receiver::Expr(Expr::LocalGet(7))));
        let single = Expr::NativeMethodCall {
            byte_offset: 0,
            module: "array".to_string(),
            class_name: None,
            object: Some(Box::new(Expr::LocalGet(7))),
            method: "push_single".to_string(),
            args: vec![lit(1.0)],
        };
        assert!(folded_call(&single).is_none());
        // It is the call `recv.push(v)` all the same, for the readers that
        // guard the native arm (`native_array_push`).
        let call = native_array_push(&single).expect("a native push is a call of push");
        assert_eq!((call.method, call.args.len()), ("push", 1));
        assert!(matches!(call.receiver, Receiver::Expr(Expr::LocalGet(7))));
        let spread = Expr::NativeMethodCall {
            byte_offset: 0,
            module: "array".to_string(),
            class_name: None,
            object: Some(Box::new(Expr::LocalGet(7))),
            method: "push_spread".to_string(),
            args: vec![Expr::LocalGet(8)],
        };
        assert!(native_array_push(&spread).is_none());
    }

    /// An optional argument is part of the call when present and absent when
    /// not — the dispatcher arm must pass exactly what the source passed.
    #[test]
    fn optional_arguments_follow_the_source() {
        let one = Expr::ArraySlice {
            layout: None,
            array: Box::new(Expr::LocalGet(1)),
            start: Box::new(lit(0.0)),
            end: None,
        };
        assert_eq!(folded_call(&one).unwrap().args.len(), 1);
        let two = Expr::ArraySlice {
            layout: None,
            array: Box::new(Expr::LocalGet(1)),
            start: Box::new(lit(0.0)),
            end: Some(Box::new(lit(2.0))),
        };
        assert_eq!(folded_call(&two).unwrap().args.len(), 2);
    }

    /// The zero-argument Date folds missing from the table until #11493, each
    /// under the name a user would write to shadow it.
    #[test]
    fn the_remaining_date_folds_are_guarded_under_their_own_names() {
        let date = || Box::new(Expr::LocalGet(1));
        let cases = [
            (Expr::DateGetTimezoneOffset(date()), "getTimezoneOffset"),
            (Expr::DateToJSON(date()), "toJSON"),
            (Expr::DateToDateString(date()), "toDateString"),
            (Expr::DateToTimeString(date()), "toTimeString"),
            (Expr::DateToUTCString(date()), "toUTCString"),
            (Expr::DateToLocaleDateString(date()), "toLocaleDateString"),
            (Expr::DateToLocaleTimeString(date()), "toLocaleTimeString"),
            (Expr::DateToLocaleString(date()), "toLocaleString"),
        ];
        for (node, name) in cases {
            let call = folded_call(&node).unwrap_or_else(|| panic!("{name} is guarded"));
            assert_eq!((call.method, call.args.len()), (name, 0));
        }
    }

    /// A node folded by its receiver's static type names the member and how it
    /// is used; the compiler's own nodes and the Array folds name none.
    #[test]
    fn a_static_type_fold_names_its_member() {
        let native = |module: &str, method: &str, args: Vec<Expr>| Expr::NativeMethodCall {
            byte_offset: 0,
            module: module.to_string(),
            class_name: None,
            object: Some(Box::new(Expr::LocalGet(1))),
            method: method.to_string(),
            args,
        };
        let href = Expr::UrlGetHref(Box::new(Expr::LocalGet(1)));
        let member = folded_member(&href).expect("a read of `href`");
        assert_eq!((member.name, member.access), ("href", MemberUse::Get));
        let call = native("net", "address", Vec::new());
        let member = folded_member(&call).expect("a call of `address`");
        assert_eq!((member.name, member.access), ("address", MemberUse::Get));
        let store = native("http", "__set_maxSockets", vec![lit(1.0)]);
        let member = folded_member(&store).expect("a store to `maxSockets`");
        assert_eq!((member.name, member.access), ("maxSockets", MemberUse::Set));
        assert!(member.value.is_some());
        assert!(folded_member(&native("readline", "iterator", Vec::new())).is_none());
        assert!(folded_member(&native("array", "push", Vec::new())).is_none());
    }

    /// A node that is not a folded builtin method call is left alone: the
    /// guard must not wrap arbitrary expressions in a diamond.
    #[test]
    fn a_non_call_node_is_not_guarded() {
        assert!(folded_call(&lit(1.0)).is_none());
        assert!(folded_call(&Expr::LocalGet(1)).is_none());
        assert!(folded_call(&Expr::MapSize(Box::new(Expr::LocalGet(1)))).is_none());
    }
}
