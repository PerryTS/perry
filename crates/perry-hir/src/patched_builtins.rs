//! #10848: program-wide record of built-in members the program REPLACES.
//!
//! Direct member calls on the built-in namespaces (`console.log(…)`,
//! `Math.max(…)`, `JSON.stringify(…)`) are devirtualized at lowering: the call
//! binds straight to the intrinsic implementation and never re-reads the
//! property. That is only sound while the property still holds the built-in.
//! Replacing it is ordinary JS — spies, polyfills, loggers, OpenTUI's console
//! capture — and the write itself lands (every *read* path already sees the
//! replacement), so the devirtualized call site was the one place that
//! silently kept running the original.
//!
//! The fix is a whole-program pre-scan: every module's AST is searched for
//! writes to a built-in member (`console.log = f`, `Math["max"] = f`,
//! `console[m] = f`, `Object.defineProperty(Math, "max", …)`,
//! `globalThis.console = {…}`, …). The union over the program is installed per
//! lowering thread (the driver re-lowers when a later module adds a patch that
//! an earlier-lowered module missed), and a direct call whose member is in the
//! set lowers as an ordinary dynamic property-get-then-call instead of the
//! intrinsic. Programs that never patch a built-in are unaffected: the set is
//! empty and every fast path stays.
//!
//! Keys are `(namespace, member)`: `member` is the property name, or
//! [`ANY_MEMBER`] when the write's key is not static (`console[m] = f`) or the
//! whole namespace object was replaced (`globalThis.console = {…}`).
//!
//! #11394: the same pre-scan records writes onto the PROTOTYPE of the builtins
//! whose instance methods are dispatched by name (`Array.prototype.push = f`,
//! `Map.prototype.get = f`, `Function.prototype.bind = f`), keyed
//! `("Array.prototype", "push")`. A proven receiver folds such a call to an
//! intrinsic (`ArrayPush`, `MapGet`) and a dynamic one matches the name in the
//! runtime's native dispatcher; neither reads the prototype slot. A call whose
//! method name is patched on any of these prototypes lowers instead to the
//! runtime entry that performs the property lookup first
//! (`js_native_call_method_patched_proto`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

#[path = "proto_census.rs"]
pub mod proto_census;

#[path = "patched_builtins_node.rs"]
mod node_ns;

#[path = "patched_builtins_helpers.rs"]
mod helpers;

#[path = "patched_builtins_symkey.rs"]
mod symkey;

#[path = "patched_builtins_reach.rs"]
mod reach;
pub use reach::member_of;

#[path = "patched_builtins_call_form.rs"]
mod call_form;
#[path = "patched_builtins_stores.rs"]
mod stores;
pub(crate) use call_form::lowered_namespace_call_form;
pub use call_form::{namespace_call_form, NamespaceCallForm};
pub(crate) use reach::{
    array_prototype_function_fixed, global_function_fixed, namespace_function_fixed,
};

/// Member wildcard: a dynamic-key write, or the whole namespace replaced.
pub const ANY_MEMBER: &str = "*";

/// The set of patched `(namespace, member)` pairs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchedBuiltins {
    entries: BTreeSet<(String, String)>,
    pub dynamic_code_reach: crate::dynamic_code::DynamicCodeReach,
    /// MATHB1: lower every direct namespace call as the pair
    /// `NamespacePatched(ns) ? <generic> : <intrinsic>`, so the whole-program
    /// facts see its member read (wpfacts `IntrinsicCallee`). Off in the
    /// compiler (`PERRY_NS_PAIRS=1` turns it on for a facts run); the
    /// facts-on lowering of phase B2 picks one arm from the verdict.
    pub namespace_pairs: bool,
    /// STATICWRITE1: the property names the program stores onto receivers the
    /// scan cannot resolve (`o.m = v`, `o["m"] = v`). A key the scan cannot
    /// read names nothing: the runtime refuses such a store onto a built-in
    /// member (`perry-runtime` `builtin_write_guard`); it is `*` when the
    /// program turned that guard off ([`crate::builtin_write_flag`]).
    /// Kept apart from the entries, which per-call queries iterate; read
    /// only for a holder handed on as a value ([`STATIC_ESCAPED`]).
    pub static_unresolved: BTreeSet<String>,
    /// STATICWRITE1: the member names of the `$static:` entries. The compiler
    /// reads such a name at some store, so that store meets no run-time check,
    /// whichever holder an inlined copy of it writes.
    pub static_named: BTreeSet<String>,
    /// The functions that store into a module handed to them. Shared: every
    /// lowered module gets a clone of the set.
    helpers: Arc<helpers::Helpers>,
}
impl PatchedBuiltins {
    /// The entry count the driver's re-lower test compares, without the
    /// STATICWRITE1 entries: those re-lower only when they flip a call a
    /// lowered module already bound ([`static_queries_flip`]).
    pub fn len_without_statics(&self) -> usize {
        self.entries
            .iter()
            .filter(|(k, _)| !k.starts_with(STATIC_HOLDER) && k != STATIC_ESCAPED)
            .count()
    }
    pub fn new() -> Self {
        Self::default()
    }
    /// MATHC1: the namespace pairs are the facts lowering's: codegen lowers
    /// each pair as ONE arm, the one its call site's `IntrinsicCallee`
    /// verdict picks, with no shadow-bit test. Dynamic code writes no
    /// namespace member (owner rule 2026-11-29), so it changes nothing here.
    pub fn namespace_pairs_by_verdict(&self) -> bool {
        self.namespace_pairs
    }
    /// Is anything recorded: a program write, dynamic code that may rebind a
    /// global function ([`global_function_patched`]), or the facts pairs?
    pub fn is_inert(&self) -> bool {
        self.entries.is_empty()
            && self.static_unresolved.is_empty()
            && self.static_named.is_empty()
            && !self.dynamic_code_reach.rebinds_global_functions()
            && !self.namespace_pairs
    }
}
impl std::ops::Deref for PatchedBuiltins {
    type Target = BTreeSet<(String, String)>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}
impl std::ops::DerefMut for PatchedBuiltins {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

/// Global namespace objects whose direct member calls lowering devirtualizes.
/// A patch to any other global object's member is already honored, because
/// its calls go through ordinary property dispatch.
const BUILTIN_NAMESPACES: &[&str] = &[
    "console", "Math", "JSON", "Reflect", "Object", "Number", "String", "Array", "Promise", "Date",
    "Symbol", "BigInt", "Atomics", "Intl", "Boolean",
];

/// Pseudo-namespace of a store into the global object under a key that is not
/// static (`globalThis[k] = v`, `Object.assign(globalThis, shims)`): it may
/// rebind any namespace, so [`namespace_call_guarded_by_scan`] holds (DEC 255).
pub const GLOBAL_ANY_KEY: &str = "$global";

/// Pseudo-namespace of a store into the global object whose key is a `const`
/// initialized by `Symbol.for(..)` (`const k = Symbol.for("x");
/// globalThis[k] = v`, undici's `globalDispatcher`). The key is the registry
/// symbol while `Symbol.for` is the builtin, and a symbol-keyed store
/// creates or updates only that symbol-keyed property: it names no
/// namespace or global function. It counts as [`GLOBAL_ANY_KEY`] only when
/// some OTHER site may replace `Symbol` or `Symbol.for`
/// ([`global_any_key_store`]).
pub const GLOBAL_SYMBOL_FOR_KEY: &str = "$globalSymbolFor";

/// Does the program store into the global object under a key that may be any
/// String: a [`GLOBAL_ANY_KEY`] store, or a [`GLOBAL_SYMBOL_FOR_KEY`] store
/// while another site may replace `Symbol` or `Symbol.for`?
///
/// The least fixpoint over the program's patch sites: start with no
/// `Symbol.for`-keyed store counting. `Symbol` / `Symbol.for` are then
/// replaceable only through a remaining site: a write to `Symbol.for` or any
/// member of `Symbol` (`Symbol.for = f`, `Symbol[k] = f`), the global binding
/// replaced (`globalThis.Symbol = x`, `Symbol = x`), `Symbol` handed on as a
/// value, or an any-key global store. If none exists, on every run the
/// first `Symbol.for`-keyed store, and the `Symbol.for(..)` call that
/// initialized its `const` before it, see the builtin, so its key is a
/// registry symbol and it replaces nothing a String names; by induction no
/// later one does either. If one exists, every such store counts as an
/// any-key store, as before. Monotone in the entry set, so the driver's
/// growing union stays sound.
fn global_any_key_store(s: &PatchedBuiltins) -> bool {
    let has = |ns: &str, m: &str| s.contains(&(ns.to_string(), m.to_string()));
    has(GLOBAL_ANY_KEY, ANY_MEMBER)
        || has(GLOBAL_SYMBOL_FOR_KEY, ANY_MEMBER)
            && (has("Symbol", "for") || has("Symbol", ANY_MEMBER) || namespace_escaped(s, "Symbol"))
}

/// Pseudo-namespace of a namespace object the program hands on as a value
/// (`f(Math)`, `const M = Math`, `{ Math }`), keyed `(NS_ESCAPED, ns)`: code
/// the scan cannot follow may store into any of its members. `(NS_ESCAPED,
/// *)`: a member of the global object under a key only known at run time is
/// handed on (`const o = globalThis[k]`), and any namespace may be that one.
/// Read when no facts decide ([`namespace_call_form`]): with the pass off, and
/// after a solve that stopped at its limit; else the call site's verdict
/// decides (MATHC1).
pub const NS_ESCAPED: &str = "$escaped";

/// Is the namespace `ns` handed on as a value ([`NS_ESCAPED`])?
fn namespace_escaped(s: &PatchedBuiltins, ns: &str) -> bool {
    let has = |ns: &str| s.contains(&(NS_ESCAPED.to_string(), ns.to_string()));
    has(ns) || has(ANY_MEMBER)
}

/// Global functions a bare call binds straight to the runtime (`setTimeout(…)`
/// lowers to the timer entry, `queueMicrotask(…)` to `Expr::QueueMicrotask`,
/// `btoa(…)` to `Expr::Btoa`), without reading the global binding. A program
/// store to one of these keys of the global object (`globalThis.setTimeout =
/// f`, a bare `setTimeout = f`, `Object.assign(globalThis, { setTimeout })`)
/// is recorded as `(GLOBAL_FUNCTION, name)`, and the bare call reads the
/// binding instead ([`global_function_patched`]).
const GLOBAL_FUNCTIONS: &[&str] = &[
    "setTimeout",
    "setInterval",
    "setImmediate",
    "clearTimeout",
    "clearInterval",
    "clearImmediate",
    "queueMicrotask",
    "fetch",
    "structuredClone",
    "atob",
    "btoa",
    "gc",
];

/// Pseudo-namespace of a store into a [`GLOBAL_FUNCTIONS`] binding.
pub const GLOBAL_FUNCTION: &str = "$globalFunction";

pub fn is_global_function(name: &str) -> bool {
    GLOBAL_FUNCTIONS.contains(&name)
}

/// STATICWRITE1: holder-key prefix of a store into a global holder that is not
/// a #10848 namespace (a constructor's statics, `Buffer`, `URL`, ...): the
/// holder is a FREE identifier of the module (bound nowhere in it), so no name
/// list decides it. `($static:X, m)` = `X.m` written, `($static:X, *)` = a
/// dynamic key or the whole holder replaced. A call `X.m(..)` it names reads
/// the property and calls the value ([`static_member_written`]).
pub const STATIC_HOLDER: &str = "$static:";

/// The holder name of the global object's own members (`globalThis.n = v`,
/// a bare `n = v`): `($static:%Global%, n)` ([`global_binding_written`]).
pub const GLOBAL_HOLDER: &str = "%Global%";

/// `($staticEscaped, X)`: the free identifier `X` (or `%Global%`, the global
/// object) is handed on as a value, so code the scan cannot follow may hold it.
pub const STATIC_ESCAPED: &str = "$staticEscaped";

/// The member of a `$static:` entry that says the program stores into the
/// holder under a key the scan cannot read. The runtime checks that store, but
/// the key may become a constant after the scan, and a constant some other
/// store names is not checked any more (`perry_transform::static_write_keys`):
/// a member named anywhere then counts as written on this holder.
const RUN_TIME_KEY: &str = "$runTimeKey";

fn static_key(holder: &str) -> String {
    format!("{STATIC_HOLDER}{holder}")
}

/// Identifiers that name the global object.
const GLOBAL_OBJECT_NAMES: &[&str] = &["globalThis", "global", "window", "self"];

/// Builtins whose `prototype` methods the runtime answers by NAME on an
/// instance (arrays, Map/Set, functions), so a replacement on the prototype is
/// only honored if the call site is routed through a lookup (#11394).
const PROTOTYPE_OWNERS: &[&str] = &["Array", "Map", "Set", "Function"];

/// Suffix of a [`PatchedBuiltins`] key naming a builtin's prototype object.
const PROTOTYPE_SUFFIX: &str = ".prototype";

pub fn is_builtin_namespace(name: &str) -> bool {
    BUILTIN_NAMESPACES.contains(&name)
}

pub(crate) fn peel(mut e: &ast::Expr) -> &ast::Expr {
    loop {
        e = match e {
            ast::Expr::Paren(x) => &x.expr,
            ast::Expr::TsAs(x) => &x.expr,
            ast::Expr::TsNonNull(x) => &x.expr,
            ast::Expr::TsSatisfies(x) => &x.expr,
            ast::Expr::TsTypeAssertion(x) => &x.expr,
            ast::Expr::TsConstAssertion(x) => &x.expr,
            _ => return e,
        };
    }
}

/// Static property name of a member access (`o.p` / `o["p"]` / `o[7]`).
pub fn static_member_name(prop: &ast::MemberProp) -> Option<String> {
    match prop {
        ast::MemberProp::Ident(p) => Some(p.sym.to_string()),
        ast::MemberProp::Computed(c) => str_arg(&c.expr),
        ast::MemberProp::PrivateName(_) => None,
    }
}

fn is_global_object(e: &ast::Expr) -> bool {
    matches!(peel(e), ast::Expr::Ident(id) if GLOBAL_OBJECT_NAMES.contains(&id.sym.as_ref()))
}

/// `N` or `globalThis.N` (and the `global`/`window`/`self` spellings) for a
/// builtin namespace `N`.
fn namespace_receiver(e: &ast::Expr) -> Option<String> {
    match peel(e) {
        ast::Expr::Ident(id) if is_builtin_namespace(id.sym.as_ref()) => Some(id.sym.to_string()),
        ast::Expr::Member(m) if is_global_object(&m.obj) => {
            static_member_name(&m.prop).filter(|n| is_builtin_namespace(n))
        }
        _ => None,
    }
}

/// `C.prototype` or `globalThis.C.prototype` for a builtin `C` in
/// [`PROTOTYPE_OWNERS`], or an identifier in `aliases` bound to one
/// (`const AP = Array.prototype; AP.push = f`); answers the owner name.
fn prototype_receiver(e: &ast::Expr, aliases: &BTreeMap<String, String>) -> Option<String> {
    let m = match peel(e) {
        ast::Expr::Ident(id) => return aliases.get(id.sym.as_ref()).cloned(),
        ast::Expr::Member(m) => m,
        _ => return None,
    };
    if static_member_name(&m.prop).as_deref() != Some("prototype") {
        return None;
    }
    let owner = match peel(&m.obj) {
        ast::Expr::Ident(id) => id.sym.to_string(),
        ast::Expr::Member(g) if is_global_object(&g.obj) => static_member_name(&g.prop)?,
        _ => return None,
    };
    PROTOTYPE_OWNERS.contains(&owner.as_str()).then_some(owner)
}

fn prop_name_key(p: &ast::PropName) -> Option<String> {
    match p {
        ast::PropName::Ident(i) => Some(i.sym.to_string()),
        ast::PropName::Str(s) => s.value.as_str().map(str::to_string),
        _ => None,
    }
}

/// Static keys an object literal defines, or `None` if any key is dynamic.
pub(crate) fn object_literal_keys(e: &ast::Expr) -> Option<Vec<String>> {
    let ast::Expr::Object(obj) = peel(e) else {
        return None;
    };
    let mut keys = Vec::new();
    for prop in &obj.props {
        let ast::PropOrSpread::Prop(prop) = prop else {
            return None;
        };
        let key = match prop.as_ref() {
            ast::Prop::Shorthand(i) => Some(i.sym.to_string()),
            ast::Prop::KeyValue(kv) => prop_name_key(&kv.key),
            ast::Prop::Method(m) => prop_name_key(&m.key),
            ast::Prop::Getter(g) => prop_name_key(&g.key),
            ast::Prop::Setter(s) => prop_name_key(&s.key),
            ast::Prop::Assign(_) => None,
        };
        keys.push(key?);
    }
    Some(keys)
}

/// Every key an object literal defines, numbers included, or `None` when one is
/// computed, a spread or an accessor: the run-time check then covers the copy.
fn stated_literal_keys(e: &ast::Expr) -> Option<BTreeSet<String>> {
    let ast::Expr::Object(obj) = peel(e) else {
        return None;
    };
    let key = |key: &ast::PropName| match key {
        ast::PropName::Num(n) => Some(n.value.to_string()),
        key => prop_name_key(key),
    };
    obj.props
        .iter()
        .map(|prop| match prop {
            ast::PropOrSpread::Prop(prop) => match prop.as_ref() {
                ast::Prop::Shorthand(i) => Some(i.sym.to_string()),
                ast::Prop::KeyValue(kv) => key(&kv.key),
                ast::Prop::Method(m) => key(&m.key),
                _ => None,
            },
            ast::PropOrSpread::Spread(_) => None,
        })
        .collect()
}

fn is_index_key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit())
}

/// A literal property key: a string, or an integer-valued number (`[7]`,
/// `defineProperty(o, 7, …)` — an index, which no method call can name).
pub(crate) fn str_arg(e: &ast::Expr) -> Option<String> {
    match peel(e) {
        ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str().map(str::to_string),
        ast::Expr::Lit(ast::Lit::Num(n))
            if n.value.fract() == 0.0 && n.value.abs() < 9_007_199_254_740_992.0 =>
        {
            Some(format!("{}", n.value as i64))
        }
        _ => None,
    }
}

/// `[Symbol.iterator]` etc. as a key that can never equal a method name, so a
/// patched well-known symbol is not read as "any member" (which would also
/// mark `push` patched and bypass spread's iterator protocol, #11772).
fn well_known_symbol_key(prop: &ast::MemberProp) -> Option<String> {
    let ast::MemberProp::Computed(c) = prop else {
        return None;
    };
    let ast::Expr::Member(m) = peel(&c.expr) else {
        return None;
    };
    match peel(&m.obj) {
        ast::Expr::Ident(id) if id.sym.as_ref() == "Symbol" => {}
        _ => return None,
    }
    match &m.prop {
        ast::MemberProp::Ident(p) => Some(format!("@@{}", p.sym)),
        _ => None,
    }
}

struct Scanner<'a> {
    out: &'a mut PatchedBuiltins,
    /// Identifiers bound to a builtin prototype anywhere in the module, by
    /// NAME and not by scope: a same-named binding elsewhere can only add a
    /// patch that never happens, which costs a lookup and never a wrong call.
    proto_aliases: BTreeMap<String, String>,
    /// Identifiers bound to a builtin namespace (`const M: any = Math`), by
    /// name for the same reason: a write through one patches the namespace.
    ns_aliases: BTreeMap<String, String>,
    /// Identifiers bound to the global object (`const g = globalThis as any`),
    /// by name for the same reason: a write through one is a store into the
    /// global object.
    global_aliases: BTreeSet<String>,
    /// The module binds the name `process` somewhere (any declaration,
    /// parameter or import): `global.process = process` may then store a
    /// different value.
    binds_process: bool,
    /// Identifiers bound to a node-core module namespace (NXCALL3).
    node_bindings: node_ns::NodeBindings,
    /// The module's computed keys that are symbols (SYMGLOB1), when the
    /// module may have one.
    symbol_keys: Option<&'a symkey::SymbolKeys>,
    /// STATICWRITE1: every name the module binds (by name, not by scope).
    bound: Arc<BTreeSet<String>>,
    /// `const B = X` / `const B = globalThis.X` for a free `X`, by name.
    static_aliases: BTreeMap<String, String>,
    /// The constant strings of the module's `const` bindings and enum members.
    const_keys: ConstKeys,
    /// A key the scan cannot read names every member
    /// ([`crate::builtin_write_flag::allowed`]).
    unread_keys_name_all: bool,
}

/// The strings each `const` binding (`k`) and enum member (`E.m`) of a module
/// may hold, by name and not by scope: a same-named binding elsewhere can only
/// add a store that never happens.
#[derive(Default)]
struct ConstKeys {
    names: BTreeMap<String, BTreeSet<String>>,
}

impl ConstKeys {
    /// Every string key expression `e` may evaluate to, or `None` when the
    /// module's constants do not say (one unknown operand makes the key a
    /// run-time one). A number is no name and makes the key unknown too.
    fn of(&self, e: &ast::Expr) -> Option<BTreeSet<String>> {
        match peel(e) {
            ast::Expr::Ident(id) => self.names.get(id.sym.as_ref()).cloned(),
            ast::Expr::Member(m) => match (peel(&m.obj), static_member_name(&m.prop)) {
                (ast::Expr::Ident(id), Some(p)) => {
                    self.names.get(&format!("{}.{p}", id.sym)).cloned()
                }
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

impl Visit for ConstKeys {
    fn visit_var_decl(&mut self, d: &ast::VarDecl) {
        if d.kind == ast::VarDeclKind::Const {
            for decl in &d.decls {
                if let (ast::Pat::Ident(name), Some(init)) = (&decl.name, &decl.init) {
                    if let Some(keys) = self.of(init) {
                        self.names
                            .entry(name.id.sym.to_string())
                            .or_default()
                            .extend(keys);
                    }
                }
            }
        }
        d.visit_children_with(self);
    }
    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        for member in &e.members {
            let name = match &member.id {
                ast::TsEnumMemberId::Ident(i) => i.sym.to_string(),
                ast::TsEnumMemberId::Str(s) => match s.value.as_str() {
                    Some(s) => s.to_string(),
                    None => continue,
                },
            };
            if let Some(keys) = member.init.as_ref().and_then(|init| self.of(init)) {
                self.names
                    .entry(format!("{}.{name}", e.id.sym))
                    .or_default()
                    .extend(keys);
            }
        }
        e.visit_children_with(self);
    }
}

/// Collects `const AP = Array.prototype`-style aliases ahead of the scan, so a
/// write through one is seen wherever the declaration sits.
struct AliasCollector<'a> {
    aliases: &'a mut BTreeMap<String, String>,
    ns_aliases: &'a mut BTreeMap<String, String>,
    global_aliases: &'a mut BTreeSet<String>,
    static_aliases: &'a mut BTreeMap<String, String>,
    bound: &'a BTreeSet<String>,
}

/// `(key, local)` of a destructuring property that binds one name: `{ a }`,
/// `{ a = v }`, `{ a: b }`, `{ a: b = v }`.
fn destructured_name(p: &ast::ObjectPatProp) -> Option<(String, String)> {
    match p {
        ast::ObjectPatProp::Assign(a) => {
            let name = a.key.id.sym.to_string();
            Some((name.clone(), name))
        }
        ast::ObjectPatProp::KeyValue(kv) => {
            let local = match &*kv.value {
                ast::Pat::Ident(i) => i,
                ast::Pat::Assign(a) => match &*a.left {
                    ast::Pat::Ident(i) => i,
                    _ => return None,
                },
                _ => return None,
            };
            Some((prop_name_key(&kv.key)?, local.id.sym.to_string()))
        }
        ast::ObjectPatProp::Rest(_) => None,
    }
}

/// STATICWRITE1: the free holder `X` an expression names: `X` itself (bound
/// nowhere in the module, not the global object) or `globalThis.X`.
fn free_holder(e: &ast::Expr, bound: &BTreeSet<String>) -> Option<String> {
    match peel(e) {
        ast::Expr::Ident(id) if !bound.contains(id.sym.as_ref()) && !is_global_object(e) => {
            Some(id.sym.to_string())
        }
        ast::Expr::Member(m) if is_global_object(&m.obj) => static_member_name(&m.prop),
        _ => None,
    }
}

/// Every name the module binds anywhere (declarations, parameters, imports).
struct BoundNames<'a> {
    out: &'a mut BTreeSet<String>,
    /// Inside an assignment pattern, whose identifiers are stored to and not
    /// declared (`X = f`, `[X] = a`, `({ X } = o)`, `for (X of a)`).
    assigned: bool,
}

impl BoundNames<'_> {
    fn within(&mut self, assigned: bool, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.assigned, assigned);
        visit(self);
        self.assigned = outer;
    }
}

impl Visit for BoundNames<'_> {
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        if !self.assigned {
            self.out.insert(b.id.sym.to_string());
        }
    }
    fn visit_assign_target(&mut self, t: &ast::AssignTarget) {
        self.within(true, |v| t.visit_children_with(v));
    }
    fn visit_for_head(&mut self, head: &ast::ForHead) {
        let assigned = matches!(head, ast::ForHead::Pat(_));
        self.within(assigned, |v| head.visit_children_with(v));
    }
    fn visit_expr(&mut self, e: &ast::Expr) {
        self.within(false, |v| e.visit_children_with(v));
    }
    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.out.insert(f.ident.sym.to_string());
        f.visit_children_with(self);
    }
    fn visit_fn_expr(&mut self, f: &ast::FnExpr) {
        if let Some(i) = &f.ident {
            self.out.insert(i.sym.to_string());
        }
        f.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        self.out.insert(c.ident.sym.to_string());
        c.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, c: &ast::ClassExpr) {
        if let Some(i) = &c.ident {
            self.out.insert(i.sym.to_string());
        }
        c.visit_children_with(self);
    }
    fn visit_import_default_specifier(&mut self, s: &ast::ImportDefaultSpecifier) {
        self.out.insert(s.local.sym.to_string());
    }
    fn visit_import_star_as_specifier(&mut self, s: &ast::ImportStarAsSpecifier) {
        self.out.insert(s.local.sym.to_string());
    }
    fn visit_import_named_specifier(&mut self, s: &ast::ImportNamedSpecifier) {
        self.out.insert(s.local.sym.to_string());
    }
    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        self.out.insert(e.id.sym.to_string());
    }
    fn visit_ts_module_decl(&mut self, m: &ast::TsModuleDecl) {
        if let ast::TsModuleName::Ident(i) = &m.id {
            self.out.insert(i.sym.to_string());
        }
        m.visit_children_with(self);
    }
}

impl Visit for AliasCollector<'_> {
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        if let (ast::Pat::Ident(name), Some(init)) = (&d.name, &d.init) {
            if let Some(owner) = prototype_receiver(init, &BTreeMap::new()) {
                self.aliases.insert(name.id.sym.to_string(), owner);
            } else if let Some(ns) = namespace_receiver(init) {
                self.ns_aliases.insert(name.id.sym.to_string(), ns);
            } else if is_global_object(init) {
                self.global_aliases.insert(name.id.sym.to_string());
            } else if let Some(x) = free_holder(init, self.bound) {
                self.static_aliases.insert(name.id.sym.to_string(), x);
            }
        }
        // `const { Buffer: B, crypto } = globalThis`: each name is the holder
        // of that global binding.
        if let (ast::Pat::Object(o), Some(init)) = (&d.name, &d.init) {
            if is_global_object(init) {
                for (key, local) in o.props.iter().filter_map(destructured_name) {
                    self.static_aliases.insert(local, key);
                }
            }
        }
        d.visit_children_with(self);
    }
}

impl Scanner<'_> {
    fn add(&mut self, namespace: String, member: Option<String>) {
        let member = member.unwrap_or_else(|| ANY_MEMBER.to_string());
        self.out.insert((namespace, member));
    }

    /// A write of property `member` (None = dynamic key) onto `target`.
    fn record_write(&mut self, target: &ast::Expr, member: Option<String>) {
        // Array iteration reads one member (object model step 7): a write that
        // may reach any `Symbol.iterator` (or re-parent an array) makes the
        // program check it at run time.
        if matches!(member.as_deref(), None | Some("@@iterator" | "__proto__")) {
            self.out.insert((ARRAY_ITERATION.into(), "write".into()));
        }
        // NXCALL3: a write into a node-core namespace (`path.join = f`).
        // A static key stored onto a target the scan does not resolve is
        // kept by name: it may reach a namespace the program handed on
        // (`patched_builtins_node` module docs).
        if let Some(ns) = node_ns::resolve(target, &self.node_bindings) {
            self.out.insert(node_ns::entry(&ns, member.as_deref()));
            return;
        }
        if let Some(ns) = namespace_receiver(target).or_else(|| match peel(target) {
            ast::Expr::Ident(id) => self.ns_aliases.get(id.sym.as_ref()).cloned(),
            _ => None,
        }) {
            self.add(ns, member);
        } else if let Some(owner) = prototype_receiver(target, &self.proto_aliases) {
            // An index (`Array.prototype[7]`) is an element, not a method any
            // call site names; the array runtime already honors it (#6981).
            if member.as_deref().is_some_and(is_index_key) {
                return;
            }
            self.add(format!("{owner}{PROTOTYPE_SUFFIX}"), member);
        } else if is_global_object(target)
            || matches!(peel(target), ast::Expr::Ident(id) if self.global_aliases.contains(id.sym.as_ref()))
        {
            // `globalThis.console = {…}` replaces the whole namespace.
            // A dynamic key (`globalThis[k] = v`, `Object.assign(global,
            // shims)`) may name any namespace, but shim and bundle preludes
            // install globals that way: reading it as "every namespace
            // replaced" would strip every Math/JSON/console fast path. It
            // records [`GLOBAL_ANY_KEY`] instead, and the namespace calls are
            // GUARDED on `Pristine(ns)`, which the runtime's global-object
            // store funnel sets for whichever writer rebinds the namespace
            // (DEC 255).
            // STATICWRITE1: a static key names the global binding and
            // replaces the holder of that name.
            if let Some(n) = &member {
                self.add_static(GLOBAL_HOLDER, Some(n.clone()));
                self.add(static_key(n), None);
            }
            match member {
                Some(n) if is_builtin_namespace(&n) => self.add(n, None),
                Some(n) if is_global_function(&n) => self.add(GLOBAL_FUNCTION.into(), Some(n)),
                // `globalThis.process = {…}` replaces node:process.
                Some(n) if n == "process" => self.add("node:process".into(), None),
                Some(_) => {}
                None => {
                    self.add(GLOBAL_ANY_KEY.into(), None);
                    if self.unread_keys_name_all {
                        self.add(static_key(GLOBAL_HOLDER), None);
                    }
                }
            }
        } else if member.is_some() || self.unread_keys_name_all {
            // A key the scan cannot read names no member: the runtime refuses
            // the store ([`PatchedBuiltins::static_unresolved`]).
            match self.static_holder(target) {
                Some(x) => self.add_static(&x, member),
                // STATICWRITE1: a receiver the scan cannot resolve may be a
                // holder handed on as a value ([`STATIC_ESCAPED`]).
                None => {
                    let m = member.unwrap_or_else(|| ANY_MEMBER.to_string());
                    self.out.static_unresolved.insert(m);
                }
            }
        }
    }

    /// A `$static:` entry, its member also in [`PatchedBuiltins::static_named`].
    fn add_static(&mut self, holder: &str, member: Option<String>) {
        if let Some(m) = &member {
            self.out.static_named.insert(m.clone());
        }
        self.add(static_key(holder), member);
    }

    /// A write onto `target` under a computed key: for every fact but the
    /// static ones a dynamic key; for those a write of each string the key may
    /// be, or a run-time key ([`RUN_TIME_KEY`]) when the module's constants do
    /// not say.
    fn record_computed_write(&mut self, target: &ast::Expr, key: &ast::Expr) {
        self.record_write(target, None);
        match self.const_keys.of(key) {
            Some(names) => {
                for name in names {
                    self.record_static_name(target, name);
                }
            }
            None => self.record_run_time_key(target),
        }
    }

    /// A write onto `target` under a key the scan cannot read: it names
    /// nothing, and the runtime checks it. Kept for a holder the scan resolves
    /// ([`RUN_TIME_KEY`]); an unresolved receiver holds only a holder that was
    /// handed on ([`STATIC_ESCAPED`]).
    fn record_run_time_key(&mut self, target: &ast::Expr) {
        if is_global_object(target)
            || matches!(peel(target), ast::Expr::Ident(id) if self.global_aliases.contains(id.sym.as_ref()))
        {
            self.add(static_key(GLOBAL_HOLDER), Some(RUN_TIME_KEY.into()));
        } else if let Some(x) = self.static_holder(target) {
            self.add(static_key(&x), Some(RUN_TIME_KEY.into()));
        }
    }

    /// The static part of [`Self::record_write`] for one member name.
    fn record_static_name(&mut self, target: &ast::Expr, name: String) {
        let ident_in = |set: &dyn Fn(&str) -> bool| matches!(peel(target), ast::Expr::Ident(id) if set(id.sym.as_ref()));
        if node_ns::resolve(target, &self.node_bindings).is_some()
            || namespace_receiver(target).is_some()
            || ident_in(&|n| self.ns_aliases.contains_key(n))
            || prototype_receiver(target, &self.proto_aliases).is_some()
        {
            return;
        }
        if is_global_object(target) || ident_in(&|n| self.global_aliases.contains(n)) {
            self.add_static(GLOBAL_HOLDER, Some(name.clone()));
            self.add(static_key(&name), None);
        } else if let Some(x) = self.static_holder(target) {
            self.add_static(&x, Some(name));
        } else {
            self.out.static_unresolved.insert(name);
        }
    }

    /// STATICWRITE1: the free holder a store target names, through an alias.
    fn static_holder(&self, target: &ast::Expr) -> Option<String> {
        match peel(target) {
            ast::Expr::Ident(id) if self.static_aliases.contains_key(id.sym.as_ref()) => {
                self.static_aliases.get(id.sym.as_ref()).cloned()
            }
            ast::Expr::Member(m) if matches!(peel(&m.obj), ast::Expr::Ident(id) if self.global_aliases.contains(id.sym.as_ref())) => {
                static_member_name(&m.prop)
            }
            _ => free_holder(target, &self.bound),
        }
    }

    fn record_member_target(&mut self, m: &ast::MemberExpr) {
        let key = static_member_name(&m.prop).or_else(|| well_known_symbol_key(&m.prop));
        if let (None, ast::MemberProp::Computed(c)) = (&key, &m.prop) {
            if let Some(kind) = self.symbol_key(&c.expr) {
                return self.record_symbol_keyed_write(&m.obj, kind);
            }
            return self.record_computed_write(&m.obj, &c.expr);
        }
        self.record_write(&m.obj, key);
    }

    fn symbol_key(&self, key: &ast::Expr) -> Option<symkey::SymKind> {
        self.symbol_keys.and_then(|k| k.kind(key))
    }

    /// A write onto `target` under a symbol key (SYMGLOB1). Onto the global
    /// object it names no namespace and no global function: nothing, or
    /// [`GLOBAL_SYMBOL_FOR_KEY`] for a `Symbol.for(..)` key. Onto anything
    /// else it is the dynamic-key write it was.
    fn record_symbol_keyed_write(&mut self, target: &ast::Expr, kind: symkey::SymKind) {
        let global = node_ns::resolve(target, &self.node_bindings).is_none()
            && namespace_receiver(target).is_none()
            && (is_global_object(target)
                || matches!(peel(target), ast::Expr::Ident(id) if self.global_aliases.contains(id.sym.as_ref())));
        if !global {
            return self.record_write(target, None);
        }
        // The array-iteration fact a dynamic key records, unchanged.
        self.out.insert((ARRAY_ITERATION.into(), "write".into()));
        if kind == symkey::SymKind::SymbolFor {
            self.add(GLOBAL_SYMBOL_FOR_KEY.into(), None);
        }
    }

    /// The target of a simple assignment. A parenthesized or TS-typed target
    /// (`(Object as any) = w`, `Object! = w`) is the target it wraps: the
    /// lowering peels it to the same store (`simple_ident_target_name`), so
    /// the scan reads the same store (DEC 255).
    fn record_simple_target(&mut self, t: &ast::SimpleAssignTarget) {
        let inner = match t {
            ast::SimpleAssignTarget::Member(m) => return self.record_member_target(m),
            ast::SimpleAssignTarget::Ident(id) => return self.record_ident_target(&id.id),
            ast::SimpleAssignTarget::Paren(x) => &x.expr,
            ast::SimpleAssignTarget::TsAs(x) => &x.expr,
            ast::SimpleAssignTarget::TsNonNull(x) => &x.expr,
            ast::SimpleAssignTarget::TsTypeAssertion(x) => &x.expr,
            ast::SimpleAssignTarget::TsSatisfies(x) => &x.expr,
            ast::SimpleAssignTarget::SuperProp(s) => return self.record_super_target(s),
            _ => return,
        };
        self.record_target_expr(inner);
    }

    /// `super.m = v` / `super[k] = v` stores onto `this`, a receiver the scan
    /// does not resolve: a borrowed method takes it from its caller
    /// (`o.m.call(Buffer)`). A key the constants do not say is a run-time one.
    fn record_super_target(&mut self, s: &ast::SuperPropExpr) {
        let names = match &s.prop {
            ast::SuperProp::Ident(p) => Some(BTreeSet::from([p.sym.to_string()])),
            ast::SuperProp::Computed(c) => self.const_keys.of(&c.expr),
        };
        match names {
            Some(names) => self.out.static_unresolved.extend(names),
            None if self.unread_keys_name_all => {
                self.out.static_unresolved.insert(ANY_MEMBER.into());
            }
            None => {}
        }
    }

    /// An assignment target given as an expression: under parentheses or a
    /// TS cast, or an element of a destructuring assignment.
    fn record_target_expr(&mut self, e: &ast::Expr) {
        match peel(e) {
            ast::Expr::Member(m) => self.record_member_target(m),
            ast::Expr::Ident(id) => self.record_ident_target(id),
            _ => {}
        }
    }

    /// `console = {…}`: the bare name rebinds the global (sloppy: a property
    /// set on the global object; strict: the existing-global store).
    fn record_ident_target(&mut self, id: &ast::Ident) {
        // `path = other` rebinds a name the native calls read as the module.
        let node_ns = self
            .node_bindings
            .get(id.sym.as_ref())
            .cloned()
            .or_else(|| (id.sym == "process").then(|| ("node:process".to_string(), String::new())));
        if let Some(ns) = node_ns {
            self.out.insert(node_ns::entry(&ns, None));
        }
        // STATICWRITE1: `parseInt = f` / `Buffer = x` (a free name) stores
        // the global binding.
        if !self.bound.contains(id.sym.as_ref()) {
            self.add_static(GLOBAL_HOLDER, Some(id.sym.to_string()));
            self.add(static_key(id.sym.as_ref()), None);
        }
        if is_builtin_namespace(id.sym.as_ref()) {
            self.add(id.sym.to_string(), None);
        } else if is_global_function(id.sym.as_ref()) {
            // `setTimeout = f`: by name, not by scope. A same-named local
            // binding is resolved before the global one, so recording its
            // store only costs the global read of an unshadowed call.
            self.add(GLOBAL_FUNCTION.into(), Some(id.sym.to_string()));
        }
    }

    fn record_pat(&mut self, pat: &ast::Pat) {
        match pat {
            ast::Pat::Expr(e) => self.record_target_expr(e),
            ast::Pat::Ident(id) => self.record_ident_target(&id.id),
            ast::Pat::Array(a) => {
                for p in a.elems.iter().flatten() {
                    self.record_pat(p);
                }
            }
            ast::Pat::Object(o) => {
                for p in &o.props {
                    match p {
                        ast::ObjectPatProp::KeyValue(kv) => self.record_pat(&kv.value),
                        ast::ObjectPatProp::Rest(r) => self.record_pat(&r.arg),
                        ast::ObjectPatProp::Assign(a) => self.record_ident_target(&a.key.id),
                    }
                }
            }
            ast::Pat::Assign(a) => self.record_pat(&a.left),
            ast::Pat::Rest(r) => self.record_pat(&r.arg),
            _ => {}
        }
    }
}

impl Visit for Scanner<'_> {
    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        if !import.type_only && matches!(import.src.value.as_str(), Some("module" | "node:module"))
        {
            let exposes_sync = import.specifiers.iter().any(|specifier| match specifier {
                ast::ImportSpecifier::Named(named) => {
                    !named.is_type_only
                        && match &named.imported {
                            Some(ast::ModuleExportName::Ident(name)) => {
                                name.sym == "syncBuiltinESMExports"
                            }
                            Some(ast::ModuleExportName::Str(name)) => {
                                name.value.as_str() == Some("syncBuiltinESMExports")
                            }
                            None => named.local.sym == "syncBuiltinESMExports",
                        }
                }
                _ => true,
            });
            if exposes_sync {
                self.out
                    .insert(("node:module".into(), "syncBuiltinESMExports".into()));
            }
        }
        import.visit_children_with(self);
    }

    fn visit_ident(&mut self, id: &ast::Ident) {
        // Dynamic code can obtain every writer, including through aliases.
        if matches!(id.sym.as_ref(), "eval" | "Function") {
            for fact in ["write", "proto", "elements"] {
                self.out.insert((ARRAY_ITERATION.into(), fact.into()));
            }
        }
    }

    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        // Taking a descriptor-producing builtin as a value is enough: a
        // call through any alias can install indexed accessors later.
        if matches!(
            static_member_name(&m.prop).as_deref(),
            Some("defineProperty" | "defineProperties" | "__defineGetter__" | "__defineSetter__")
        ) || static_member_name(&m.prop).is_none() && namespace_receiver(&m.obj).is_some()
        {
            self.out.insert((ARRAY_ITERATION.into(), "elements".into()));
        }
        let name = static_member_name(&m.prop);
        if matches!(name.as_deref(), Some("getPrototypeOf")) {
            self.out.insert((ARRAY_ITERATION.into(), "proto".into()));
        }
        if matches!(
            name.as_deref(),
            Some("setPrototypeOf" | "defineProperty" | "defineProperties" | "set" | "assign")
        ) || name.is_none() && (namespace_receiver(&m.obj).is_some() || is_global_object(&m.obj))
        {
            self.out.insert((ARRAY_ITERATION.into(), "write".into()));
        }
        if name.is_none() && (namespace_receiver(&m.obj).is_some() || is_global_object(&m.obj)) {
            self.out.insert((ARRAY_ITERATION.into(), "proto".into()));
            self.out.insert((ARRAY_ITERATION.into(), "elements".into()));
        }
        m.visit_children_with(self);
    }

    fn visit_prop_name(&mut self, name: &ast::PropName) {
        if let ast::PropName::Computed(key) = name {
            let symbol = well_known_symbol_key(&ast::MemberProp::Computed(key.clone()));
            if symbol.as_deref() == Some("@@iterator") || symbol.is_none() {
                self.out.insert((ARRAY_ITERATION.into(), "write".into()));
            }
        }
        name.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        // `delete console.log` / `delete path.join` removes the member.
        if u.op == ast::UnaryOp::Delete {
            if let Some(m) = member_of(&u.arg) {
                self.record_member_target(m);
            }
        }
        u.visit_children_with(self);
    }

    /// `for (X.m of ..)` / `for (X[k] in ..)` stores into its head.
    fn visit_for_head(&mut self, head: &ast::ForHead) {
        if let ast::ForHead::Pat(pat) = head {
            self.record_pat(pat);
        }
        head.visit_children_with(self);
    }
    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        match &a.left {
            // `global.process = process` with the global `process` (no binding
            // of that name in the module) stores the value the slot holds.
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m))
                if a.op == ast::AssignOp::Assign
                    && !self.binds_process
                    && is_global_object(&m.obj)
                    && static_member_name(&m.prop).as_deref() == Some("process")
                    && matches!(peel(&a.right), ast::Expr::Ident(id) if id.sym == "process") => {}
            ast::AssignTarget::Simple(t) => self.record_simple_target(t),
            ast::AssignTarget::Pat(p) => match p {
                ast::AssignTargetPat::Array(a) => {
                    for e in a.elems.iter().flatten() {
                        self.record_pat(e);
                    }
                }
                ast::AssignTargetPat::Object(o) => {
                    for p in &o.props {
                        match p {
                            ast::ObjectPatProp::KeyValue(kv) => self.record_pat(&kv.value),
                            ast::ObjectPatProp::Assign(a) => self.record_ident_target(&a.key.id),
                            ast::ObjectPatProp::Rest(r) => self.record_pat(&r.arg),
                        }
                    }
                }
                ast::AssignTargetPat::Invalid(_) => {}
            },
        }
        a.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        call.visit_children_with(self);
        let loads_module = match &call.callee {
            ast::Callee::Import(_) => true,
            ast::Callee::Expr(expr) => {
                matches!(peel(expr), ast::Expr::Ident(name) if name.sym == "require")
            }
            _ => false,
        };
        if loads_module
            && call.args.first().is_some_and(|arg| {
                matches!(
                    str_arg(&arg.expr).as_deref(),
                    Some("module" | "node:module")
                )
            })
        {
            self.out
                .insert(("node:module".into(), "syncBuiltinESMExports".into()));
        }
        let ast::Callee::Expr(callee) = &call.callee else {
            return;
        };
        let ast::Expr::Member(m) = peel(callee) else {
            return;
        };
        let Some(method) = static_member_name(&m.prop) else {
            return;
        };
        let owner = match peel(&m.obj) {
            ast::Expr::Ident(id) => id.sym.to_string(),
            _ => return,
        };
        let arg = |i: usize| call.args.get(i).map(|a| (a.spread.is_some(), &*a.expr));
        let Some((false, target)) = arg(0) else {
            return;
        };
        match (owner.as_str(), method.as_str()) {
            ("Object" | "Reflect", "setPrototypeOf") => {
                self.out.insert((ARRAY_ITERATION.into(), "write".into()));
                if let Some(ns) = node_ns::resolve(target, &self.node_bindings) {
                    self.out.insert(node_ns::entry(&ns, None));
                }
            }
            // The only way to name `%ArrayIteratorPrototype%` (and so to
            // replace its `next`) is to ask an iterator for its prototype.
            ("Object" | "Reflect", "getPrototypeOf") => {
                self.out.insert((ARRAY_ITERATION.into(), "proto".into()));
            }

            ("Object" | "Reflect", "defineProperty") | ("Reflect", "set") => {
                // The store lands on an explicit receiver.
                if let ("set", Some((false, k)), Some((false, r))) =
                    (method.as_str(), arg(1), arg(3))
                {
                    match str_arg(k) {
                        Some(name) => self.record_write(r, Some(name)),
                        None => self.record_computed_write(r, k),
                    }
                }
                let key = match arg(1) {
                    Some((false, k)) => match str_arg(k) {
                        None => match self.symbol_key(k) {
                            Some(kind) => return self.record_symbol_keyed_write(target, kind),
                            None => return self.record_computed_write(target, k),
                        },
                        key => key,
                    },
                    _ => None,
                };
                if key.is_none() {
                    self.record_run_time_key(target);
                }
                self.record_write(target, key);
            }
            ("Object", "defineProperties" | "assign") => {
                // `Object.assign(Math, a, b)` — every source's keys land.
                let sources: Vec<_> = call.args.iter().skip(1).collect();
                if sources.is_empty() {
                    return;
                }
                for src in sources {
                    match (src.spread.is_none())
                        .then(|| object_literal_keys(&src.expr))
                        .flatten()
                    {
                        Some(keys) => {
                            for k in keys {
                                self.record_write(target, Some(k));
                            }
                        }
                        None => {
                            self.record_write(target, None);
                            match stated_literal_keys(&src.expr).filter(|_| src.spread.is_none()) {
                                Some(names) => {
                                    for name in names {
                                        self.record_static_name(target, name);
                                    }
                                }
                                None => self.record_run_time_key(target),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Does the module bind `name` anywhere (by name, not by scope)?
struct BindsName {
    name: &'static str,
    found: bool,
}

impl Visit for BindsName {
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        self.found |= b.id.sym == self.name;
    }
    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.found |= f.ident.sym == self.name;
        f.visit_children_with(self);
    }
    fn visit_fn_expr(&mut self, f: &ast::FnExpr) {
        self.found |= f.ident.as_ref().is_some_and(|i| i.sym == self.name);
        f.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        self.found |= c.ident.sym == self.name;
        c.visit_children_with(self);
    }
    fn visit_class_expr(&mut self, c: &ast::ClassExpr) {
        self.found |= c.ident.as_ref().is_some_and(|i| i.sym == self.name);
        c.visit_children_with(self);
    }
    fn visit_import_default_specifier(&mut self, s: &ast::ImportDefaultSpecifier) {
        self.found |= s.local.sym == self.name;
    }
    fn visit_import_star_as_specifier(&mut self, s: &ast::ImportStarAsSpecifier) {
        self.found |= s.local.sym == self.name;
    }
    fn visit_import_named_specifier(&mut self, s: &ast::ImportNamedSpecifier) {
        self.found |= s.local.sym == self.name;
    }
}

/// Collect every built-in member write in `module`.
pub fn scan_module(module: &ast::Module, out: &mut PatchedBuiltins) {
    scan_program_code(module, false, out);
    let writes = out.helpers.writes();
    out.extend(writes);
}

/// [`scan_module`]; `source`: `module` is the body of a constant
/// `eval`/`Function` source.
fn scan_program_code(module: &ast::Module, source: bool, out: &mut PatchedBuiltins) {
    reach::scan(module, source, out);
    stores::scan(module, out);
    let mut proto_aliases = BTreeMap::new();
    let mut ns_aliases = BTreeMap::new();
    let mut global_aliases = BTreeSet::new();
    let mut static_aliases = BTreeMap::new();
    let mut bound = BTreeSet::new();
    module.visit_with(&mut BoundNames {
        out: &mut bound,
        assigned: false,
    });
    let bound = Arc::new(bound);
    let mut node_bindings = node_ns::NodeBindings::new();
    module.visit_with(&mut node_ns::BindingCollector {
        bindings: &mut node_bindings,
    });
    module.visit_with(&mut AliasCollector {
        aliases: &mut proto_aliases,
        ns_aliases: &mut ns_aliases,
        global_aliases: &mut global_aliases,
        static_aliases: &mut static_aliases,
        bound: &bound,
    });
    Arc::make_mut(&mut out.helpers).scan(module, &node_bindings);
    let mut const_keys = ConstKeys::default();
    module.visit_with(&mut const_keys);
    let binds_process = {
        let mut b = BindsName {
            name: "process",
            found: false,
        };
        module.visit_with(&mut b);
        b.found
    };
    let mut escaped = BTreeSet::new();
    let mut static_escaped = BTreeSet::new();
    symkey::with_symbol_keys(module, |scanned, symbol_keys| {
        scanned.visit_with(&mut EscapeScan {
            out: &mut escaped,
            statics: &mut static_escaped,
            bound: &bound,
            static_aliases: &static_aliases,
            global_aliases: &global_aliases,
            const_keys: &const_keys,
            symbol_keys,
        });
        scanned.visit_with(&mut Scanner {
            out: &mut *out,
            proto_aliases,
            ns_aliases,
            global_aliases: global_aliases.clone(),
            node_bindings,
            binds_process,
            symbol_keys,
            bound: bound.clone(),
            static_aliases: static_aliases.clone(),
            const_keys,
            unread_keys_name_all: crate::builtin_write_flag::allowed(),
        })
    });
    for ns in escaped {
        out.insert((NS_ESCAPED.to_string(), ns));
    }
    for x in static_escaped {
        out.insert((STATIC_ESCAPED.to_string(), x));
    }
    // Constant `eval`/`Function` source (any spelling of the evaluator) is
    // program code: its builtin writes are program writes.
    for source in crate::dynamic_code::constant_source_bodies(module) {
        if let Ok(parsed) = perry_parser::parse_typescript(&source, "<static source>.cjs") {
            scan_program_code(&parsed, true, out);
        }
    }
}

/// The builtin namespaces an expression hands on as a value. A namespace
/// identifier is not handed on where its value is only read from: the object
/// of a member access, a call or `new` callee, the operand of `typeof`, the
/// right side of `instanceof`. By name, not by scope (a local `Math` can
/// only add an escape that never happens: a generic call, never a wrong one).
///
/// STATICWRITE1: the same positions decide whether a free holder (`Buffer`,
/// `globalThis.URL`, an alias of one) or the global object itself is handed
/// on ([`STATIC_ESCAPED`]); a `const B = X` alias declaration is not.
struct EscapeScan<'a> {
    out: &'a mut BTreeSet<String>,
    statics: &'a mut BTreeSet<String>,
    bound: &'a BTreeSet<String>,
    static_aliases: &'a BTreeMap<String, String>,
    global_aliases: &'a BTreeSet<String>,
    const_keys: &'a ConstKeys,
    symbol_keys: Option<&'a symkey::SymbolKeys>,
}

/// `("Object", "assign")` for a call `Object.assign(..)` / `Reflect.set(..)`.
fn builtin_method(c: &ast::CallExpr) -> Option<(&'static str, &str)> {
    let ast::Callee::Expr(callee) = &c.callee else {
        return None;
    };
    let ast::Expr::Member(m) = peel(callee) else {
        return None;
    };
    let ast::Expr::Ident(owner) = peel(&m.obj) else {
        return None;
    };
    let owner = match owner.sym.as_ref() {
        "Object" => "Object",
        "Reflect" => "Reflect",
        _ => return None,
    };
    match &m.prop {
        ast::MemberProp::Ident(p) => Some((owner, p.sym.as_ref())),
        _ => None,
    }
}

impl EscapeScan<'_> {
    fn ns_ident(e: &ast::Expr) -> bool {
        matches!(peel(e), ast::Expr::Ident(id) if is_builtin_namespace(id.sym.as_ref()))
    }
    /// The free holder (or [`GLOBAL_HOLDER`]) an expression's value is.
    fn holder_of(&self, e: &ast::Expr) -> Option<String> {
        let global = |e: &ast::Expr| match peel(e) {
            ast::Expr::Ident(id) => {
                self.global_aliases.contains(id.sym.as_ref())
                    || is_global_object(e) && !self.bound.contains(id.sym.as_ref())
            }
            _ => false,
        };
        match peel(e) {
            ast::Expr::Ident(_) if global(e) => Some(GLOBAL_HOLDER.to_string()),
            ast::Expr::Ident(id) => match self.static_aliases.get(id.sym.as_ref()) {
                Some(x) => Some(x.clone()),
                None => (!self.bound.contains(id.sym.as_ref())).then(|| id.sym.to_string()),
            },
            ast::Expr::Member(m) if global(&m.obj) => static_member_name(&m.prop),
            _ => None,
        }
    }
    /// The computed member of the global object `e` reads (`globalThis[k]`),
    /// under a key that is no literal.
    fn computed_global<'e>(&self, e: &'e ast::Expr) -> Option<&'e ast::ComputedPropName> {
        let m = reach::member_of(e)?;
        let ast::MemberProp::Computed(key) = &m.prop else {
            return None;
        };
        (static_member_name(&m.prop).is_none()
            && self.holder_of(&m.obj).as_deref() == Some(GLOBAL_HOLDER))
        .then_some(key)
    }
    /// `globalThis[key]` is handed on: each builtin its constant keys name,
    /// or, under a run-time key, any of them (`globalThis` too). A symbol
    /// names none.
    fn computed_global_escapes(&mut self, key: &ast::Expr) {
        if self.symbol_keys.and_then(|k| k.kind(key)).is_some() {
            return;
        }
        match self.const_keys.of(key) {
            Some(names) => {
                let namespaces = names.iter().filter(|n| is_builtin_namespace(n)).cloned();
                self.out.extend(namespaces);
                self.statics.extend(names);
            }
            None => {
                self.out.insert(ANY_MEMBER.to_string());
                self.statics.insert(GLOBAL_HOLDER.to_string());
            }
        }
    }
    /// Visit `e` as the target of a store or a `delete`: `globalThis[k]` is
    /// not read there.
    fn target(&mut self, e: &ast::Expr) {
        match self.computed_global(e) {
            Some(key) => key.visit_with(self),
            None => e.visit_with(self),
        }
    }
    /// Visit `e` unless it is a holder (a namespace is still handed on, as
    /// the namespace rule has it).
    fn holder_stays(&mut self, e: &ast::Expr) {
        if Self::ns_ident(e) || self.holder_of(e).is_none() {
            e.visit_with(self);
        }
    }
    /// Visit an expression whose value is discarded. `Object.assign(X, ..)`
    /// and `Object.defineProperty(X, ..)` store into `X` (the scan records the
    /// stores) and hand it on only as their value.
    fn visit_discarded(&mut self, e: &ast::Expr) {
        match peel(e) {
            ast::Expr::Seq(s) => s.exprs.iter().for_each(|e| self.visit_discarded(e)),
            ast::Expr::Unary(u) if u.op == ast::UnaryOp::Void => self.visit_discarded(&u.arg),
            ast::Expr::Bin(b)
                if matches!(b.op, ast::BinaryOp::LogicalAnd | ast::BinaryOp::LogicalOr) =>
            {
                b.left.visit_with(self);
                self.visit_discarded(&b.right);
            }
            ast::Expr::Call(c)
                if matches!(
                    builtin_method(c),
                    Some(("Object", "assign" | "defineProperty" | "defineProperties"))
                ) =>
            {
                self.visit_first_arg_stays(c);
            }
            e => e.visit_with(self),
        }
    }
    /// A call whose first argument is not handed on.
    fn visit_first_arg_stays(&mut self, c: &ast::CallExpr) {
        c.callee.visit_with(self);
        for (i, arg) in c.args.iter().enumerate() {
            if i == 0 && arg.spread.is_none() {
                self.holder_stays(&arg.expr);
            } else {
                arg.visit_with(self);
            }
        }
    }
    /// Is `c` `f.bind(..)` / `f.call(..)` / `f.apply(..)` on a built-in global
    /// function's value? It does not hand its `this` on: a function the
    /// program put there instead gets the global object as `this` from an
    /// ordinary call too.
    fn binds_global_function(&self, c: &ast::CallExpr) -> bool {
        let ast::Callee::Expr(callee) = &c.callee else {
            return false;
        };
        let ast::Expr::Member(m) = peel(callee) else {
            return false;
        };
        matches!(
            static_member_name(&m.prop).as_deref(),
            Some("bind" | "call" | "apply")
        ) && match peel(&m.obj) {
            ast::Expr::Ident(id) => {
                !self.bound.contains(id.sym.as_ref()) && is_global_function(id.sym.as_ref())
            }
            ast::Expr::Member(g) => {
                self.holder_of(&g.obj).as_deref() == Some(GLOBAL_HOLDER)
                    && static_member_name(&g.prop).is_some_and(|n| is_global_function(&n))
            }
            _ => false,
        }
    }
    /// Visit `e` unless it is a bare namespace identifier or holder.
    fn read_only(&mut self, e: &ast::Expr) {
        if let Some(key) = self.computed_global(e) {
            key.visit_with(self);
        } else if !Self::ns_ident(e) && self.holder_of(e).is_none() {
            e.visit_with(self);
        }
    }
}

impl Visit for EscapeScan<'_> {
    fn visit_expr(&mut self, e: &ast::Expr) {
        if let ast::Expr::Ident(id) = e {
            if is_builtin_namespace(id.sym.as_ref()) {
                self.out.insert(id.sym.to_string());
            }
        }
        // A namespace has its own escape entry (above).
        if matches!(e, ast::Expr::Ident(_) | ast::Expr::Member(_)) && !Self::ns_ident(e) {
            if let Some(h) = self.holder_of(e) {
                self.statics.insert(h);
            }
        }
        if let Some(key) = self.computed_global(e) {
            self.computed_global_escapes(&key.expr);
        }
        e.visit_children_with(self);
    }
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        // `const B = X`: an alias the scan follows, not a hand-on.
        if let (ast::Pat::Ident(_), Some(init)) = (&d.name, &d.init) {
            if self.holder_of(init).is_some() && !Self::ns_ident(init) {
                return;
            }
        }
        // `const { a, b: c } = X` reads members of `X`; the names it takes
        // from the global object are aliases ([`AliasCollector`]).
        if let (ast::Pat::Object(o), Some(init)) = (&d.name, &d.init) {
            let global = self.holder_of(init).as_deref() == Some(GLOBAL_HOLDER);
            if o.props.iter().all(|p| match destructured_name(p) {
                Some(_) => true,
                None => !global && !matches!(p, ast::ObjectPatProp::Rest(_)),
            }) && (!global || is_global_object(init))
            {
                d.name.visit_with(self);
                self.holder_stays(init);
                return;
            }
        }
        d.visit_children_with(self);
    }
    fn visit_expr_stmt(&mut self, s: &ast::ExprStmt) {
        self.visit_discarded(&s.expr);
    }
    fn visit_seq_expr(&mut self, s: &ast::SeqExpr) {
        if let Some((last, rest)) = s.exprs.split_last() {
            rest.iter().for_each(|e| self.visit_discarded(e));
            last.visit_with(self);
        }
    }
    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        // Their value is a boolean, the target only stored into.
        if matches!(
            builtin_method(c),
            Some(("Reflect", "set" | "defineProperty" | "deleteProperty"))
        ) && c.args.len() <= 3
            || self.binds_global_function(c)
        {
            self.visit_first_arg_stays(c);
        } else {
            c.visit_children_with(self);
        }
    }
    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        // `globalThis[k].abs = f` stores into it: handed on, also where the
        // member is only read.
        if let Some(key) = self.computed_global(&m.obj) {
            self.computed_global_escapes(&key.expr);
        }
        self.read_only(&m.obj);
        m.prop.visit_with(self);
    }
    fn visit_callee(&mut self, c: &ast::Callee) {
        match c {
            ast::Callee::Expr(e) => self.read_only(e),
            _ => c.visit_children_with(self),
        }
    }
    fn visit_new_expr(&mut self, n: &ast::NewExpr) {
        self.read_only(&n.callee);
        n.args.visit_with(self);
    }
    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        match u.op {
            ast::UnaryOp::TypeOf => self.read_only(&u.arg),
            ast::UnaryOp::Delete => self.target(&u.arg),
            _ => u.visit_children_with(self),
        }
    }
    fn visit_pat(&mut self, p: &ast::Pat) {
        match p {
            ast::Pat::Expr(e) => self.target(e),
            _ => p.visit_children_with(self),
        }
    }
    fn visit_simple_assign_target(&mut self, t: &ast::SimpleAssignTarget) {
        match stores::wrapped_target(t) {
            Some(e) => self.target(e),
            None => t.visit_children_with(self),
        }
    }
    fn visit_bin_expr(&mut self, b: &ast::BinExpr) {
        match b.op {
            ast::BinaryOp::InstanceOf => {
                b.left.visit_with(self);
                self.read_only(&b.right);
            }
            // A strict comparison only compares identities (ECMA-262 7.2.16
            // IsStrictlyEqual): no conversion runs, nothing receives the
            // namespace (Babel's `typeof` helper: `o.constructor === Symbol`).
            ast::BinaryOp::EqEqEq | ast::BinaryOp::NotEqEq => {
                self.read_only(&b.left);
                self.read_only(&b.right);
            }
            _ => b.visit_children_with(self),
        }
    }
    fn visit_prop(&mut self, p: &ast::Prop) {
        if let ast::Prop::Shorthand(id) = p {
            if is_builtin_namespace(id.sym.as_ref()) {
                self.out.insert(id.sym.to_string());
            }
            if let Some(h) = self.holder_of(&ast::Expr::Ident(id.clone())) {
                self.statics.insert(h);
            }
        }
        p.visit_children_with(self);
    }
}

thread_local! {
    /// The program-wide union, installed by the driver before each module's
    /// lowering and cleared after (rayon-safe: one copy per worker thread).
    static PATCHED: std::cell::RefCell<Option<Arc<PatchedBuiltins>>> =
        const { std::cell::RefCell::new(None) };
}

pub fn set_patched_builtins(set: Arc<PatchedBuiltins>) {
    PATCHED.with(|p| *p.borrow_mut() = if set.is_inert() { None } else { Some(set) });
}

pub fn clear_patched_builtins() {
    PATCHED.with(|p| *p.borrow_mut() = None);
}

fn with_set<R>(f: impl FnOnce(&PatchedBuiltins) -> R) -> Option<R> {
    PATCHED.with(|p| p.borrow().as_deref().map(f))
}

/// May a store the scan does not resolve reach `ns.member` or the global
/// binding `ns`: `ns` handed on as a value ([`namespace_escaped`]), or a store
/// of the name `member` or `ns` while the global object, or `ns` read off it,
/// is handed on ([`static_written_in`]: `const r = c ? o : globalThis;
/// r.Math.abs = f; r.Number = f`)?
fn namespace_handed_on(s: &PatchedBuiltins, ns: &str, member: &str) -> bool {
    namespace_escaped(s, ns) || static_written_in(s, ns, member) || global_written_in(s, ns)
}

/// May any code replace `ns.member` at run time: a program write to it or to
/// any member of `ns`, `ns` handed on as a value (code the scan cannot follow
/// may write into it), or a store into the global object under a non-static
/// key ([`namespace_call_guarded_by_scan`])? Dynamic code writes no namespace
/// member (owner rule 2026-11-29). Unlike [`namespace_member_patched`] the
/// handed-on namespace is not left to the facts lowering's pairs: this is for a
/// caller that needs `ns.member` to be the builtin on every path.
pub fn namespace_member_replaceable(ns: &str, member: &str) -> bool {
    with_set(|s| {
        s.contains(&(ns.to_string(), member.to_string()))
            || s.contains(&(ns.to_string(), ANY_MEMBER.to_string()))
            || namespace_handed_on(s, ns, member)
            || global_any_key_store(s)
    })
    .unwrap_or(false)
}

/// Was `ns.member` (for a builtin namespace `ns`) replaced by program code?
pub fn namespace_member_patched(ns: &str, member: &str) -> bool {
    lowered_namespace_call_form(ns, member) == NamespaceCallForm::Generic
}

fn static_written_in(s: &PatchedBuiltins, holder: &str, member: &str) -> bool {
    let has = |h: &str, m: &str| s.contains(&(static_key(h), m.to_string()));
    let escaped = |h: &str| s.contains(&(STATIC_ESCAPED.to_string(), h.to_string()));
    has(holder, member)
        || has(holder, ANY_MEMBER)
        || has(GLOBAL_HOLDER, ANY_MEMBER)
        || (escaped(holder) || escaped(GLOBAL_HOLDER) || has(holder, RUN_TIME_KEY))
            && named_anywhere(s, member)
        // The holder itself replaced through the global object.
        || (escaped(GLOBAL_HOLDER) || has(GLOBAL_HOLDER, RUN_TIME_KEY))
            && named_anywhere(s, holder)
}

fn global_written_in(s: &PatchedBuiltins, name: &str) -> bool {
    s.contains(&(static_key(GLOBAL_HOLDER), name.to_string()))
        || s.contains(&(static_key(GLOBAL_HOLDER), ANY_MEMBER.to_string()))
        || (s.contains(&(STATIC_ESCAPED.to_string(), GLOBAL_HOLDER.to_string()))
            || s.contains(&(static_key(GLOBAL_HOLDER), RUN_TIME_KEY.to_string())))
            && named_anywhere(s, name)
}

/// Does some store of the program name `member`, on whatever receiver?
fn named_anywhere(s: &PatchedBuiltins, member: &str) -> bool {
    s.static_unresolved.contains(member)
        || s.static_unresolved.contains(ANY_MEMBER)
        || s.static_named.contains(member)
}

/// A call lowering bound to the built-in member it names, without reading the
/// member off its holder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DirectCall {
    /// `X` of `X.m(..)`, `X.y` of `X.y.m(..)`; `None` for a global function.
    pub holder: Option<String>,
    pub member: String,
    /// The holder is an import, which the builtin-write scan does not resolve.
    pub imported: bool,
    /// The call is the intrinsic arm of a namespace pair: bound to the member
    /// only when no facts come and the scan picks that arm.
    pub paired: bool,
}

impl DirectCall {
    /// Is the call bound to the member under `s`? A pair is not while the
    /// facts are to pick its arm, nor when it stays a pair or takes the
    /// generic call ([`namespace_call_form`]).
    fn bound_in(&self, s: &PatchedBuiltins) -> bool {
        !self.paired
            || self.holder.as_ref().is_some_and(|h| {
                namespace_call_form(s, h, &self.member) == NamespaceCallForm::Direct
            })
    }

    /// Does the program write the member under a name the compiler reads?
    fn written_in(&self, s: &PatchedBuiltins) -> bool {
        match &self.holder {
            Some(_) if self.imported => named_anywhere(s, &self.member),
            Some(h) => static_written_in(s, h, &self.member),
            None => global_written_in(s, &self.member),
        }
    }
}

/// The direct calls of each lowered module, by source path. This is the one
/// source of what the compiler rewrites: the driver's re-lower test
/// ([`static_queries_flip`]), the run-time keys ([`unnamed_bound_members`]) and
/// the members the runtime guard refuses to replace ([`direct_members`]).
static DIRECT_CALLS: std::sync::Mutex<BTreeMap<String, BTreeSet<DirectCall>>> =
    std::sync::Mutex::new(BTreeMap::new());

/// The lowering of module `path` starts (again): its earlier calls are gone.
pub(crate) fn begin_direct_calls(path: &str) {
    if let Ok(mut calls) = DIRECT_CALLS.lock() {
        calls.remove(path);
    }
}

pub(crate) fn note_direct_call(path: &str, call: DirectCall) {
    if let Ok(mut calls) = DIRECT_CALLS.lock() {
        calls.entry(path.to_string()).or_default().insert(call);
    }
}

/// The recorded direct calls of module `path`.
#[cfg(test)]
pub(crate) fn direct_calls_of(path: &str) -> BTreeSet<DirectCall> {
    let calls = DIRECT_CALLS.lock().unwrap();
    calls.get(path).cloned().unwrap_or_default()
}

/// Does `set` turn a call some lowered module bound directly into a written
/// one? The driver then re-lowers, as for any other entry it grew by.
pub fn static_queries_flip(set: &PatchedBuiltins) -> bool {
    DIRECT_CALLS.lock().is_ok_and(|calls| {
        let mut calls = calls.values().flatten();
        calls.any(|c| !c.imported && !c.paired && c.written_in(set))
    })
}

/// The members some direct call is bound to, and the holders it reads them
/// from, that no store of the scanned source names. A store whose key
/// became such a constant only after the scan (an inlined parameter, a folded
/// import) is to the scan a store under a key it cannot read, so it keeps the
/// run-time check: `perry_transform::static_write_keys`. Empty when the guard
/// is off.
pub fn unnamed_bound_members(set: &PatchedBuiltins) -> BTreeSet<String> {
    if crate::builtin_write_flag::allowed() {
        return BTreeSet::new();
    }
    let Ok(calls) = DIRECT_CALLS.lock() else {
        return BTreeSet::new();
    };
    calls
        .values()
        .flatten()
        .filter(|c| c.bound_in(set))
        .flat_map(|c| c.holder.iter().chain([&c.member]))
        .filter(|m| !named_anywhere(set, m))
        .cloned()
        .collect()
}

/// The members the program calls directly and never writes by name, one
/// `holder.member` a line (`.member` for a global function): a store under a
/// run-time key that replaces one would be ignored by those calls, so the
/// runtime refuses it (`perry-runtime` `builtin_write_guard`). A member no
/// call is bound to is not listed: its store is made and used.
pub fn direct_members(set: &PatchedBuiltins) -> String {
    let Ok(calls) = DIRECT_CALLS.lock() else {
        return String::new();
    };
    let lines: BTreeSet<String> = calls
        .values()
        .flatten()
        .filter(|c| c.bound_in(set) && !c.written_in(set))
        .map(|c| format!("{}.{}\n", c.holder.as_deref().unwrap_or(""), c.member))
        .collect();
    lines.into_iter().collect()
}

/// STATICWRITE1: may program code have written member `member` of the free
/// global holder `holder` (`Buffer`, `URL`, `Uint8Array`, ...): a store to it
/// or to any member of it (or the holder replaced), or the holder (or the
/// global object) handed on as a value while the program stores that key (or
/// any key, with `--allow-computed-builtin-writes`) onto a receiver the scan
/// cannot resolve? A direct call
/// `holder.member(..)` then reads the property and calls the value.
pub fn static_member_written(holder: &str, member: &str) -> bool {
    with_set(|s| static_written_in(s, holder, member)).unwrap_or(false)
}

/// STATICWRITE1: may program code have stored the global binding `name`
/// (`globalThis.parseInt = f`, `P.parseInt = f` with `P = globalThis`, a bare
/// `parseInt = f`), or handed the global object on while it stores key `name`
/// onto a receiver the scan cannot resolve? An unknown-key store into the
/// global object never overwrites a builtin global (owner rule 2026-12-13), so
/// it does not count. A bare call `name(..)` then calls the binding's value.
pub fn global_binding_written(name: &str) -> bool {
    with_set(|s| global_written_in(s, name)).unwrap_or(false)
}

/// Does program code store the built-in constructor `name` on the global
/// object by that name? `new name(..)` then constructs the value of the global
/// (ECMA-262 13.3.5.1.1 step 2: GetValue of the constructor reference), of
/// which no built-in type is known. A store that may only reach it (a run-time
/// key, or the name on an object the scan does not resolve) does not count:
/// `new name(..)` does not see such a store.
pub fn global_constructor_written(name: &str) -> bool {
    let has = |s: &PatchedBuiltins, m: &str| s.contains(&(static_key(GLOBAL_HOLDER), m.into()));
    with_set(|s| has(s, name) || has(s, ANY_MEMBER)).unwrap_or(false)
}

/// `PERRY_STATIC_WRITE_REPORT` reason for a written call: `"written"` when
/// the program stores the member (or the binding) itself, `"escaped"` when
/// only the escaped-holder rule (holder or global object handed on + an
/// unresolved store of that key) sends it through the value.
pub fn static_write_reason(holder: Option<&str>, member: &str) -> &'static str {
    let direct = with_set(|s| match holder {
        Some(h) => {
            s.contains(&(static_key(h), member.to_string()))
                || s.contains(&(static_key(h), ANY_MEMBER.to_string()))
        }
        None => s.contains(&(static_key(GLOBAL_HOLDER), member.to_string())),
    })
    .unwrap_or(false);
    if direct {
        "written"
    } else {
        "escaped"
    }
}

/// NXCALL3: may the program replace member path `path` of node-core module
/// `module` (the lowering's module name: `"path"`, `"node:fs"`,
/// `"process.namespace"`) or a namespace on the way to it? A direct native
/// call of it then lowers as the generic member get plus call.
pub fn node_member_patched(module: &str, path: &[&str]) -> bool {
    with_set(|s| node_ns::member_patched(s, module, path)).unwrap_or(false)
}

/// The recorded program write behind [`node_member_patched`] (for
/// `PERRY_NODE_NS_REPORT`).
pub fn node_member_patch_entry(module: &str, path: &[&str]) -> Option<(String, String)> {
    with_set(|s| node_ns::patch_entry(s, module, path)).flatten()
}

/// May the program rebind the global function `name` ([`GLOBAL_FUNCTIONS`])?
/// True for a program store to that key of the global object, a store into the
/// global object under a non-static key ([`GLOBAL_ANY_KEY`]), or dynamic code
/// that reaches the global scope. A bare call then reads the binding off the
/// global object; otherwise it binds the runtime entry directly.
pub fn global_function_patched(name: &str) -> bool {
    is_global_function(name)
        && with_set(|s| {
            s.contains(&(GLOBAL_FUNCTION.to_string(), name.to_string()))
                || global_any_key_store(s)
                || s.dynamic_code_reach.rebinds_global_functions()
        })
        .unwrap_or(false)
}

/// May something the scan cannot name replace a builtin namespace binding: a
/// program store into the global object under a non-static key
/// ([`GLOBAL_ANY_KEY`])? Then a direct namespace call is guarded
/// ([`NamespaceCallForm::Guarded`]) also with no facts to come.
pub fn namespace_call_guarded_by_scan() -> bool {
    with_set(global_any_key_store).unwrap_or(false)
}

/// Was a method named `member` written onto the prototype of a builtin whose
/// instance methods are dispatched by name (#11394)? Deliberately not keyed by
/// the receiver's kind: a call site rarely proves it, and the runtime entry it
/// selects consults the actual receiver.
pub fn prototype_method_patched(member: &str) -> bool {
    with_set(|s| {
        s.iter()
            .any(|(ns, m)| ns.ends_with(PROTOTYPE_SUFFIX) && (m == member || m == ANY_MEMBER))
    })
    .unwrap_or(false)
}

/// The scanner's pseudo-namespace for array-iteration facts.
const ARRAY_ITERATION: &str = "$ArrayIteration";
/// Reported by [`patched_prototype_methods`]: a write may reach a
/// `Symbol.iterator` member (or re-parent an array).
pub const ARRAY_ITERATOR_WRITABLE: &str = "$array_iterator_writable";
/// Array elements may receive non-default property descriptors.
pub const ARRAY_ELEMENT_DESCRIPTORS: &str = "$array_element_descriptors";
/// Reported by [`patched_prototype_methods`]: `%ArrayIteratorPrototype%` may
/// be named, so its `next` may be replaced.
pub const ARRAY_ITERATOR_PROTO_REACHABLE: &str = "$array_iterator_proto_reachable";

/// The method names [`prototype_method_patched`] answers for, as the sorted
/// list codegen is handed ([`ANY_MEMBER`] when a write's key was dynamic).
pub fn patched_prototype_methods(set: &PatchedBuiltins) -> Vec<String> {
    let names: BTreeSet<&str> = set
        .iter()
        .filter(|(ns, _)| ns.ends_with(PROTOTYPE_SUFFIX))
        .map(|(_, m)| m.as_str())
        .collect();
    let mut names: Vec<String> = names.into_iter().map(str::to_string).collect();
    if set.contains(&(ARRAY_ITERATION.into(), "write".into())) {
        names.push(ARRAY_ITERATOR_WRITABLE.into());
    }
    if set.contains(&(ARRAY_ITERATION.into(), "elements".into())) {
        names.push(ARRAY_ELEMENT_DESCRIPTORS.into());
    }
    if set.contains(&(ARRAY_ITERATION.into(), "proto".into())) {
        names.push(ARRAY_ITERATOR_PROTO_REACHABLE.into());
    }
    names
}

#[cfg(test)]
#[path = "patched_builtins_tests.rs"]
mod tests;
