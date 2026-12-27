//! The constant strings a computed key of the module may be.

use std::collections::{BTreeMap, BTreeSet};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::names::{self, Binding, Names};
use super::{peel, static_member_name};

/// The strings each `const` binding (`k`) and enum member (`E.m`) of a module
/// may hold.
pub(super) struct ConstKeys<'a> {
    pub(super) names: &'a Names,
    /// By declaration, and by member for an enum.
    pub(super) keys: BTreeMap<(Binding, Option<String>), BTreeSet<String>>,
    /// The enum whose initializer is read: its members are names there.
    pub(super) within: Option<Binding>,
}

impl ConstKeys<'_> {
    /// The strings of the declaration `id` refers to, or of its member.
    fn declared(&self, id: &ast::Ident, member: Option<String>) -> Option<BTreeSet<String>> {
        if self.names.may_be_global(id) {
            return None;
        }
        self.keys.get(&(self.names.binding(id)?, member)).cloned()
    }

    fn declare(&mut self, id: &ast::Ident, member: Option<String>, keys: BTreeSet<String>) {
        if let Some(binding) = self.names.binding(id) {
            self.keys.entry((binding, member)).or_default().extend(keys);
        }
    }

    /// Every string key expression `e` may evaluate to, or `None` when the
    /// module's constants do not say (one unknown operand makes the key a
    /// run-time one). A number is no name and makes the key unknown too.
    pub(super) fn of(&self, e: &ast::Expr) -> Option<BTreeSet<String>> {
        match peel(e) {
            ast::Expr::Ident(id) => match self.within {
                Some(e) if self.names.is_member(e, &id.sym) => {
                    self.keys.get(&(e, Some(id.sym.to_string()))).cloned()
                }
                _ => self.declared(id, None),
            },
            ast::Expr::Member(m) => match (peel(&m.obj), static_member_name(&m.prop)) {
                (ast::Expr::Ident(id), Some(p)) => self.declared(id, Some(p)),
                _ => None,
            },
            ast::Expr::Tpl(t) => {
                let mut out = BTreeSet::from([String::new()]);
                for (i, quasi) in t.quasis.iter().enumerate() {
                    let text = quasi.cooked.as_ref()?.as_str()?.to_string();
                    out = concat_key_sets(&out, &BTreeSet::from([text]))?;
                    if let Some(e) = t.exprs.get(i) {
                        out = concat_key_sets(&out, &self.of(e)?)?;
                    }
                }
                Some(out)
            }
            ast::Expr::Bin(b) if b.op == ast::BinaryOp::Add => {
                concat_key_sets(&self.of(&b.left)?, &self.of(&b.right)?)
            }
            ast::Expr::Bin(b)
                if matches!(
                    b.op,
                    ast::BinaryOp::LogicalOr
                        | ast::BinaryOp::LogicalAnd
                        | ast::BinaryOp::NullishCoalescing
                ) =>
            {
                let mut out = self.of(&b.left)?;
                out.extend(self.of(&b.right)?);
                Some(out)
            }
            ast::Expr::Cond(c) => {
                let mut out = self.of(&c.cons)?;
                out.extend(self.of(&c.alt)?);
                Some(out)
            }
            ast::Expr::Seq(s) => self.of(s.exprs.last()?),
            ast::Expr::Lit(ast::Lit::Str(s)) => Some(BTreeSet::from([s.value.as_str()?.into()])),
            _ => None,
        }
    }
}

/// The concatenations of a string of `a` and one of `b`; `None` (unknown)
/// past 64 of them. The key sets of the scan and of
/// `perry_transform::static_write_keys` are built with it.
pub fn concat_key_sets(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    (a.len() * b.len() <= 64).then(|| {
        a.iter()
            .flat_map(|x| b.iter().map(move |y| format!("{x}{y}")))
            .collect()
    })
}

impl Visit for ConstKeys<'_> {
    only_code!();
    fn visit_var_decl(&mut self, d: &ast::VarDecl) {
        if d.kind == ast::VarDeclKind::Const {
            for decl in &d.decls {
                if let (ast::Pat::Ident(name), Some(init)) = (&decl.name, &decl.init) {
                    if let Some(keys) = self.of(init) {
                        self.declare(&name.id, None, keys);
                    }
                }
            }
        }
        d.visit_children_with(self);
    }
    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        let Some(own) = self.names.binding(&e.id) else {
            return e.visit_children_with(self);
        };
        self.within = Some(own);
        for member in &e.members {
            let Some(name) = names::enum_member_name(member) else {
                continue;
            };
            if let Some(keys) = member.init.as_ref().and_then(|init| self.of(init)) {
                self.declare(&e.id, Some(name), keys);
            }
        }
        self.within = None;
        e.visit_children_with(self);
    }
}
