//! Value homes on a scan target.
//!
//! The root-set analysis marks every local or temporary that may hold a heap
//! reference with a `js_shadow_slot_bind` directive (shadow targets lower that
//! directive to a shadow-frame write). On a scan target the collector finds
//! references by scanning the machine stack, so the directives are dropped;
//! what stays of them is the TYPE of the marked home: an `i64` local, so a
//! value carried round a loop lives in a general register, where the scan
//! reads it, and not in a vector register.
use super::ir_line::{Body, Name, Op, Ty};

/// Drop the bind directives and give every bound home the type `i64`.
pub(super) fn type_value_homes(body: &mut Body) {
    let mut roots = vec![false; body.name_count()];
    for line in body.lines() {
        if let Op::ShadowBind { ptr, .. } = line.op {
            roots[ptr.index()] = true;
        }
    }
    let is_root = |name: Name| roots.get(name.index()).copied().unwrap_or(false);
    let mut casts = 0usize;
    body.rewrite(|out, _, line| {
        let text = match (line.op, line.result) {
            (Op::ShadowBind { .. } | Op::ShadowSet, _) => return,
            (Op::Alloca(Ty::Double), Some(reg)) if is_root(reg) => {
                format!("  %{} = alloca i64\n", out.body().name(reg))
            }
            (
                Op::Store {
                    ty: Ty::Double,
                    value,
                    ptr,
                    ..
                },
                _,
            ) if is_root(ptr) => {
                casts += 1;
                let (value, ptr) = (out.body().str(value), out.body().name(ptr));
                format!(
                    "  %xnr.b{casts} = bitcast double {value} to i64\n  store i64 %xnr.b{casts}, ptr %{ptr}\n"
                )
            }
            (
                Op::Load {
                    ty: Ty::Double,
                    ptr,
                },
                Some(result),
            ) if is_root(ptr) => {
                let (result, ptr) = (out.body().name(result), out.body().name(ptr));
                format!(
                    "  %{result}.xnr = load i64, ptr %{ptr}\n  %{result} = bitcast i64 %{result}.xnr to double\n"
                )
            }
            _ => return out.keep(line),
        };
        out.push(&text);
    });
}
