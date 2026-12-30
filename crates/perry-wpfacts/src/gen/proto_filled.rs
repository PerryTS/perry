//! Rule R-PROTO-FILLED: the keys a constructor function's prototype object
//! has before any code can read through it.
//!
//! `function F(){}` followed by `F.prototype.k = V` fills an ordinary object
//! step by step (ECMA-262 10.2.5 MakeConstructor makes it with `constructor`
//! alone). A read through it finds `k` only after the store has run. This scan
//! finds the statements during which nothing but the function's own statement
//! list can reach F, its prototype object p or an instance: the *private
//! window*. Any other code may run in it; it holds no name for them.
//!
//! A *body* is a module's top level or the statement list of a plain function.
//! *Carriers* are the names through which F can be reached: F, a variable
//! initialized with a value that names a carrier, a declared function whose
//! code names one. The window stays open over a statement that names no
//! carrier, and over these forms:
//! 1. a declaration `var x = V`, V quiet (x becomes a carrier);
//! 2. `F.prototype.k = V`, `x.k = V` with `x = F.prototype`, `F.k = V`, and
//!    chains of them, V quiet or naming no carrier;
//! 3. `Object.defineProperty(p | F, k, d)`, `Object.defineProperties(p, m)`
//!    with d and m written in place or naming no carrier;
//! 4. a block, or an `if` whose test names no carrier, of such statements;
//! 5. `F.prototype = {..}`, a literal of quiet values, as a direct statement
//!    before anything takes p: p is dead then, no object is ever born with it.
//!
//! *Quiet*: evaluating V runs no code and hands a carrier to nothing but the
//! value it makes. The first other statement closes the window for good.
//!
//! So every direct store of form 2 has run before a read through p can: each
//! run of the body makes its own F and p, no instance, subclass or other name
//! for p exists before the store, and a throw that leaves the body leaves them
//! unreachable. What needs the solved program (no setter or read-only property
//! above p takes the store, `Object` is the realm's) is checked after the
//! solve, step by step in window order (`derive::proto_filled`): the scan
//! gives the solve nothing.

mod names;

use std::cell::OnceCell;

use names::{Name, own_names, text};
use perry_hir::tdz_check::{for_each_class_expr, for_each_function_expr, for_each_stmts_expr};
use perry_hir::tdz_check::{for_each_expr_in, for_each_module_expr, for_each_stmt_deep};
use perry_hir::{Class, Expr, Function, Module, Param, Stmt};

use crate::pts::{FxHashMap, FxHashSet};

/// What a private window does to F and p, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A [[Set]] of `key` on p (on F if `on_fn`); `own`: it runs whenever the
    /// body gets this far, so p has the key from here on.
    Store { key: String, on_fn: bool, own: bool },
    /// `Object.<member>(..)` with F or p as its target.
    Define { member: &'static str },
    /// The define before it gave p this half of an accessor.
    Accessor { key: String, setter: bool },
    /// An object literal took p's place before anything held p.
    Replaced,
}

/// The private window of function `func` (HIR id) of module `module`.
#[derive(Clone, Debug)]
pub struct ProtoWindow {
    pub module: u32,
    pub func: u32,
    pub steps: Vec<Step>,
}

/// The negative controls: `PERRY_FACTS_SABOTAGE=protofill-<x>` (a comma list).
pub(crate) fn sabotage(x: &str) -> bool {
    crate::provenance::env("PERRY_FACTS_SABOTAGE").is_some_and(|s| {
        s.split(',')
            .any(|c| c.strip_prefix("protofill-") == Some(x))
    })
}

/// The bodies whose windows a module has: `on_cycle` is whether an importer
/// may run before the module's own top level (its exported bindings are then
/// names the scan does not see).
pub(crate) fn proto_windows(mi: u32, module: &Module, on_cycle: bool) -> Vec<ProtoWindow> {
    let mut bodies: Vec<Body> = Vec::new();
    let top_level = !module.has_top_level_await
        && module.async_init_function.is_none()
        // A classic script's top-level names are properties of the global object.
        && module.script_global_functions.is_empty()
        && module.annexb_global_undefined_names.is_empty()
        && module.native_script_completion_local.is_none()
        && (!on_cycle || sabotage("cycle"));
    if top_level {
        bodies.extend(Body::new(&module.init, &[], true));
    }
    for f in &module.functions {
        if !f.is_async && !f.is_generator {
            bodies.extend(Body::new(&f.body, &f.params, false));
        }
    }
    for_each_module_expr(module, &mut |e| {
        if let Expr::Closure {
            body,
            params,
            is_async: false,
            is_generator: false,
            ..
        } = e
        {
            bodies.extend(Body::new(body, params, false));
        }
    });
    if bodies.is_empty() {
        return Vec::new();
    }
    let Some(scope) = Scope::new(module) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for b in &bodies {
        for &f in &b.stored {
            let steps = scope.constructor(b, f).map(|c| c.window());
            if let Some((func, steps)) = steps
                && !steps.is_empty()
            {
                out.push(ProtoWindow {
                    module: mi,
                    func,
                    steps,
                });
            }
        }
    }
    out
}

/// A statement list that stores to the prototype of the names `stored`.
struct Body<'a> {
    stmts: &'a [Stmt],
    params: &'a [Param],
    init: bool,
    stored: Vec<Name>,
    index: OnceCell<FxHashMap<Name, Vec<usize>>>,
}

impl<'a> Body<'a> {
    /// None: no direct statement makes an alias of a prototype, replaces one,
    /// stores to one or defines on one.
    fn new(stmts: &'a [Stmt], params: &'a [Param], init: bool) -> Option<Self> {
        let mut stored = Vec::new();
        for s in stmts {
            let e = match s {
                Stmt::Let { init: Some(e), .. } => Some(e),
                Stmt::Expr(e) => assign_target(e),
                _ => None,
            };
            let replaced = match s {
                Stmt::Expr(Expr::SetFunctionPrototype { func, .. }) => binding(func),
                _ => None,
            };
            if let Some(f) = replaced.or_else(|| e.and_then(prototype_of))
                && !stored.contains(&f)
            {
                stored.push(f);
            }
        }
        (!stored.is_empty()).then(|| Body {
            stmts,
            params,
            init,
            stored,
            index: OnceCell::new(),
        })
    }

    /// The direct statements that name each binding, in order.
    fn naming(&self, n: Name) -> &[usize] {
        let index = self.index.get_or_init(|| {
            let mut index: FxHashMap<Name, Vec<usize>> = FxHashMap::default();
            for (i, s) in self.stmts.iter().enumerate() {
                let mut add = |n: Name| {
                    let at = index.entry(n).or_default();
                    if at.last() != Some(&i) {
                        at.push(i);
                    }
                };
                let s = std::slice::from_ref(s);
                for_each_stmts_expr(s, &mut |e| own_names(e, &mut add));
                for_each_stmt_deep(s, &mut |s| {
                    if let Stmt::Let { id, .. } = s {
                        add(Name::Local(*id));
                    }
                });
            }
            index
        });
        index.get(&n).map_or(&[], |v| v.as_slice())
    }
}

/// The object an assignment or a define statement changes.
fn assign_target(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::PutValueSet { target, .. } => Some(target),
        Expr::PropertySet { object, .. } => Some(object),
        Expr::ObjectDefineProperty(o, ..) | Expr::ObjectDefineProperties(o, _) => Some(o),
        _ => None,
    }
}

/// The define of the pair `NamespacePatched(Object) ? Object.defineProperty(..)
/// : <define>` (`perry_hir::namespace_pairs`): one call, which is the define as
/// long as the member is the realm's (`derive::proto_filled::realm_define`).
fn intrinsic_define(e: &Expr) -> &Expr {
    match e {
        Expr::Conditional {
            condition,
            else_expr,
            ..
        } if matches!(&**condition, Expr::NamespacePatched(ns) if ns == "Object")
            && matches!(
                **else_expr,
                Expr::ObjectDefineProperty(..) | Expr::ObjectDefineProperties(..)
            ) =>
        {
            else_expr
        }
        e => e,
    }
}

/// `F` of `F.prototype`.
fn prototype_of(e: &Expr) -> Option<Name> {
    match e {
        Expr::PropertyGet {
            object, property, ..
        } if property == "prototype" => binding(object),
        _ => None,
    }
}

fn binding(e: &Expr) -> Option<Name> {
    match e {
        Expr::LocalGet(id) => Some(Name::Local(*id)),
        Expr::FuncRef(id) => Some(Name::Func(*id)),
        _ => None,
    }
}

/// `c` is an object literal's layout (`Class::is_literal_shape`), one whose
/// objects are allocated wider for the keys they gain later included.
fn literal_class(c: &Class) -> bool {
    c.is_literal_shape()
        || c.alloc_width_hint != 0 && {
            let mut c = c.clone();
            c.alloc_width_hint = 0;
            c.is_literal_shape()
        }
}

/// A declaration of the module whose code runs when something names it.
#[derive(Clone, Copy)]
enum Decl {
    Func(u32),
    /// The statement of the module's top level that evaluates the class.
    Class(Option<u32>),
}

/// What the module says about its names.
struct Scope<'a> {
    module: &'a Module,
    /// The object literals' layout classes.
    literals: FxHashMap<&'a str, &'a Class>,
    /// How many closures of the module carry a function id.
    closures: FxHashMap<u32, u32>,
    /// How many `var` / `let` / `const` give a local a value; its name.
    values: FxHashMap<u32, u32>,
    local_name: FxHashMap<u32, &'a str>,
    /// Locals an assignment writes.
    written: FxHashSet<u32>,
    /// The declared functions and classes whose code holds a name.
    named_by: FxHashMap<Name, Vec<Decl>>,
}

impl<'a> Scope<'a> {
    /// None: a `with` statement, whose object may answer any name.
    fn new(module: &'a Module) -> Option<Self> {
        let mut s = Scope {
            module,
            literals: FxHashMap::default(),
            closures: FxHashMap::default(),
            values: FxHashMap::default(),
            local_name: FxHashMap::default(),
            written: FxHashSet::default(),
            named_by: FxHashMap::default(),
        };
        let mut with = false;
        for_each_module_expr(module, &mut |e| match e {
            Expr::Closure { func_id, body, .. } => {
                *s.closures.entry(*func_id).or_default() += 1;
                s.locals(body);
            }
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
                s.written.insert(*id);
            }
            Expr::WithGet { .. } | Expr::WithSet { .. } => with = true,
            _ => {}
        });
        if with {
            return None;
        }
        s.locals(&module.init);
        for f in &module.functions {
            s.locals(&f.body);
            s.note(Decl::Func(f.id), |add| {
                for_each_function_expr(f, &mut |e| own_names(e, add))
            });
        }
        for c in &module.classes {
            if literal_class(c) {
                s.literals.insert(&c.name, c);
                continue;
            }
            let at = c.decl_stmt.filter(|_| !c.is_nested);
            s.note(Decl::Class(at), |add| {
                for_each_class_expr(c, &mut |e| own_names(e, add));
                c.extends_name.iter().for_each(|n| add(text(n)));
            });
        }
        Some(s)
    }

    fn locals(&mut self, body: &'a [Stmt]) {
        // Closure bodies come with their closures (`Scope::new`).
        fn each<'a>(s: &'a Stmt, f: &mut dyn FnMut(&'a Stmt)) {
            f(s);
            crate::r#gen::webs::for_child_stmts(s, &mut |c| each(c, f));
        }
        for s in body {
            each(s, &mut |s| {
                if let Stmt::Let { id, name, init, .. } = s {
                    self.local_name.insert(*id, name);
                    if init.as_ref().is_some_and(|e| !matches!(e, Expr::Undefined)) {
                        *self.values.entry(*id).or_default() += 1;
                    }
                }
            });
        }
    }

    fn note(&mut self, d: Decl, names: impl FnOnce(&mut dyn FnMut(Name))) {
        let mut seen = FxHashSet::default();
        names(&mut |n| {
            if seen.insert(n) {
                self.named_by.entry(n).or_default().push(d);
            }
        });
    }

    /// The constructor function `f` names, declared once at the top of `b`.
    fn constructor<'b>(&'b self, b: &'b Body<'a>, f: Name) -> Option<Constructor<'b, 'a>> {
        let (func, opens) = match f {
            Name::Func(id) => {
                let mut same = self.module.functions.iter().filter(|x| x.id == id);
                let d: &Function = same.next()?;
                // Declared twice: one binding, the last function.
                let twice = self.module.functions.iter().filter(|x| x.name == d.name);
                if !b.init || d.is_async || d.is_generator || twice.count() != 1 {
                    return None;
                }
                ((!self.closures.contains_key(&id)).then_some(id)?, None)
            }
            Name::Local(id) => {
                let at = b.stmts.iter().position(|s| {
                    matches!(s, Stmt::Let { id: x, init: Some(e), .. }
                        if *x == id && !matches!(e, Expr::Undefined))
                })?;
                let Stmt::Let {
                    init:
                        Some(Expr::Closure {
                            func_id,
                            is_arrow: false,
                            is_async: false,
                            is_generator: false,
                            ..
                        }),
                    ..
                } = &b.stmts[at]
                else {
                    return None;
                };
                // Its name is no parameter: `arguments` would hold it too.
                let param = |n: &&str| b.params.iter().any(|p| p.name == **n);
                let once = self.values.get(&id) == Some(&1)
                    && !self.local_name.get(&id).is_some_and(param)
                    && !self.written.contains(&id)
                    && self.closures.get(func_id) == Some(&1);
                (once.then_some(*func_id)?, Some(at))
            }
            Name::Text(_) => return None,
        };
        Some(Constructor {
            scope: self,
            body: b,
            f,
            func,
            opens,
        })
    }

    fn name_of(&self, n: Name) -> Option<&str> {
        match n {
            Name::Local(id) => self.local_name.get(&id).copied(),
            Name::Func(id) => (self.module.functions.iter())
                .find(|f| f.id == id)
                .map(|f| f.name.as_str()),
            Name::Text(_) => None,
        }
    }

    /// The fields of an object literal and their values.
    fn literal<'e>(&self, e: &'e Expr) -> Option<Vec<(&str, &'e Expr)>> {
        let Expr::New {
            class_name, args, ..
        } = e
        else {
            return None;
        };
        let c = self.literals.get(class_name.as_str())?;
        // `__proto__: V` in a literal sets its prototype (B.3.1).
        if c.fields.len() != args.len() || c.fields.iter().any(|f| f.name == "__proto__") {
            return None;
        }
        Some(
            (c.fields.iter().map(|f| f.name.as_str()))
                .zip(args)
                .collect(),
        )
    }
}

struct Constructor<'b, 'a> {
    scope: &'b Scope<'a>,
    body: &'b Body<'a>,
    f: Name,
    func: u32,
    /// The statement that makes F; None: it is there from the start.
    opens: Option<usize>,
}

/// The names that reach F, and the first statement at which a class that
/// holds one of them is evaluated.
#[derive(Clone, Default)]
struct Carriers {
    names: FxHashSet<Name>,
    until: usize,
}

enum Stop {
    Close,
    /// This local became a carrier here.
    Carrier(u32),
}

impl Constructor<'_, '_> {
    /// `n` reaches F: so does every declared function whose code holds it.
    /// False: a class whose place is not known, or not after `at`, does.
    fn carry(&self, c: &mut Carriers, n: Name, at: usize) -> bool {
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            if !c.names.insert(n) {
                continue;
            }
            // Class kinds of `Expr` name their class by its text.
            todo.extend(self.scope.name_of(n).map(text));
            if sabotage("carriers") {
                continue;
            }
            for d in self.scope.named_by.get(&n).into_iter().flatten() {
                match *d {
                    Decl::Func(g) => todo.push(Name::Func(g)),
                    Decl::Class(Some(d)) if self.body.init && d as usize > at => {
                        c.until = c.until.min(d as usize)
                    }
                    Decl::Class(_) => return false,
                }
            }
        }
        true
    }

    /// Runs the statements that name a carrier in order. A new carrier counts
    /// from the start of the body (a closure made earlier may hold it): when
    /// anything before names it, the run starts over with it, and a statement
    /// that closes the window earlier now ends the window where the carrier
    /// got its value.
    fn window(&self) -> (u32, Vec<Step>) {
        let mut carriers = Carriers {
            until: self.body.stmts.len(),
            ..Default::default()
        };
        // The window up to the last statement that forced a new start.
        let (mut held, mut steps) = (0, Vec::new());
        if !self.carry(&mut carriers, self.f, 0) {
            return (self.func, steps);
        }
        for _ in 0..512 {
            let mut run = Run::new(self, carriers);
            let (at, stop) = run.all();
            if at < held {
                return (self.func, steps);
            }
            steps = run.steps;
            carriers = run.carriers;
            let Stop::Carrier(x) = stop else {
                return (self.func, steps);
            };
            held = at;
            if !self.carry(&mut carriers, Name::Local(x), at) {
                return (self.func, steps);
            }
        }
        (self.func, steps)
    }

    /// `m` in `Object.defineProperties(p, m)`: a variable that holds an object
    /// literal of descriptor literals and that the statements before
    /// `at` name only to put functions under a descriptor's `get` / `set`:
    /// `m.k.get = function ..`. The keys, with the halves they get.
    fn map_in_var(&self, m: u32, at: usize) -> Option<Map> {
        let (scope, b) = (self.scope, self.body);
        if scope.written.contains(&m)
            || scope.values.get(&m) != Some(&1)
            || scope.named_by.contains_key(&Name::Local(m))
        {
            return None;
        }
        let name = scope.local_name.get(&m)?;
        if b.params.iter().any(|p| p.name == **name) {
            return None;
        }
        let mut map: Option<Map> = None;
        for &i in b.naming(Name::Local(m)).iter().take_while(|&&i| i < at) {
            match &b.stmts[i] {
                Stmt::Let {
                    id,
                    init: None | Some(Expr::Undefined),
                    ..
                } if *id == m && map.is_none() => {}
                Stmt::Let {
                    id, init: Some(e), ..
                } if *id == m => map = Some(self.map_in_place(e)?),
                Stmt::Expr(Expr::PutValueSet {
                    target,
                    key,
                    value,
                    receiver,
                    ..
                }) if same(target, receiver) => {
                    let (
                        Expr::PropertyGet {
                            object, property, ..
                        },
                        Expr::String(half),
                    ) = (&**target, &**key)
                    else {
                        return None;
                    };
                    if !matches!(**object, Expr::LocalGet(x) if x == m)
                        || !matches!(half.as_str(), "get" | "set")
                        || !is_function(value)
                        || holds(value, &|n| n == Name::Local(m))
                    {
                        return None;
                    }
                    let (_, halves) = map.as_mut()?.iter_mut().find(|(k, _)| k == property)?;
                    halves[usize::from(half == "set")] = true;
                }
                _ => return None,
            }
        }
        map
    }

    /// The keys of a map of descriptor literals written in place.
    fn map_in_place(&self, m: &Expr) -> Option<Map> {
        (self.scope.literal(m)?.into_iter())
            .map(|(k, d)| Some((k.to_string(), self.halves(d)?)))
            .collect()
    }

    /// The accessor functions of a descriptor literal: `[get, set]`.
    fn halves(&self, d: &Expr) -> Option<[bool; 2]> {
        let fields = self.scope.literal(d)?;
        let has = |k: &str| fields.iter().any(|(f, v)| *f == k && is_function(v));
        Some([has("get"), has("set")])
    }
}

type Map = Vec<(String, [bool; 2])>;

fn is_function(e: &Expr) -> bool {
    matches!(e, Expr::Closure { .. } | Expr::FuncRef(_))
}

fn holds(e: &Expr, wanted: &dyn Fn(Name) -> bool) -> bool {
    let mut found = false;
    for_each_expr_in(e, &mut |e| own_names(e, &mut |n| found |= wanted(n)));
    found
}

/// Two copies of one reference: `x`, `F.prototype`, `m.k`.
fn same(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (
            Expr::PropertyGet {
                object: a,
                property: p,
                ..
            },
            Expr::PropertyGet {
                object: b,
                property: q,
                ..
            },
        ) => p == q && same(a, b),
        _ => binding(a).is_some() && binding(a) == binding(b),
    }
}

/// One pass over the body with a set of carriers.
struct Run<'c, 'b, 'a> {
    c: &'c Constructor<'b, 'a>,
    carriers: Carriers,
    /// The statement being run, and whether F exists.
    at: usize,
    open: bool,
    /// Variables that hold p.
    aliases: FxHashSet<u32>,
    /// Keys stored on p; keys defined on p, or on F (true).
    stored: FxHashSet<String>,
    defined: FxHashSet<(bool, String)>,
    /// A define under keys the scan does not know.
    defined_any: bool,
    /// p was changed or given to a value; a literal took its place.
    taken: std::cell::Cell<bool>,
    replaced: bool,
    steps: Vec<Step>,
}

impl<'c, 'b, 'a> Run<'c, 'b, 'a> {
    fn new(c: &'c Constructor<'b, 'a>, carriers: Carriers) -> Self {
        Run {
            c,
            carriers,
            at: 0,
            open: c.opens.is_none(),
            aliases: FxHashSet::default(),
            stored: FxHashSet::default(),
            defined: FxHashSet::default(),
            defined_any: false,
            taken: Default::default(),
            replaced: false,
            steps: Vec::new(),
        }
    }

    /// Where the window ends, and why.
    fn all(&mut self) -> (usize, Stop) {
        let body = self.c.body;
        let mut todo: std::collections::BTreeSet<usize> = (self.carriers.names.iter())
            .flat_map(|&n| body.naming(n).iter().copied())
            .collect();
        while let Some(i) = todo.pop_first() {
            if i >= self.carriers.until {
                break;
            }
            self.at = i;
            match self.stmt(&body.stmts[i], true) {
                Ok(()) => {}
                Err(Stop::Close) if sabotage("close") || sabotage("dead") => {}
                Err(Stop::Carrier(x)) if self.first_named_here(x) => {
                    // Nothing before this statement names it: go on.
                    self.carriers.names.insert(Name::Local(x));
                    let text = self.c.scope.name_of(Name::Local(x)).map(text);
                    self.carriers.names.extend(text);
                    todo.extend(body.naming(Name::Local(x)).iter().filter(|&&j| j >= i));
                    // Again, as the declaration of a carrier.
                    todo.insert(i);
                }
                Err(stop) => return (i, stop),
            }
        }
        (self.carriers.until, Stop::Close)
    }

    /// `x`, declared by the direct statement `at`, is named by no statement
    /// before it, no declared function and no class.
    fn first_named_here(&self, x: u32) -> bool {
        let (c, n) = (self.c, Name::Local(x));
        let by_text = c.scope.name_of(n).map(text);
        let quiet = |n: Name| {
            !c.scope.named_by.contains_key(&n) && c.body.naming(n).iter().all(|&i| i >= self.at)
        };
        matches!(&c.body.stmts[self.at], Stmt::Let { id, .. } if *id == x)
            && quiet(n)
            && by_text.is_none_or(quiet)
    }

    fn names_carrier(&self, e: &Expr) -> bool {
        holds(e, &|n| self.carriers.names.contains(&n))
    }

    fn is_f(&self, e: &Expr) -> bool {
        binding(e) == Some(self.c.f)
    }

    fn is_p(&self, e: &Expr) -> bool {
        match e {
            Expr::LocalGet(id) => self.aliases.contains(id),
            _ => prototype_of(e) == Some(self.c.f),
        }
    }

    /// `e` is p, which is no longer F's alone.
    fn takes_p(&self, e: &Expr) -> bool {
        let p = self.is_p(e);
        self.taken.set(self.taken.get() || p);
        p
    }

    /// `direct`: it runs whenever the body gets to it.
    fn stmt(&mut self, s: &Stmt, direct: bool) -> Result<(), Stop> {
        match s {
            Stmt::Let { id, name, init, .. } => {
                let value = init.as_ref().filter(|e| !matches!(e, Expr::Undefined));
                if Name::Local(*id) == self.c.f {
                    // Its own declaration; a `var` is `undefined` before it.
                    return match value {
                        Some(_) if direct && self.c.opens == Some(self.at) => {
                            self.open = true;
                            Ok(())
                        }
                        None if !self.open => Ok(()),
                        _ => Err(Stop::Close),
                    };
                }
                self.aliases.remove(id);
                let Some(v) = value.filter(|v| self.names_carrier(v)) else {
                    return Ok(());
                };
                let alias = self.open && self.is_p(v);
                // A parameter's name: the `arguments` object may hold it too.
                if !self.quiet(v) || self.c.body.params.iter().any(|p| p.name == *name) {
                    return Err(Stop::Close);
                }
                if !self.carriers.names.contains(&Name::Local(*id))
                    && !(sabotage("carriers") && is_function(v))
                {
                    return Err(Stop::Carrier(*id));
                }
                if alias && direct {
                    self.aliases.insert(*id);
                }
                Ok(())
            }
            Stmt::Expr(e) if self.names_carrier(e) => {
                if !self.open {
                    return Err(Stop::Close);
                }
                self.effect(e, direct)
            }
            Stmt::Expr(_) => Ok(()),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if self.names_carrier(condition) {
                    return Err(Stop::Close);
                }
                // A block is lowered as `if (true)`.
                let direct = direct
                    && (matches!(condition, Expr::Bool(true)) && else_branch.is_none()
                        || sabotage("cond"));
                for s in then_branch.iter().chain(else_branch.iter().flatten()) {
                    self.stmt(s, direct)?;
                }
                Ok(())
            }
            // Cells for the body's captured variables: no code, no value.
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) => Ok(()),
            s => {
                let (mut found, names) = (false, &self.carriers.names);
                let s = std::slice::from_ref(s);
                for_each_stmts_expr(s, &mut |e| {
                    own_names(e, &mut |n| found |= names.contains(&n))
                });
                for_each_stmt_deep(s, &mut |s| {
                    found |= matches!(s, Stmt::Let { id, .. } if names.contains(&Name::Local(*id)))
                });
                match found {
                    true => Err(Stop::Close),
                    false => Ok(()),
                }
            }
        }
    }

    /// An expression statement, or the value of an outer assignment, that
    /// names a carrier: forms 2 and 3.
    fn effect(&mut self, e: &Expr, direct: bool) -> Result<(), Stop> {
        match intrinsic_define(e) {
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } if same(target, receiver) => {
                let symbol = key.known_symbol();
                let key = match &**key {
                    Expr::String(k) => k.as_str(),
                    _ => symbol.as_deref().ok_or(Stop::Close)?,
                };
                self.store(target, key, symbol.is_none(), value, direct)
            }
            Expr::PropertySet {
                object,
                property,
                value,
                ..
            } => self.store(object, property, true, value, direct),
            // F's own writable `prototype` (10.2.5): no code runs.
            Expr::SetFunctionPrototype { func, proto, .. } => {
                let literal = self.c.scope.literal(proto).is_some() && self.quiet(proto);
                let first = !self.taken.get() || sabotage("dead");
                if !self.is_f(func) || !direct || !literal || !first {
                    return Err(Stop::Close);
                }
                (self.replaced, self.taken) = (true, true.into());
                self.steps.push(Step::Replaced);
                Ok(())
            }
            Expr::ObjectDefineProperty(o, k, d) => {
                let on_fn = self.is_f(o);
                if !on_fn && !self.takes_p(o) {
                    return Err(Stop::Close);
                }
                let symbol = k.known_symbol();
                let key = match &**k {
                    Expr::String(k) => Some(k.as_str()),
                    _ => symbol.as_deref(),
                };
                // Under an unknown key, or `prototype`, F may lose p.
                if self.names_carrier(k) || on_fn && key.is_none_or(|k| k == "prototype") {
                    return Err(Stop::Close);
                }
                if !self.descriptor(d) {
                    return Err(Stop::Close);
                }
                self.steps.push(Step::Define {
                    member: "defineProperty",
                });
                let Some(key) = key else {
                    self.defined_any = true;
                    return Ok(());
                };
                self.defined.insert((on_fn, key.to_string()));
                if !on_fn && symbol.is_none() && direct {
                    let halves = self.c.halves(d).unwrap_or_default();
                    self.accessors(key, halves);
                }
                Ok(())
            }
            Expr::ObjectDefineProperties(o, m) => {
                if !self.takes_p(o) {
                    return Err(Stop::Close);
                }
                let map = match &**m {
                    Expr::LocalGet(m) => self.c.map_in_var(*m, self.at),
                    m => self.c.map_in_place(m),
                };
                if map.is_none() && !self.map(m) {
                    return Err(Stop::Close);
                }
                if let Some(entries) = self.c.scope.literal(m)
                    && !entries.iter().all(|(_, d)| self.descriptor(d))
                {
                    return Err(Stop::Close);
                }
                self.steps.push(Step::Define {
                    member: "defineProperties",
                });
                self.defined_any |= map.is_none();
                for (k, halves) in map.into_iter().flatten() {
                    if direct {
                        self.accessors(&k, halves);
                    }
                    self.defined.insert((false, k));
                }
                Ok(())
            }
            _ => Err(Stop::Close),
        }
    }

    fn accessors(&mut self, key: &str, halves: [bool; 2]) {
        for (setter, has) in [false, true].into_iter().zip(halves) {
            if has && !self.replaced {
                self.steps.push(Step::Accessor {
                    key: key.to_string(),
                    setter,
                });
            }
        }
    }

    /// `target.key = value`: 13.15.2 evaluates the value, then PutValue.
    fn store(
        &mut self,
        target: &Expr,
        key: &str,
        named: bool,
        value: &Expr,
        direct: bool,
    ) -> Result<(), Stop> {
        let on_fn = self.is_f(target);
        if !on_fn && !self.takes_p(target) {
            return Err(Stop::Close);
        }
        // Accessors of the realm, and own properties a function is made with.
        let special = matches!(key, "__proto__" | "caller" | "arguments")
            || on_fn && matches!(key, "prototype" | "name" | "length");
        if named && special {
            return Err(Stop::Close);
        }
        if self.names_carrier(value) && !self.quiet(value) {
            // A chain `a.k = b.j = V`.
            self.effect(value, direct)?;
        }
        // A setter defined in the window gets F or p as `this`, and a
        // read-only property refuses the store.
        if self.defined_any || self.defined.contains(&(on_fn, key.to_string())) {
            return Err(Stop::Close);
        }
        // A store on the literal: nothing is said about its key.
        let own = named && direct && !self.replaced;
        if !on_fn && own {
            self.stored.insert(key.to_string());
        }
        self.steps.push(Step::Store {
            key: key.to_string(),
            on_fn,
            own,
        });
        Ok(())
    }

    /// Evaluating `e` runs no code that a carrier reaches, and gives the
    /// carriers it names to no one but the value it makes.
    fn quiet(&self, e: &Expr) -> bool {
        if !self.names_carrier(e) || self.open && self.takes_p(e) {
            return true;
        }
        match e {
            Expr::LocalGet(_) | Expr::FuncRef(_) | Expr::Closure { .. } => true,
            // A key the window stored on p: own data (10.1.8.1).
            Expr::PropertyGet {
                object, property, ..
            } => {
                self.open
                    && self.is_p(object)
                    && self.stored.contains(property)
                    && !self.defined_any
                    && !self.defined.contains(&(false, property.clone()))
            }
            Expr::Array(elems, _) => elems.iter().all(|e| self.quiet(e)),
            e => (self.c.scope.literal(e))
                .is_some_and(|fields| fields.iter().all(|(_, v)| self.quiet(v))),
        }
    }

    /// ToPropertyDescriptor (6.2.6.5) reads the fields of `d`: a getter there
    /// that names a carrier would run, so `d` names none or is a literal.
    fn descriptor(&self, d: &Expr) -> bool {
        !self.names_carrier(d)
            || (self.c.scope.literal(d))
                .is_some_and(|fields| fields.iter().all(|(_, v)| self.quiet(v)))
    }

    /// As `descriptor`, for the map of `Object.defineProperties`.
    fn map(&self, m: &Expr) -> bool {
        !self.names_carrier(m)
            || (self.c.scope.literal(m))
                .is_some_and(|fields| fields.iter().all(|(_, d)| self.descriptor(d)))
    }
}
