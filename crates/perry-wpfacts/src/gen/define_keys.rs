//! Keys a definition names by a constant: `Object.defineProperties(o, map)`
//! with a literal map, or a constant binding holding one, defines each of the
//! literal's keys (`Cons::DefineAll`), and `Object.defineProperty(o, K, d)`
//! with a constant binding `K` defines key `K`, as does a class accessor
//! `get [K]()`. A lookup walks accessors only
//! for keys generation knows (`Model::accessor_atoms`), so they are named
//! before any lookup is generated.

use super::*;
use perry_hir::tdz_check::for_each_stmt_deep;
use perry_hir::{Expr, Stmt, WithSetFallback};

/// A constant binding: a local (`false`) or a module global (`true`).
type Binding = (u32, bool, u32);

/// What a constant binding is initialized with, as far as keys go.
pub(crate) enum ConstInit {
    /// An expression a constant may come of (`Gen::const_eval`, or another
    /// binding).
    Value(Expr),
    /// A literal of this class.
    Lit(String),
}

impl ConstInit {
    fn of(e: &Expr) -> Option<ConstInit> {
        match e {
            Expr::New { class_name, .. } => Some(ConstInit::Lit(class_name.clone())),
            Expr::String(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::Bool(_)
            | Expr::Undefined
            | Expr::Null
            | Expr::TypeOf(_)
            | Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::Compare { .. }
            | Expr::Logical { .. }
            | Expr::Conditional { .. }
            | Expr::SymbolFor(_)
            | Expr::LocalGet(_)
            | Expr::GlobalGet(_) => Some(ConstInit::Value(e.clone())),
            _ => None,
        }
    }
}

impl<'a> Gen<'a> {
    /// Only immutable numeric definitions may establish an allocation extent.
    pub(crate) fn owner_extent(&self, mi: u32, e: &Expr) -> Option<u32> {
        fn num(g: &Gen<'_>, mi: u32, e: &Expr, seen: &mut Vec<Binding>) -> Option<f64> {
            Some(match e {
                Expr::Integer(n) => *n as f64,
                Expr::Number(n) => *n,
                Expr::LocalGet(id) | Expr::GlobalGet(id) => {
                    let b = (mi, matches!(e, Expr::GlobalGet(_)), *id);
                    if seen.contains(&b) {
                        return None;
                    }
                    seen.push(b);
                    let fallback;
                    let v = if let Some(ConstInit::Value(v)) = g.const_inits.get(&b) {
                        v
                    } else {
                        // Declaration units share the immutable literal interface
                        // of their source module. No other unit's solved values
                        // or mutable storage are inspected here.
                        let m = g.modules[mi as usize].1;
                        fallback = if b.1 {
                            m.globals
                                .iter()
                                .find(|x| x.id == *id && !x.mutable)?
                                .init
                                .clone()?
                        } else {
                            let mut found = None;
                            for_each_stmt_deep(&m.init, &mut |s| {
                                if let Stmt::Let {
                                    id: j,
                                    mutable: false,
                                    init: Some(e),
                                    ..
                                } = s
                                {
                                    if j == id {
                                        found = Some(e.clone());
                                    }
                                }
                            });
                            found?
                        };
                        &fallback
                    };
                    let n = num(g, mi, v, seen)?;
                    seen.pop();
                    n
                }
                Expr::Binary {
                    op, left, right, ..
                } => {
                    let l = num(g, mi, left, seen)?;
                    let r = num(g, mi, right, seen)?;
                    // ECMA-262 7.1.6 ToInt32 of a finite Number: truncate,
                    // then modulo 2^32 into the int32 range.
                    let int32 = |x: f64| -> Option<i32> {
                        x.is_finite()
                            .then(|| x.trunc().rem_euclid(4294967296.0) as u32 as i32)
                    };
                    match op {
                        perry_hir::BinaryOp::Add => l + r,
                        perry_hir::BinaryOp::Sub => l - r,
                        perry_hir::BinaryOp::Mul => l * r,
                        // 13.9 and 13.12 on Numbers (6.1.6.1.9-11 and
                        // 6.1.6.1.17-19): ToInt32 of the left operand, the
                        // shift count ToUint32 of the right one modulo 32
                        // (`HASH_SIZE = 1 << HASH_BITS`).
                        perry_hir::BinaryOp::Shl => {
                            f64::from(int32(l)?.wrapping_shl(int32(r)? as u32 & 31))
                        }
                        perry_hir::BinaryOp::Shr => {
                            f64::from(int32(l)?.wrapping_shr(int32(r)? as u32 & 31))
                        }
                        perry_hir::BinaryOp::UShr => {
                            f64::from((int32(l)? as u32).wrapping_shr(int32(r)? as u32 & 31))
                        }
                        perry_hir::BinaryOp::BitAnd => f64::from(int32(l)? & int32(r)?),
                        perry_hir::BinaryOp::BitOr => f64::from(int32(l)? | int32(r)?),
                        perry_hir::BinaryOp::BitXor => f64::from(int32(l)? ^ int32(r)?),
                        _ => return None,
                    }
                }
                _ => return None,
            })
        }
        let n = num(self, mi, e, &mut Vec::new())?;
        (n >= 0.0 && n <= i32::MAX as f64 && n.fract() == 0.0).then_some(n as u32)
    }

    /// A constant string expression or immutable binding. Numeric index
    /// paths keep their element representation in callers of this helper.
    pub(crate) fn const_key(&mut self, mi: u32, e: &Expr) -> Option<String> {
        match self.const_key_value(mi, e)? {
            crate::gen_const::Const::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The node of a computed key: the key expression's own node, or,
    /// for a read of an immutable binding (`const`, HIR's `mutable: false`
    /// temps such as the computed key `params[0] += v` spills) whose
    /// initializer is a numeric literal, that literal's node
    /// (`Gen::num_literal`): the binding holds nothing else. A read before
    /// its initialization throws (TDZ) and keys no access at all.
    pub(crate) fn index_key_node(&mut self, fx: &crate::r#gen::Fx, index: &Expr) -> NodeId {
        let i = self.key_expr(fx, index, true);
        if !matches!(index, Expr::LocalGet(_) | Expr::GlobalGet(_)) {
            return i;
        }
        match self.const_key_value(fx.module, index) {
            Some(crate::gen_const::Const::Num(n)) => self.num_literal(n),
            _ => i,
        }
    }

    /// The node of a computed member key `key` (`expr_zs` when `zs`, else
    /// `expr`). Rule R-KEY-CONCAT: a key that is a sum or a template part,
    /// itself or as the one argument of the `js_to_property_key` call that
    /// wraps a computed key, is a key sum (`Gen::key_sum`): its value meets
    /// ToPropertyKey only (ECMA-262 13.3.3, 13.15.2, 13.10.1, 13.5.1.2).
    pub(crate) fn key_expr(&mut self, fx: &crate::r#gen::Fx, key: &Expr, zs: bool) -> NodeId {
        let inner = match key {
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
                if args.len() == 1
                    && matches!(callee.as_ref(),
                        Expr::ExternFuncRef { name, .. } if name == "js_to_property_key") =>
            {
                &args[0]
            }
            e => e,
        };
        self.key_sum = Self::key_sum_of(true, inner);
        let k = if zs {
            self.expr_zs(fx, key)
        } else {
            self.expr(fx, key)
        };
        self.key_sum = 0;
        k
    }

    /// A call's constant primitive argument as its ToPropertyKey spelling.
    pub(crate) fn const_property_key(&mut self, mi: u32, e: &Expr) -> Option<String> {
        use crate::gen_const::Const;
        Some(match self.const_key_value(mi, e)? {
            Const::Str(s) => s,
            Const::Num(n) => perry_hir::js_number_to_string(n),
            Const::Bool(b) => b.to_string(),
            Const::Undef => "undefined".into(),
            Const::Null => "null".into(),
        })
    }

    fn const_key_value(&mut self, mi: u32, e: &Expr) -> Option<crate::gen_const::Const> {
        let mut seen: Vec<Binding> = Vec::new();
        let mut e = e.clone();
        loop {
            let b = match &e {
                Expr::LocalGet(id) => (mi, false, *id),
                Expr::GlobalGet(id) => (mi, true, *id),
                // ToPropertyKey of a string is the string.
                Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
                    if args.len() == 1
                        && matches!(callee.as_ref(),
                            Expr::ExternFuncRef { name, .. } if name == "js_to_property_key") =>
                {
                    e = args[0].clone();
                    continue;
                }
                _ => break,
            };
            if seen.contains(&b) {
                return None;
            }
            seen.push(b);
            match self.const_inits.get(&b)? {
                ConstInit::Value(x) => e = x.clone(),
                ConstInit::Lit(_) => return None,
            }
        }
        self.const_eval(mi, &e)
    }

    /// Rule SYMKEY: the registry key `s` when `e` is `Symbol.for(s)` of a
    /// string literal `s`, or a constant binding (`const_inits`, rule
    /// LET-ONCE included) whose initializer is one. `Symbol.for(s)` is the
    /// one symbol of the GlobalSymbolRegistry for `s` (ECMA-262 20.4.2.2).
    pub(crate) fn const_symbol_for(&self, mi: u32, e: &Expr) -> Option<String> {
        let mut seen: Vec<Binding> = Vec::new();
        let mut e = e;
        loop {
            let b = match e {
                Expr::SymbolFor(k) => {
                    return match k.as_ref() {
                        Expr::String(s) => Some(s.clone()),
                        _ => None,
                    };
                }
                Expr::LocalGet(id) => (mi, false, *id),
                Expr::GlobalGet(id) => (mi, true, *id),
                _ => return None,
            };
            if seen.contains(&b) {
                return None;
            }
            seen.push(b);
            match self.const_inits.get(&b)? {
                ConstInit::Value(x) => e = x,
                ConstInit::Lit(_) => return None,
            }
        }
    }

    /// Rule SF-PAIR: the registry key `s` and the binding when `e` is a
    /// constant local (`const_inits`, rule LET-ONCE included, chased as
    /// `const_symbol_for` chases) initialized with the namespace pair
    /// `NamespacePatched(Symbol) ? globalThis.Symbol.for(s) : Symbol.for(s)`
    /// (`symbol_pair_key`), walked as one call (`Gen::namespace_pair`). Its
    /// value is the intrinsic arm's, the realm's `Symbol.for(s)` (the one
    /// registry symbol for `s`, ECMA-262 20.4.2.2), or one the generic
    /// arm's call returns: that call binds every callee but the original
    /// `Symbol.for` (`Model::call_tok`), and its result flows into the
    /// binding's generic node (`sf_pair_node`, recorded where the `let` is
    /// walked). While nothing writes `globalThis.Symbol` or `Symbol.for`
    /// the node stays empty; a replaced member's results reach it.
    pub(crate) fn symbol_for_pair(&self, mi: u32, e: &Expr) -> Option<(String, Binding)> {
        if !self.m.ns_pairs {
            return None;
        }
        let mut seen: Vec<Binding> = Vec::new();
        let mut e = e;
        loop {
            let b = match e {
                Expr::LocalGet(id) => (mi, false, *id),
                Expr::GlobalGet(id) => (mi, true, *id),
                _ => return None,
            };
            if seen.contains(&b) {
                return None;
            }
            seen.push(b);
            match self.const_inits.get(&b)? {
                ConstInit::Value(x) => {
                    if let Some(s) = symbol_pair_key(x) {
                        // Only a local's `Stmt::Let` records the node; a
                        // module global's initializer keeps any key.
                        return (!b.1).then_some((s, b));
                    }
                    e = x;
                }
                ConstInit::Lit(_) => return None,
            }
        }
    }

    /// The node of what the generic arm of the `Symbol.for` pair local `id`
    /// of module `mi` holds returns (rule SF-PAIR), made by whichever of the
    /// `let` and a store under it is walked first.
    pub(crate) fn sf_pair_node(&mut self, mi: u32, id: u32) -> NodeId {
        if let Some(&n) = self.sf_pair_generic.get(&(mi, id)) {
            return n;
        }
        let n = self.tmp("sfpair");
        self.sf_pair_generic.insert((mi, id), n);
        n
    }

    /// The shape of computed STORE key `e` (`Gen::key_shape`), and under
    /// rule SF-PAIR the node whose values the store also stores under any
    /// key: a local holding a `Symbol.for(s)` pair stores under the
    /// `Symbol.for(s)` shape (`KeyShape::symbol_for`) for the intrinsic
    /// arm, and as an Any store for each value the generic arm returns.
    pub(crate) fn store_key_shape(&mut self, mi: u32, e: &Expr) -> (KeyShapeId, Option<NodeId>) {
        if let Some((s, b)) = self.symbol_for_pair(mi, e) {
            let shape = self.m.key_shape(Some(KeyShape::symbol_for(&s)));
            return (shape, Some(self.sf_pair_node(b.0, b.2)));
        }
        (self.key_shape(mi, e), None)
    }

    /// The keys a store under computed key `e` may name, when they are a
    /// finite set of constant strings: a constant (`const_key`), a
    /// conditional whose branches are such sets, or a constant binding
    /// initialized by one (`const k = w ? "a" : "b"`). Each is a named store.
    pub(crate) fn const_key_set(&mut self, mi: u32, e: &Expr) -> Option<Vec<String>> {
        fn go(
            g: &mut crate::r#gen::Gen,
            mi: u32,
            e: &Expr,
            depth: u32,
            out: &mut Vec<String>,
        ) -> bool {
            if depth > 8 {
                return false;
            }
            if let Some(s) = g.const_key(mi, e) {
                if !out.contains(&s) {
                    out.push(s);
                }
                return true;
            }
            match e {
                Expr::Conditional {
                    then_expr,
                    else_expr,
                    ..
                } => go(g, mi, then_expr, depth + 1, out) && go(g, mi, else_expr, depth + 1, out),
                Expr::LocalGet(id) | Expr::GlobalGet(id) => {
                    let b = (mi, matches!(e, Expr::GlobalGet(_)), *id);
                    match g.const_inits.get(&b) {
                        Some(ConstInit::Value(x)) => {
                            let x = x.clone();
                            go(g, mi, &x, depth + 1, out)
                        }
                        _ => false,
                    }
                }
                _ => false,
            }
        }
        let mut out = Vec::new();
        go(self, mi, e, 0, &mut out).then_some(out)
    }

    /// The literal class a constant binding is born with.
    fn bound_literal(&self, b: Binding) -> Option<&String> {
        match self.const_inits.get(&b)? {
            ConstInit::Lit(class_name) => Some(class_name),
            ConstInit::Value(_) => None,
        }
    }

    /// Record every constant binding's initializer (before classes are
    /// registered: a class accessor's computed key may be one).
    pub(crate) fn note_const_inits(&mut self) {
        for mi in 0..self.modules.len() {
            let w = self.walked(mi);
            let mut inits: Vec<(Binding, ConstInit)> = Vec::new();
            // Rule LET-ONCE: a `let` binding (`Stmt::Let::lexical`) whose
            // declaration is the only one of its id and that nothing writes
            // (no `=`, `++` or compound assignment in any body or closure of
            // the module, `LocalSet` / `Update`; no `with` fallback write,
            // `WithSet`; no temp rebinding the id, `ScopedTemp`) holds its
            // initializer's value at every read: a read before the
            // initializer has run throws (TDZ, ECMA-262 9.1.1.1.6
            // GetBindingValue), as a `const`'s does. A `var` is out: a read
            // before its initializer is `undefined` (10.2.11).
            let mut lets: Vec<(u32, ConstInit)> = Vec::new();
            let mut decls: FxHashMap<u32, u32> = FxHashMap::default();
            {
                let mut note = |s: &Stmt| match s {
                    Stmt::Let {
                        id,
                        mutable,
                        lexical,
                        init,
                        ..
                    } => {
                        *decls.entry(*id).or_default() += 1;
                        if let Some(c) = init.as_ref().and_then(ConstInit::of) {
                            match (*mutable, *lexical) {
                                (false, _) => inits.push(((mi as u32, false, *id), c)),
                                (true, true) => lets.push((*id, c)),
                                (true, false) => {}
                            }
                        }
                    }
                    _ => {}
                };
                // Each declaration once (`Walked::each_stmt`): a `let` in
                // a closure is one declaration, however deep the closure.
                w.each_stmt(&mut note);
            }
            if !lets.is_empty() {
                let mut written: crate::pts::FxHashSet<u32> = Default::default();
                w.each_expr(&mut |e| match e {
                    Expr::LocalSet(x, _)
                    | Expr::Update { id: x, .. }
                    | Expr::ScopedTemp { id: x, .. } => {
                        written.insert(*x);
                    }
                    Expr::WithSet {
                        fallback: WithSetFallback::Local(x) | WithSetFallback::SloppyImplicit(x),
                        ..
                    } => {
                        written.insert(*x);
                    }
                    _ => {}
                });
                for (id, c) in lets {
                    if decls.get(&id) == Some(&1) && !written.contains(&id) {
                        inits.push(((mi as u32, false, id), c));
                    }
                }
            }
            for g in self.globals_of(mi) {
                if let (false, Some(c)) = (g.mutable, g.init.as_ref().and_then(ConstInit::of)) {
                    inits.push(((mi as u32, true, g.id), c));
                }
            }
            self.const_inits.extend(inits);
        }
    }

    /// Name the keys of the literal maps `defineProperties` (and
    /// `Object.create`, rule CREATE-PROPS) is given and
    /// the keys `defineProperty` is given by a constant binding.
    pub(crate) fn note_define_keys(&mut self) {
        for mi in 0..self.modules.len() {
            let w = self.walked(mi);
            let mut lits: Vec<String> = Vec::new();
            let mut keys: Vec<Expr> = Vec::new();
            w.each_expr(&mut |e| match e {
                Expr::ObjectDefineProperties(_, props) | Expr::ObjectCreate(_, Some(props))
                    if !matches!(e, Expr::ObjectCreate(..))
                        || crate::builtins::object_statics::create_props_rule() =>
                {
                    let name = match props.as_ref() {
                        Expr::New { class_name, .. } => Some(class_name),
                        Expr::LocalGet(id) => self.bound_literal((mi as u32, false, *id)),
                        Expr::GlobalGet(id) => self.bound_literal((mi as u32, true, *id)),
                        _ => None,
                    };
                    if name.is_none() {
                        keys.push(Expr::Undefined);
                    }
                    lits.extend(name.cloned());
                }
                Expr::ObjectDefineProperty(_, k, _)
                | Expr::ReflectDefineProperty { key: k, .. } => keys.push(k.as_ref().clone()),
                Expr::RegisterClassComputedAccessor { key_expr, .. } => {
                    keys.push(key_expr.as_ref().clone());
                }
                _ => {}
            });
            for k in &keys {
                if let Some(a) = self.accessor_key(mi as u32, k) {
                    self.m.add_accessor_atom(a);
                } else {
                    let star = self.m.atom(crate::STAR_KEY);
                    self.m.add_accessor_atom(star);
                }
            }
            for name in lits {
                for n in self.literal_keys(mi, &name) {
                    let a = self.m.atom(&n);
                    self.m.add_accessor_atom(a);
                }
            }
        }
    }

    /// An accessor of a class (on its prototype, or `static` on the class
    /// object) under a computed key that names one property key
    /// (`accessor_key`): the key it is installed under, and whether it is
    /// the setter. It is that key's accessor, as a named one is (ECMA-262
    /// 15.4.4 MethodDefinitionEvaluation of `get [k]()`: DefinePropertyOrThrow
    /// of the home object under ToPropertyKey of `k`).
    pub(crate) fn named_computed(
        &mut self,
        mi: u32,
        cm: &perry_hir::ClassComputedMember,
    ) -> Option<(Atom, bool)> {
        let setter = match cm.kind {
            perry_hir::ClassComputedMemberKind::Getter => false,
            perry_hir::ClassComputedMemberKind::Setter => true,
            perry_hir::ClassComputedMemberKind::Method => return None,
        };
        Some((self.accessor_key(mi, &cm.key_expr)?, setter))
    }

    /// The one property key an accessor's computed key `e` names: a
    /// well-known symbol (`[Symbol.species]`; its atom is
    /// `@@__perry_wk_<name>`, one symbol per name, as `read_key` names it)
    /// or a constant string (`const_key`). `None`: any key. The class
    /// registration evaluates the key through `js_to_property_key` (ECMA-262
    /// 7.1.19 ToPropertyKey: a symbol is that symbol).
    pub(crate) fn accessor_key(&mut self, mi: u32, e: &Expr) -> Option<Atom> {
        let e = match e {
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
                if args.len() == 1
                    && matches!(callee.as_ref(),
                        Expr::ExternFuncRef { name, .. } if name == "js_to_property_key") =>
            {
                &args[0]
            }
            _ => e,
        };
        if let Expr::WellKnownSymbol(name) = e {
            return Some(
                self.m
                    .atom(&format!("{}{name}", crate::builtins::WK_PREFIX)),
            );
        }
        let k = self.const_key(mi, e)?;
        Some(self.m.atom(&k))
    }

    /// The own keys of literal class `name` of module `mi`: its fields,
    /// accessors and methods.
    pub(crate) fn literal_keys(&self, mi: usize, name: &str) -> Vec<String> {
        let Some(c) = self.modules[mi]
            .1
            .classes
            .iter()
            .find(|c| c.name == name && c.is_literal_shape())
        else {
            return Vec::new();
        };
        c.fields
            .iter()
            .filter(|f| !f.is_private && f.key_expr.is_none())
            .map(|f| f.name.clone())
            .chain(c.getters.iter().chain(&c.setters).map(|(n, _)| n.clone()))
            .chain(c.methods.iter().map(|m| m.name.clone()))
            .collect()
    }
}

/// Rule SF-PAIR: the registry key `s` of the namespace pair
/// `NamespacePatched(Symbol) ? <member call> : Symbol.for(s)`, `s` a string
/// literal, whose generic arm `Gen::namespace_pair` walks as one named member
/// call (a `Call` of a `PropertyGet`).
pub(crate) fn symbol_pair_key(e: &Expr) -> Option<String> {
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = e
    else {
        return None;
    };
    if !matches!(condition.as_ref(), Expr::NamespacePatched(ns) if ns == "Symbol") {
        return None;
    }
    let Expr::Call { callee, .. } = then_expr.as_ref() else {
        return None;
    };
    if !matches!(callee.as_ref(), Expr::PropertyGet { .. }) {
        return None;
    }
    match else_expr.as_ref() {
        Expr::SymbolFor(k) => match k.as_ref() {
            Expr::String(s) => Some(s.clone()),
            _ => None,
        },
        _ => None,
    }
}
