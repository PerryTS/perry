//! The built-in-member write guard's late constants (owner 2026-12-22, lane
//! STATICWRITE).
//!
//! `perry_hir::patched_builtins` scans the source for the built-in statics and
//! global functions the program writes, and binds the calls of every other one
//! directly. A store whose key it cannot read is refused by the runtime when it
//! would replace such a member (`perry-runtime` `builtin_write_guard.rs`).
//! After the scan a key can still become a constant: a parameter of an inlined
//! helper, an imported `const`. Codegen would then emit the store of a name the
//! compiler read, with no check. This pass, after the last fold, keeps such a
//! key a run-time one when it names a member some direct call is bound to and
//! no scanned store names (`patched_builtins::unnamed_bound_members`): a
//! one-element sequence evaluates to the same string and is no literal.
//!
//! A key that is one of several constants (`c ? "from" : "of"`) is decided here
//! for codegen too: when no name of the set is such a member, the store is one
//! the scan read, and its key becomes a `builtin_write_flag::named_key`; else
//! it stays a run-time key. So each site is either named or checked.

use crate::install_paths::{visit_module, walk_stmts};
use perry_hir::builtin_write_flag::{allowed, is_named_key, named_key};
use perry_hir::ir::*;
use perry_hir::patched_builtins::concat_key_sets;
use perry_hir::types::LocalId;
use perry_hir::walker::walk_expr_children_mut;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type Names = BTreeSet<String>;

/// What a module's constants say about its store keys.
#[derive(Default)]
struct Constants {
    /// Every string an immutable local may hold.
    locals: HashMap<LocalId, Names>,
    /// Locals one of whose declarations is a literal of `unnamed`.
    unread: HashSet<LocalId>,
    /// `(enum, member)` of a string enum.
    enums: BTreeMap<(String, String), String>,
    /// The keys of the literal shapes (`Expr::New` of `__AnonShape_*`).
    shapes: HashMap<String, Vec<String>>,
}

impl Constants {
    /// Every string `e` evaluates to one of, when the constants say.
    fn strings(&self, e: &Expr) -> Option<Names> {
        let both = |a: &Expr, b: &Expr| {
            let mut out = self.strings(a)?;
            out.extend(self.strings(b)?);
            Some(out)
        };
        match e {
            Expr::String(s) => Some(Names::from([s.clone()])),
            Expr::LocalGet(id) => self.locals.get(id).cloned(),
            Expr::EnumMember {
                enum_name,
                member_name,
            } => {
                let key = (enum_name.clone(), member_name.clone());
                self.enums.get(&key).map(|s| Names::from([s.clone()]))
            }
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => both(then_expr, else_expr),
            Expr::Logical { .. } => {
                let mut out = Names::default();
                perry_hir::walker::all_expr_children(e, |child| {
                    let Some(names) = self.strings(child) else {
                        return false;
                    };
                    out.extend(names);
                    true
                })
                .then_some(out)
            }
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } => concat_key_sets(&self.strings(left)?, &self.strings(right)?),
            Expr::StringCoerce(e) | Expr::TemplateStringCoerce(e) => self.strings(e),
            // One element is a key this pass keeps a run-time one.
            Expr::Sequence(parts) if parts.len() > 1 => self.strings(parts.last()?),
            _ => None,
        }
    }
}

/// Decide each store key of `module`: named, or a run-time key.
pub fn run(module: &mut Module, unnamed: &BTreeSet<String>) {
    // The guard is off: no site is checked.
    if allowed() {
        return;
    }
    let mut constants = Constants::default();
    for e in &module.enums {
        for m in &e.members {
            if let EnumValue::String(s) = &m.value {
                let key = (e.name.clone(), m.name.clone());
                constants.enums.insert(key, s.clone());
            }
        }
    }
    for class in module.classes.iter().filter(|c| c.is_literal_shape()) {
        let keys = class.fields.iter().map(|f| f.name.clone()).collect();
        constants.shapes.insert(class.name.clone(), keys);
    }
    // Inlined parameters are locals holding the argument's literal.
    let mut lets = Vec::new();
    visit_module(module, &mut |e| collect(e, &mut lets));
    collect_lets(&mut module.init, &mut lets);
    for f in &mut module.functions {
        collect_lets(&mut f.body, &mut lets);
    }
    for class in &mut module.classes {
        for f in class
            .constructor
            .iter_mut()
            .chain(class.methods.iter_mut())
            .chain(class.static_methods.iter_mut())
            .chain(class.getters.iter_mut().map(|(_, f)| f))
            .chain(class.setters.iter_mut().map(|(_, f)| f))
            .chain(class.computed_members.iter_mut().map(|m| &mut m.function))
        {
            collect_lets(&mut f.body, &mut lets);
        }
    }
    resolve(lets, unnamed, &mut constants);
    visit_module(module, &mut |e| rewrite(e, unnamed, &constants));
}

/// A declaration: its local, and the initializer of an immutable one that may
/// be a string constant.
type Decl = (LocalId, Option<Expr>);

/// The strings of every local all of whose declarations are constants.
fn resolve(lets: Vec<Decl>, unnamed: &BTreeSet<String>, constants: &mut Constants) {
    let mut by_id: HashMap<LocalId, Vec<Option<Expr>>> = HashMap::new();
    for (id, init) in lets {
        if matches!(&init, Some(Expr::String(s)) if unnamed.contains(s)) {
            constants.unread.insert(id);
        }
        by_id.entry(id).or_default().push(init);
    }
    by_id.retain(|_, inits| inits.iter().all(Option::is_some));
    loop {
        let mut found = Vec::new();
        for (id, inits) in &by_id {
            let sets: Option<Vec<Names>> = inits
                .iter()
                .map(|e| e.as_ref().and_then(|e| constants.strings(e)))
                .collect();
            if let Some(sets) = sets {
                found.push((*id, sets.into_iter().flatten().collect::<Names>()));
            }
        }
        if found.is_empty() {
            return;
        }
        for (id, names) in found {
            by_id.remove(&id);
            constants.locals.insert(id, names);
        }
    }
}

/// The locals declared in the closures of `e`.
fn collect(e: &mut Expr, lets: &mut Vec<Decl>) {
    if let Expr::Closure { body, .. } = e {
        collect_lets(body, lets);
        walk_stmts(body, &mut |e| collect(e, lets));
    }
    walk_expr_children_mut(e, &mut |e| collect(e, lets));
}

/// The locals `stmts` declare, closures aside.
fn constant_key_candidate(e: &Expr) -> bool {
    matches!(
        e,
        Expr::String(_)
            | Expr::LocalGet(_)
            | Expr::EnumMember { .. }
            | Expr::Conditional { .. }
            | Expr::Logical { .. }
            | Expr::Binary { .. }
            | Expr::StringCoerce(_)
            | Expr::TemplateStringCoerce(_)
            | Expr::Sequence(_)
    )
}

fn collect_lets(stmts: &mut [Stmt], lets: &mut Vec<Decl>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let {
                id, init, mutable, ..
            } => {
                let constant = init
                    .as_ref()
                    .filter(|e| !*mutable && constant_key_candidate(e));
                lets.push((*id, constant.cloned()));
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_lets(then_branch, lets);
                if let Some(b) = else_branch {
                    collect_lets(b, lets);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => collect_lets(body, lets),
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    collect_lets(std::slice::from_mut(init.as_mut()), lets);
                }
                collect_lets(body, lets);
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    collect_lets(&mut case.body, lets);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_lets(body, lets);
                if let Some(c) = catch {
                    collect_lets(&mut c.body, lets);
                }
                if let Some(f) = finally {
                    collect_lets(f, lets);
                }
            }
            Stmt::Labeled { body, .. } => collect_lets(std::slice::from_mut(body.as_mut()), lets),
            _ => {}
        }
    }
}

fn rewrite(e: &mut Expr, unnamed: &BTreeSet<String>, constants: &Constants) {
    if let Expr::Closure { body, .. } = e {
        walk_stmts(body, &mut |e| rewrite(e, unnamed, constants));
    }
    walk_expr_children_mut(e, &mut |e| rewrite(e, unnamed, constants));
    let key = match e {
        Expr::IndexSet { index, .. } | Expr::IndexUpdate { index, .. } => index,
        Expr::PutValueSet { key, .. }
        | Expr::ReflectSet { key, .. }
        | Expr::ReflectDefineProperty { key, .. }
        | Expr::ReflectDelete { key, .. }
        | Expr::SuperPropertySet { key, .. }
        | Expr::ObjectSuperPropertySet { key, .. }
        | Expr::ObjectDefineProperty(_, key, _) => key,
        Expr::Delete(operand) => match operand.as_mut() {
            Expr::IndexGet { index, .. } => index,
            _ => return,
        },
        Expr::ObjectAssign { sources, .. } => {
            for source in sources {
                let unread = match &*source {
                    Expr::Object(props) => props.iter().any(|(k, _)| unnamed.contains(k)),
                    Expr::New { class_name, .. } if class_name.starts_with("__AnonShape_") => {
                        constants
                            .shapes
                            .get(class_name)
                            .is_none_or(|keys| keys.iter().any(|k| unnamed.contains(k)))
                    }
                    _ => false,
                };
                if unread {
                    keep_run_time(source);
                }
            }
            return;
        }
        _ => return,
    };
    // A program's own `(undefined, k)` states nothing about `k`.
    if is_named_key(key) {
        if let Expr::Sequence(parts) = key.as_mut() {
            **key = parts.pop().expect("a named key has two parts");
        }
    }
    let unread = matches!(&**key, Expr::LocalGet(id) if constants.unread.contains(id));
    match constants.strings(key) {
        Some(names) if !unread && names.is_disjoint(unnamed) => {
            // Codegen reads a literal and a constant local itself.
            if !matches!(**key, Expr::String(_) | Expr::LocalGet(_))
                || matches!(**key, Expr::LocalGet(_)) && names.len() > 1
            {
                let set = std::mem::replace(key.as_mut(), Expr::Undefined);
                **key = named_key(set);
            }
        }
        Some(_) => keep_run_time(key),
        None if unread => keep_run_time(key),
        None => {}
    }
}

/// Make `e` an expression of the same value that no reader takes for a literal.
fn keep_run_time(e: &mut Expr) {
    let literal = std::mem::replace(e, Expr::Undefined);
    *e = Expr::Sequence(vec![literal]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(key: Expr) -> Expr {
        Expr::IndexSet {
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(key),
            value: Box::new(Expr::Undefined),
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        }
    }

    #[test]
    fn a_late_constant_key_of_a_bound_member_stays_a_run_time_key() {
        let unnamed = BTreeSet::from(["from".to_string()]);
        let string = |s: &str| Expr::String(s.into());
        let choice = |a: &str, b: &str| Expr::Conditional {
            condition: Box::new(Expr::LocalGet(9)),
            then_expr: Box::new(string(a)),
            else_expr: Box::new(string(b)),
            byte_offset: 0,
        };
        let mut constants = Constants::default();
        let lets = vec![
            (7, Some(string("from"))),
            (6, Some(choice("of", "alloc"))),
            (5, Some(string("of"))),
            (5, None),
        ];
        resolve(lets, &unnamed, &mut constants);
        // (key, stays a run-time key, is named)
        for (key, run_time, named) in [
            (string("from"), true, false),
            (string("other"), false, false),
            (Expr::LocalGet(7), true, false),
            (Expr::LocalGet(8), false, false),
            (Expr::LocalGet(6), false, true),
            (Expr::LocalGet(5), false, false),
            (choice("of", "alloc"), false, true),
            (choice("of", "from"), true, false),
            (named_key(Expr::LocalGet(8)), false, false),
        ] {
            let mut e = store(key);
            rewrite(&mut e, &unnamed, &constants);
            let Expr::IndexSet { index, .. } = &e else {
                panic!("still a store");
            };
            assert_eq!(is_named_key(index), named, "{e:?}");
            let wrapped = matches!(&**index, Expr::Sequence(p) if p.len() == 1);
            assert_eq!(wrapped, run_time, "{e:?}");
        }
    }
}
