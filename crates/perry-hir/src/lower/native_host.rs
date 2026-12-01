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

pub(crate) fn global_name(name: &str) -> bool {
    constructor_name(name)
        || matches!(
            name,
            "eval"
                | "WebAssembly"
                | "Math"
                | "JSON"
                | "console"
                | "Reflect"
                | "fetch"
                | "crypto"
                | "setTimeout"
                | "setInterval"
                | "clearTimeout"
                | "clearInterval"
                | "setImmediate"
                | "clearImmediate"
                | "queueMicrotask"
                | "performance"
        )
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

pub(crate) fn native_language_global_root(expression: &ast::Expr) -> bool {
    match unwrap_transparent(expression) {
        ast::Expr::Ident(name) => global_name(name.sym.as_ref()),
        ast::Expr::MetaProp(meta) => meta.kind == ast::MetaPropKind::ImportMeta,
        ast::Expr::Member(member) => {
            if let ast::Expr::Ident(root) = unwrap_transparent(&member.obj) {
                if matches!(root.sym.as_ref(), "globalThis" | "window" | "self") {
                    return static_member_prop_name(&member.prop)
                        .is_some_and(|name| global_name(&name));
                }
            }
            native_language_global_root(&member.obj)
        }
        ast::Expr::Seq(sequence) => sequence
            .exprs
            .last()
            .is_some_and(|last| native_language_global_root(last)),
        ast::Expr::Call(call) => {
            matches!(&call.callee, ast::Callee::Expr(callee) if native_language_global_root(callee))
        }
        ast::Expr::New(new_expr) => native_language_global_root(&new_expr.callee),
        _ => false,
    }
}

pub(super) fn lower_new(
    ctx: &mut LoweringContext,
    new_expr: &ast::NewExpr,
) -> Result<Option<Expr>> {
    use super::expr_new::{lower_new_spread_args, lower_optional_args, peel_new_callee};
    let callee_expr = peel_new_callee(&new_expr.callee);
    let new_byte_offset = new_expr.span.lo.0;
    let browser_constructor = match callee_expr {
        ast::Expr::Ident(ident) => {
            constructor_name(ident.sym.as_ref())
                || (ctx.lookup_class(ident.sym.as_ref()).is_none()
                    && ctx
                        .resolve_class_alias(ident.sym.as_ref())
                        .is_some_and(|name| constructor_name(&name)))
        }
        ast::Expr::Member(member) => match &member.prop {
            ast::MemberProp::Ident(name) => constructor_name(name.sym.as_ref()),
            ast::MemberProp::Computed(_) => true,
            _ => false,
        },
        _ => false,
    };
    if browser_constructor {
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
                }));
            }
        }
        return Ok(Some(Expr::NewDynamic {
            callee,
            args: lower_optional_args(ctx, new_expr.args.as_deref())?,
            byte_offset: new_byte_offset,
            byte_end: new_expr.span.hi.0,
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
        if native_language_global_root(callee)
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
                    let mut arguments = Vec::with_capacity(call.args.len());
                    for argument in &call.args {
                        let value = lower_expr(ctx, &argument.expr)?;
                        arguments.push(if argument.spread.is_some() {
                            crate::ir::ArrayElement::Spread(value)
                        } else {
                            crate::ir::ArrayElement::Expr(value)
                        });
                    }
                    // Compiler-private operation, not a JS namespace. Codegen
                    // captures GetValue before arguments and preserves receiver.
                    return Ok(Some(Expr::NativeMethodCall {
                        module: "__perry_native_language".to_string(),
                        class_name: None,
                        object: Some(object),
                        method: "apply".to_string(),
                        args: vec![key, Expr::ArraySpread(arguments)],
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
                }));
            }
            return Ok(Some(Expr::Call {
                callee,
                args,
                type_args,
                byte_offset: call.span.lo.0,
                byte_end: call.span.hi.0,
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
                    && matches!(**then_expr, Expr::New { ref class_name, .. } if class_name == "Worker")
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
    #[test]
    fn native_host_primitive_calls_and_namespace_calls_read_the_realm() {
        for name in ["String", "Number", "Boolean"] {
            let module = lowered(&format!("return {name}(first());"));
            assert!(matches!(returned(&module), Expr::Call { callee, args, .. }
                if matches!(**callee, Expr::Sequence(_)) && args.len() == 1));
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
        assert!(matches!(returned(&module), Expr::Sequence(values)
            if matches!(values.last(), Some(Expr::IndexGet { object, .. }) if matches!(**object, Expr::GlobalThisExpr))));
    }
}
