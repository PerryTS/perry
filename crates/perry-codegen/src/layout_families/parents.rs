//! Program-wide class heritage. These are compilation facts only. A resolved
//! parent describes a proposed layout; runtime identity checks admit births.

use super::*;
use perry_hir::ir::{Export, ImportSpecifier};

pub(super) struct Parents<'a> {
    modules: &'a [(&'a str, &'a HirModule)],
    paths: HashMap<&'a str, usize>,
    owners: HashMap<u32, usize>,
    heritage: &'a [std::sync::Arc<Heritage>],
    writes: HashMap<(usize, String), u32>,
    reexports: &'a BTreeMap<(String, String), String>,
}

impl<'a> Parents<'a> {
    pub fn new(
        modules: &'a [(&'a str, &'a HirModule)],
        heritage: &'a [std::sync::Arc<Heritage>],
        reexports: &'a BTreeMap<(String, String), String>,
    ) -> Self {
        let mut graph = Self {
            modules,
            paths: modules
                .iter()
                .enumerate()
                .map(|(i, (p, _))| (*p, i))
                .collect(),
            owners: HashMap::new(),
            heritage,
            writes: HashMap::new(),
            reexports,
        };
        let mut open_require = false;
        for (i, (_, m)) in modules.iter().enumerate() {
            for c in &m.classes {
                graph.owners.insert(c.id, i);
            }
            if let Some(syntax) = &m.class_family_syntax {
                for (source, key) in &syntax.writes {
                    if source.as_deref() == Some("") {
                        open_require = true;
                        continue;
                    }
                    let target = match source {
                        None => Some(i),
                        Some(source) => graph.target(i, source).ok(),
                    };
                    if let Some(target) = target {
                        *graph.writes.entry((target, key.clone())).or_default() += 1;
                    }
                }
            }
        }
        if open_require {
            for (i, (_, m)) in modules.iter().enumerate() {
                if m.is_commonjs_wrap() {
                    graph.writes.insert((i, String::new()), 1);
                }
            }
        }
        graph
    }

    fn target(&self, module: usize, source: &str) -> Result<usize, &'static str> {
        let path = self.modules[module]
            .1
            .imports
            .iter()
            .find(|i| i.source == source && !i.type_only && !i.runtime_erased)
            .and_then(|i| i.resolved_path.as_deref())
            .or_else(|| {
                self.reexports
                    .get(&(self.modules[module].0.to_string(), source.to_string()))
                    .map(String::as_str)
            });
        path.and_then(|p| self.paths.get(p))
            .copied()
            .ok_or("unresolved-import")
    }

    fn class(&self, module: usize, name: &str) -> Result<&'a Class, &'static str> {
        let mut classes = self.modules[module]
            .1
            .classes
            .iter()
            .filter(|c| c.name == name);
        let class = classes.next().ok_or("unresolved-class")?;
        if classes.next().is_some() {
            return Err("ambiguous-class");
        }
        Ok(class)
    }

    fn exported(
        &self,
        module: usize,
        name: &str,
        seen: &mut Vec<(usize, String)>,
    ) -> Result<&'a Class, &'static str> {
        if seen.len() >= 64 || seen.iter().any(|(m, n)| *m == module && n == name) {
            return Err("import-cycle");
        }
        seen.push((module, name.to_string()));
        let result = self.exported_inner(module, name, seen);
        seen.pop();
        result
    }

    fn exported_inner(
        &self,
        module: usize,
        name: &str,
        seen: &mut Vec<(usize, String)>,
    ) -> Result<&'a Class, &'static str> {
        let hir = self.modules[module].1;
        if hir.is_commonjs_wrap() {
            if self.writes.contains_key(&(module, String::new())) {
                return Err("cjs-export-whole-or-escape");
            }
            if self.writes.get(&(module, name.to_string())).copied() != Some(1) {
                return Err("cjs-export-reassigned");
            }
            let class = hir
                .class_family_syntax
                .as_ref()
                .and_then(|s| s.exports.get(name))
                .ok_or("cjs-export-not-top-level-class")?;
            return self.class(module, class);
        }
        // Explicit exports take precedence over star exports.
        for export in &hir.exports {
            match export {
                Export::Named { local, exported } if exported == name => {
                    return self.named(module, local, seen);
                }
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if exported == name => {
                    return self.exported(self.target(module, source)?, imported, seen);
                }
                _ => {}
            }
        }
        if let Ok(c) = self.class(module, name)
            && c.is_exported
        {
            return Ok(c);
        }
        let mut found: Option<&Class> = None;
        if name != "default" {
            for export in &hir.exports {
                if let Export::ExportAll { source } = export {
                    match self.exported(self.target(module, source)?, name, seen) {
                        Ok(c) => {
                            if found.is_some_and(|old| old.id != c.id) {
                                return Err("ambiguous-export");
                            }
                            found = Some(c);
                        }
                        Err("ambiguous-export") => return Err("ambiguous-export"),
                        Err(_) => {}
                    }
                }
            }
        }
        found.ok_or("unresolved-export")
    }

    fn named(
        &self,
        module: usize,
        name: &str,
        seen: &mut Vec<(usize, String)>,
    ) -> Result<&'a Class, &'static str> {
        let hir = self.modules[module].1;
        for import in &hir.imports {
            if import.type_only || import.runtime_erased || import.is_adopted_require {
                continue;
            }
            for spec in &import.specifiers {
                let exported = match spec {
                    ImportSpecifier::Named { imported, local } if local == name => {
                        Some(imported.as_str())
                    }
                    ImportSpecifier::Default { local } if local == name => Some("default"),
                    _ => None,
                };
                if let Some(exported) = exported {
                    return self.exported(self.target(module, &import.source)?, exported, seen);
                }
            }
        }
        self.class(module, name)
    }

    pub fn native(&self, c: &Class) -> Option<(u32, [FamilyKey; 5])> {
        let module = *self.owners.get(&c.id)?;
        let n = c.extends_name.as_deref()?;
        if !node_event_emitter_heritage(c)
            || self.modules[module].1.classes.iter().any(|c| c.name == n)
        {
            return None;
        }
        Some((
            crate::expr::builtin_parent_reserved_class_id(n)?,
            event_emitter_init_keys(),
        ))
    }

    pub fn parent(&self, c: &Class) -> Result<Option<&'a Class>, &'static str> {
        if self.native(c).is_some() {
            return Ok(None);
        }
        let module = self.owners[&c.id];
        let hir = self.modules[module].1;
        if let Some((source, key)) = hir
            .class_family_syntax
            .as_ref()
            .and_then(|s| s.parents.get(&c.name))
        {
            return self
                .exported(self.target(module, source)?, key, &mut Vec::new())
                .map(Some);
        }
        // A CJS require is not an ESM default import. Without an original
        // const/literal binding proof, refuse rather than trusting its wrap.
        if hir.is_commonjs_wrap()
            && c.extends.is_none()
            && (c.extends_name.is_some() || c.extends_expr.is_some())
            && !matches!(c.extends_expr.as_deref(), Some(Expr::ClassRef(_)))
            && !matches!(c.extends_expr.as_deref(), Some(Expr::LocalGet(id)) if self.heritage[module].bindings.contains_key(id))
        {
            return Err("cjs-parent-binding");
        }
        let name = match c.extends_expr.as_deref() {
            Some(Expr::LocalGet(id)) => self.heritage[module]
                .bindings
                .get(id)
                .map(String::as_str)
                .or(c.extends_name.as_deref())
                .ok_or("unresolved-binding")?,
            Some(Expr::ClassRef(n)) => n,
            Some(Expr::ExternFuncRef { name: n, .. }) => c.extends_name.as_deref().unwrap_or(n),
            Some(_) => return Err("dynamic-heritage"),
            None => match c.extends_name.as_deref() {
                Some(n) => n,
                None => {
                    return match c.extends {
                        None => Ok(None),
                        Some(id) => self
                            .owners
                            .get(&id)
                            .and_then(|m| self.modules[*m].1.classes.iter().find(|p| p.id == id))
                            .map(Some)
                            .ok_or("unresolved-class-id"),
                    };
                }
            },
        };
        self.named(module, name, &mut Vec::new()).map(Some)
    }
}

/// LAYOUT2: heritage locals bound to a module wrapper's export, local id ->
/// class name. A local `L` names class `C` when, in this module:
///
/// 1. `L` is initialised `R().K`, or `T.K` with `T` initialised `R()` (a
///    destructuring `var {K} = R()`), and neither `L` nor `T` is written
///    again;
/// 2. `R` is initialised by a call whose one argument is a function
///    expression `F` (no rest parameter, no `arguments`), and `R` is not
///    written again;
/// 3. `F` writes property `K` of its result exactly once, with class `C`:
///    every occurrence of `F`'s first parameter `P` (nested
///    functions included) is a static-key read `P.X` or a static-key
///    write `P.X = v` / `P["X"] = v`; `P` and `F`'s second parameter are
///    not otherwise used (no escape, no computed key, no delete, no
///    `module.exports` replacement); the one write of `K` is a statement of
///    `F`'s own statement list (not under a condition, a loop, a `try` or
///    a nested function);
///    no other static-key write of `K` exists in the module (on any
///    object: `require_x().K = D` elsewhere names nothing); and the written
///    value is `ClassRef(C)` or a local bound to class `C`
///    that is never written again.
///
/// A proposal only, like every parent edge here: the runtime admits a birth
/// on the family layout only when the class's runtime parent is the layout's
/// (`layout_desc::family_of_class`), and a direct field access additionally
/// requires the facts' parent chain to be the family's
/// (`wpfacts_access::family_slot`). What `R()` returns is not assumed: a
/// heritage that evaluates to anything else gives keyless births and guarded
/// accesses.
pub(super) fn export_bindings(
    hir: &HirModule,
    classes: &HashMap<u32, String>,
) -> HashMap<u32, String> {
    let mut written: std::collections::HashSet<u32> = Default::default();
    // Every initialiser of a binding but the `undefined` a hoisted `var`
    // declares it with first.
    let mut inits: HashMap<u32, Vec<&Expr>> = HashMap::new();
    for body in module_bodies(hir) {
        visit_stmts(
            body,
            &mut |s| {
                if let Stmt::Let {
                    id,
                    init: Some(init),
                    ..
                } = s
                    && !matches!(init, Expr::Undefined)
                {
                    inits.entry(*id).or_default().push(init);
                }
            },
            &mut |e| match e {
                Expr::LocalSet(id, _) | Expr::Update { id, .. } | Expr::ScopedTemp { id, .. } => {
                    written.insert(*id);
                }
                _ => {}
            },
        );
    }
    let fixed = |id: u32| !written.contains(&id);
    // Static-key property writes of the module by key, on any object: an
    // export key the module writes elsewhere too (`require_x().K = D`,
    // `som.K = D`) names nothing.
    let mut key_writes: HashMap<&str, usize> = HashMap::new();
    for body in module_bodies(hir) {
        visit_stmts(body, &mut |_| {}, &mut |e| {
            let k = match e {
                Expr::PropertySet { property, .. } => Some(property.as_str()),
                Expr::PutValueSet { key, .. } => match key.as_ref() {
                    Expr::String(k) => Some(k.as_str()),
                    _ => None,
                },
                _ => None,
            };
            if let Some(k) = k {
                *key_writes.entry(k).or_default() += 1;
            }
        });
    }
    // Bindings initialised exactly once and never written again.
    let lets: HashMap<u32, &Expr> = inits
        .iter()
        .filter(|(id, v)| v.len() == 1 && fixed(**id))
        .map(|(id, v)| (*id, v[0]))
        .collect();
    // The class a written value names.
    let class_of = |v: &Expr| match v {
        Expr::ClassRef(n) => Some(n.clone()),
        Expr::LocalGet(id) if fixed(*id) => classes.get(id).cloned(),
        _ => None,
    };
    // `R` -> the export key -> its class, per wrapper function.
    let mut exported: HashMap<u32, HashMap<String, String>> = HashMap::new();
    for (&r, init) in &lets {
        if !fixed(r) {
            continue;
        }
        let Expr::Call { args, .. } = init else {
            continue;
        };
        let [f @ Expr::Closure { .. }] = args.as_slice() else {
            continue;
        };
        if let Some(keys) = wrapper_exports(f, &class_of) {
            exported.insert(r, keys);
        }
    }
    // `R()` with `R` a wrapper; a destructuring's `RequireObjectCoercible`
    // (it throws on null/undefined, else is its argument) is looked through.
    let required = |e: &Expr| match e {
        Expr::NativeMethodCall {
            module,
            method,
            object: None,
            args,
            ..
        } if module == "__perry_runtime" && method == "requireObjectCoercible" => {
            match args.first() {
                Some(Expr::Call { callee, args, .. }) if args.is_empty() => match callee.as_ref() {
                    Expr::LocalGet(r) => exported.get(r),
                    _ => None,
                },
                _ => None,
            }
        }
        Expr::Call { callee, args, .. } if args.is_empty() => match callee.as_ref() {
            Expr::LocalGet(r) => exported.get(r),
            _ => None,
        },
        _ => None,
    };
    let mut out = HashMap::new();
    for (&l, init) in &lets {
        if !fixed(l) || classes.contains_key(&l) {
            continue;
        }
        let Expr::PropertyGet {
            object, property, ..
        } = init
        else {
            continue;
        };
        let keys = match object.as_ref() {
            Expr::LocalGet(t) if fixed(*t) => lets.get(t).and_then(|i| required(i)),
            other => required(other),
        };
        if key_writes.get(property.as_str()) != Some(&1) {
            continue;
        }
        if let Some(c) = keys.and_then(|k| k.get(property)) {
            if explain() {
                eprintln!("perry: layout export binding: local {l} .{property} -> class {c}");
            }
            out.insert(l, c.clone());
        }
    }
    out
}

/// [`export_bindings`] rule 3: the keys wrapper function `f` writes exactly
/// once with a class, or `None` when its result escapes the rule.
fn wrapper_exports(
    f: &Expr,
    class_of: &dyn Fn(&Expr) -> Option<String>,
) -> Option<HashMap<String, String>> {
    let Expr::Closure { params, body, .. } = f else {
        return None;
    };
    let p = params.first().map(|p| p.id);
    let m = params.get(1).map(|p| p.id);
    // `arguments` (a hidden parameter) or a rest parameter aliases `P`.
    if params.len() > 2
        || params
            .iter()
            .any(|p| p.default.is_some() || p.is_rest || p.arguments_object.is_some())
    {
        return None;
    }
    let is = |e: &Expr, id: Option<u32>| matches!(e, Expr::LocalGet(x) if Some(*x) == id);
    // Every occurrence of `P` / `M`, and those the rule admits.
    let (mut p_uses, mut p_admitted, mut m_uses) = (0usize, 0usize, 0usize);
    let mut deleted = false;
    let mut writes: HashMap<String, usize> = HashMap::new();
    visit_stmts(body, &mut |_| {}, &mut |e| {
        if is(e, p) {
            p_uses += 1;
        }
        if is(e, m) {
            m_uses += 1;
        }
        match e {
            Expr::PropertyGet { object, .. } if is(object, p) => p_admitted += 1,
            Expr::PropertySet {
                object, property, ..
            } if is(object, p) => {
                p_admitted += 1;
                *writes.entry(property.clone()).or_default() += 1;
            }
            Expr::PutValueSet {
                target,
                key,
                receiver,
                ..
            } if is(target, p) && is(receiver, p) => {
                if let Expr::String(k) = key.as_ref() {
                    p_admitted += 2;
                    *writes.entry(k.clone()).or_default() += 1;
                }
            }
            // `delete P.K` reads nothing: it removes the key.
            Expr::Delete(inner) if matches!(inner.as_ref(), Expr::PropertyGet { object, .. } if is(object, p)) =>
            {
                deleted = true;
            }
            _ => {}
        }
    });
    // A statement `X.K = v` / `X["K"] = v` with `X` a local: (X, K, v).
    fn top(s: &Stmt) -> Option<(Option<u32>, String, &Expr)> {
        let Stmt::Expr(e) = s else { return None };
        match e {
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => match object.as_ref() {
                Expr::LocalGet(x) => Some((Some(*x), property.clone(), value)),
                _ => None,
            },
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } => match (target.as_ref(), key.as_ref()) {
                (Expr::LocalGet(x), Expr::String(k)) if matches!(receiver.as_ref(), Expr::LocalGet(r) if r == x) => {
                    Some((Some(*x), k.clone(), value))
                }
                _ => None,
            },
            _ => None,
        }
    }
    let mut out = HashMap::new();
    if m_uses == 0 && p.is_some() && p_uses == p_admitted && !deleted {
        // Exports form.
        for s in body {
            if let Some((target, key, value)) = top(s)
                && target == p
                && writes.get(&key) == Some(&1)
                && let Some(c) = class_of(value)
            {
                out.insert(key, c);
            }
        }
    }
    Some(out)
}

/// The own keys node's `EventEmitter.init` adds to a fresh `this`, in order
/// (`perry-runtime` `js_event_emitter_subclass_init`; `_maxListeners` only
/// when the prototype's is falsy), its two symbols included. A subclass's
/// family layout leads with them; a birth that adds anything else gets the
/// object's overflow, so this list decides speed only.
fn event_emitter_init_keys() -> [FamilyKey; perry_abi::emitter_init::KEYS] {
    use perry_abi::emitter_init as order;
    let symbol = |number: u32| FamilyKey::Symbol(format!("@@rt:{number}"));
    std::array::from_fn(|at| match at {
        order::EVENTS => "_events".into(),
        order::EVENTS_COUNT => "_eventsCount".into(),
        order::SHAPE_MODE => symbol(perry_abi::RUNTIME_SYMBOL_SHAPE_MODE),
        order::MAX_LISTENERS => "_maxListeners".into(),
        order::CAPTURE => symbol(perry_abi::RUNTIME_SYMBOL_K_CAPTURE),
        _ => unreachable!("a key of EventEmitter.init without a name"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(path: &str, source: &str, offset: u32) -> HirModule {
        let ast = perry_parser::parse_typescript(source, path).expect("parse fixture");
        let mut hir = perry_hir::lower_module(&ast, path, path).expect("lower fixture");
        for c in &mut hir.classes {
            c.id += offset;
            if let Some(parent) = &mut c.extends {
                *parent += offset;
            }
        }
        for import in &mut hir.imports {
            import.resolved_path = Some(import.source.clone());
        }
        hir
    }

    fn child<'a>(families: &'a [RawFamily], hir: &HirModule, name: &str) -> &'a RawFamily {
        let id = hir
            .classes
            .iter()
            .find(|c| c.name == name)
            .expect("class")
            .id;
        families
            .iter()
            .find(|f| f.class_id == id)
            .expect("family admitted")
    }

    #[test]
    fn named_and_default_imports_include_the_exporters_constructor() {
        let base = module(
            "/base",
            "export default class Base { constructor() { this.base = 1; } } export { Base as Named };",
            100,
        );
        let leaf = module(
            "/leaf",
            "import Parent, {Named} from '/base'; class Leaf extends Parent { constructor() { super(); this.leaf = 2; } } class Other extends Named { constructor() { super(); this.other = 3; } }",
            200,
        );
        let modules = [("/base", &base), ("/leaf", &leaf)];
        let families = program_families(&modules, &BTreeMap::new(), &mut BTreeMap::new());
        let f = child(&families, &leaf, "Leaf");
        assert_eq!(f.keys, vec!["base", "leaf"]);
        assert_eq!(f.parent, base.classes[0].id);
        assert_eq!(child(&families, &leaf, "Other").keys, vec!["base", "other"]);
    }

    /// Answers for the module at `path` with what was found in `then`.
    struct Then<'a> {
        path: &'a str,
        then: &'a HirModule,
    }

    impl Then<'_> {
        fn of<'m>(&'m self, path: &str, hir: &'m HirModule) -> &'m HirModule {
            if path == self.path { self.then } else { hir }
        }
    }

    impl ModuleCensus for Then<'_> {
        fn key_use(&self, path: &str, hir: &HirModule) -> std::sync::Arc<KeyUse> {
            FromHir.key_use(path, self.of(path, hir))
        }
        fn receivers(&self, path: &str, hir: &HirModule) -> std::sync::Arc<Receivers> {
            FromHir.receivers(path, self.of(path, hir))
        }
        fn births(&self, path: &str, hir: &HirModule) -> std::sync::Arc<Births> {
            FromHir.births(path, self.of(path, hir))
        }
        fn heritage(&self, path: &str, hir: &HirModule) -> std::sync::Arc<Heritage> {
            FromHir.heritage(path, self.of(path, hir))
        }
    }

    /// Answers with the key use of another module, and reads everything else.
    struct KeyUseOf<'a>(&'a HirModule);

    impl ModuleCensus for KeyUseOf<'_> {
        fn key_use(&self, path: &str, hir: &HirModule) -> std::sync::Arc<KeyUse> {
            FromHir.key_use(path, if path == "/leaf" { self.0 } else { hir })
        }
    }

    /// The census of a module that stayed is right when another one changed;
    /// each part of a census that did change is needed.
    #[test]
    fn a_kept_census_answers_for_its_own_module_only() {
        let base = |body: &str| {
            let source = format!("export class Base {{ constructor() {{ {body} }} }}");
            module("/base", &source, 100)
        };
        let leaf = |more: &str| {
            let source = format!(
                "import {{Base}} from '/base'; class Leaf extends Base {{ constructor() {{ super(); this.leaf = 1; }} }} \
                 class Free {{}} const l = new Leaf(); console.log(l.leaf); {more}"
            );
            module("/leaf", &source, 200)
        };
        let layouts = |base: &HirModule, leaf: &HirModule, census: &dyn ModuleCensus| {
            let modules = [("/base", base), ("/leaf", leaf)];
            let none = BTreeMap::new();
            let late = BTreeMap::new();
            let found = compute_image_with_facts(modules, true, true, &none, &late, census);
            (found.digest, format!("{:?}", found.fresh_templates))
        };
        let (one, two) = (
            base("this.base = 1;"),
            base("this.base = 1; this.more = 2;"),
        );
        let plain = leaf("");
        let kept = Then {
            path: "/leaf",
            then: &plain,
        };
        assert_eq!(
            layouts(&two, &plain, &kept),
            layouts(&two, &plain, &FromHir)
        );
        assert_ne!(layouts(&two, &plain, &kept), layouts(&one, &plain, &kept));
        for more in [
            // A receiver group, and the keys of the colouring.
            "l.late = 2;",
            // A record other code fills.
            "const at: any = {}; at.x = new Free();",
            // Heritage: a site that keeps both classes out.
            "Reflect.construct(Leaf, [], Free);",
        ] {
            let now = leaf(more);
            assert_ne!(
                layouts(&one, &now, &FromHir),
                layouts(&one, &now, &kept),
                "{more}: the census of the module before was not noticed"
            );
        }
        // The key use alone: a literal's keys and the reads of them.
        let now = leaf("const o = { zebra: 1, yak: 2 }; console.log(o.yak, o.zebra);");
        assert_ne!(KeyUse::of(&now), KeyUse::of(&plain));
        assert_ne!(
            layouts(&one, &now, &FromHir),
            layouts(&one, &now, &KeyUseOf(&plain))
        );
    }

    #[test]
    fn reexports_and_import_cycles_resolve_without_global_name_lookup() {
        let base = module(
            "/base",
            "import '/leaf'; export class Base { constructor() { this.base = 1; } }",
            100,
        );
        let bridge = module("/bridge", "export {Base as Parent} from '/base';", 200);
        let leaf = module(
            "/leaf",
            "import {Parent} from '/bridge'; class Leaf extends Parent { constructor() { super(); this.leaf = 2; } }",
            300,
        );
        let unrelated = module(
            "/unrelated",
            "export class Base { constructor() { this.wrong = 9; } }",
            400,
        );
        let modules = [
            ("/base", &base),
            ("/bridge", &bridge),
            ("/leaf", &leaf),
            ("/unrelated", &unrelated),
        ];
        let reexports = [(("/bridge".into(), "/base".into()), "/base".into())].into();
        let families = program_families(&modules, &reexports, &mut BTreeMap::new());
        assert_eq!(child(&families, &leaf, "Leaf").keys, vec!["base", "leaf"]);
    }

    #[test]
    fn cjs_requires_closed_single_export_and_counts_cross_module_writes() {
        // Original syntax is attached before CJS wrapping. This fixture's
        // lowered module stands in for that wrapper, including its marker.
        let mut base = module(
            "/base",
            "import {createRequire as __perry_cjs_create_require} from 'module'; class Base { constructor() { this.base = 1; } }",
            100,
        );
        base.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax {
            exports: [("Base".into(), "Base".into())].into(),
            writes: vec![(None, "Base".into())],
            ..Default::default()
        });
        let mut leaf = module(
            "/leaf",
            "import req from '/base'; class Leaf extends req { constructor() { super(); this.leaf = 2; } }",
            200,
        );
        leaf.classes[0].extends_name = Some("ImportedBase".into());
        leaf.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax {
            parents: [("Leaf".into(), ("/base".into(), "Base".into()))].into(),
            ..Default::default()
        });
        let modules = [("/base", &base), ("/leaf", &leaf)];
        let families = program_families(&modules, &BTreeMap::new(), &mut BTreeMap::new());
        assert_eq!(child(&families, &leaf, "Leaf").keys, vec!["base", "leaf"]);
        leaf.class_family_syntax
            .as_mut()
            .unwrap()
            .writes
            .push((Some("/base".into()), "Base".into()));
        let mut refused = BTreeMap::new();
        let modules = [("/base", &base), ("/leaf", &leaf)];
        let families = program_families(&modules, &BTreeMap::new(), &mut refused);
        assert!(!families.iter().any(|f| f.class_id == leaf.classes[0].id));
        assert_eq!(refused["cjs-export-reassigned"], 1);
        leaf.class_family_syntax.as_mut().unwrap().writes[0]
            .1
            .clear();
        let modules = [("/base", &base), ("/leaf", &leaf)];
        let mut refused = BTreeMap::new();
        program_families(&modules, &BTreeMap::new(), &mut refused);
        assert_eq!(refused["cjs-export-whole-or-escape"], 1);
    }

    #[test]
    fn ambiguous_star_exports_are_refused() {
        let a = module(
            "/a",
            "export class Base { constructor() { this.a = 1; } }",
            100,
        );
        let b = module(
            "/b",
            "export class Base { constructor() { this.b = 2; } }",
            200,
        );
        let bridge = module("/bridge", "export * from '/a'; export * from '/b';", 300);
        let leaf = module(
            "/leaf",
            "import {Base} from '/bridge'; class Leaf extends Base { constructor() { super(); this.leaf = 3; } }",
            400,
        );
        let modules = [
            ("/a", &a),
            ("/b", &b),
            ("/bridge", &bridge),
            ("/leaf", &leaf),
        ];
        let edges = [
            (("/bridge".into(), "/a".into()), "/a".into()),
            (("/bridge".into(), "/b".into()), "/b".into()),
        ]
        .into();
        let mut refused = BTreeMap::new();
        let families = program_families(&modules, &edges, &mut refused);
        assert!(!families.iter().any(|f| f.class_id == leaf.classes[0].id));
        assert_eq!(refused["ambiguous-export"], 1);
    }

    /// LAYOUT2: a bundle in `__commonJS` form. `$EXPORT` is the export
    /// statement of the `som` wrapper, `$PARENT` Vector's heritage, `$DB` more
    /// code in the `db` wrapper after Plan.
    const BUNDLE: &str = r#"
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var require_som = __commonJS(function($PARAMS) {
  class Vector $PARENT { constructor(n) { $SUPER this.storage = n; this.firstIdx = 0; this.lastIdx = 0; } size() { return this.lastIdx - this.firstIdx; } }
  class Other { constructor() { this.other = 1; } }
  $EXPORT
});
var require_db = __commonJS(function(exports) {
  var { Vector } = require_som();
  class Plan extends Vector { constructor() { super(15); this.mark = 1; } }
  $DB
  exports.Plan = Plan;
});
var require_q = __commonJS(function(exports) {
  var som = require_som();
  var Vector = som.Vector;
  class Queue extends Vector { constructor() { super(4); this.q = 2; } }
  exports.newInstance = () => new Queue();
});
var require_sub = __commonJS(function(exports) {
  var { Plan } = require_db();
  class Sub extends Plan { constructor() { super(); this.sub = 3; } }
  exports.newInstance = () => new Sub();
});
"#;

    fn bundle(export: &str, db: &str) -> HirModule {
        bundle_with("exports", "", export, db)
    }

    fn bundle_with(params: &str, parent: &str, export: &str, db: &str) -> HirModule {
        let sup = if parent.is_empty() { "" } else { "super();" };
        let src = BUNDLE
            .replace("$PARAMS", params)
            .replace("$PARENT", parent)
            .replace("$SUPER", sup)
            .replace("$EXPORT", export)
            .replace("$DB", db);
        module("/bundle", &src, 0)
    }

    /// The family of class `name`, when admitted.
    fn family_of<'a>(
        families: &'a [RawFamily],
        hir: &HirModule,
        name: &str,
    ) -> Option<&'a RawFamily> {
        let id = class_id(hir, name);
        families.iter().find(|f| f.class_id == id)
    }

    fn families_of(hir: &HirModule) -> (Vec<RawFamily>, BTreeMap<String, u32>) {
        let mut refused = BTreeMap::new();
        let families = program_families(&[("/bundle", hir)], &BTreeMap::new(), &mut refused);
        (families, refused)
    }

    /// The class written as `name`; its registered name can be another one.
    fn class_id(hir: &HirModule, name: &str) -> u32 {
        let written = |c: &perry_hir::Class| {
            hir.class_display_names
                .get(&c.id)
                .unwrap_or(&c.name)
                .clone()
        };
        hir.classes
            .iter()
            .find(|c| written(c) == name)
            .expect("class")
            .id
    }

    #[test]
    fn a_wrapper_export_written_once_with_a_class_names_the_heritage() {
        let hir = bundle("exports.Vector = Vector;", "");
        let (families, _) = families_of(&hir);
        let plan = family_of(&families, &hir, "Plan").expect("Plan is a family on Vector");
        assert_eq!(plan.parent, class_id(&hir, "Vector"));
        assert_eq!(plan.keys, vec!["storage", "firstIdx", "lastIdx", "mark"]);
        // A second child in another wrapper (via `T.K`), with its own key.
        let queue = family_of(&families, &hir, "Queue").expect("Queue");
        assert_eq!(queue.parent, class_id(&hir, "Vector"));
        assert_eq!(queue.keys, vec!["storage", "firstIdx", "lastIdx", "q"]);
        // A grandchild through the child's own wrapper export.
        let sub = family_of(&families, &hir, "Sub").expect("Sub");
        assert_eq!(sub.parent, class_id(&hir, "Plan"));
        assert_eq!(
            sub.keys,
            vec!["storage", "firstIdx", "lastIdx", "mark", "sub"]
        );
    }

    /// `module.exports = {...}` (an object literal: an anonymous shape
    /// birth) is not read by the rule: the child keeps no family.
    #[test]
    fn a_module_exports_literal_is_left_without_a_family() {
        let hir = bundle_with(
            "exports, module",
            "",
            "module.exports = { Vector, Other };",
            "",
        );
        let (families, _) = families_of(&hir);
        assert!(family_of(&families, &hir, "Plan").is_none());
    }

    /// Every case where the export or the binding is not the one class
    /// written once keeps Plan without a family layout (`unresolved-binding`).
    #[test]
    fn an_export_not_written_once_with_a_class_names_nothing() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "exports",
                "exports.Vector = Vector; exports.Vector = Vector;",
                "twice",
            ),
            (
                "exports",
                "if (globalThis.x) exports.Vector = Vector;",
                "conditionally",
            ),
            (
                "exports",
                "for (;;) { exports.Vector = Vector; break; }",
                "in a loop",
            ),
            (
                "exports",
                "try { exports.Vector = Vector; } finally {}",
                "in a try",
            ),
            (
                "exports",
                "(() => { exports.Vector = Vector; })();",
                "in a nested function",
            ),
            (
                "exports",
                "exports.Vector = Vector; (() => { exports.Vector = Other; });",
                "again in a nested function",
            ),
            (
                "exports",
                "exports.Vector = Vector; exports[globalThis.k] = Other;",
                "computed key",
            ),
            (
                "exports",
                "exports.Vector = Vector; Object.assign(exports, { Vector: Other });",
                "Object.assign",
            ),
            (
                "exports",
                "Object.defineProperty(exports, 'Vector', { get() { return Vector; } });",
                "getter",
            ),
            (
                "exports",
                "exports.Vector = Vector; Object.defineProperty(exports, 'Vector', { get() { return Other; } });",
                "getter after",
            ),
            (
                "exports",
                "exports.Vector = Vector; delete exports.Vector;",
                "deleted",
            ),
            (
                "exports",
                "exports.Vector = Vector; globalThis.e = exports;",
                "escapes",
            ),
            (
                "exports, module",
                "exports.Vector = Vector; module.exports = { Vector: Other };",
                "module.exports replaced",
            ),
            (
                "exports, module",
                "exports.Vector = Vector; module.exports.Vector = Other;",
                "module used",
            ),
            (
                "exports, module",
                "module.exports = { Vector }; module.exports = { Vector };",
                "module.exports twice",
            ),
            (
                "exports, module",
                "module.exports = { Vector, Vector: Other };",
                "literal key twice",
            ),
            (
                "exports, module",
                "module.exports = { Vector }; exports.Vector = Other;",
                "both forms",
            ),
            (
                "exports",
                "exports.Vector = () => Vector;",
                "function returning a class",
            ),
            (
                "exports",
                "exports.Vector = (function () { return Vector; })();",
                "call returning a class",
            ),
            (
                "exports",
                "exports.Vector = globalThis.x ? Vector : Other;",
                "class chosen at run time",
            ),
            ("exports", "exports.Vector = 5;", "non-class"),
            (
                "exports",
                "var V = Vector; V = Other; exports.Vector = V;",
                "rebound class local",
            ),
            (
                "exports",
                "exports.Vector = Vector; arguments[0][globalThis.k] = Other;",
                "arguments aliases exports",
            ),
            (
                "exports",
                "exports.Vector = Vector; globalThis.o = {}; globalThis.o.Vector = Other;",
                "key written on another object",
            ),
        ];
        for (params, export, why) in cases {
            let hir = bundle_with(params, "", export, "");
            let (families, refused) = families_of(&hir);
            assert!(
                family_of(&families, &hir, "Plan").is_none(),
                "{why}: Plan must stay without a family"
            );
            assert!(
                refused.get("unresolved-binding").copied().unwrap_or(0) >= 1,
                "{why}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_rebound_or_shadowed_heritage_local_names_nothing() {
        // The destructured local written again.
        let hir = bundle("exports.Vector = Vector;", "Vector = globalThis.V;");
        let (families, _) = families_of(&hir);
        assert!(family_of(&families, &hir, "Plan").is_none());
        // The require result written again.
        let src = BUNDLE
            .replace("$PARAMS", "exports")
            .replace("$PARENT", "")
            .replace("$SUPER", "")
            .replace("$EXPORT", "exports.Vector = Vector;")
            .replace("$DB", "")
            .replace(
                "var som = require_som();",
                "var som = require_som(); som = globalThis.s;",
            );
        let hir = module("/bundle", &src, 0);
        let (families, _) = families_of(&hir);
        assert!(family_of(&families, &hir, "Queue").is_none());
        assert!(family_of(&families, &hir, "Plan").is_some());
        // A shadowing local of the same name is another binding.
        let hir = bundle(
            "exports.Vector = Vector;",
            "function f() { let Vector = globalThis.V; class Y extends Vector { constructor() { super(); this.y = 1; } } return Y; }",
        );
        let (families, _) = families_of(&hir);
        assert!(family_of(&families, &hir, "Y").is_none());
        assert!(family_of(&families, &hir, "Plan").is_some());
    }

    #[test]
    fn a_builtin_parent_or_reflect_construct_keeps_the_child_without_a_family() {
        let hir = bundle_with("exports", "extends Array", "exports.Vector = Vector;", "");
        let (families, _) = families_of(&hir);
        assert!(family_of(&families, &hir, "Plan").is_none());
        let hir = bundle(
            "exports.Vector = Vector;",
            "globalThis.r = Reflect.construct(Vector, [1], Plan);",
        );
        let (families, refused) = families_of(&hir);
        assert!(family_of(&families, &hir, "Plan").is_none(), "{refused:?}");
    }

    /// The child keeps every inherited key at its parent's slot (prefix),
    /// a late key a parent method adds included, and enumeration order is the
    /// key sequence (store order). No facts are an input: an aborted solve
    /// gets the same layouts.
    #[test]
    fn the_child_layout_extends_the_parents_slots() {
        let src = BUNDLE
            .replace("$PARAMS", "exports")
            .replace("$PARENT", "")
            .replace("$SUPER", "")
            .replace("$EXPORT", "exports.Vector = Vector;")
            .replace("$DB", "")
            .replace("size() {", "grow() { this.extra = 9; } size() {");
        let hir = module("/bundle", &src, 0);
        let layouts = crate::layout_families::compute([("/bundle", &hir)], true, &BTreeMap::new());
        let fam = |n: &str| {
            layouts
                .families
                .get(&class_id(&hir, n))
                .unwrap_or_else(|| panic!("{n} family"))
        };
        let (vector, plan, queue) = (fam("Vector"), fam("Plan"), fam("Queue"));
        assert_eq!(plan.parent_class_id, class_id(&hir, "Vector"));
        // Birth keys (the constructor chain's): late keys are placed per
        // family after its own keys (`late::add_late_keys`, as for every
        // family), so `extra` may sit elsewhere in a child.
        for (k, slot) in vector.keys.iter().filter(|(k, _)| *k != "extra") {
            for child in [plan, queue, fam("Sub")] {
                let at = child.keys.iter().find(|(c, _)| c == k).map(|(_, s)| *s);
                assert_eq!(at, Some(*slot), "inherited key {k:?} at the parent's slot");
            }
        }
        let names = |f: &FamilyLayout| {
            f.keys
                .iter()
                .map(|(k, _)| format!("{k:?}"))
                .collect::<Vec<_>>()
        };
        assert!(
            names(plan)
                .iter()
                .take(4)
                .zip(["storage", "firstIdx", "lastIdx", "mark"])
                .all(|(a, b)| a.contains(b)),
            "{:?}",
            names(plan)
        );
        // Two children of one parent with different own keys do not share
        // a family: each own key has its own family's slot.
        assert_ne!(plan.class_id, queue.class_id);
    }

    #[test]
    fn an_extends_call_is_refused_by_reason() {
        let hir = module(
            "/leaf",
            "class Base {} function choose() { return Base; } class Leaf extends choose() { constructor() { super(); this.leaf = 2; } }",
            100,
        );
        let mut refused = BTreeMap::new();
        program_families(&[("/leaf", &hir)], &BTreeMap::new(), &mut refused);
        assert_eq!(refused["dynamic-heritage"], 1);
    }
}
