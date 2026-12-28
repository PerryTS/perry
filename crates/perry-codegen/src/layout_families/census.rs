//! What the layouts read of each module's bodies.
//!
//! Everything here is found from one module's HIR and nothing else: the
//! functions get no other module. What needs several modules (a class's chain,
//! which family a receiver holds, the colours) is decided from these in the
//! parent module, in every build. A [`ModuleCensus`] can therefore answer with
//! what it found in a module that has not changed since.

use std::sync::Arc;

use super::*;

/// The keys a module's sites name, and the key lists of its layouts but those
/// of its classes, whose chains leave the module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyUse {
    pub(super) reads: HashMap<String, u64>,
    /// Keys a fixed-key store site names. The store form of the coloured site
    /// (`layout_read::begin_store`) asks the record's store mask, which holds
    /// a bit only for a coloured key: a key the program stores but never
    /// reads needs its colour as much as a read key does.
    pub(super) stores: HashSet<String>,
    /// Static reads of a declared data global (DYNP2 step 5 rule 1): the realm
    /// global holds the name at its declared position
    /// (`perry_abi::realm_data_global`), a layout of this program that weighs
    /// as many layouts as the program has such reads, so the key's colour is
    /// that position unless more of the program's own layouts hold it
    /// elsewhere.
    pub(super) global_reads: HashMap<String, u32>,
    pub(super) layouts: Vec<Vec<String>>,
}

/// The receiver groups of a module: (`this` class or none, group).
#[derive(Clone, Debug, PartialEq)]
pub struct Receivers(pub(super) Vec<(Option<u32>, Group)>);

/// How a module's class objects are born and where its instances go.
#[derive(Clone, Debug, PartialEq)]
pub struct Births {
    /// The class ids of its `ClassExprFresh` templates.
    pub(super) fresh_templates: Vec<u32>,
    /// See [`filled_records`].
    pub(super) filled: BTreeSet<String>,
}

/// What the module's class heritage names.
#[derive(Clone, Debug, PartialEq)]
pub struct Heritage {
    /// The class a local names, by a class value or by an export of a module
    /// wrapper (`parents::export_bindings`).
    pub(super) bindings: HashMap<u32, String>,
    pub(super) reflect: ReflectUse,
}

/// The classes a module's `Reflect.construct` sites name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ReflectUse {
    pub(super) named: BTreeSet<String>,
    /// Every class the module uses as a value.
    pub(super) values: BTreeSet<String>,
    /// A site's newTarget may be a class it does not name.
    pub(super) unbounded: bool,
}

/// Where the census of a module comes from. Each part is asked at most once
/// per module and only by a program that needs it.
pub trait ModuleCensus {
    fn key_use(&self, _path: &str, hir: &HirModule) -> Arc<KeyUse> {
        Arc::new(KeyUse::of(hir))
    }
    fn receivers(&self, _path: &str, hir: &HirModule) -> Arc<Receivers> {
        Arc::new(Receivers::of(hir))
    }
    fn births(&self, _path: &str, hir: &HirModule) -> Arc<Births> {
        Arc::new(Births::of(hir))
    }
    fn heritage(&self, _path: &str, hir: &HirModule) -> Arc<Heritage> {
        Arc::new(Heritage::of(hir))
    }
}

/// Reads the modules, and keeps nothing.
pub struct FromHir;

impl ModuleCensus for FromHir {}

impl Receivers {
    pub fn of(hir: &HirModule) -> Self {
        Self(module_groups(hir))
    }
}

impl Births {
    pub fn of(hir: &HirModule) -> Self {
        let templates = crate::codegen::fresh_class_templates::fresh_class_templates(hir);
        let fresh = hir.classes.iter().filter(|c| templates.contains(&c.name));
        Self {
            fresh_templates: fresh.map(|c| c.id).collect(),
            filled: filled_records(hir),
        }
    }
}

impl Heritage {
    pub fn of(hir: &HirModule) -> Self {
        let classes = class_bindings(hir);
        let reflect = ReflectUse::of(hir, &classes);
        let mut bindings = classes;
        for (id, class) in parents::export_bindings(hir, &bindings) {
            bindings.entry(id).or_insert(class);
        }
        Self { bindings, reflect }
    }
}

impl KeyUse {
    pub fn of(hir: &HirModule) -> Self {
        let Self {
            mut reads,
            mut stores,
            mut global_reads,
            mut layouts,
        } = Self::default();
        for body in module_bodies(hir) {
            visit_stmts(body, &mut |_| {}, &mut |e| match e {
                Expr::PropertyGet {
                    object, property, ..
                } => {
                    *reads.entry(property.clone()).or_default() += 1;
                    if matches!(object.as_ref(), Expr::GlobalGet(_)) {
                        *global_reads.entry(property.clone()).or_default() += 1;
                    }
                }
                Expr::Call { callee, args, .. }
                    if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. }
                        if name == "js_global_get_optional"
                            || name == "js_global_get_or_throw_unresolved") =>
                {
                    if let [Expr::String(key)] = args.as_slice() {
                        *reads.entry(key.clone()).or_default() += 1;
                        *global_reads.entry(key.clone()).or_default() += 1;
                    }
                }
                Expr::ExternFuncRef { name, .. }
                    if perry_abi::realm_data_global(name).is_some() =>
                {
                    *reads.entry(name.clone()).or_default() += 1;
                    *global_reads.entry(name.clone()).or_default() += 1;
                }
                Expr::PropertySet { property, .. } | Expr::PropertyUpdate { property, .. } => {
                    stores.insert(property.clone());
                }
                Expr::PutValueSet { key, .. } => {
                    if let Expr::String(k) = key.as_ref() {
                        stores.insert(k.clone());
                    }
                }
                Expr::Object(props) => {
                    let mut keys: Vec<String> = Vec::new();
                    for (k, _) in props {
                        if !keys.contains(k) {
                            keys.push(k.clone());
                        }
                    }
                    layouts.push(keys);
                }
                Expr::Closure { body, .. } => {
                    let keys = this_store_keys(body);
                    if !keys.is_empty() {
                        layouts.push(keys);
                    }
                }
                // A sync generator's resume body returns raw step values; its
                // protocol results are born by the runtime on the
                // ITERATOR_RESULT layout `{value, done}`, a layout of this
                // program like any literal's.
                Expr::LinkGeneratorPrototype {
                    fixed_state: true, ..
                } => {
                    layouts.push(vec!["value".to_string(), "done".to_string()]);
                }
                _ => {}
            });
        }
        for f in &hir.functions {
            let keys = this_store_keys(&f.body);
            if !keys.is_empty() {
                layouts.push(keys);
            }
        }
        Self {
            reads,
            stores,
            global_reads,
            layouts,
        }
    }

    /// Add what another module's sites name.
    pub(super) fn add(&mut self, module: &Self) {
        fn count<N: Copy + std::ops::AddAssign + Default>(
            to: &mut HashMap<String, N>,
            from: &HashMap<String, N>,
        ) {
            for (key, n) in from {
                match to.get_mut(key) {
                    Some(sum) => *sum += *n,
                    None => {
                        to.insert(key.clone(), *n);
                    }
                }
            }
        }
        count(&mut self.reads, &module.reads);
        count(&mut self.global_reads, &module.global_reads);
        for key in &module.stores {
            if !self.stores.contains(key) {
                self.stores.insert(key.clone());
            }
        }
        self.layouts.extend_from_slice(&module.layouts);
    }
}

impl ReflectUse {
    fn of(hir: &HirModule, bindings: &HashMap<u32, String>) -> Self {
        let Self {
            mut named,
            mut values,
            mut unbounded,
        } = Self::default();
        let functions = function_bindings(hir);
        let class_of = |e: &Expr| match e {
            Expr::ClassRef(n) => Some(n.clone()),
            Expr::LocalGet(id) => bindings.get(id).cloned(),
            _ => None,
        };
        for body in module_bodies(hir) {
            visit_stmts(body, &mut |_| {}, &mut |e| match e {
                Expr::ClassRef(n) => {
                    values.insert(n.clone());
                }
                Expr::ReflectConstruct {
                    target, new_target, ..
                } => {
                    if matches!(
                        **new_target,
                        Expr::Undefined | Expr::Closure { .. } | Expr::FuncRef(_)
                    ) || matches!(**new_target, Expr::LocalGet(id) if functions.contains(&id))
                    {
                        return;
                    }
                    let t = class_of(target);
                    let nt = class_of(new_target);
                    if t.is_some() && t == nt {
                        return;
                    }
                    named.extend(t);
                    match nt {
                        Some(n) => {
                            named.insert(n);
                        }
                        None => unbounded = true,
                    }
                }
                _ => {}
            });
        }
        Self {
            named,
            values,
            unbounded,
        }
    }
}
