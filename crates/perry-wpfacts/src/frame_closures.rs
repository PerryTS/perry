//! FRAMECL S0 (gcaudit/DESIGN_frame_closures.md §2-§3): which closure
//! literals passed as a call argument the whole program proves "not
//! retained", so their birth could live in the creating frame.
//!
//! The rule is the one parameter-fate rule (`perry_transform::effects`,
//! `Fates`), solved once over every module (one unit per module, keys
//! `fn_key(module, id)`), with the call targets this solve proved:
//!
//! - `f(..)` of a function declaration of the module: that body;
//! - `f(..)` of a named import of another program module's exported function
//!   declaration (`imported_functions`): that body;
//! - `o.k(..)`: every record of the site is `T0Mono` / `T0Set` over bodies
//!   with a HIR identity, no ⊤ receiver, no primitive receiver but
//!   `undefined` / `null` (whose call throws before any argument is used);
//! - `o.k(..)` and a folded node (`perry_hir::folded_call`) whose site is an
//!   Array member but for `null` / `undefined` receivers, which throw at the
//!   member read before any argument is evaluated
//!   (`method_sites::ARRAY_MEMBER_OR_NULLISH`, the `NativeMember` verdict
//!   over the Array family): the realm's `Array.prototype.<k>`.
//!
//! A realm built-in's fates are its declaration's (`#[realm(.., effects)]`
//! at the runtime's definition, no list here): argument `i` is dropped iff
//! every effect that names it is a `calls` whose callee is exactly `arg(i)`,
//! not `host`, not `construct`, no `if_callable`; `open` keeps everything;
//! an undeclared built-in has no fates (unknown code keeps). A position is
//! named by `arg(i)`, by `rest(n)` for `n <= i`, by `last_arg`, by a
//! `field_arg(i)` step, or by `fresh_by_tag(arg = i)`; the walk is over the
//! effect's operand types, and an operand kind that can hold an argument
//! without naming it (`bound`, `native(..)`, `unknown`, an accessor of a
//! fresh object) names every position.
//!
//! The literal itself is excluded when its birth could outlive the call by
//! its own means: async or generator, `arguments`, a box capture (a mutated
//! captured binding), more than 8 captures, and a creating body that
//! suspends. A self-referencing named function expression is lowered as an
//! IIFE wrapper, so it is no literal argument here.
//!
//! Codegen reads the verdicts (`ElisionFacts::frame_closures`) and births a
//! `frame` literal in the creating frame (`perry-codegen`
//! `expr::closure::frame_birth`): a plain slot when its captures hold no
//! pointer (S1), else the function's root record (S2); the check builds birth it on
//! the heap and claim its death after the call; `PERRY_LIFE_CENSUS` reports
//! it.

use crate::model::prim;
use crate::pts::{FxHashMap, FxHashSet};
use crate::{ProgramFacts, Verdict};
use perry_hir::folded_call::{folded_call, receiver_site, FoldedCall, Site};
use perry_hir::realm_manifest::{
    RealmCloneOf, RealmEffect, RealmFormatArgs, RealmFreshField, RealmOperand, RealmSlot,
    RealmSlotRoot, RealmSlotStep,
};
use perry_hir::{Expr, Module, Stmt};
use perry_transform::effects::{
    fn_key, key_unit, FateProof, Fates, FnFates, FnKey, ParamFate, Proof, Unit,
};

/// The unit of the realm's built-ins.
const NATIVE_UNIT: u32 = u32::MAX;
/// Positions a declaration is read for one by one; the rest share the fate
/// of this one.
const POSITIONS: usize = 16;
/// LIFE-DF §6: the most captures a frame closure holds.
const MAX_CAPTURES: usize = 8;

/// One closure literal that is an argument of a call: its module, its HIR
/// id, `frame` or `heap:<why>`, and the call's targets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameClosure {
    pub module: u32,
    pub func_id: u32,
    pub verdict: String,
    pub targets: String,
}

/// The whole-program verdicts, with the solve's wall time.
#[derive(Clone, Debug, Default)]
pub struct FrameClosures {
    pub sites: Vec<FrameClosure>,
    pub ms: f64,
}

/// The argument positions a declaration holds: one entry per position below
/// `POSITIONS`, and the last for every position from `POSITIONS` on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held([bool; POSITIONS + 1]);

impl Held {
    fn none() -> Self {
        Held([false; POSITIONS + 1])
    }
    fn all(&mut self) {
        self.0 = [true; POSITIONS + 1];
    }
    fn arg(&mut self, i: u8) {
        self.0[(i as usize).min(POSITIONS)] = true;
    }
    fn from(&mut self, n: u8) {
        for h in &mut self.0[(n as usize).min(POSITIONS)..] {
            *h = true;
        }
    }

    /// A slot names the positions of its root, and of every `field_arg(i)`
    /// step (a key made of argument `i`).
    fn slot(&mut self, s: &RealmSlot) {
        match s.root {
            RealmSlotRoot::Arg(i) => self.arg(i),
            RealmSlotRoot::Rest(n) => self.from(n),
            RealmSlotRoot::LastArg => self.all(),
            // Not an argument position: the receiver, the call's own
            // results, the function value called, a realm native, a pool
            // (which holds only what a `stores` naming its source put there).
            RealmSlotRoot::This
            | RealmSlotRoot::Result
            | RealmSlotRoot::Returned(_)
            | RealmSlotRoot::Thrown(_)
            | RealmSlotRoot::Callee
            | RealmSlotRoot::Native(_)
            | RealmSlotRoot::Pool(_) => {}
            // The value of the N-th `get_once` of this invocation: what its
            // slot read, which that effect already names (`effect`).
            RealmSlotRoot::Local(_) => {}
        }
        for step in s.steps.iter() {
            match step {
                RealmSlotStep::FieldArg(i) => self.arg(*i),
                RealmSlotStep::Elems
                | RealmSlotStep::Got
                | RealmSlotStep::Iterated
                | RealmSlotStep::OwnValues
                | RealmSlotStep::StrKey
                | RealmSlotStep::Field(_)
                | RealmSlotStep::FieldSymbol(_)
                | RealmSlotStep::Internal(_)
                | RealmSlotStep::Proto => {}
            }
        }
    }

    /// An operand names the positions of the slots in it. An operand kind
    /// that can hold an argument without naming it names every position.
    fn operand(&mut self, o: &RealmOperand) {
        match o {
            RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Integer(_)
            | RealmOperand::Json
            | RealmOperand::Namespace(_)
            | RealmOperand::Global
            | RealmOperand::Never
            | RealmOperand::RuntimeError
            | RealmOperand::Clone(RealmCloneOf::Any(_)) => {}
            RealmOperand::Slot(s) | RealmOperand::Spread(s) => self.slot(s),
            // An array literal of the declaration holds its items.
            RealmOperand::Array { items, .. } => items.iter().for_each(|i| self.operand(i)),
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => self.slot(s),
            RealmOperand::Is { slot, .. } => self.slot(slot),
            RealmOperand::FreshByTag { arg, .. } => self.arg(*arg),
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => {
                elems.iter().for_each(|e| self.operand(e));
                for f in fields.iter() {
                    match f {
                        RealmFreshField::Data(d) => self.operand(&d.value),
                        // Natives the body makes for the object: a closure
                        // the runtime made may capture what the call got.
                        RealmFreshField::Accessor { .. } => self.all(),
                    }
                }
                slots.iter().for_each(|f| self.operand(&f.value));
            }
            RealmOperand::Promise { value, reject } => {
                value
                    .iter()
                    .chain(reject.iter())
                    .for_each(|v| self.operand(v));
            }
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                self.slot(of);
                args.iter().for_each(|a| self.operand(a));
                elems.iter().for_each(|e| self.slot(e));
            }
            RealmOperand::Interned { fields, .. } => {
                // The key is argument 0 (its ToString); named, stricter.
                self.arg(0);
                fields.iter().for_each(|f| self.operand(&f.value));
            }
            RealmOperand::Union(xs) | RealmOperand::Or(xs) => {
                xs.iter().for_each(|x| self.operand(x))
            }
            // BoundFunctionCreate holds the receiver, `arg(0)` and `rest(1)`
            // without naming them; a host function value the body makes may
            // capture what the call got; unknown code's value may be any
            // value it was handed.
            RealmOperand::Bound | RealmOperand::Native(_) | RealmOperand::Unknown => self.all(),
        }
    }

    /// An effect names the positions of its operands, but the callee of a
    /// plain synchronous call of an argument (`calls(arg(i), ..)`, not
    /// `host`, not `construct`, no `if_callable`), which only calls it.
    fn effect(&mut self, e: &RealmEffect) {
        match e {
            RealmEffect::Open => self.all(),
            RealmEffect::Calls {
                callee,
                this,
                args,
                host,
                if_callable,
                construct,
            } => {
                let plain = !*host
                    && if_callable.is_none()
                    && !*construct
                    && callee.steps.is_empty()
                    && matches!(callee.root, RealmSlotRoot::Arg(_));
                if !plain {
                    self.slot(callee);
                }
                self.operand(this);
                args.iter().for_each(|a| self.operand(a));
            }
            RealmEffect::Reads(slots) => slots.iter().for_each(|s| self.slot(s)),
            RealmEffect::UtilFormat(RealmFormatArgs::Rest(n)) => self.from(*n),
            RealmEffect::Coerce { slot, .. }
            | RealmEffect::Escapes(slot)
            | RealmEffect::AsyncResource(slot)
            | RealmEffect::StoresBytes(slot)
            | RealmEffect::Detaches(slot)
            | RealmEffect::TransferList(slot)
            | RealmEffect::Identity(slot) => self.slot(slot),
            RealmEffect::Stores { src, dst, .. } => {
                self.operand(src);
                self.slot(dst);
            }
            RealmEffect::SetsProto { obj, proto } => {
                self.slot(obj);
                self.slot(proto);
            }
            RealmEffect::Returns(o) | RealmEffect::Throws(o) => self.operand(o),
            RealmEffect::StoresFresh => {}
            // A bound read, a comparison (`greater_than` runs ToPrimitive,
            // which calls the operand's methods) and a numeric step use the
            // slot's value: they name it, as `reads` and `coerce` do.
            RealmEffect::GetOnce(slot)
            | RealmEffect::IsInteger { slot, .. }
            | RealmEffect::NumericStep { slot, .. } => self.slot(slot),
            RealmEffect::SameObject { left, right }
            | RealmEffect::StrictEqual { left, right }
            | RealmEffect::GreaterThan { left, right } => {
                self.slot(left);
                self.slot(right);
            }
            RealmEffect::Bind(o) | RealmEffect::Yield(o) => self.operand(o),
            // Nested effects name what they name; `when`'s local is a
            // `get_once` value, named by that effect.
            RealmEffect::Choose(effects) | RealmEffect::When { effects, .. } => {
                effects.iter().for_each(|e| self.effect(e))
            }
        }
    }
}

/// The fates a realm declaration gives its arguments: a position is dropped
/// iff no effect names it but as the callee of a plain call.
fn declared_fates(effects: &[RealmEffect]) -> FnFates {
    let mut held = Held::none();
    effects.iter().for_each(|e| held.effect(e));
    let fate = |h: bool| {
        if h {
            ParamFate::KEPT
        } else {
            ParamFate::DROPPED
        }
    };
    FnFates::declared(
        held.0[..POSITIONS].iter().map(|h| fate(*h)).collect(),
        ParamFate::KEPT,
        fate(held.0[POSITIONS]),
    )
}

/// The call targets this solve proved, per site.
struct WpProof<'a> {
    /// (module, callee read offset, key): the bodies, `None` when a record
    /// of the site proves less.
    member: FxHashMap<(u32, u32, &'a str), Option<Vec<FnKey>>>,
    /// (module, site, method) of the Array-member sites.
    array_member: FxHashSet<(u32, Site, &'a str)>,
    /// Declared realm built-ins by name.
    natives: FxHashMap<&'static str, FnKey>,
    /// (module, local name) of a named import whose binding is a function
    /// declaration another module of the program exports under that name.
    imported: FxHashMap<(u32, &'a str), FnKey>,
}

impl<'a> WpProof<'a> {
    fn new(pf: &'a ProgramFacts, units: &[(u32, &'a Module)]) -> Self {
        let mut member: FxHashMap<(u32, u32, &str), Option<Vec<FnKey>>> = FxHashMap::default();
        for s in pf.sites.iter().filter(|s| s.is_call) {
            let proved = matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set)
                && !s.top
                && s.receiver_prims & !(prim::NULL | prim::UNDEF) == 0
                && !s.target_fns.is_empty()
                && s.target_fns.len() == s.targets.len();
            let these = proved.then(|| {
                s.target_fns
                    .iter()
                    .map(|&(m, f)| fn_key(m, f))
                    .collect::<Vec<_>>()
            });
            let e = member
                .entry((s.module, s.byte_offset, s.key.as_str()))
                .or_insert_with(|| Some(Vec::new()));
            match (e.as_mut(), these) {
                (Some(v), Some(t)) => {
                    v.extend(t);
                    v.sort_unstable();
                    v.dedup();
                }
                _ => *e = None,
            }
        }
        let mut array_member = FxHashSet::default();
        for (mi, mb) in pf.bindings.iter().enumerate() {
            for (site, key, flags) in &mb.method_sites {
                if flags & crate::method_sites::ARRAY_MEMBER_OR_NULLISH != 0 {
                    array_member.insert((mi as u32, *site, key.as_str()));
                }
            }
        }
        let natives = crate::native_effects::realm()
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.effects.is_empty())
            .map(|(i, e)| (e.name, fn_key(NATIVE_UNIT, i as u32)))
            .collect();
        WpProof {
            member,
            array_member,
            natives,
            imported: imported_functions(pf, units),
        }
    }

    fn array_native(&self, unit: u32, site: Site, method: &str) -> Option<(Vec<FnKey>, Proof)> {
        if !self.array_member.contains(&(unit, site, method)) {
            return None;
        }
        let k = *self
            .natives
            .get(format!("Array.prototype.{method}").as_str())?;
        Some((vec![k], Proof::Proven))
    }
}

impl FateProof for WpProof<'_> {
    fn read(&self, _: FnKey, _: &Expr, _: &str, _: u32) -> Option<Proof> {
        None
    }
    fn store(&self, _: FnKey, _: &str) -> Option<Proof> {
        None
    }
    fn targets(&self, func: FnKey, callee: &Expr) -> Option<(Vec<FnKey>, Proof)> {
        let unit = key_unit(func);
        match callee {
            Expr::FuncRef(id) => Some((vec![fn_key(unit, *id)], Proof::Proven)),
            Expr::ExternFuncRef { name, .. } => self
                .imported
                .get(&(unit, name.as_str()))
                .map(|&k| (vec![k], Proof::Proven)),
            Expr::PropertyGet {
                byte_offset,
                property,
                ..
            } if *byte_offset != 0 => {
                if let Some(t) = self.array_native(unit, Site::Callee(*byte_offset), property) {
                    return Some(t);
                }
                self.member
                    .get(&(unit, *byte_offset, property.as_str()))?
                    .clone()
                    .map(|v| (v, Proof::Proven))
            }
            _ => None,
        }
    }
    fn folded(&self, func: FnKey, call: &FoldedCall<'_>) -> Option<(Vec<FnKey>, Proof)> {
        let site = receiver_site(&call.receiver)?;
        self.array_native(key_unit(func), site, call.method)
    }
}

/// `f(..)` where `f` is a named import (`import { f } from "./m"`): codegen
/// calls the exporting module's declaration directly
/// (`perry_fn_<prefix>__<name>`, `lower_call::extern_func`), so its target is
/// that body when the source module is a program module that declares exactly
/// one function `f` and exports it under the imported name
/// (`export function f` / `export { f }`). A re-export, a default or
/// namespace import, a renamed import, a type-only, dynamic, deferred or
/// native import resolves nothing here (no target: the argument keeps).
fn imported_functions<'a>(
    pf: &ProgramFacts,
    units: &[(u32, &'a Module)],
) -> FxHashMap<(u32, &'a str), FnKey> {
    let by_unit: FxHashMap<u32, &Module> = units.iter().copied().collect();
    let mut out = FxHashMap::default();
    for &(unit, m) in units {
        for imp in &m.imports {
            if imp.type_only
                || imp.runtime_erased
                || imp.is_dynamic
                || imp.is_deferred
                || imp.has_native_value_bindings()
            {
                continue;
            }
            let Some(source) = imp
                .resolved_path
                .as_deref()
                .and_then(|p| pf.module_paths.iter().position(|q| q == p))
                .and_then(|at| by_unit.get(&(at as u32)).map(|m| (at as u32, *m)))
            else {
                continue;
            };
            for spec in &imp.specifiers {
                let perry_hir::ImportSpecifier::Named { imported, local } = spec else {
                    continue;
                };
                if imported != local {
                    continue;
                }
                if let Some(k) = exported_function(source, imported) {
                    out.insert((unit, local.as_str()), k);
                }
            }
        }
    }
    out
}

/// The function declaration module `m` (unit `at`) exports as `name`.
fn exported_function((at, m): (u32, &Module), name: &str) -> Option<FnKey> {
    let local = m.exports.iter().find_map(|e| match e {
        perry_hir::Export::Named { local, exported } if exported == name => Some(local),
        _ => None,
    })?;
    let mut declared = m.functions.iter().filter(|f| &f.name == local);
    let f = declared.next()?;
    (declared.next().is_none() && !f.is_async && !f.is_generator).then(|| fn_key(at, f.id))
}

/// Solve the fates of the whole program and judge every closure literal
/// passed as an argument. `modules` as `compute_with` takes them.
pub fn solve(pf: &ProgramFacts, modules: &[(String, &Module)]) -> FrameClosures {
    let started = std::time::Instant::now();
    let units: Vec<(u32, &Module)> = modules
        .iter()
        .filter_map(|(p, m)| {
            let at = pf.module_paths.iter().position(|q| q == p)?;
            Some((at as u32, *m))
        })
        .collect();
    let proof = WpProof::new(pf, &units);
    let solve_units: Vec<Unit<'_>> = units
        .iter()
        .map(|&(unit, m)| Unit {
            unit,
            functions: m.functions.iter().collect(),
            classes: m.classes.iter().collect(),
        })
        .collect();
    let seeds = crate::native_effects::realm()
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.effects.is_empty())
        .map(|(i, e)| (fn_key(NATIVE_UNIT, i as u32), declared_fates(&e.effects)))
        .collect();
    let fates = Fates::compute_units(&solve_units, &proof, seeds);
    let names: FxHashMap<FnKey, &str> = proof.natives.iter().map(|(n, k)| (*k, *n)).collect();
    // The negative control names a program callee by its own name.
    let mut fn_names: FxHashMap<FnKey, &str> = FxHashMap::default();
    if sabotage().is_some() {
        for &(unit, m) in &units {
            for f in &m.functions {
                fn_names.insert(fn_key(unit, f.id), f.name.as_str());
            }
            for c in &m.classes {
                for f in c
                    .constructor
                    .iter()
                    .chain(&c.methods)
                    .chain(&c.static_methods)
                {
                    fn_names.insert(fn_key(unit, f.id), f.name.as_str());
                }
            }
        }
    }
    let mut sites = Vec::new();
    for &(unit, m) in &units {
        let mut j = Judge {
            unit,
            proof: &proof,
            fates: &fates,
            names: &names,
            fn_names: &fn_names,
            out: &mut sites,
        };
        j.stmts(&m.init, false);
        for f in &m.functions {
            j.stmts(&f.body, f.is_async || f.is_generator);
        }
        for c in &m.classes {
            for f in c
                .constructor
                .iter()
                .chain(&c.methods)
                .chain(&c.static_methods)
            {
                j.stmts(&f.body, f.is_async || f.is_generator);
            }
            for (_, f) in c.getters.iter().chain(&c.setters) {
                j.stmts(&f.body, false);
            }
        }
    }
    sites.sort_by(|a, b| (a.module, a.func_id).cmp(&(b.module, b.func_id)));
    sites.dedup_by(|a, b| (a.module, a.func_id) == (b.module, b.func_id));
    FrameClosures {
        sites,
        ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

struct Judge<'a, 'o> {
    unit: u32,
    proof: &'a WpProof<'a>,
    fates: &'a Fates,
    names: &'a FxHashMap<FnKey, &'static str>,
    fn_names: &'a FxHashMap<FnKey, &'a str>,
    out: &'o mut Vec<FrameClosure>,
}

impl Judge<'_, '_> {
    fn stmts(&mut self, body: &[Stmt], suspends: bool) {
        for s in body {
            perry_hir::walker::stmt_any_expr(s, &mut |e| {
                self.expr(e, suspends);
                false
            });
        }
    }

    fn expr(&mut self, e: &Expr, suspends: bool) {
        let here = fn_key(self.unit, 0);
        match e {
            Expr::Call { callee, args, .. } => {
                let t = self.proof.targets(here, callee);
                for (i, a) in args.iter().enumerate() {
                    self.argument(a, i, t.as_ref(), suspends);
                }
            }
            Expr::New {
                class_name, args, ..
            } => {
                for (i, a) in args.iter().enumerate() {
                    if let Expr::Closure { func_id, .. } = a {
                        let f = self.fates.construction_arg(self.unit, class_name, i);
                        let verdict = self.literal(a, suspends).unwrap_or_else(|| verdict_of(f));
                        self.push(*func_id, verdict, format!("new:{class_name}"));
                    }
                }
            }
            _ => {
                if let Some(call) = folded_call(e) {
                    let t = self.proof.folded(here, &call);
                    for (i, a) in call.args.iter().enumerate() {
                        self.argument(a, i, t.as_ref(), suspends);
                    }
                }
            }
        }
        if let Expr::Closure {
            body,
            is_async,
            is_generator,
            ..
        } = e
        {
            self.stmts(body, *is_async || *is_generator);
        }
        let mut kids: Vec<&Expr> = Vec::new();
        perry_hir::walker::walk_expr_children(e, &mut |c| kids.push(c));
        for c in kids {
            self.expr(c, suspends);
        }
    }

    fn argument(&mut self, a: &Expr, i: usize, t: Option<&(Vec<FnKey>, Proof)>, suspends: bool) {
        let Expr::Closure { func_id, .. } = a else {
            return;
        };
        let targets = match t {
            Some((ts, _)) => ts
                .iter()
                .map(|k| match self.names.get(k) {
                    Some(n) => format!("native:{n}"),
                    None => format!("fn:{}#{}", key_unit(*k), *k as u32),
                })
                .collect::<Vec<_>>()
                .join(","),
            None => "unresolved".to_string(),
        };
        // Every target this proof names is proven (`Proof::Proven`).
        let verdict = self.literal(a, suspends).unwrap_or_else(|| match t {
            None => "heap:callee-unresolved".to_string(),
            Some((ts, _)) if self.sabotaged(ts, i) => "frame".to_string(),
            Some((ts, _)) => verdict_of(self.fates.call_arg(ts, i)),
        });
        self.push(*func_id, verdict, targets);
    }

    /// The negative control `PERRY_FACTS_SABOTAGE=fate:<callee>#<i>`:
    /// argument `i` of a call some target of which is named `<callee>` (a
    /// program function or method, or a realm built-in's path) reads as
    /// dropped. The check build must then trap at the site (FRAMECL §5).
    fn sabotaged(&self, targets: &[FnKey], i: usize) -> bool {
        let Some((name, at)) = sabotage() else {
            return false;
        };
        *at == i
            && targets.iter().any(|k| {
                self.fn_names.get(k).is_some_and(|n| n == name)
                    || self.names.get(k).is_some_and(|n| n == name)
            })
    }

    /// The literal's own exclusions (§1.1), `None` when it has none.
    fn literal(&self, a: &Expr, suspends: bool) -> Option<String> {
        let Expr::Closure {
            is_async,
            is_generator,
            params,
            captures,
            mutable_captures,
            ..
        } = a
        else {
            return Some("heap:not-a-literal".into());
        };
        let verdict = if suspends {
            "heap:creator-suspends"
        } else if *is_async {
            "heap:async-literal"
        } else if *is_generator {
            "heap:generator-literal"
        } else if params.iter().any(|p| p.arguments_object.is_some()) {
            "heap:arguments"
        } else if !mutable_captures.is_empty() {
            "heap:box-capture"
        } else if captures.len() > MAX_CAPTURES {
            "heap:captures>8"
        } else {
            return None;
        };
        Some(verdict.into())
    }

    fn push(&mut self, func_id: u32, verdict: String, targets: String) {
        self.out.push(FrameClosure {
            module: self.unit,
            func_id,
            verdict,
            targets,
        });
    }
}

/// `PERRY_FACTS_SABOTAGE=fate:<callee>#<i>` (the census's negative control,
/// `life_claims`): (callee name, argument index).
fn sabotage() -> Option<&'static (String, usize)> {
    static S: std::sync::OnceLock<Option<(String, usize)>> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let s = std::env::var("PERRY_FACTS_SABOTAGE").ok()?;
        let (name, i) = s.strip_prefix("fate:")?.rsplit_once('#')?;
        Some((name.to_string(), i.parse().ok()?))
    })
    .as_ref()
}

fn verdict_of(f: ParamFate) -> String {
    if f.proven_dropped() {
        return "frame".into();
    }
    match f.why {
        Some(w) => format!("heap:{:?}:{w}", f.fate),
        None => format!("heap:{:?}", f.fate),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fate_at(name: &str, i: usize) -> ParamFate {
        let e = crate::native_effects::realm()
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name} is a realm native"));
        declared_fates(&e.effects).arg(i)
    }

    /// The array callbacks drop their callback (only `calls(arg(0), ..)`);
    /// `thisArg` (`this = arg(1)`) is kept.
    #[test]
    fn array_callbacks_drop_their_callback() {
        for m in ["forEach", "map", "filter", "some", "every", "find"] {
            let n = format!("Array.prototype.{m}");
            assert!(fate_at(&n, 0).proven_dropped(), "{n}");
            assert!(!fate_at(&n, 1).proven_dropped(), "{n} thisArg");
        }
    }

    /// `push` stores its arguments; `bind` returns a function holding its
    /// target and arguments; `Promise.prototype.then` keeps its reactions.
    #[test]
    fn keepers_keep() {
        assert!(!fate_at("Array.prototype.push", 0).proven_dropped());
        for n in ["Function.prototype.bind", "Promise.prototype.then"] {
            if crate::native_effects::realm()
                .iter()
                .any(|e| e.name == n && !e.effects.is_empty())
            {
                assert!(!fate_at(n, 0).proven_dropped(), "{n}");
            }
        }
    }

    fn held(effects: &[RealmEffect]) -> Held {
        let mut h = Held::none();
        effects.iter().for_each(|e| h.effect(e));
        h
    }
    fn slot(root: RealmSlotRoot) -> RealmSlot {
        RealmSlot {
            root,
            steps: std::borrow::Cow::Borrowed(&[]),
        }
    }
    fn call(callee: RealmSlotRoot, args: Vec<RealmOperand>, host: bool) -> RealmEffect {
        RealmEffect::Calls {
            callee: slot(callee),
            this: RealmOperand::Prim(std::borrow::Cow::Borrowed(&[])),
            args: args.into(),
            host,
            if_callable: None,
            construct: false,
        }
    }

    #[test]
    fn positions_by_shape() {
        let h = held(&[RealmEffect::Returns(RealmOperand::Slot(slot(
            RealmSlotRoot::Arg(1),
        )))]);
        assert!(h.0[1] && !h.0[0] && !h.0[POSITIONS]);
        let h = held(&[RealmEffect::Reads(
            vec![slot(RealmSlotRoot::Rest(1))].into(),
        )]);
        assert!(!h.0[0] && h.0[3] && h.0[POSITIONS]);
        // The plain callee is only called; a host callee is kept.
        let h = held(&[call(RealmSlotRoot::Arg(0), vec![], false)]);
        assert_eq!(h, Held::none());
        let h = held(&[call(RealmSlotRoot::Arg(0), vec![], true)]);
        assert!(h.0[0] && !h.0[1]);
        // Implicit holders name every position.
        let h = held(&[call(
            RealmSlotRoot::Arg(0),
            vec![RealmOperand::Slot(slot(RealmSlotRoot::LastArg))],
            false,
        )]);
        assert!(h.0.iter().all(|x| *x));
        for o in [
            RealmOperand::Bound,
            RealmOperand::Unknown,
            RealmOperand::Native("f".into()),
        ] {
            assert!(held(&[RealmEffect::Returns(o)]).0.iter().all(|x| *x));
        }
    }
}
