//! The operand of an iteration as V8 writes it in `obj.a is not iterable`.

use super::FnCtx;
use perry_hir::Expr;

/// The names the iteration lowering gives the locals that hold its operand.
const TEMPORARIES: [&str; 4] = [
    "__forof_lit_",
    "__iterator_record_",
    "__iter_",
    "__destruct_",
];

fn is_temporary(name: &str) -> bool {
    TEMPORARIES.iter().any(|prefix| name.starts_with(prefix))
}

/// The text of a name or of a chain of names; `None` for any other operand.
pub(crate) fn iterated_text(ctx: &FnCtx<'_>, operand: &Expr) -> Option<Box<str>> {
    match operand {
        Expr::LocalGet(id) => {
            let name = ctx.local_id_to_name.get(id)?;
            if is_temporary(name) {
                ctx.strings.iterated_text(*id)
            } else {
                Some(name.as_str().into())
            }
        }
        Expr::PropertyGet {
            object, property, ..
        } => {
            let object = iterated_text(ctx, object)?;
            Some(format!("{object}.{property}").into())
        }
        _ => None,
    }
}

/// Keep the text of what the temporary `id` is made of.
pub(crate) fn note_temporary(ctx: &FnCtx<'_>, id: u32, name: &str, init: Option<&Expr>) {
    if is_temporary(name)
        && let Some(text) = init.and_then(|init| iterated_text(ctx, init))
    {
        ctx.strings.note_iterated_text(id, text);
    }
}
