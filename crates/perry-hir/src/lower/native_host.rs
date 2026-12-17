//! Browser realm reads and calls. Names select ordinary runtime operations;
//! they never establish a DOM brand or substitute a standalone Node intrinsic.
use super::expr_member::{static_member_prop_name, unwrap_transparent};
use super::{lower_expr, LoweringContext};
use crate::ir::*;
use anyhow::Result;
use swc_ecma_ast as ast;

pub(crate) fn constructor_name(name: &str) -> bool {
    matches!(
        name,
        "Function"
            | "FormData"
            | "MessageChannel"
            | "Event"
            | "DOMException"
            | "WebSocket"
            | "Worker"
            | "String"
            | "Number"
            | "Boolean"
            | "Date"
            | "Symbol"
            | "Object"
            | "Array"
            | "Map"
            | "Set"
            | "WeakMap"
            | "WeakSet"
            | "Promise"
            | "Error"
            | "TypeError"
            | "RangeError"
            | "ReferenceError"
            | "SyntaxError"
            | "EvalError"
            | "URIError"
            | "TextEncoder"
            | "TextDecoder"
            | "ArrayBuffer"
            | "Uint8Array"
            | "Headers"
            | "Request"
            | "Response"
            | "AbortController"
            | "AbortSignal"
            | "URL"
            | "URLSearchParams"
            | "Blob"
            | "File"
            | "ReadableStream"
            | "RegExp"
    )
}

/// An IdentifierReference `name` that resolves to the global environment: no
/// binding of the program (local, function, import, class, native module, a
/// lexical or class declared later in scope, a class declared anywhere in the
/// module) shadows it, and it is not a value
/// the language or the module wrapper binds. Under a native host the global
/// environment is the host realm's: Feather installs its own `console` and
/// timers there before the program runs, and every other global lives there
/// too. Such a reference reads the global, whatever its name.
pub(crate) fn global_reference(ctx: &LoweringContext, name: &str) -> bool {
    !ctx.native_completion_locals.contains_key(name)
        && !ctx.deferred_unknown_native_imports.contains_key(name)
        && !ctx.shadows_unqualified_global(name)
        && ctx.lookup_native_module(name).is_none()
        && ctx.resolve_class_self_binding(name).is_none()
        && ctx.resolve_class_inner_binding(name).is_none()
        && ctx.current_class_inner_name.as_deref() != Some(name)
        && !ctx.forward_lexical_names.contains(name)
        && !ctx.forward_class_names.contains(name)
        // A class the module declares at any depth binds the name when the
        // reference runs, even where the textual CJS hoister moved the
        // referencing code out of that class's scope (#8882).
        && !ctx.class_decl_names_any_depth.contains(name)
        // Non-writable value properties of the global object (folded exactly),
        // the global object itself, and the CommonJS wrapper's bindings.
        && !matches!(
            name,
            "undefined"
                | "NaN"
                | "Infinity"
                | "globalThis"
                | "arguments"
                | "require"
                | "module"
                | "exports"
                | "__dirname"
                | "__filename"
        )
}

/// `typeof x` of a global reference: the non-throwing read of the global
/// environment (GetValue is skipped for an unresolvable reference), behind any
/// `with` object that may bind the name. `typeof <member>` rooted at a global
/// is the type of that member's ordinary read. No name folds to a type here:
/// the host realm may have replaced or removed the global.
pub(super) fn lower_typeof(
    ctx: &mut LoweringContext,
    argument: &ast::Expr,
    byte_offset: u32,
) -> Result<Option<Expr>> {
    match unwrap_transparent(argument) {
        ast::Expr::Ident(ident) if global_reference(ctx, ident.sym.as_ref()) => {
            let name = ident.sym.as_ref();
            let global = Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::ExternFuncRef {
                    name: "js_global_get_optional".to_string(),
                    param_types: vec![crate::types::Type::Any],
                    return_type: crate::types::Type::Any,
                }),
                args: vec![Expr::String(name.to_string())],
                type_args: Vec::new(),
                byte_offset,
                callee_text: None,
            };
            let with_envs = ctx.active_with_envs_for_ident(name);
            Ok(Some(Expr::TypeOf(Box::new(
                super::lower_expr::wrap_with_gets(name, global, with_envs),
            ))))
        }
        ast::Expr::Member(member) if native_language_global_root(ctx, &member.obj) => {
            Ok(Some(Expr::TypeOf(Box::new(lower_expr(ctx, argument)?))))
        }
        _ => Ok(None),
    }
}

pub(crate) fn native_fetch_member(expression: &ast::Expr) -> bool {
    match unwrap_transparent(expression) {
        ast::Expr::Member(member) => {
            native_fetch_property(&member.prop)
                || (static_member_prop_name(&member.prop)
                    .is_some_and(|name| matches!(name.as_str(), "call" | "apply" | "bind"))
                    && native_fetch_member(&member.obj))
        }
        _ => false,
    }
}

pub(crate) fn native_fetch_property(property: &ast::MemberProp) -> bool {
    // Names select ordinary Get semantics, never a guessed Fetch brand or a
    // standalone host function. This also preserves authored/local shadows.
    static_member_prop_name(property).is_some_and(|name| {
        matches!(
            name.as_str(),
            "encode"
                | "encodeInto"
                | "decode"
                | "arrayBuffer"
                | "blob"
                | "bytes"
                | "formData"
                | "json"
                | "text"
                | "textStream"
                | "clone"
                | "append"
                | "delete"
                | "get"
                | "getSetCookie"
                | "has"
                | "set"
                | "forEach"
                | "entries"
                | "keys"
                | "values"
                | "abort"
                | "throwIfAborted"
                | "any"
                | "timeout"
                | "error"
                | "redirect"
                | "body"
                | "bodyUsed"
                | "headers"
                | "ok"
                | "redirected"
                | "status"
                | "statusText"
                | "type"
                | "url"
                | "cache"
                | "credentials"
                | "destination"
                | "duplex"
                | "integrity"
                | "isHistoryNavigation"
                | "keepalive"
                | "method"
                | "mode"
                | "referrer"
                | "referrerPolicy"
                | "signal"
                | "aborted"
                | "reason"
                | "onabort"
                | "createObjectURL"
                | "revokeObjectURL"
                | "href"
                | "origin"
                | "protocol"
                | "username"
                | "password"
                | "host"
                | "hostname"
                | "port"
                | "pathname"
                | "searchParams"
                | "hash"
                | "sort"
                | "size"
                | "stream"
                | "name"
                | "lastModified"
                | "webkitRelativePath"
                | "getReader"
                | "cancel"
                | "tee"
                | "pipeTo"
                | "pipeThrough"
                | "locked"
                | "closed"
                | "read"
                | "releaseLock"
                | "subtle"
                | "randomUUID"
                | "getRandomValues"
                | "importKey"
                | "exportKey"
                | "generateKey"
                | "sign"
                | "verify"
                | "digest"
                | "encrypt"
                | "decrypt"
                | "deriveBits"
                | "deriveKey"
                | "wrapKey"
                | "unwrapKey"
                | "replace"
                | "replaceAll"
                | "search"
                | "matchAll"
                | "test"
                | "exec"
                | "source"
                | "flags"
                | "lastIndex"
                | "global"
                | "ignoreCase"
                | "multiline"
                | "dotAll"
                | "sticky"
                | "unicode"
                | "unicodeSets"
                | "hasIndices"
        )
    })
}

/// An expression rooted at a value of the host realm: a global reference, the
/// unshadowed `globalThis`, or `import.meta`, through members, calls, `new` and
/// a comma's last operand. Members and calls on it are ordinary Get / Call on
/// that value; no name selects a Perry intrinsic.
pub(crate) fn native_language_global_root(ctx: &LoweringContext, expression: &ast::Expr) -> bool {
    match unwrap_transparent(expression) {
        ast::Expr::Ident(ident) => {
            let name = ident.sym.as_ref();
            global_reference(ctx, name)
                || (name == "globalThis" && !ctx.shadows_unqualified_global(name))
        }
        ast::Expr::MetaProp(meta) => meta.kind == ast::MetaPropKind::ImportMeta,
        ast::Expr::Member(member) => native_language_global_root(ctx, &member.obj),
        ast::Expr::Seq(sequence) => sequence
            .exprs
            .last()
            .is_some_and(|last| native_language_global_root(ctx, last)),
        ast::Expr::Call(call) => {
            matches!(&call.callee, ast::Callee::Expr(callee) if native_language_global_root(ctx, callee))
        }
        ast::Expr::New(new_expr) => native_language_global_root(ctx, &new_expr.callee),
        _ => false,
    }
}

/// `new <callee>` constructs with the host realm's constructor: a global
/// reference, a browser constructor name, an alias of one, or a member read
/// rooted at the global environment. Such a `new` is the [[Construct]] of
/// whatever value the callee reads, so it proves no Perry Web-class brand of
/// its result: the host decides what it builds (Feather's `URL` is Blink's
/// DOMURL). `callee` is the peeled callee of the `new`.
pub(crate) fn host_constructs(ctx: &LoweringContext, callee: &ast::Expr) -> bool {
    match callee {
        ast::Expr::Ident(ident) => {
            constructor_name(ident.sym.as_ref())
                || global_reference(ctx, ident.sym.as_ref())
                || (ctx.lookup_class(ident.sym.as_ref()).is_none()
                    && ctx
                        .resolve_class_alias(ident.sym.as_ref())
                        .is_some_and(|name| constructor_name(&name)))
        }
        ast::Expr::Member(member) => match &member.prop {
            ast::MemberProp::Ident(name) => {
                constructor_name(name.sym.as_ref()) || native_language_global_root(ctx, &member.obj)
            }
            ast::MemberProp::Computed(_) => true,
            _ => false,
        },
        _ => false,
    }
}

/// The ECMA-262 constructors. A native host's realm shares Perry's language
/// intrinsics (Date, the typed arrays, Set, the Error family, ...), so a
/// construction through one of these names keeps its brand.
fn language_constructor(name: &str) -> bool {
    crate::ir::is_error_builtin_name(name)
        || (crate::ir::is_other_builtin_constructor_name(name) && name != "URL")
        || crate::ir::typed_array_kind_for_name(name).is_some()
        || matches!(name, "WeakRef" | "FinalizationRegistry" | "Proxy")
}

/// `new <callee>` builds a host object: the host realm constructs it
/// ([`host_constructs`]) and the callee names no ECMA-262 constructor, so the
/// result carries no Perry Web-class brand (NH-NEW-BRAND).
pub(crate) fn host_builds_web_object(ctx: &LoweringContext, callee: &ast::Expr) -> bool {
    host_constructs(ctx, callee)
        && match callee {
            ast::Expr::Ident(ident) => !language_constructor(ident.sym.as_ref()),
            _ => true,
        }
}

pub(super) fn lower_new(
    ctx: &mut LoweringContext,
    new_expr: &ast::NewExpr,
) -> Result<Option<Expr>> {
    use super::expr_new::{lower_new_spread_args, lower_optional_args, peel_new_callee};
    let callee_expr = peel_new_callee(&new_expr.callee);
    let new_byte_offset = new_expr.span.lo.0;
    if host_constructs(ctx, callee_expr) {
        // Preserve the actual callee, including a shadowed identifier or
        // getter, and evaluate it exactly once before all arguments.
        let callee = Box::new(lower_expr(ctx, callee_expr)?);
        if let Some(args) = new_expr.args.as_deref() {
            if args.iter().any(|arg| arg.spread.is_some()) {
                return Ok(Some(Expr::NewDynamicSpread {
                    callee,
                    args: lower_new_spread_args(ctx, args)?,
                    byte_offset: new_byte_offset,
                    byte_end: new_expr.span.hi.0,
                    callee_text: None,
                }));
            }
        }
        return Ok(Some(Expr::NewDynamic {
            callee,
            args: lower_optional_args(ctx, new_expr.args.as_deref())?,
            byte_offset: new_byte_offset,
            byte_end: new_expr.span.hi.0,
            callee_text: None,
            cjs_class_ref: None,
        }));
    }
    Ok(None)
}

pub(super) fn lower_call(ctx: &mut LoweringContext, call: &ast::CallExpr) -> Result<Option<Expr>> {
    if let ast::Callee::Expr(callee) = &call.callee {
        // These names are shared by real DOM collections, arrays, typed
        // arrays and authored objects. Their actual member lookup must precede
        // argument evaluation; a name alone cannot establish Array identity.
        // Reuse the existing rooted native Get+Call operation, retaining the
        // original receiver and all arguments (including ignored extras).
        if native_language_global_root(ctx, callee)
            || native_fetch_member(callee)
            || matches!(unwrap_transparent(callee),
                ast::Expr::Member(member) if matches!(static_member_prop_name(&member.prop).as_deref(),
                    Some("values" | "keys" | "entries")))
        {
            if let ast::Expr::Member(member) = unwrap_transparent(callee) {
                if !matches!(&member.prop, ast::MemberProp::PrivateName(_)) {
                    let object = Box::new(lower_expr(ctx, &member.obj)?);
                    let key = match &member.prop {
                        ast::MemberProp::Ident(name) => Expr::String(name.sym.to_string()),
                        ast::MemberProp::Computed(key) => lower_expr(ctx, &key.expr)?,
                        ast::MemberProp::PrivateName(_) => unreachable!(),
                    };
                    // Compiler-private operation, not a JS namespace. Codegen
                    // captures GetValue before arguments and preserves receiver.
                    // `call` passes the arguments themselves; only a spread
                    // argument needs the `apply` form's argument array.
                    let (method, args) = if call.args.iter().any(|arg| arg.spread.is_some()) {
                        let mut arguments = Vec::with_capacity(call.args.len());
                        for argument in &call.args {
                            let value = lower_expr(ctx, &argument.expr)?;
                            arguments.push(if argument.spread.is_some() {
                                crate::ir::ArrayElement::Spread(value)
                            } else {
                                crate::ir::ArrayElement::Expr(value)
                            });
                        }
                        ("apply", vec![key, Expr::ArraySpread(arguments)])
                    } else {
                        let mut args = Vec::with_capacity(call.args.len() + 1);
                        args.push(key);
                        for argument in &call.args {
                            args.push(lower_expr(ctx, &argument.expr)?);
                        }
                        ("call", args)
                    };
                    return Ok(Some(Expr::NativeMethodCall {
                        module: "__perry_native_language".to_string(),
                        class_name: None,
                        object: Some(object),
                        method: method.to_string(),
                        args,
                        byte_offset: crate::lower::member_token(member),
                    }));
                }
            }
            // Lower the real callee before arguments; no named builtin or
            // namespace rewrites may replace a reassigned/shadowed function.
            let callee = Box::new(lower_expr(ctx, callee)?);
            let mut args = Vec::with_capacity(call.args.len());
            for argument in &call.args {
                args.push(lower_expr(ctx, &argument.expr)?);
            }
            let type_args = call
                .type_args
                .as_ref()
                .map(|types| {
                    types
                        .params
                        .iter()
                        .map(|ty| crate::lower_types::extract_ts_type_with_ctx(ty, Some(ctx)))
                        .collect()
                })
                .unwrap_or_default();
            if call.args.iter().any(|arg| arg.spread.is_some()) {
                return Ok(Some(Expr::CallSpread {
                    callee,
                    args: call
                        .args
                        .iter()
                        .zip(args)
                        .map(|(arg, value)| {
                            if arg.spread.is_some() {
                                CallArg::Spread(value)
                            } else {
                                CallArg::Expr(value)
                            }
                        })
                        .collect(),
                    type_args,
                    byte_offset: call.span.lo.0,
                    byte_end: call.span.hi.0,
                    callee_text: None,
                }));
            }
            return Ok(Some(Expr::Call {
                callee,
                args,
                type_args,
                byte_offset: call.span.lo.0,
                byte_end: call.span.hi.0,
                callee_text: None,
            }));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lowered(body: &str) -> Module {
        let source = format!("function go(first: any, second: any, third: any) {{ {body} }}");
        let ast = perry_parser::parse_typescript(&source, "browser.ts").unwrap();
        crate::lower_module_full(
            &ast,
            "browser",
            "browser.ts",
            41,
            None,
            None,
            None,
            false,
            false,
        )
        .unwrap()
        .0
    }
    fn returned(module: &Module) -> &Expr {
        module
            .functions
            .iter()
            .find(|f| f.name == "go")
            .unwrap()
            .body
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Return(Some(expr), _) => Some(expr),
                _ => None,
            })
            .unwrap()
    }
    #[test]
    fn native_host_constructors_keep_actual_callee_arguments_spreads_and_shadowing() {
        for name in [
            "String",
            "Number",
            "Boolean",
            "Event",
            "DOMException",
            "WebSocket",
            "Worker",
            "FormData",
            "Date",
            "Map",
            "TextEncoder",
            "Response",
        ] {
            for callee in [
                name.to_owned(),
                format!("globalThis.{name}"),
                format!("first['{name}']"),
            ] {
                let module = lowered(&format!("return new {callee}(first(), second(), third());"));
                let Expr::NewDynamic { args, .. } = returned(&module) else {
                    panic!("specialized {callee}")
                };
                assert_eq!(args.len(), 3);
                assert!(args.iter().all(|arg| matches!(arg, Expr::Call { .. })));
                let module = lowered(&format!(
                    "return new {callee}(first(), ...second(), third());"
                ));
                assert!(matches!(returned(&module), Expr::NewDynamicSpread { .. }));
            }
            let module = lowered(&format!(
                "const {name} = first; return new {name}(second());"
            ));
            assert!(matches!(returned(&module), Expr::NewDynamic { callee, .. }
                if matches!(**callee, Expr::LocalGet(_))));
        }
    }
    #[test]
    fn native_host_browser_worker_preserves_overrides_and_local_class_shadowing() {
        for source in [
            "return new Worker(first());",
            "return new globalThis.Worker(first());",
            "globalThis.Worker=first; return new Worker(second());",
            "class Worker {} return new Worker();",
        ] {
            let module = lowered(source);
            let actual = returned(&module);
            if source.starts_with("class ") {
                assert!(
                    matches!(actual, Expr::Conditional { condition, then_expr, else_expr, .. }
                    if matches!(**condition, Expr::ClassIsFirstEvaluation { .. })
                    && matches!(**then_expr, Expr::New { ref class_name, .. } if class_name.starts_with("Worker"))
                    && matches!(**else_expr, Expr::NewDynamic { .. })),
                    "{actual:?}"
                );
            } else {
                assert!(
                    matches!(actual, Expr::NewDynamic { .. }),
                    "{source}: {actual:?}"
                );
            }
            assert!(!format!("{module:?}").contains("WorkerNew"));
            assert!(module.imports.iter().all(|i| i.source != "worker_threads"));
        }
    }

    #[test]
    fn native_host_member_calls_preserve_receiver_and_spread_structure() {
        for callee in [
            "Object.create",
            "Array.from",
            "first.entries",
            "first.append",
            "first.json",
            "first.encode",
        ] {
            let module = lowered(&format!("return {callee}(first(), ...second(), third());"));
            let Expr::NativeMethodCall {
                module,
                object,
                args,
                ..
            } = returned(&module)
            else {
                panic!("lost member {callee}")
            };
            assert_eq!(module, "__perry_native_language");
            assert!(object.is_some());
            let Expr::ArraySpread(arguments) = &args[1] else {
                panic!("lost argument positions")
            };
            assert!(matches!(
                arguments.as_slice(),
                [
                    ArrayElement::Expr(_),
                    ArrayElement::Spread(_),
                    ArrayElement::Expr(_)
                ]
            ));
        }
    }
    /// A call rooted at a global without a spread argument passes its
    /// arguments in place (`call`), in source order after the key, for every
    /// arity: no argument array. Any spread keeps the `apply` array form.
    #[test]
    fn native_host_fixed_arity_member_calls_pass_arguments_in_place() {
        for callee in [
            "Math.min",
            "Object.entries",
            "Array.isArray",
            "document.createElement",
            "globalThis.probe.m",
            "console.log",
        ] {
            for arity in 0..=9 {
                let list: Vec<String> = (0..arity).map(|i| format!("\"a{i}\"")).collect();
                let module = lowered(&format!("return {callee}({});", list.join(", ")));
                let Expr::NativeMethodCall {
                    module,
                    method,
                    object,
                    args,
                    ..
                } = returned(&module)
                else {
                    panic!("{callee}/{arity}: lost the member call")
                };
                assert_eq!(module, "__perry_native_language");
                assert_eq!(method, "call", "{callee}/{arity}");
                assert!(object.is_some());
                assert_eq!(args.len(), arity + 1, "{callee}/{arity}");
                assert!(!args.iter().any(|a| matches!(a, Expr::ArraySpread(_))));
                for (i, argument) in args[1..].iter().enumerate() {
                    assert!(
                        matches!(argument, Expr::String(s) if *s == format!("a{i}")),
                        "{callee}/{arity}: argument {i} = {argument:?}"
                    );
                }
            }
            let module = lowered(&format!("return {callee}(first(), ...second());"));
            assert!(
                matches!(returned(&module), Expr::NativeMethodCall { method, args, .. }
                    if method == "apply" && matches!(args.as_slice(), [_, Expr::ArraySpread(_)])),
                "{callee}: spread lost the array form"
            );
        }
        // A computed key is the first operand, before the arguments.
        let module = lowered("return Math[first()](second(), third());");
        assert!(
            matches!(returned(&module), Expr::NativeMethodCall { method, args, .. }
                if method == "call" && args.len() == 3 && !matches!(args[0], Expr::String(_))),
            "{:?}",
            returned(&module)
        );
        // A bare global call and `new` on a global member keep their own forms.
        let module = lowered("return parseInt(first(), 10);");
        assert!(matches!(returned(&module), Expr::Call { callee, args, .. }
            if is_global_reference(callee, "parseInt") && args.len() == 2));
        let module = lowered("return new Intl.Collator(first());");
        assert!(matches!(returned(&module), Expr::NewDynamic { .. }));
    }

    #[test]
    fn native_host_primitive_calls_and_namespace_calls_read_the_realm() {
        for name in ["String", "Number", "Boolean"] {
            let module = lowered(&format!("return {name}(first());"));
            assert!(matches!(returned(&module), Expr::Call { callee, args, .. }
                if is_global_reference(callee, name) && args.len() == 1));
            let module = lowered(&format!("return globalThis.{name}(first());"));
            assert!(
                matches!(returned(&module), Expr::NativeMethodCall { module, .. }
                if module == "__perry_native_language")
            );
            let module = lowered(&format!("const {name} = first; return {name}(second());"));
            assert!(matches!(returned(&module), Expr::Call { callee, .. }
                if matches!(**callee, Expr::LocalGet(_))));
        }
        for callee in ["JSON.parse", "console.log", "globalThis.JSON.stringify"] {
            let module = lowered(&format!("return {callee}(first());"));
            assert!(
                matches!(returned(&module), Expr::NativeMethodCall { module, object, .. }
                if module == "__perry_native_language" && object.is_some())
            );
        }
    }

    #[test]
    fn native_host_globals_do_not_replace_local_classes() {
        let module = lowered("class Event {} return Event;");
        assert!(matches!(
            returned(&module),
            Expr::LocalGet(_) | Expr::ClassRef(_)
        ));
        let module = lowered("return Event;");
        assert!(
            is_global_reference(returned(&module), "Event"),
            "{:?}",
            returned(&module)
        );
    }

    fn extern_call<'a>(expr: &'a Expr, extern_name: &str) -> Option<&'a str> {
        match expr {
            Expr::Call { callee, args, .. } => match (callee.as_ref(), args.as_slice()) {
                (Expr::ExternFuncRef { name, .. }, [Expr::String(key)]) if name == extern_name => {
                    Some(key.as_str())
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// `js_global_get_or_throw_unresolved(name)`: a global reference.
    fn is_global_reference(expr: &Expr, name: &str) -> bool {
        extern_call(expr, "js_global_get_or_throw_unresolved") == Some(name)
    }

    /// `js_global_get_optional(name)`: a global reference under `typeof`.
    fn is_optional_global_reference(expr: &Expr, name: &str) -> bool {
        extern_call(expr, "js_global_get_optional") == Some(name)
    }

    /// The host realm replaces `console` and the timers, and owns every other
    /// global: a bare global is a global reference whatever its name, never an
    /// `ExternFuncRef` to a Perry intrinsic or the `GlobalGet(0)` sentinel.
    #[test]
    fn native_host_bare_global_identifiers_are_global_references() {
        for name in [
            "Object",
            "Math",
            "JSON",
            "Intl",
            "Atomics",
            "console",
            "fetch",
            "setTimeout",
            "setInterval",
            "clearTimeout",
            "clearInterval",
            "structuredClone",
            "btoa",
            "parseInt",
            "process",
            "Buffer",
            "document",
            "window",
        ] {
            let module = lowered(&format!("return {name};"));
            let ret = returned(&module);
            assert!(is_global_reference(ret, name), "{name}: {ret:?}");
        }
        // A bare call of the value: callee = the global reference.
        for name in [
            "fetch",
            "setTimeout",
            "clearInterval",
            "structuredClone",
            "parseInt",
        ] {
            let module = lowered(&format!("return {name}(first(), 0);"));
            assert!(
                matches!(returned(&module), Expr::Call { callee, args, .. }
                    if is_global_reference(callee, name) && args.len() == 2),
                "{name}: {:?}",
                returned(&module)
            );
        }
    }

    #[test]
    fn native_host_global_references_keep_shadowing_and_language_values() {
        let module = lowered("const setTimeout = first(); return setTimeout;");
        assert!(matches!(returned(&module), Expr::LocalGet(_)));
        let module = lowered("function console() {} return console;");
        assert!(!is_global_reference(returned(&module), "console"));
        let module = lowered("return undefined;");
        assert!(matches!(returned(&module), Expr::Undefined));
        let module = lowered("return globalThis;");
        assert!(!is_global_reference(returned(&module), "globalThis"));
    }

    /// Calls and reads rooted at a global (bare or through `globalThis`) are
    /// the generic Get(+Call) on the global's value, for every name.
    #[test]
    fn native_host_members_rooted_at_globals_are_ordinary_gets() {
        for callee in [
            "console.log",
            "globalThis.console.log",
            "Atomics.add",
            "process.nextTick",
            "Intl.getCanonicalLocales",
            "globalThis.setTimeout",
        ] {
            let module = lowered(&format!("return {callee}(first());"));
            assert!(
                matches!(returned(&module), Expr::NativeMethodCall { module, object, .. }
                    if module == "__perry_native_language" && object.is_some()),
                "{callee}: {:?}",
                returned(&module)
            );
        }
        for read in [
            "globalThis.console",
            "globalThis.setTimeout",
            "console.log",
            "process.env",
        ] {
            let module = lowered(&format!("return {read};"));
            assert!(
                matches!(returned(&module), Expr::IndexGet { .. }),
                "{read}: {:?}",
                returned(&module)
            );
        }
        let module = lowered("return console.log;");
        let Expr::IndexGet { object, .. } = returned(&module) else {
            unreachable!()
        };
        assert!(is_global_reference(object, "console"), "{object:?}");
    }

    #[test]
    fn native_host_typeof_of_globals_is_the_optional_global_reference() {
        for name in [
            "setTimeout",
            "clearInterval",
            "console",
            "fetch",
            "gc",
            "Function",
            "Iterator",
            "Map",
            "process",
            "nfhAbsentGlobal",
        ] {
            let module = lowered(&format!("return typeof {name};"));
            let ret = returned(&module);
            assert!(
                matches!(ret, Expr::TypeOf(inner) if is_optional_global_reference(inner, name)),
                "{name}: {ret:?}"
            );
        }
        // A member rooted at a global: the type of its ordinary read, no fold.
        for operand in [
            "Math.max",
            "process.memoryUsage.rss",
            "globalThis.setTimeout",
        ] {
            let module = lowered(&format!("return typeof {operand};"));
            let ret = returned(&module);
            assert!(
                matches!(ret, Expr::TypeOf(inner) if matches!(**inner, Expr::IndexGet { .. })),
                "{operand}: {ret:?}"
            );
        }
        let module = lowered("const setTimeout = first(); return typeof setTimeout;");
        assert!(!matches!(returned(&module), Expr::TypeOf(inner)
            if is_optional_global_reference(inner, "setTimeout")));
    }

    #[test]
    fn native_host_new_of_any_global_reads_the_realm() {
        for callee in [
            "Float64Array",
            "Intl.NumberFormat",
            "WeakRef",
            "Proxy",
            "URL",
            "Blob",
            "TextEncoder",
            "FinalizationRegistry",
            "EventTarget",
            "CustomEvent",
            "DOMException",
            "ReadableStream",
            "globalThis.URL",
            "globalThis.FinalizationRegistry",
        ] {
            let module = lowered(&format!("return new {callee}(first());"));
            assert!(
                matches!(returned(&module), Expr::NewDynamic { .. }),
                "{callee}: {:?}",
                returned(&module)
            );
        }
    }

    fn go_body(module: &Module) -> String {
        let go = module.functions.iter().find(|f| f.name == "go").unwrap();
        format!("{:?}", go.body)
    }

    /// NH-NEW-BRAND: the host realm's ECMA-262 intrinsics are Perry's own.
    #[test]
    fn native_host_ecma_constructions_keep_their_types() {
        let module = lowered(
            "const s = new Set(); const a = new Uint8Array(first()); return s.size + a.length;",
        );
        let text = go_body(&module);
        assert!(text.contains("Generic { base: \"Set\""), "{text}");
        assert!(text.contains("Named(\"Uint8Array\")"), "{text}");
    }

    /// NH-NEW-BRAND: a `new` of a host Web constructor builds the host's
    /// object (Feather's `URL` is Blink's DOMURL), so neither the bound local
    /// nor the immediate receiver is Perry's URL / URLPattern / TextEncoder:
    /// members are the ordinary Get/Set/Call, never a Perry Web intrinsic.
    #[test]
    fn native_host_web_constructions_carry_no_perry_brand() {
        for body in [
            "const u = new URL(first()); u.search = \"\"; u.searchParams.set(\"a\", second()); return u.toString();",
            "const u = new URL(first()); return u.href + u.toJSON();",
            "return new URL(first()).toString();",
            "new URL(first()).search = second(); return 0;",
            "const u = new globalThis.URL(first()); return u.toString();",
            "const U = globalThis.URL; const u = new U(first()); u.hash = \"\"; return u.toString();",
            "const p = new URLSearchParams(first()); return p.size + p.toString();",
            "const e = new TextEncoder(); return e.encode(first());",
            "const d = new TextDecoder(); return d.decode(first());",
            "return new URLPattern(first()).test(second());",
            "const ev = new CustomEvent(first()); return ev.detail;",
            "const x = new DOMException(first()); return x.name;",
        ] {
            let module = lowered(body);
            let text = go_body(&module);
            assert!(text.contains("NewDynamic"), "{body}: {text}");
            for perry_web in [
                "Url",
                "TextEncoderNew",
                "TextEncoderEncode",
                "TextDecoderNew",
                "TextDecoderDecode",
                "Named(\"URL",
                "Named(\"TextEncoder",
                "Named(\"TextDecoder",
                "Named(\"CustomEvent",
                "Named(\"DOMException",
            ] {
                assert!(!text.contains(perry_web), "{body}: {perry_web} in {text}");
            }
        }
    }
}
