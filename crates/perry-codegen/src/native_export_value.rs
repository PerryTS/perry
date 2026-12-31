//! A static member names its export declaration, not its containing dispatcher.
use crate::{
    block::LlBlock,
    strings::StringPool,
    types::{DOUBLE, I32, PTR},
};

pub(crate) enum PreparedExport {
    Callable {
        symbol: String,
        observe: &'static str,
        /// The provider hook the export's body dispatches through, called
        /// before the value is read (`provider_install`).
        install: Option<&'static str>,
    },
    SubmoduleMember {
        install: &'static str,
        source: String,
        member: String,
        helper: &'static str,
    },
    Submodule {
        install: &'static str,
        key: String,
        key_len: String,
        default: String,
    },
}
impl PreparedExport {
    pub(crate) fn emit(self, block: &mut LlBlock) -> String {
        match self {
            Self::Callable {
                symbol,
                observe,
                install,
            } => {
                if let Some(install) = install {
                    block.call_void(install, &[]);
                }
                block.call(DOUBLE, &symbol, &[(I32, observe)])
            }
            Self::SubmoduleMember {
                install,
                source,
                member,
                helper,
            } => {
                block.call_void(install, &[]);
                let source = block.load(DOUBLE, &source);
                let member = block.load(DOUBLE, &member);
                block.call(DOUBLE, helper, &[(DOUBLE, &source), (DOUBLE, &member)])
            }
            Self::Submodule {
                install,
                key,
                key_len,
                default,
            } => {
                block.call_void(install, &[]);
                block.call(
                    DOUBLE,
                    "js_node_submodule_export_as_function",
                    &[(PTR, &key), (I32, &key_len), (PTR, &default), (I32, "7")],
                )
            }
        }
    }
}
/// An export whose body is implemented by a provider crate, not the runtime:
/// the runtime body dispatches through a pointer only that provider's hook
/// registers. Bun's `listen`/`connect` live in perry-ext-net
/// (`js_bun_tcp_nm_install` registers them; calling it also links that
/// provider). An export with no static callable needs its module's bucket.
/// Every other callable export's body is the runtime's own.
fn provider_install(module: &str, export: &str) -> Option<&'static str> {
    match (module, export) {
        ("bun", "listen" | "connect") => Some("js_bun_tcp_nm_install"),
        ("fs", "lchmod" | "lchmodSync") => Some("js_nm_install_fs"),
        _ => None,
    }
}

pub(crate) fn prepare(
    strings: &mut StringPool,
    source: &str,
    export: &str,
    observe_writes: bool,
) -> Option<PreparedExport> {
    if source.strip_prefix("node:").unwrap_or(source) == "fs/promises" && export == "constants" {
        return prepare(strings, "fs", "constants", observe_writes);
    }
    // `require("path/posix")` IS `require("path").posix` (and the same for
    // win32) on every host: the default import is that one value.
    if export == "default" {
        match source.strip_prefix("node:").unwrap_or(source) {
            "path/posix" => return prepare(strings, "path", "posix", observe_writes),
            "path/win32" => return prepare(strings, "path", "win32", observe_writes),
            _ => {}
        }
    }
    if export != "default"
        && let Some(symbol) =
            perry_dispatch::native_submodule_exports::export_value_symbol(source, export)
    {
        return Some(PreparedExport::Callable {
            symbol: symbol.to_string(),
            observe: if observe_writes { "1" } else { "0" },
            install: None,
        });
    }
    let callable_source = match source.strip_prefix("node:").unwrap_or(source) {
        "util/types" => "util.types",
        "path/posix" => "path.posix",
        "path/win32" => "path.win32",
        other => other,
    };
    // A listed path (`hrtime.bigint`) is no export of the module.
    let callable = (!export.contains('.')).then(|| {
        perry_dispatch::native_callable_exports::export_value_symbol(callable_source, export)
    });
    if let Some(symbol) = callable.flatten() {
        return Some(PreparedExport::Callable {
            symbol,
            observe: if observe_writes { "1" } else { "0" },
            install: provider_install(callable_source, export),
        });
    }
    let subpath = if export == "default" {
        source.to_string()
    } else {
        format!("{source}/{export}")
    };
    let subpath = subpath.strip_prefix("node:").unwrap_or(&subpath);
    let submodule = perry_dispatch::native_submodule_exports::SUBMODULE_EXPORTS
        .iter()
        .find(|(module, _, _)| *module == subpath)
        .map(|(_, key, _)| *key);
    if submodule.is_none()
        && export != "default"
        && perry_api_manifest::is_node_core_module(source)
        && perry_api_manifest::module_has_public_named_export(source, export)
        && perry_dispatch::native_callable_exports::export_bucket(source).is_some()
    {
        return Some(PreparedExport::Callable {
            symbol: perry_dispatch::native_callable_exports::constant_value_symbol(source, export),
            observe: if observe_writes { "1" } else { "0" },
            install: provider_install(callable_source, export),
        });
    }
    let key = submodule?;
    let install = crate::nm_install::nm_submod_install_symbol(key)?;
    if export != "default" {
        let m = strings.intern(source);
        let p = strings.intern(export);
        return Some(PreparedExport::SubmoduleMember {
            install,
            source: format!("@{}", strings.entry(m).handle_global),
            member: format!("@{}", strings.entry(p).handle_global),
            helper: if observe_writes {
                "js_native_module_esm_export_value"
            } else {
                "js_native_module_named_esm_export_value"
            },
        });
    }
    let k = strings.intern(key);
    let d = strings.intern("default");
    Some(PreparedExport::Submodule {
        install,
        key: format!("@{}", strings.entry(k).bytes_global),
        key_len: key.len().to_string(),
        default: format!("@{}", strings.entry(d).bytes_global),
    })
}

/// The namespace name of the default object of `module`, for the modules whose
/// default export is that object. The others export a function (`assert`,
/// `events`, `stream`, `module`), the namespace itself (`process`) or an
/// object of their own (`cluster`).
pub(crate) fn default_namespace(module: &str) -> Option<&'static str> {
    let module = module.strip_prefix("node:").unwrap_or(module);
    if matches!(module, "cluster" | "module" | "process") {
        return None;
    }
    perry_dispatch::cjs_default_namespace_name(module)
}

/// Import metadata for registry-backed modules carries the declaration key.
pub(crate) fn prepare_submodule(
    strings: &mut StringPool,
    key: &str,
    export: &str,
    observe_writes: bool,
) -> Option<PreparedExport> {
    let (module, _, _) = perry_dispatch::native_submodule_exports::SUBMODULE_EXPORTS
        .iter()
        .find(|(_, candidate, _)| *candidate == key)?;
    prepare(strings, module, export, observe_writes)
}

/// Resolve the callee before evaluating its arguments, then keep it rooted
/// through their evaluation just as an ordinary first-class call does.
pub(crate) fn call(
    ctx: &mut crate::expr::FnCtx<'_>,
    export: PreparedExport,
    args: &[perry_hir::Expr],
) -> anyhow::Result<String> {
    let value = export.emit(ctx.block());
    let (value, args, group) =
        crate::lower_call::lower_args_after_emitted_rooted(ctx, &value, args)?;
    // An export can hold any value.
    let handle = crate::expr::ic_fast_split::emit_checked_callee_unbox(ctx, &value);
    let result = crate::lower_call::emit_closure_handle_call(ctx, &handle, &args);
    group.release(ctx);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_platform_gated_fs_export_installs_its_bucket() {
        for (export, wanted) in [
            ("lchmod", Some("js_nm_install_fs")),
            ("lchmodSync", Some("js_nm_install_fs")),
            ("lchownSync", None),
        ] {
            let prepared = prepare(&mut StringPool::new(), "fs", export, false);
            let Some(PreparedExport::Callable { install, .. }) = prepared else {
                panic!("fs.{export} is a callable export");
            };
            assert_eq!(install, wanted, "fs.{export}");
        }
    }
}
