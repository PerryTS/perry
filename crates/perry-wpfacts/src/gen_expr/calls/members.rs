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
        let at = self.callee_gate(fx, callee);
        self.m.cons(at, Cons::Call { call });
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
            // The member's realm identity: the native the module object's
            // key holds, which an alias module names under another module
            // (`util.getCallSites` is `node:sys.getCallSites`, one object).
            let identity = crate::builtins::node_module_ns(bare)
                .and_then(|ns| self.m.namespace_property(ns, method))
                .and_then(|p| p.native);
            identity
                .and_then(crate::builtins::declared_member)
                .or_else(|| crate::builtins::declared_member(&format!("node:{bare}.{method}")))
                .filter(|e| e.kind != perry_hir::realm_manifest::RealmKind::Constructor)
                .map(|e| e.name)
                .or_else(|| {
                    // The HIR's fold of a realm constructor's static call
                    // (`URL.createObjectURL(blob)`, `Response.json(data,
                    // init)`): a call of that static, whose declaration the
                    // solver runs.
                    let (owner, key) = perry_hir::folded_call::native_static_fold(module, method)?;
                    crate::builtins::declared_static(&format!("{owner}.{key}"))
                        .map(|e| e.name)
                        // A `Buffer` static the solver models by its token
                        // (`builtins::BufferStatic`).
                        .or_else(|| crate::builtins::buffer_folded_static(owner, key))
                })
        })?;
        Some(self.m.tok(TokKind::BuiltinFn(Native::Member {
            identity,
            holder: None,
        })))
    }

    /// The token of the getter `C.prototype.k.<get>` when `NativeMethodCall
    /// { module, object: Some(recv), method: k, args: [] }` is the HIR's fold
    /// of the read `recv.k` of that data getter
    /// (`folded_call::native_getter_fold`: `res.body` on a Response) and the
    /// runtime declares what a call of it does
    /// (`builtins::declared_proto_getter`, or `declared_receiver_method` when
    /// the declaration names `this`: a Response's body is the stream the
    /// receiver was made with): a call of it with the receiver as `this` runs
    /// that declaration.
    pub(crate) fn native_getter_callee(&mut self, module: &str, method: &str) -> Option<Tok> {
        let class = perry_hir::folded_call::native_getter_fold(module, method)?;
        let identity = format!("{class}.prototype.{method}.<get>");
        let e = crate::builtins::declared_proto_getter(&identity)
            .or_else(|| crate::builtins::declared_receiver_method(&identity))?;
        Some(self.m.tok(TokKind::BuiltinFn(Native::Member {
            identity: e.name,
            holder: None,
        })))
    }

    /// The token of the method `C.prototype.k` when `NativeMethodCall {
    /// module, object: Some(recv), method: k, .. }` is the HIR's fold of the
    /// call `recv.k(..)` (`folded_call::native_method_fold`: `res.arrayBuffer()`
    /// on a Response) and the runtime declares what a call of it does
    /// (`builtins::declared_proto_method`, or `declared_receiver_method` when
    /// the declaration names `this`: a Response body reader's rejection holds
    /// the receiver's `bodyError`): a call of it with the receiver as `this`
    /// runs that declaration.
    pub(crate) fn native_method_callee(&mut self, module: &str, method: &str) -> Option<Tok> {
        let class = perry_hir::folded_call::native_method_fold(module, method)?;
        let identity = format!("{class}.prototype.{method}");
        let e = crate::builtins::declared_proto_method(&identity)
            .or_else(|| crate::builtins::declared_receiver_method(&identity))?;
        Some(self.m.tok(TokKind::BuiltinFn(Native::Member {
            identity: e.name,
            holder: None,
        })))
    }
}
