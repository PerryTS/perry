//! URLSearchParams method-call HIR builder.
//!
//! Extracted from `expr_call/mod.rs` in #1104 as a pure mechanical move;
//! the only consumer is `lower_call_inner` inside this module.

use crate::ir::*;

/// The read of `recv.<method>` that comes before the argument list
/// (ECMA-262 13.3.6.1): a call with too few arguments still throws for an
/// `undefined` or `null` receiver first.
fn member_read(recv: Expr, method: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(recv),
        property: method.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

/// Build the `Expr::UrlSearchParams*` HIR variant for `<recv>.<method>(args)`.
/// Returns the populated `args` back when the (method, arity) combo doesn't
/// match a known URLSearchParams op so the caller can fall through.
///
/// Shared between the typed-local arm and the chained-`new URLSearchParams(...)`
/// arm so both surfaces dispatch identically (refs #575).
pub(super) fn build_url_search_params_method_call(
    recv: Expr,
    method: &str,
    args: Vec<Expr>,
) -> std::result::Result<Expr, Vec<Expr>> {
    match method {
        "get" if args.is_empty() => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: false,
        }),
        "get" => {
            let name = args.into_iter().next().unwrap();
            Ok(Expr::UrlSearchParamsGet {
                params: Box::new(recv),
                name: Box::new(name),
            })
        }
        "has" if args.is_empty() => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: false,
        }),
        "has" => {
            let mut iter = args.into_iter();
            let name = iter.next().unwrap();
            let value = iter.next().map(Box::new);
            Ok(Expr::UrlSearchParamsHas {
                params: Box::new(recv),
                name: Box::new(name),
                value,
            })
        }
        "set" if args.len() < 2 => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: true,
        }),
        "set" => {
            let mut iter = args.into_iter();
            let name = iter.next().unwrap();
            let value = iter.next().unwrap();
            Ok(Expr::UrlSearchParamsSet {
                params: Box::new(recv),
                name: Box::new(name),
                value: Box::new(value),
            })
        }
        "append" if args.len() < 2 => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: true,
        }),
        "append" => {
            let mut iter = args.into_iter();
            let name = iter.next().unwrap();
            let value = iter.next().unwrap();
            Ok(Expr::UrlSearchParamsAppend {
                params: Box::new(recv),
                name: Box::new(name),
                value: Box::new(value),
            })
        }
        "delete" if args.is_empty() => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: false,
        }),
        "delete" => {
            let mut iter = args.into_iter();
            let name = iter.next().unwrap();
            let value = iter.next().map(Box::new);
            Ok(Expr::UrlSearchParamsDelete {
                params: Box::new(recv),
                name: Box::new(name),
                value,
            })
        }
        "toString" => Ok(Expr::UrlSearchParamsToString(Box::new(recv))),
        "sort" => Ok(Expr::UrlSearchParamsSort(Box::new(recv))),
        // `keys()` / `values()` / `entries()` return iterators (WHATWG), not
        // the eager arrays the `UrlSearchParams{Keys,Values,Entries}` nodes
        // build for the internal for-of lowering: fall through to the
        // generic method call, whose runtime dispatch returns the iterator.
        "keys" | "values" | "entries" => Err(args),
        "forEach" if !args.is_empty() => {
            let mut iter = args.into_iter();
            let callback = iter.next().unwrap();
            let this_arg = iter.next().map(Box::new);
            Ok(Expr::UrlSearchParamsForEach {
                params: Box::new(recv),
                callback: Box::new(callback),
                this_arg,
            })
        }
        "getAll" if args.is_empty() => Ok(Expr::UrlSearchParamsMissingArgs {
            params: Box::new(member_read(recv, method)),
            args,
            name_and_value: false,
        }),
        "getAll" => {
            let name = args.into_iter().next().unwrap();
            Ok(Expr::UrlSearchParamsGetAll {
                params: Box::new(recv),
                name: Box::new(name),
            })
        }
        _ => Err(args),
    }
}
