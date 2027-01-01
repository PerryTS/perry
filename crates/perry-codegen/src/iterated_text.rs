//! The operand of an iteration as V8 writes it in `obj.a is not iterable`.

use std::collections::HashMap;

use crate::expr::FnCtx;
use perry_hir::{Expr, Module, Param, Stmt};

/// What the names start with that the lowering gives to locals of its own.
const TEMPORARY: &str = "__";

/// A local and the properties read from it: `.b.c` of `a.b.c`.
fn chain(operand: &Expr) -> Option<(u32, String)> {
    match operand {
        Expr::LocalGet(id) => Some((*id, String::new())),
        Expr::PropertyGet {
            object, property, ..
        } => {
            let (root, path) = chain(object)?;
            Some((root, format!("{path}.{property}")))
        }
        _ => None,
    }
}

/// How each local of `module` is written, by id: its name, or for a temporary
/// the operand it holds. Locals are captured across functions, so one map
/// serves them all.
pub(crate) fn collect(module: &Module) -> HashMap<u32, Box<str>> {
    let mut texts: HashMap<u32, Box<str>> = HashMap::new();
    let mut held: Vec<(u32, (u32, String))> = Vec::new();
    crate::scope_env::for_each_body(module, &mut |params: &[Param], body: &[Stmt]| {
        let named = params.iter().filter(|p| !p.name.starts_with(TEMPORARY));
        texts.extend(named.map(|p| (p.id, p.name.as_str().into())));
        perry_hir::tdz_check::for_each_stmt_shallow(body, &mut |stmt| {
            let Stmt::Let { id, name, init, .. } = stmt else {
                return;
            };
            if !name.starts_with(TEMPORARY) {
                texts.insert(*id, name.as_str().into());
            } else if let Some(operand) = init.as_ref().and_then(chain) {
                held.push((*id, operand));
            }
        });
    });
    // A temporary can hold the one declared before it.
    for (id, (root, path)) in held {
        if let Some(text) = texts.get(&root).map(|root| format!("{root}{path}")) {
            texts.insert(id, text.into());
        }
    }
    texts
}

/// The text of a name or of a chain of names; `None` for any other operand.
pub(crate) fn iterated_text(ctx: &FnCtx<'_>, operand: &Expr) -> Option<Box<str>> {
    let (root, path) = chain(operand)?;
    let root = ctx.strings.iterated_texts.get(&root)?;
    Some(format!("{root}{path}").into())
}
