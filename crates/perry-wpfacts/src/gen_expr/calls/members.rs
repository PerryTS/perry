//! Direct calls of a module member the runtime declares.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// A call of the module member `member` (`node:fs.existsSync`) the HIR
    /// names directly (`FsExistsSync`): when the runtime declares the
    /// member's effects at its body, a call of its function value
    /// (`Native::Member`) with `args`, whose declaration the solver runs;
    /// `None` (nothing evaluated): undeclared.
    pub(crate) fn declared_member_call(
        &mut self,
        fx: &Fx,
        member: &str,
        args: &[&Expr],
    ) -> Option<NodeId> {
        let e = crate::builtins::declared_member(member)?;
        let args = args.iter().map(|a| self.expr(fx, a)).collect();
        let t = self.m.tok(TokKind::BuiltinFn(Native::Member {
            identity: e.name,
            holder: None,
        }));
        let callee = self.tok_node(t);
        let (call, ret) = self.new_call(ThisArg::Undef, args, vec![]);
        self.m.cons(callee, Cons::Call { call });
        Some(ret)
    }

    /// The token of module member `module.method` when the solver models a
    /// call of it by that token (`builtins::solved_namespace_call`), so a
    /// direct HIR call of it runs the same arm a call through the namespace
    /// runs.
    /// A member whose effects the runtime declares at its body
    /// (`builtins::declared_member`: `node:util/types.isArrayBufferView`)
    /// is called the same way: the solver runs the declaration. So is a
    /// declared static the HIR folds to this form (`URL.createObjectURL`).
    pub(crate) fn namespace_member_callee(&mut self, module: &str, method: &str) -> Option<Tok> {
        let identity = crate::builtins::solved_namespace_call(module, method).or_else(|| {
            let bare = module.strip_prefix("node:").unwrap_or(module);
            crate::builtins::declared_member(&format!("node:{bare}.{method}"))
                .filter(|e| e.kind != perry_hir::realm_manifest::RealmKind::Constructor)
                .map(|e| e.name)
                .or_else(|| {
                    // The HIR's fold of a realm constructor's static call
                    // (`URL.createObjectURL(blob)`, `Response.json(data,
                    // init)`): a call of that static, whose declaration the
                    // solver runs.
                    let (owner, key) = perry_hir::folded_call::native_static_fold(module, method)?;
                    crate::builtins::declared_static(&format!("{owner}.{key}")).map(|e| e.name)
                })
        })?;
        Some(self.m.tok(TokKind::BuiltinFn(Native::Member {
            identity,
            holder: None,
        })))
    }
}
