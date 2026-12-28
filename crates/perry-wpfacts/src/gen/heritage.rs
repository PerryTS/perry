//! Rule R-IMPORT-PARENT: the class a module-scope name is bound to for the
//! whole run, resolved from the module records alone.
//!
//! A class's heritage is evaluated once, when the class is defined (ECMA-262
//! 15.7.14 ClassDefinitionEvaluation). When it is an identifier, the
//! identifier resolves by static scope (9.1.2.1 GetIdentifierReference). An
//! import binding is immutable in the importer and reads the exporting
//! module's binding (9.1.1.5.5 CreateImportBinding, 9.1.1.5.1
//! GetBindingValue), and which binding that is, is fixed when the modules are
//! linked (16.2.1.6.3 ResolveExport). A class declaration initialises its
//! binding once (15.7.15 BindingClassDeclarationEvaluation); the binding
//! holds another value only after an assignment to its name (13.15.2), and
//! HIR gives every assigned declaration a mutable module local
//! (`perry-hir` `lower/module_assigned_bindings.rs`). A read before the
//! declaration ran throws (9.1.1.1.6), so no child class exists on that path.
//!
//! So a heritage that names such a binding is that class on every path, and
//! the child is linked to it by name before the solve, exactly as when the
//! parent is declared in the child's own module.
//!
//! Not resolved here (the parent stays a value, §17.2): a default import or
//! a `default` export name, a namespace import, a binding that is not a class
//! declaration or whose declaration is assigned, a name two `export *`
//! sources bind differently, and a resolution that leaves the program's ES
//! modules.

use super::Gen;
use crate::model::TmplId;
use crate::pts::FxHashMap;
use perry_hir::{Export, Expr, ImportSpecifier, Stmt};
use std::rc::Rc;

/// What a name resolves to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolved {
    /// The class declaration of this template, whose binding nothing assigns.
    Class(TmplId),
    /// A binding that is not one, or one this walk cannot name.
    Other,
    /// The module exports no such name (ResolveExport returns null).
    Absent,
}

impl<'a> Gen<'a> {
    /// The class declaration the module-scope name `name` of module `mi` is
    /// bound to for the whole run.
    pub(crate) fn binding_class(&self, mi: u32, name: &str) -> Option<TmplId> {
        match self.binding_resolved(mi, name, &mut Vec::new()) {
            Resolved::Class(tm) => Some(tm),
            Resolved::Other | Resolved::Absent => None,
        }
    }

    /// The binding `name` of module `mi`: an import binding (followed to the
    /// exporter's binding), else a declaration of the module.
    fn binding_resolved(&self, mi: u32, name: &str, seen: &mut Vec<(u32, String)>) -> Resolved {
        let mut import = None;
        for imp in self.imports_of(mi as usize) {
            if imp.type_only || imp.runtime_erased {
                continue;
            }
            for sp in &imp.specifiers {
                let (ImportSpecifier::Named { local, .. }
                | ImportSpecifier::Default { local }
                | ImportSpecifier::Namespace { local }) = sp;
                if local != name {
                    continue;
                }
                if import.is_some() {
                    return Resolved::Other;
                }
                import = Some((imp, sp));
            }
        }
        if let Some((imp, sp)) = import {
            let ImportSpecifier::Named { imported, .. } = sp else {
                return Resolved::Other;
            };
            let target = imp
                .resolved_path
                .as_ref()
                .and_then(|p| self.path_index.get(p).copied());
            return match target {
                Some(t) if imported != "default" => self.export_named(t, imported, seen),
                _ => Resolved::Other,
            };
        }
        let Some(c) = self
            .classes_of(mi as usize)
            .into_iter()
            .find(|c| c.name == name && !c.is_nested)
        else {
            return Resolved::Other;
        };
        // The only local a never-assigned class declaration has is the
        // immutable one holding the class itself.
        let written = self.init_of(mi as usize).into_iter().any(|s| match s {
            Stmt::Let {
                name: n,
                mutable,
                init,
                ..
            } if n == name => *mutable || !matches!(init, Some(Expr::ClassRef(t)) if *t == c.name),
            _ => false,
        });
        match self.mods[mi as usize].classes.get(name) {
            Some(&tm) if !written || self.import_parent_written_sabotage => Resolved::Class(tm),
            _ => Resolved::Other,
        }
    }

    /// An export an importer names: it must exist, or the program does not
    /// link.
    fn export_named(&self, t: u32, x: &str, seen: &mut Vec<(u32, String)>) -> Resolved {
        match self.export_resolved(t, x, seen) {
            Resolved::Absent => Resolved::Other,
            r => r,
        }
    }

    /// ResolveExport (16.2.1.6.3) of name `x` in module `t`: a local or
    /// indirect export of the module first (it shadows every `export *`),
    /// else the star exports, which must all agree. `seen` is its resolveSet:
    /// a repeated request resolves nothing.
    fn export_resolved(&self, t: u32, x: &str, seen: &mut Vec<(u32, String)>) -> Resolved {
        if seen.iter().any(|(m, n)| *m == t && n == x) {
            return Resolved::Absent;
        }
        seen.push((t, x.to_string()));
        let module = self.modules[t as usize].1;
        // A wrapped CommonJS file exports the keys of `module.exports`.
        if module.is_commonjs_wrap() {
            return Resolved::Other;
        }
        for e in self.exports_of(t as usize) {
            match e {
                Export::Named { local, exported } if exported == x => {
                    return match module.is_type_only_export_binding(local) {
                        true => Resolved::Other,
                        false => self.binding_resolved(t, local, seen),
                    };
                }
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if exported == x => {
                    return match self.resolve_source(t, module, source) {
                        Some(s) if imported != "default" => self.export_named(s, imported, seen),
                        _ => Resolved::Other,
                    };
                }
                Export::NamespaceReExport { name, .. } if name == x => return Resolved::Other,
                _ => {}
            }
        }
        // Every other name the module exports itself (`link_exports`): a
        // function, or a declaration exported under its own name.
        if self
            .exported_functions_of(t as usize)
            .iter()
            .any(|(n, _)| n == x)
            || self
                .functions_of(t as usize)
                .iter()
                .any(|f| f.is_exported && f.name == x)
        {
            return Resolved::Other;
        }
        if self
            .classes_of(t as usize)
            .iter()
            .any(|c| c.is_exported && c.name == x)
            || self.exported_objects_of(t as usize).iter().any(|n| n == x)
        {
            return self.binding_resolved(t, x, seen);
        }
        // `export *` never provides `default`.
        if x == "default" {
            return Resolved::Absent;
        }
        let mut found = Resolved::Absent;
        for e in self.exports_of(t as usize) {
            let Export::ExportAll { source } = e else {
                continue;
            };
            let Some(s) = self.resolve_source(t, module, source) else {
                return Resolved::Other;
            };
            match (self.export_resolved(s, x, seen), found) {
                (Resolved::Absent, _) => {}
                (r @ Resolved::Class(_), Resolved::Absent) => found = r,
                (r, f) if r == f => {}
                // Two star sources name different bindings: ambiguous.
                _ if self.import_parent_star_sabotage => {}
                _ => return Resolved::Other,
            }
            if self.import_parent_star_sabotage && found != Resolved::Absent {
                return found;
            }
        }
        found
    }
}

/// What one write stores into a local (rule R-VALUE-PARENT-KEYS).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Held {
    /// `undefined`: a `var` before its initializer ran, a `let x;`.
    Undefined,
    /// The class object of an evaluation of this class template.
    Class(String),
    /// Whatever this local holds when the write runs.
    Local(u32),
    /// Anything else, or a value no expression of the module names (a
    /// parameter's argument, a caught value, `++`).
    Other,
}

fn held_by(e: &Expr) -> Held {
    match perry_hir::tdz_check::without_checks(e) {
        Expr::Undefined => Held::Undefined,
        Expr::ClassRef(t) | Expr::ClassExprFresh { template: t, .. } => Held::Class(t.clone()),
        Expr::LocalGet(l) => Held::Local(*l),
        // 13.16.1: a comma expression is its last operand's value.
        Expr::Sequence(parts) => parts.last().map_or(Held::Other, held_by),
        _ => Held::Other,
    }
}

impl<'a> Gen<'a> {
    /// Every write of every local of module `mi`: a declaration, an
    /// assignment, an update, a parameter or catch binding, the self binding
    /// of a class expression.
    fn local_holds(&mut self, mi: u32) -> Rc<FxHashMap<u32, Vec<Held>>> {
        if let Some(m) = self.local_holds.get(&mi) {
            return m.clone();
        }
        let w = self.walked(mi as usize);
        let mut m: FxHashMap<u32, Vec<Held>> = FxHashMap::default();
        for f in &w.fns {
            for p in &f.params {
                m.entry(p.id).or_default().push(Held::Other);
            }
        }
        w.each_stmt(&mut |s| match s {
            Stmt::Let { id, init, .. } => {
                let h = held_by(perry_hir::walker::let_stored_value(init));
                m.entry(*id).or_default().push(h);
            }
            Stmt::Try { catch: Some(c), .. } => {
                if let Some((id, _)) = &c.param {
                    m.entry(*id).or_default().push(Held::Other);
                }
            }
            _ => {}
        });
        w.each_expr(&mut |e| match e {
            Expr::LocalSet(id, v) => m.entry(*id).or_default().push(held_by(v)),
            Expr::Closure { params, .. } => {
                for p in params {
                    m.entry(p.id).or_default().push(Held::Other);
                }
            }
            Expr::ClassExprFresh {
                template,
                evaluation_owner: Some(id),
                ..
            } => m
                .entry(*id)
                .or_default()
                .push(Held::Class(template.clone())),
            // Every other write of a local stores a value no expression names.
            _ => {
                if let Some(id) = super::for_in::local_written_by(e) {
                    m.entry(id).or_default().push(Held::Other);
                }
            }
        });
        let m = Rc::new(m);
        self.local_holds.insert(mi, m.clone());
        m
    }

    /// The one class template local `l` holds whenever it holds a
    /// constructor: every write stores `undefined`, a class of that template,
    /// or a local of which the same is true.
    fn local_class(
        &self,
        holds: &FxHashMap<u32, Vec<Held>>,
        l: u32,
        seen: &mut Vec<u32>,
    ) -> Option<String> {
        if seen.contains(&l) {
            return None;
        }
        seen.push(l);
        let mut found: Option<String> = None;
        for h in holds.get(&l)? {
            let t = match h {
                Held::Undefined => continue,
                Held::Class(t) => t.clone(),
                Held::Local(x) => self.local_class(holds, *x, seen)?,
                Held::Other => return None,
            };
            match &found {
                Some(f) if *f != t => {
                    if !self.value_parent_two_sabotage {
                        return None;
                    }
                }
                Some(_) => {}
                None => found = Some(t),
            }
        }
        found
    }

    /// Rule R-VALUE-PARENT-KEYS: the class the heritage expression `e` of
    /// class `tm` is on every path that defines `tm`.
    ///
    /// `e` reads a local. A local is written only by the writes of its own
    /// module (`local_holds`). When each of them stores `undefined` or a
    /// class object of one template `P`, the read yields `undefined` or such
    /// a class; a read in the dead zone throws (9.1.1.1.6). With `undefined`
    /// ClassDefinitionEvaluation throws a TypeError (ECMA-262 15.7.14: the
    /// superclass is neither null nor a constructor), so no class `tm` and no
    /// instance of it exists on that path. Otherwise the constructor's
    /// [[Prototype]] is a class of template `P`, which `super(..)` constructs
    /// (13.3.7.1, GetSuperConstructor): the child is linked to `P` before the
    /// solve as a child that names a declared parent is, and the evaluated
    /// value is checked after the solve as there (`feed_parent`).
    pub(crate) fn heritage_class(&mut self, mi: u32, tm: TmplId, e: &Expr) -> Option<TmplId> {
        let Expr::LocalGet(l) = perry_hir::tdz_check::without_checks(e) else {
            return None;
        };
        let holds = self.local_holds(mi);
        let name = self.local_class(&holds, *l, &mut Vec::new())?;
        let p = *self.mods[mi as usize].classes.get(&name)?;
        // A class on its own parent chain is never defined (its heritage is
        // read before its binding is initialised).
        let mut cur = Some(p);
        while let Some(c) = cur {
            if c == tm {
                return None;
            }
            cur = self.m.tmpls[c as usize].parent;
        }
        Some(p)
    }
}
