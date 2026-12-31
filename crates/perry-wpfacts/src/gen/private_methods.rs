//! A private method, getter or setter call selects the declaring brand's member, independently
//! of the receiver's public prototype chain or the property's storage spelling.
use crate::r#gen::Gen;
use crate::model::*;
use perry_hir::Expr;

impl Gen<'_> {
    pub(crate) fn private_method_callee(&mut self, mi: u32, guard: &Expr) -> Option<NodeId> {
        let Expr::PrivateGuard {
            class_id,
            field_name,
            kind: 1,
            op,
            ..
        } = guard
        else {
            return None;
        };
        let target = self.modules[mi as usize]
            .1
            .classes
            .iter()
            .find(|c| *class_id != 0 && c.id == *class_id)
            .and_then(|c| {
                let methods = if *op >= 2 {
                    &c.static_methods
                } else {
                    &c.methods
                };
                methods.iter().find(|m| m.name == *field_name)
            })
            .and_then(|m| self.mods[mi as usize].funcs.get(&m.id))
            .map(|&f| self.m.funcs[f as usize].token);
        let out = self.tmp("private-method-callee");
        match target {
            Some(t) => self.m.add_tok(out, t),
            None => self.m.add_top(out, |_| {
                "unregistered function id: private declaring member".into()
            }),
        }
        Some(out)
    }

    /// A private getter is selected by its lexical declaration even when a
    /// constructor return override installs its brand on a function or exotic.
    pub(crate) fn private_getter_callee(&mut self, mi: u32, guard: &Expr) -> Option<NodeId> {
        let Expr::PrivateGuard {
            class_id,
            field_name,
            kind: 2 | 4,
            ..
        } = guard
        else {
            return None;
        };
        let target = self.modules[mi as usize]
            .1
            .classes
            .iter()
            .find(|c| *class_id != 0 && c.id == *class_id)
            .and_then(|c| c.getters.iter().find(|(name, _)| name == field_name))
            .and_then(|(_, getter)| self.mods[mi as usize].funcs.get(&getter.id))
            .map(|&f| self.m.funcs[f as usize].token);
        let out = self.tmp("private-getter-callee");
        match target {
            Some(t) => self.m.add_tok(out, t),
            None => self
                .m
                .add_top(out, |_| "unregistered function id: private getter".into()),
        }
        Some(out)
    }

    /// The declared setter of a guarded private write `o.#x = v`, selected as
    /// the getter is: the brand can be on an object of any class, whose own
    /// prototype chain names no such setter. The runtime applies the setter of
    /// the guard's class id, the origin of every class specialized from it
    /// (`class_private_instance_setter_apply`); the copies in the specialized
    /// classes are callees as well, so that no copy counts as dead. `None`: no
    /// write of a private setter.
    fn private_setter_callee(&mut self, mi: u32, guard: &Expr) -> Option<NodeId> {
        let Expr::PrivateGuard {
            class_id,
            field_name,
            kind: 3 | 4,
            op: 1 | 3,
            ..
        } = guard
        else {
            return None;
        };
        let targets: Vec<Tok> = self.modules[mi as usize]
            .1
            .classes
            .iter()
            .filter(|c| *class_id != 0 && self.private_class_id(mi, c) == *class_id)
            .flat_map(|c| c.setters.iter().filter(|(name, _)| name == field_name))
            .filter_map(|(_, setter)| self.mods[mi as usize].funcs.get(&setter.id))
            .map(|&f| self.m.funcs[f as usize].token)
            .collect();
        let out = self.tmp("private-setter-callee");
        if targets.is_empty() {
            self.m
                .add_top(out, |_| "unregistered function id: private setter".into());
        }
        for t in targets {
            self.m.add_tok(out, t);
        }
        Some(out)
    }

    /// PrivateSet of an accessor (7.3.31 step 5): call the declared setter
    /// with `receiver` and `value`. False when `guard` guards no such write.
    pub(crate) fn private_setter_call(
        &mut self,
        mi: u32,
        guard: &Expr,
        receiver: NodeId,
        value: NodeId,
    ) -> bool {
        let Some(callee) = self.private_setter_callee(mi, guard) else {
            return false;
        };
        self.call_value(callee, ThisArg::Node(receiver), vec![value], vec![]);
        true
    }

    /// `o.#g(args)` of a private accessor (EvaluateCall, 13.3.6.2): the
    /// declared getter runs once on `o`, and its value is called with `this` =
    /// `o`. The call has no site record: a site names the member's one body as
    /// the callee, and a direct call of that body would skip the getter.
    pub(crate) fn private_getter_value_call(
        &mut self,
        getter: NodeId,
        o: NodeId,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
        lit: Option<Atom>,
    ) -> NodeId {
        let callee = self.call_value(getter, ThisArg::Node(o), vec![], vec![]);
        let (call, ret) = self.new_call(ThisArg::Node(o), args, spread);
        if let Some(a) = lit {
            self.m.call_lit.insert(call, a);
        }
        self.m.cons(callee, Cons::Call { call });
        ret
    }

    pub(crate) fn private_getter_or_load(
        &mut self,
        mi: u32,
        guard: &Expr,
        receiver: NodeId,
        key: Atom,
    ) -> NodeId {
        if let Some(callee) = self.private_getter_callee(mi, guard) {
            self.call_value(callee, ThisArg::Node(receiver), vec![], vec![])
        } else {
            self.load(receiver, Key::Named(key))
        }
    }
}
