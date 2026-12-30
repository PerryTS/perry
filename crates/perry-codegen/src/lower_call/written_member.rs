//! `holder.member(args)` where the program writes `member` of a node module or
//! of a builtin (`process.cwd = f`, `Buffer.concat = f`): the receiver, one
//! read of the member, the arguments, then a call of the value that was read
//! with the receiver as `this`. HIR marks these receivers: a module's stands
//! in a sequence (`written_node_member_callee`), a global's is a read of its
//! name (`patched_builtin_call::live_namespace`, `js_global_get_or_throw_unresolved`).

use crate::lower_call::console_promise::SplitCallTail;
use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::native_export_value::{PreparedExport, default_namespace, prepare};
use crate::rooting::with_operands_rooted;
use crate::types::{DOUBLE, I64, PTR};
use perry_dispatch::native_callable_exports::export_value_symbol;

/// What the receiver of a written member is bound to.
enum Holder {
    /// The namespace or default object of this module.
    Namespace(String),
    /// A function object, whose statics the member is one of.
    Function,
}

fn holder(ctx: &FnCtx<'_>, object: &Expr) -> Option<Holder> {
    let global = match object {
        Expr::Sequence(parts) => {
            return match parts.as_slice() {
                [Expr::Number(_), path] => module_path_holder(ctx, path),
                _ => None,
            };
        }
        Expr::PropertyGet {
            object, property, ..
        } if matches!(object.as_ref(), Expr::GlobalThisExpr) => property,
        Expr::Call { callee, args, .. } => match (callee.as_ref(), args.as_slice()) {
            (Expr::ExternFuncRef { name, .. }, [Expr::String(global)])
                if name == "js_global_get_or_throw_unresolved" =>
            {
                global
            }
            _ => return None,
        },
        _ => return None,
    };
    match global.as_str() {
        "console" => Some(Holder::Namespace("console".to_string())),
        "crypto" => Some(Holder::Namespace("crypto.webcrypto".to_string())),
        // Plain objects: the method site's own probe answers these.
        "Math" | "JSON" | "Reflect" | "Atomics" | "Intl" | "WebAssembly" => None,
        // The other capitalized globals are constructors.
        name => (name.starts_with(|c: char| c.is_ascii_uppercase())
            && crate::expr::is_global_this_builtin_name(name))
        .then_some(Holder::Function),
    }
}

/// The holder a path from a module reference names: the module, its default
/// object, a namespace among its members (`util.types`) or a function among
/// them (`process.hrtime`).
fn module_path_holder(ctx: &FnCtx<'_>, path: &Expr) -> Option<Holder> {
    match path {
        // `(process as any).cwd()`: the global itself.
        Expr::PropertyGet {
            object, property, ..
        } if matches!(object.as_ref(), Expr::GlobalGet(_)) => {
            (property == "process").then(|| Holder::Namespace("process".to_string()))
        }
        Expr::NativeModuleRef(module) => {
            let module = module.strip_prefix("node:").unwrap_or(module);
            crate::nm_install::native_namespace_submodule_key(module)
                .is_none()
                .then(|| Holder::Namespace(module.to_string()))
        }
        Expr::PropertyGet {
            object, property, ..
        } => {
            if let (Expr::NativeModuleRef(module), "default") = (object.as_ref(), property.as_str())
            {
                default_namespace(module)?;
                let module = module.strip_prefix("node:").unwrap_or(module);
                return Some(Holder::Namespace(module.to_string()));
            }
            let Holder::Namespace(module) = module_path_holder(ctx, object)? else {
                return None;
            };
            if export_value_symbol(&module, property).is_some() {
                return Some(Holder::Function);
            }
            // `path.posix` is `path` itself on the host whose flavor it is.
            let host = if ctx.target_triple.contains("windows") {
                "path.win32"
            } else {
                "path.posix"
            };
            let member = format!("{module}.{property}");
            if member == host {
                return Some(Holder::Namespace("path".to_string()));
            }
            perry_dispatch::native_callable_exports::CALLABLE_EXPORT_TABLE
                .iter()
                .any(|(name, _)| *name == member)
                .then_some(Holder::Namespace(member))
        }
        _ => None,
    }
}

/// The read of one member of a module's namespace object.
pub(super) struct NamespaceMember<'a> {
    module: String,
    property: &'a str,
    getter: String,
    install: Option<&'static str>,
}

impl NamespaceMember<'_> {
    pub(super) fn emit(&self, ctx: &mut FnCtx<'_>, receiver: &str) -> String {
        if let Some(install) = self.install {
            ctx.block().call_void(install, &[]);
        }
        let mut bytes = |text: &str| {
            let idx = ctx.strings.intern(text);
            format!("@{}", ctx.strings.entry(idx).bytes_global)
        };
        let (module, property) = (bytes(&self.module), bytes(self.property));
        ctx.block().call(
            DOUBLE,
            "js_native_namespace_member",
            &[
                (DOUBLE, receiver),
                (PTR, &module),
                (I64, &self.module.len().to_string()),
                (PTR, &property),
                (I64, &self.property.len().to_string()),
                (PTR, &format!("@{}", self.getter)),
            ],
        )
    }
}

pub(super) fn try_lower_written_member_call(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    match holder(ctx, object) {
        Some(Holder::Namespace(module)) => {
            // The `performance` object's own functions share the table of
            // `perf_hooks`, whose exports object does not have them.
            if export_value_symbol(&module, property).is_none()
                || module == "perf_hooks"
                    && !perry_api_manifest::module_has_public_named_export(&module, property)
            {
                return Ok(None);
            }
            let Some(PreparedExport::Callable {
                symbol, install, ..
            }) = prepare(ctx.strings, &module, property, false)
            else {
                return Ok(None);
            };
            let member = NamespaceMember {
                module,
                property,
                getter: symbol,
                install,
            };
            super::console_promise::lower_namespace_member_call(ctx, &member, callee, args)
        }
        Some(Holder::Function)
            if crate::expr::method_site::method_site_enabled(ctx, property, args.len()) =>
        {
            let offset = ctx.strings.pending_call_offset();
            // Arguments that cannot tell when the member is read: the method
            // site reads and calls in one step, as for an unwritten static.
            // For the name of a builtin method (`concat`) that site searches a
            // function's member by name, so it stays two steps.
            if !crate::expr::method_site::is_function_member_key(property)
                && crate::builtin_proto::builtin_method(property, args.len()).is_none()
                && !crate::expr::method_site::args_may_observe_lookup(ctx, args)
            {
                let operands: Vec<&Expr> = std::iter::once(object.as_ref())
                    .chain(args.iter())
                    .collect();
                return with_operands_rooted(ctx, &operands, |ctx, values| {
                    Ok(Some(
                        super::console_promise::emit_native_method_str_dispatch(
                            ctx,
                            property,
                            offset,
                            &values[0],
                            &values[1..],
                        ),
                    ))
                });
            }
            super::console_promise::lower_split_method_call(
                ctx,
                object,
                property,
                args,
                offset,
                &[],
                SplitCallTail {
                    optional: None,
                    continuation: None,
                },
            )
            .map(Some)
        }
        _ => Ok(None),
    }
}
