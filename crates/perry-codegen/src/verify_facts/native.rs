//! Verify the resolved ABI against the call that actually ran.
use super::{FnCtx, MODULE, SITE, raw_site};
use crate::nanbox::*;
use crate::types::{DOUBLE, I1, I32, I64};
use perry_api_manifest::{
    NativeAbiType as T, NativeParam as P, NativePayload as Y, NativeRejection as J,
    NativeResult as R,
};
use perry_hir::Expr;

fn slot(p: P, t: &T) -> bool {
    match p {
        P::Json => matches!(t, T::Json),
        P::Foreign => matches!(t, T::JsValue | T::Ptr | T::Promise(_) | T::NativeObject(_)),
        P::Numbers => matches!(t, T::NumberArray { .. }),
        P::Bytes => matches!(t, T::Bytes),
        P::Checked => matches!(
            t,
            T::String
                | T::OptionalF64
                | T::Bool
                | T::I64String
                | T::F64
                | T::F32
                | T::I8
                | T::I16
                | T::I32
                | T::I64
                | T::U8
                | T::U16
                | T::U32
                | T::U64
                | T::USize
                | T::ISize
                | T::BigU64
                | T::BigI64
        ),
    }
}

pub(crate) fn native_return(ctx: &mut FnCtx<'_>, callee: &Expr, value: &str) {
    let Expr::ExternFuncRef { name, .. } = callee else {
        return;
    };
    let Some((offset, "call")) = SITE.with(|s| s.get()) else {
        return;
    };
    let Some(sig) = MODULE.with(|m| m.borrow().as_ref()?.native.get(&offset).cloned()) else {
        return;
    };
    let actual = ctx.ffi_aliases.get(name).unwrap_or(name);
    let params_match = actual == &sig.symbol
        && ctx.ffi_signatures.get(actual).is_some_and(|(params, _)| {
            params.len() == sig.params.len()
                && sig.params.iter().zip(params).all(|(p, t)| slot(*p, t))
        });
    let ok = if !params_match {
        "false".to_owned()
    } else {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(value);
        match sig.result {
            R::Number => {
                let mag = blk.and(I64, &bits, "9223372036854775807");
                blk.icmp_ult(I64, &mag, &SHORT_STRING_TAG.to_string())
            }
            R::Boolean => {
                let f = blk.icmp_eq(I64, &bits, TAG_FALSE_I64);
                let t = blk.icmp_eq(I64, &bits, TAG_TRUE_I64);
                blk.or(I1, &f, &t)
            }
            R::String => {
                let tag = blk.lshr(I64, &bits, "48");
                // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
                blk.icmp_eq(I64, &tag, STRING_TAG_TOP16_I64)
            }
            R::BigInt => {
                let tag = blk.lshr(I64, &bits, "48");
                blk.icmp_eq(I64, &tag, BIGINT_TAG_TOP16_I64)
            }
            R::Undefined => blk.icmp_eq(I64, &bits, TAG_UNDEFINED_I64),
            R::Promise(..) => {
                let brand = blk.call(I32, "js_value_is_promise", &[(DOUBLE, value)]);
                blk.icmp_ne(I32, &brand, "0")
            }
            R::Bytes => {
                let declared = ctx
                    .ffi_signatures
                    .get(actual)
                    .is_some_and(|(_, ret)| matches!(ret, T::Bytes));
                if declared {
                    let blk = ctx.block();
                    let fresh = blk.call(I32, "js_native_abi_is_bytes_result", &[(DOUBLE, value)]);
                    blk.icmp_ne(I32, &fresh, "0")
                } else {
                    "false".to_owned()
                }
            }
            R::Foreign => return,
        }
    };
    let site = raw_site(
        ctx,
        "NativeAbi",
        Some(&sig.symbol),
        &[],
        &format!("{:?} -> {:?}", sig.params, sig.result),
    );
    let pass = ctx.new_block("nativeabi.pass");
    let fail = ctx.new_cold_block("nativeabi.fail");
    let (a, b) = (ctx.block_label(pass), ctx.block_label(fail));
    ctx.block().cond_br(&ok, &a, &b);
    ctx.current_block = fail;
    ctx.block().call_void(
        "perry_verify_facts_entry",
        &[(I64, &site.pointer), (I64, site.len.as_deref().unwrap())],
    );
    ctx.block().unreachable();
    ctx.current_block = pass;
    // VFPROM1: what a handed library's `promise<T>` is fulfilled with is a
    // fact too (wpfacts `native_abi.rs`). The runtime checks it in the
    // settlement itself, before the program's reactions are queued.
    let R::Promise(payload, rejection) = sig.result else {
        return;
    };
    let kind = match payload {
        _ if !sig.handed || !params_match => return,
        Y::Foreign => 0,
        Y::Number => 1,
        Y::String => 2,
        Y::Boolean => 3,
        Y::Undefined => 4,
        Y::Json => 5,
    } | match rejection {
        J::Foreign => 0,
        J::Error => 16,
    };
    if kind == 0 {
        return;
    }
    ctx.block().call_void(
        "perry_verify_facts_native_promise",
        &[
            (DOUBLE, value),
            (I32, &kind.to_string()),
            (I64, &site.pointer),
            (I64, site.len.as_deref().unwrap()),
        ],
    );
}
