//! Shared query methods of the callback and promise Resolver prototypes.
use super::*;
use crate::closure::{JsFunctionInfo, JsThis};
use crate::object::native_module;

enum Query {
    Record(Option<RecordKind>),
    Reverse,
}

fn servers(
    receiver: &crate::gc::RuntimeHandle<'_>,
    kind: Option<RecordKind>,
    promises: bool,
) -> Vec<SocketAddr> {
    let value = JSValue::from_bits(receiver.get_nanbox_u64());
    if value.is_null() || value.is_undefined() {
        let field = b"_handle";
        crate::error::js_throw_type_error_property_access(
            u32::from(value.is_null()),
            field.as_ptr(),
            field.len(),
        );
    }
    let key = str_value(RESOLVER_SERVERS_FIELD);
    let servers =
        unsafe { crate::object::js_object_get_property_key(receiver.get_nanbox_f64(), key) };
    if array_ptr_from_value(servers).is_none() {
        // The native channel is absent. Node reads the query operation
        // from the receiver's handle after validating the arguments.
        let key = str_value("_handle");
        let handle =
            unsafe { crate::object::js_object_get_property_key(receiver.get_nanbox_f64(), key) };
        let handle = JSValue::from_bits(handle.to_bits());
        if handle.is_null() || handle.is_undefined() {
            let operation = kind.map(resolve_syscall).unwrap_or("getHostByAddr");
            crate::error::js_throw_type_error_property_access(
                u32::from(handle.is_null()),
                operation.as_ptr(),
                operation.len(),
            );
        }
        crate::collection_iter::throw_type_error(if promises {
            "resolver._handle[bindingName] is not a function"
        } else {
            "this._handle[bindingName] is not a function"
        });
    }
    socketaddrs_from(&parse_servers(servers))
}

unsafe fn invoke(this: JsThis, args: *const f64, len: usize, query: Query, promises: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let mut operands = crate::gc::RootedValues::new(&scope);
    for i in 0..len.min(3) {
        operands.push(*args.add(i));
    }
    let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(operands.len() as u32));
    for i in 0..operands.len() {
        array.with_mut_ptr(|p| crate::array::js_array_push_f64(p, operands.get(i)));
    }
    let (name, kind, callback) = array.with_mut_ptr::<crate::ArrayHeader, _>(|array| {
        let args = array as i64;
        match (query, promises) {
            (Query::Reverse, false) => {
                let (name, cb) = callback_reverse_args(args);
                (name, None, Some(cb))
            }
            (Query::Reverse, true) => (promise_reverse_args(args), None, None),
            (Query::Record(default), false) => {
                let (name, kind, cb) = callback_record_args(args, default);
                (name, Some(kind), Some(cb))
            }
            (Query::Record(default), true) => {
                let (name, kind) = promise_record_args(args, default)
                    .unwrap_or_else(|error| throw_error_value(error));
                (name, Some(kind), None)
            }
        }
    });
    let callback = callback.map(|cb| scope.root_nanbox_f64(cb));
    // Argument errors above are synchronous in both APIs. The promise
    // resolver reads the channel inside its executor, so a throw rejects.
    let servers = if promises {
        match crate::exception::catch_js_throw(|| servers(&receiver, kind, true)) {
            Ok(servers) => servers,
            Err(reason) => return promise_rejected_value(reason),
        }
    } else {
        servers(&receiver, kind, false)
    };
    let result = match kind {
        Some(kind) => resolve_records_result(kind, &name, &servers),
        None => reverse_records_result(&name, &servers),
    };
    if let Some(callback) = callback {
        match result {
            Ok(value) => call_success_callback(callback.get_nanbox_f64(), value),
            Err(error) => call_error_callback(callback.get_nanbox_f64(), error.value()),
        }
        undefined_value()
    } else {
        match result {
            Ok(value) => promise_value(value),
            Err(error) => promise_rejected_value(error.value()),
        }
    }
}

macro_rules! query {
    ($callback:ident, $promise:ident, $query:expr) => {
        unsafe extern "C" fn $callback(
            _: *const ClosureHeader,
            this: JsThis,
            args: *const f64,
            len: usize,
        ) -> f64 {
            invoke(this, args, len, $query, false)
        }
        unsafe extern "C" fn $promise(
            _: *const ClosureHeader,
            this: JsThis,
            args: *const f64,
            len: usize,
        ) -> f64 {
            invoke(this, args, len, $query, true)
        }
    };
}

query!(
    resolve_any,
    promise_resolve_any,
    Query::Record(Some(RecordKind::Any))
);
query!(
    resolve_4,
    promise_resolve_4,
    Query::Record(Some(RecordKind::A))
);
query!(
    resolve_6,
    promise_resolve_6,
    Query::Record(Some(RecordKind::Aaaa))
);
query!(
    resolve_caa,
    promise_resolve_caa,
    Query::Record(Some(RecordKind::Caa))
);
query!(
    resolve_cname,
    promise_resolve_cname,
    Query::Record(Some(RecordKind::Cname))
);
query!(
    resolve_mx,
    promise_resolve_mx,
    Query::Record(Some(RecordKind::Mx))
);
query!(
    resolve_ns,
    promise_resolve_ns,
    Query::Record(Some(RecordKind::Ns))
);
query!(
    resolve_tlsa,
    promise_resolve_tlsa,
    Query::Record(Some(RecordKind::Tlsa))
);
query!(
    resolve_txt,
    promise_resolve_txt,
    Query::Record(Some(RecordKind::Txt))
);
query!(
    resolve_srv,
    promise_resolve_srv,
    Query::Record(Some(RecordKind::Srv))
);
query!(
    resolve_ptr,
    promise_resolve_ptr,
    Query::Record(Some(RecordKind::Ptr))
);
query!(
    resolve_naptr,
    promise_resolve_naptr,
    Query::Record(Some(RecordKind::Naptr))
);
query!(
    resolve_soa,
    promise_resolve_soa,
    Query::Record(Some(RecordKind::Soa))
);
query!(reverse, promise_reverse, Query::Reverse);
query!(resolve, promise_resolve, Query::Record(None));

pub(crate) unsafe fn attach(name: &str, value: f64, _addr: usize) -> f64 {
    if name != "Resolver" {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(value);
    let promises = native_module::bound_native_callable_module_and_method(value)
        .is_some_and(|(module, _)| module == "dns/promises");
    let prototype =
        scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(value));
    crate::object::set_builtin_property_attrs(
        crate::value::js_nanbox_get_pointer(ctor.get_nanbox_f64()) as usize,
        "prototype".to_string(),
        crate::object::PropertyAttrs::new(false, false, false),
    );
    let install = |key_name: &str, query: Query, info: *const JsFunctionInfo| {
        let (display, length) = match query {
            Query::Record(Some(kind)) => (resolve_syscall(kind), 2),
            Query::Record(None) => ("resolve", if promises { 2 } else { 3 }),
            Query::Reverse => ("getHostByAddr", 2),
        };
        let method = scope.root_raw_mut_ptr(js_closure_alloc(info, 0));
        method
            .with_mut_ptr(|p| native_module::set_bound_native_closure_metadata(p, display, length));
        let key = key(key_name);
        method.with_mut_ptr::<ClosureHeader, _>(|method| {
            js_object_set_field_by_name(
                crate::value::js_nanbox_get_pointer(prototype.get_nanbox_f64())
                    as *mut ObjectHeader,
                key,
                js_nanbox_pointer(method as i64),
            )
        });
    };
    install(
        "resolveAny",
        Query::Record(Some(RecordKind::Any)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryAny")] export native_args crate::dns::resolver::promise_resolve_any, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryAny")] export native_args crate::dns::resolver::resolve_any, 2; with_declared(2))
        },
    );
    install(
        "resolve4",
        Query::Record(Some(RecordKind::A)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryA")] export native_args crate::dns::resolver::promise_resolve_4, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryA")] export native_args crate::dns::resolver::resolve_4, 2; with_declared(2))
        },
    );
    install(
        "resolve6",
        Query::Record(Some(RecordKind::Aaaa)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryAaaa")] export native_args crate::dns::resolver::promise_resolve_6, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryAaaa")] export native_args crate::dns::resolver::resolve_6, 2; with_declared(2))
        },
    );
    install(
        "resolveCaa",
        Query::Record(Some(RecordKind::Caa)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryCaa")] export native_args crate::dns::resolver::promise_resolve_caa, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryCaa")] export native_args crate::dns::resolver::resolve_caa, 2; with_declared(2))
        },
    );
    install(
        "resolveCname",
        Query::Record(Some(RecordKind::Cname)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryCname")] export native_args crate::dns::resolver::promise_resolve_cname, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryCname")] export native_args crate::dns::resolver::resolve_cname, 2; with_declared(2))
        },
    );
    install(
        "resolveMx",
        Query::Record(Some(RecordKind::Mx)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryMx")] export native_args crate::dns::resolver::promise_resolve_mx, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryMx")] export native_args crate::dns::resolver::resolve_mx, 2; with_declared(2))
        },
    );
    install(
        "resolveNs",
        Query::Record(Some(RecordKind::Ns)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryNs")] export native_args crate::dns::resolver::promise_resolve_ns, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryNs")] export native_args crate::dns::resolver::resolve_ns, 2; with_declared(2))
        },
    );
    install(
        "resolveTlsa",
        Query::Record(Some(RecordKind::Tlsa)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryTlsa")] export native_args crate::dns::resolver::promise_resolve_tlsa, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryTlsa")] export native_args crate::dns::resolver::resolve_tlsa, 2; with_declared(2))
        },
    );
    install(
        "resolveTxt",
        Query::Record(Some(RecordKind::Txt)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryTxt")] export native_args crate::dns::resolver::promise_resolve_txt, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryTxt")] export native_args crate::dns::resolver::resolve_txt, 2; with_declared(2))
        },
    );
    install(
        "resolveSrv",
        Query::Record(Some(RecordKind::Srv)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.querySrv")] export native_args crate::dns::resolver::promise_resolve_srv, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.querySrv")] export native_args crate::dns::resolver::resolve_srv, 2; with_declared(2))
        },
    );
    install(
        "resolvePtr",
        Query::Record(Some(RecordKind::Ptr)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryPtr")] export native_args crate::dns::resolver::promise_resolve_ptr, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryPtr")] export native_args crate::dns::resolver::resolve_ptr, 2; with_declared(2))
        },
    );
    install(
        "resolveNaptr",
        Query::Record(Some(RecordKind::Naptr)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.queryNaptr")] export native_args crate::dns::resolver::promise_resolve_naptr, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.queryNaptr")] export native_args crate::dns::resolver::resolve_naptr, 2; with_declared(2))
        },
    );
    install(
        "resolveSoa",
        Query::Record(Some(RecordKind::Soa)),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.querySoa")] export native_args crate::dns::resolver::promise_resolve_soa, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.querySoa")] export native_args crate::dns::resolver::resolve_soa, 2; with_declared(2))
        },
    );
    install(
        "reverse",
        Query::Reverse,
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.getHostByAddr")] export native_args crate::dns::resolver::promise_reverse, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.getHostByAddr")] export native_args crate::dns::resolver::reverse, 2; with_declared(2))
        },
    );
    install(
        "resolve",
        Query::Record(None),
        if promises {
            crate::fn_info!(#[realm("node:dns/promises.Resolver.prototype.resolve")] export native_args crate::dns::resolver::promise_resolve, 2; with_declared(2))
        } else {
            crate::fn_info!(#[realm("node:dns.Resolver.prototype.resolve")] export native_args crate::dns::resolver::resolve, 3; with_declared(3))
        },
    );
    ctor.get_nanbox_f64()
}
