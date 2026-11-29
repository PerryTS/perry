//! Function summaries (design 2026-10-19-CW, two layers).
//!
//! A function's parameter-derived nodes (its slice `D`) are the function's
//! effect over its interface terms. After generation, every summarizable
//! function gets one summary: the constraints that touch `D`, with `D`
//! nodes as slots. Each binding instantiates the summary over fresh slot
//! nodes (effect layer), so callers never merge through the shared
//! parameter nodes. The shared body stays as the observation layer: the
//! `D` nodes are marked `obs`, receive every call's arguments, and only
//! run read rules (read-site facts), never effects.
//!
//! The batch planner chooses slices, capture ownership and refusals over
//! the whole model. The body encoder receives those choices through an
//! adapter; moving encoding does not make the planner body-local.
use crate::delta::Tokens;
use crate::model::*;
use crate::pts::{FxHashMap, FxHashSet};
use std::rc::Rc;

pub(crate) mod body;
mod build;
#[cfg(test)]
pub(crate) mod packet;
use build::build_summaries;

/// A summary term: a slot index with this bit, else an absolute node.
pub const SLOT: u32 = 1 << 31;
/// A call template reference inside a summary's constraints.
pub const CALL: u32 = 1 << 31;
/// The birth context of an object no program site is behind (a literal
/// born in a context-free instance, a birth of a call the solver made for
/// no site): one token per template. Birth context ids count down from it.
pub const BORN: CallId = NO_CTX - 1;
/// The layout of no object receiver (a primitive, `undefined`, a function
/// without a `this` term).
pub const LAY_NONE: u32 = 0;
/// The lexical context of a per-site run: a kind-0 instance's program site,
/// a kind-7 instance's call site (rule C). What the run births is per
/// (birth site, that site) (`made_ctx`).
pub(crate) const LAY_SITE: u32 = 5 << 28;
/// The lexical context of a kind-5 instance: the object it constructs.
const LAY_BIRTH: u32 = 6 << 28;
/// The lexical context of a method instance on one object: the receiver
/// token (`recv_lay`), the kind `layout_of` gives one-value tokens.
const LAY_TOK: u32 = 4 << 28;
const LAY_MASK: u32 = (1 << 28) - 1;

/// What made a maker-context birth (`SumState::made`): an object (its
/// construction, or with `true` a method of it), or a per-site run, the
/// program or call site whose instance births it (`LAY_SITE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Maker {
    Obj(Tok, bool),
    Site(CallId),
    /// No maker object: a run keyed by a value (`Inst::vc`), the run's
    /// own lexical context.
    Val,
}
/// No value chain: the lexical context is the layout's alone (`Inst::vc`).
pub const NO_VC: u32 = u32::MAX;
/// `Model::solver_call_keyed` makers.
pub const MK_BOUND_CALL: u8 = 1;
pub const MK_BOUND_NEW: u8 = 2;
pub const MK_BOUND_NEW_PROGRAM: u8 = 3;
pub const MK_BOUND_REFLECT: u8 = 4;
pub const MK_ITERATE: u8 = 5;
pub const MK_FROM_MAP: u8 = 6;
pub const MK_FROM_CONSTRUCT: u8 = 7;
pub const MK_FN_CALL: u8 = 8;
pub const MK_FN_APPLY: u8 = 9;
pub const MK_WRITTEN_PRIM: u8 = 10;
/// `super(...)` into a realm constructor (`Cons::SuperCtorParent`).
pub const MK_SUPER_BUILTIN: u8 = 11;
/// A closure context key for a closure whose captured cells are its
/// creator's context's (`CAP_OUTER`): the creator's context id with this
/// bit. Lexical contexts never set it (kinds stop at 7 << 28).
const CTX_KEY: u32 = 1 << 31;
/// What a closure a summary creates captures (design §14.2), a static
/// property of (summary, closure): a slot of the creator's own frame,
/// only the creator's outer terms, or neither (shared or module nodes).
pub const CAP_OWN: u8 = 0;
pub const CAP_OUTER: u8 = 1;
pub const CAP_NONE: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub enum Deferred {
    Bind(CallId, Tok),
    Escape(Tok, u32),
    Group(Tok, Key, Tok, bool),
    RetObjects(CallId, Tok, NodeId),
    /// `this` of `call` into function token `t` (`call_tok`): the call's
    /// own operand, or the given token.
    This(CallId, Tok, Option<Tok>),
    /// `this` from a method lookup on a receiver token (`this_to`).
    ThisTo(Tok, Tok),
    /// Unknown code calls the function: its `this` is ⊤.
    EscapeThis(Tok, u32),
    /// A birth: `new` of callee token at a call, or of a builtin by name.
    /// Births wait for summaries so a summary's call is born per instance,
    /// never once into the shared body (whose nodes seed every instance).
    Construct(CallId, Tok),
    ReflectConstruct(CallId, Tok, Tok),
    NewNamed(Atom, CallId),
    /// A for-in body token run over an object token (`Model::for_in_tok`).
    ForIn(CallId, Tok, Tok, KeyList),
    /// A native method run at a call (`builtins::own_method`,
    /// `proto_method`, `prim_method`): like a birth, it waits for summaries,
    /// so what the method births and calls at a summary's call is per
    /// instance, and no node of the method holds a literal of the body.
    Native(NativeRecv, Key, CallId),
}

/// The receiver a native method runs on: a token's own builtin behaviour,
/// a prototype's methods with `this` = the origin token, or a primitive's.
#[derive(Clone, Copy, Debug)]
pub enum NativeRecv {
    Own(Tok),
    Proto(Tok, Tok),
    Prim(u16),
}

#[derive(Default, Clone, Debug)]
pub struct Summary {
    pub nslots: u32,
    /// Slot index -> the shared (observation) node it was made from.
    pub orig: Vec<NodeId>,
    /// Per parameter: a slot term, an absolute node (a captured parameter:
    /// bound as today), or `NO_NODE` (unused).
    pub params: Vec<NodeId>,
    /// The result term (slot, absolute node or `NO_NODE`).
    pub ret: NodeId,
    /// The `this` term (slot, absolute node or `NO_NODE`: an arrow, or a
    /// `this` a closure captured, keeps the shared node).
    pub this: NodeId,
    /// The rest parameter's local (slot, or `NO_NODE`: none): each run's
    /// fresh array, born in it, takes that call's extra arguments as its
    /// elements (ECMA-262 10.2.11 FunctionDeclarationInstantiation with a
    /// BindingRestElement, 8.6.3: ArrayCreate on every [[Call]]).
    pub rest: NodeId,
    /// Value seeds and the independent own-test refutation marker.
    pub seeds: Vec<(u32, Vec<Tok>, u16, bool)>,
    pub edges: Vec<(NodeId, NodeId)>,
    pub cons: Vec<(NodeId, Cons)>,
    /// (template call, the call with terms in place of nodes).
    pub calls: Vec<(CallId, CallSite)>,
    /// The slots of the function's outer terms (`SumState::outer_of`
    /// order): nodes of enclosing summaries it captured. An instance takes
    /// them from its closure context, never fresh.
    pub outer: Vec<u32>,
    /// Closures this body creates with outer terms: (slot of the closure
    /// value, closure, its outer terms as terms of this summary, what they
    /// capture: `CAP_*`). Each instance seeds the slot with the closure
    /// token of the context its captured cells are.
    pub closures: Vec<(u32, FnIdx, Vec<NodeId>, u8)>,
    /// Literals this body births: (slot of the birth node, template). Each
    /// instance seeds its own site token there; the template token stays
    /// on the observation nodes.
    pub births: Vec<(u32, TmplId)>,
    /// Calls expanded into this summary: (index in `calls`, callee). Only
    /// this summary's direct calls; the calls copied in with a callee's
    /// body bind instances (design §14.3).
    pub expanded: Vec<(u32, FnIdx)>,
    /// Per parameter: a slot nothing of the body writes (no edge, rule,
    /// call result or seed puts a value into it), so it holds only what
    /// the calls pass (DECISIONS 44 (b), `relative_params`).
    pub rel: Vec<bool>,
    /// The result is a closure this body creates over its own frame
    /// (`return (arg) => ... map ...`, through copies): a closure maker
    /// (rule C, `Model::closure_maker`).
    pub maker: bool,
    /// The parameter the body only calls (`called_param`): a call whose
    /// argument there holds exactly one function value runs the body once
    /// per that value (`Model::called_val`).
    pub called: Option<u32>,
    /// Rule M1: the parameter that is the discriminant of the body's
    /// switch (outside loops and tries) with string-literal case tests, never written
    /// (`rel`), and the label of each clause (`None`: the default); a call
    /// whose argument there holds exactly one string constant runs the body
    /// once per that constant, with only the clauses it reaches
    /// (`Model::called_val`). Only without a called parameter.
    pub switch: Option<(u32, Vec<Option<crate::model::Atom>>)>,
    /// Rule REQLIT: the parameter a computed read or store of the body is
    /// keyed by directly, never written (`rel`), in a body with no switch
    /// and no called parameter. A call whose argument there is one Number
    /// literal of an array index (`Gen::num_literal`: program text) runs
    /// the body once per that Number (`Model::called_val`): the parameter
    /// holds that one value (ECMA-262 10.2.1), so a computed access under
    /// it names the one key its ToPropertyKey gives (7.1.19: the canonical
    /// numeric String, 6.1.6.1.20), as a String constant key does (M3). A
    /// bundler's require function (`__nccwpck_require__(263)`) reads its
    /// cache and module table under that one module's key.
    pub numkey: Option<u32>,
    /// Rule REQLIT: the keyed parameter's slot (M3 or `numkey`) and the
    /// locals only it writes (the body's binding of the parameter is a copy
    /// of it): in a run of one Number each holds that Number alone.
    pub key_copies: Vec<NodeId>,
    /// Rule REQLIT: the keyed parameter's copies an `if` arm's gate passes
    /// (DEADARM `Gen::live_gate`: a read of the key inside the arm): each
    /// holds the run's key once the arm can run, else nothing.
    pub key_gated: Vec<NodeId>,
    /// Reach masks (`Model::edge_reach`) in this summary's terms: an edge
    /// absent here, a rule or call past the end of its vector (empty: no
    /// switch) is every run's.
    pub edge_reach: FxHashMap<(NodeId, NodeId), u64>,
    pub cons_reach: Vec<u64>,
    pub call_reach: Vec<u64>,
    /// Under `PERRY_FACTS_STOP_ON_TOP`: the program position of each rule
    /// (parallel to `cons`; empty when off): an instance's copy of a rule
    /// stands where the body's rule does.
    pub cons_pos: Vec<(u32, u32)>,
}

/// Every run reaches it (a reach mask).
pub const REACH_ALL: u64 = u64::MAX;

#[derive(Clone, Debug)]
pub struct Inst {
    pub f: FnIdx,
    /// The function token bound (its closure context included).
    pub tok: Tok,
    /// The instance's lexical context: its receiver layout, its program
    /// site (kind 0), or for a function without a `this` term its closure
    /// context's. The closures it makes take their context from it.
    pub lay: u32,
    pub params: Vec<NodeId>,
    pub ret: NodeId,
    pub this: NodeId,
    /// The run's rest array local (`NO_NODE`: no rest parameter).
    pub rest: NodeId,
    /// The instance's first fresh slot node (`NO_NODE`: none). Its fresh
    /// slots, the summary's slots outside `Summary::outer` in slot order,
    /// are the nodes from here on: the copy of slot `i` is a run of the
    /// shared node `Summary::orig[i]` (`Inst::copies`).
    pub fresh: NodeId,
    /// The chain of values that keys this run and the runs its closure
    /// was made in (`SumState::vctx`; `NO_VC`: none): a run keyed by a
    /// string value is its own lexical context (ECMA-262 10.2.1.1), so
    /// what it makes is per (`lay`, `vc`).
    pub vc: u32,
    /// The function value its called parameter is bound to, or the string
    /// constant (atom) its switch parameter is (`Summary::switch`); `NO_VAL`:
    /// whatever the calls pass.
    pub val: Tok,
}

/// No value keys the run (`Inst::val`, the fourth key component).
pub const NO_VAL: u32 = u32::MAX;

/// Rule PXGET: the key shape of a trap call for an access under any key.
pub const TRAP_ANY: u32 = u32::MAX;

/// Rule M1: the run of every primitive value of the switched argument
/// that is no String (`VAL_PRIM | kinds`, the `prim` bits): strictly equal
/// to no string-literal case (ECMA-262 7.2.16: another type), it enters
/// the default clause and runs on from there (14.12.4), else no clause.
pub const VAL_PRIM: u32 = 0xFFFF_0000;

/// Is `v` the run key of the other primitives (`VAL_PRIM`)?
pub fn is_prim_val(v: u32) -> bool {
    v != NO_VAL && v & VAL_PRIM == VAL_PRIM
}

#[derive(Default)]
pub struct SumState {
    /// Summaries exist: bindings run directly instead of being queued.
    pub ready: bool,
    pub deferred: Vec<Deferred>,
    /// Under `PERRY_FACTS_STOP_ON_TOP`: the program position of each
    /// deferred step (parallel to `deferred`; empty when off).
    pub deferred_pos: Vec<(u32, u32)>,
    pub of: FxHashMap<FnIdx, Rc<Summary>>,
    pub insts: Vec<Inst>,
    /// (kind, layout/site/node, function token) -> instance. Kinds: 0 a
    /// plain call at a program site outside every summary (the unsummarized
    /// body's composition: the callee's effect per site, as `compose`
    /// expands a static call into a summary), 1 every other binding (for a
    /// function with a `this` term the receiver: an object as its maker
    /// key, else its layout, `recv_lay`; without one `LAY_NONE`), 2 unknown-code
    /// entry, 3 setter group, 4 getter group, 5 a birth run (the
    /// constructor chain or field initializer of the object token being
    /// born), 6 a for-in body's run for one key (the key's atom, FVA 4.3b),
    /// 7 a closure maker's run for one call site (rule C, `closure_maker`:
    /// the call's template, so one run per site of the program text).
    /// 8 a Proxy trap's run for one key shape (rule PXGET: `trap_ctx`).
    /// 9 a call of a shared run, for the call's template (rule
    /// SHARED-SITE-RUN, `shared_run_site`): no site run, so its own calls
    /// are template runs again.
    /// The fourth component is the function value a run's called
    /// parameter is bound to (`Summary::called`), else `NO_VAL`.
    /// Nothing in a key is another instance: the count is (sites +
    /// object tokens + layouts) x functions, and the object tokens are the
    /// program's birth sites under their maker contexts (`made_of`).
    pub inst_key: FxHashMap<(u8, u32, Tok, u32), u32>,
    /// Calls that exist when summaries are built: the program's calls.
    pub n_prog: usize,
    /// Atoms that exist when summaries are built: the program's strings
    /// and keys (`Model::text_key`: a value the program text names).
    pub n_prog_atoms: usize,
    /// A call an instance made: the summary call (template) it renames.
    pub tmpl_of: FxHashMap<CallId, CallId>,
    /// A call the solver made (`solver_call`): the program site behind the
    /// call it was made for, where what it allocates is born.
    pub origin: FxHashMap<CallId, CallId>,
    /// (call an instance made, callee): the call's summary expanded the
    /// callee, so the instance already holds its effect and never binds it.
    pub composed: FxHashSet<(CallId, FnIdx)>,
    /// Calls `compose` expanded.
    pub ncomposed: usize,
    /// Summarized function -> its SCC in the static call graph.
    pub scc: FxHashMap<FnIdx, u32>,
    /// (call, instance) pairs whose arguments and result are wired.
    pub bound: FxHashSet<(CallId, u32)>,
    /// (call, function token) whose receiver node binds per token
    /// (`Cons::ThisInst`).
    pub this_inst: FxHashSet<(CallId, Tok)>,
    /// Rule PXGET: a Proxy trap call that ECMA-262 10.5.x makes with the
    /// key P of one access (get 10.5.8, set 10.5.9, has 10.5.7,
    /// deleteProperty 10.5.10, getOwnPropertyDescriptor 10.5.5) -> that
    /// access's key shape: the atom of a named key, `TRAP_ANY` for any key.
    pub trap_shape: FxHashMap<CallId, u32>,
    /// Kind-8 run contexts: id -> (the receiver context kind 1 would use,
    /// key shape), interned (`Model::trap_ctx`).
    pub trap_ctx: Vec<(u32, u32)>,
    pub trap_ctx_of: FxHashMap<(u32, u32), u32>,
    /// A call an instance made -> the instance's lexical context
    /// (`Inst::lay`): what the call births is per (site, context).
    pub call_lay: FxHashMap<CallId, (u32, u32)>,
    /// Value chains (`Inst::vc`): id -> (parent chain, function, value),
    /// interned (`vctx_of`). A closure's runs extend the chain of the run
    /// that made it; a callee's run starts its own. The length is bounded
    /// by the source's closure nesting depth.
    pub vctx: Vec<(u32, FnIdx, u32)>,
    pub vctx_of: FxHashMap<(u32, FnIdx, u32), u32>,
    /// Closure context id -> the value chain it was made under.
    pub ctx_vc: Vec<u32>,
    /// Plain calls (`Cons::Call` on the callee value) at program sites
    /// outside every summary: kind-0 keys.
    pub site_calls: FxHashSet<CallId>,
    /// Templates that are plain calls (`Cons::Call` on the callee value):
    /// a copy of one in a run is that run's kind-0 site (NESTED-SITE-RUN).
    pub site_tmpls: FxHashSet<CallId>,
    /// A call an instance made -> that instance.
    pub call_inst: FxHashMap<CallId, u32>,
    /// Instances that are some caller's own context (a site, an object, a
    /// birth, a for-in key): not the shared run of every other caller.
    pub site_run: FxHashSet<u32>,
    /// Calls that belong to a summary: the shared body never runs them.
    pub templates: FxHashSet<CallId>,
    pub stats: String,
    /// Instances whose interface exists but whose entries are not applied
    /// yet: filled from the solver's top level (`fill_instances`), never
    /// nested inside the rule application that asked for them.
    pub pending: Vec<(u32, Vec<NodeId>)>,
    /// Summarized function -> the node of its `this` values no call is
    /// behind (literal methods, accessor groups): each value binds its
    /// layout's instance.
    pub this_any: FxHashMap<Tok, NodeId>,
    /// Summarized closure -> its outer terms (nodes of enclosing slices).
    pub outer_of: FxHashMap<FnIdx, Vec<NodeId>>,
    /// Closure context id -> the nodes of the closure's outer terms.
    pub ctx_nodes: Vec<Vec<NodeId>>,
    /// Closure context id -> the lexical context it was made under.
    pub ctx_lay: Vec<u32>,
    /// (closure, key) -> context id. The key is what the captured cells
    /// differ by (design §14.2): the creating instance's lexical context
    /// for a closure capturing its own frame, its closure context
    /// (`CTX_KEY | ctx`) for one capturing only outer terms, `CTX_KEY |
    /// NO_CTX` for one capturing neither. A context is fixed by the
    /// program (closures x (sites + layouts + contexts)), never by an
    /// instance, so closure tokens never multiply through instances.
    pub ctx_of: FxHashMap<(FnIdx, u32, u32), CallId>,
    /// Maker birth contexts: (birth site, maker key) -> context id,
    /// counting down from `BORN`. An object a method or constructor of
    /// object `o` births is `o`'s (`made_ctx`), so a container's backing
    /// store is per container, and a part a constructor makes is per
    /// whole. Construction nests (a part of a part of `o` is `o`'s); a
    /// receiver a method made stands for the object its chain of method
    /// calls started from (`maker_key`), so results of results never form
    /// a chain. A site already on the maker chain folds onto the object
    /// born there.
    /// A per-site run's births are per (birth site, site) the same way
    /// (`Maker::Site`): each run of a closure maker has its own `new Map()`.
    /// The value chain (`Inst::vc`) is the third component: a run keyed
    /// by a value births per (birth site, maker, chain).
    pub made_of: FxHashMap<(CallId, Maker, u32), CallId>,
    /// Maker context `BORN - 1 - i` -> (its birth site, its maker).
    pub made: Vec<(CallId, Maker)>,
    /// Rule SINKBIRTH: the instance copies of calls whose result reaches
    /// only nodes every run shares (`sink_calls`), with the operands every
    /// run shares (bit 0 the receiver, bit 1 + i argument i): the object
    /// such a copy returns from those operands alone is born as the
    /// template run's (`Model::birth_ctx_result`).
    pub sink_calls: FxHashMap<CallId, u32>,
    /// `sink_calls` of each summary, with the summary it was read from.
    pub(crate) sink_of: FxHashMap<FnIdx, (Rc<Summary>, Rc<Vec<SinkCall>>)>,
}

/// One `sink_calls` entry: the call's index in `Summary::calls`, whether
/// its result reaches an outer slot, and its operands (bit 0 the receiver,
/// bit 1 + i argument i) that are absolute nodes / outer slots.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SinkCall {
    pub k: u32,
    pub via_outer: bool,
    pub abs: u32,
    pub outer: u32,
}

/// Rule SINKBIRTH: the calls of `s` (index in `calls`) whose result reaches
/// only nodes every run of `s` shares, and whether an outer slot is among
/// them (shared only by the runs with no closure context). The result term
/// is an absolute node, an outer slot, or a fresh slot whose only uses are
/// copy edges into such nodes: no rule reads or names it, no call takes it
/// (or returns into it besides this one), no closure captures it, and it is
/// no parameter, `this`, rest or the body's result. With each, the call's
/// operands every run shares: an absolute node, or an outer slot (shared
/// only by the runs with no closure context); with a spread argument no
/// argument is (its positions come from a run's array).
pub(crate) fn sink_calls(s: &Summary) -> Vec<SinkCall> {
    let n = s.nslots as usize;
    let ix = |x: NodeId| (x != NO_NODE && x & SLOT != 0).then(|| (x & !SLOT) as usize);
    let mut outer = vec![false; n];
    for &o in &s.outer {
        outer[o as usize] = true;
    }
    let mut used = vec![false; n];
    let mut rets = vec![0u32; n];
    {
        let mut mark = |x: NodeId| {
            if let Some(i) = ix(x) {
                used[i] = true;
            }
        };
        for &p in s.params.iter().chain([&s.ret, &s.this, &s.rest]) {
            mark(p);
        }
        for (h, c) in &s.cons {
            mark(*h);
            for x in cons_fields(c).0 {
                mark(x);
            }
        }
        for (_, cs) in &s.calls {
            if let ThisArg::Node(x) = cs.this {
                mark(x);
            }
            for &x in cs.args.iter().chain(&cs.spread) {
                mark(x);
            }
            if let Some(sp) = cs.spread_pos {
                mark(sp.src);
                mark(sp.joined);
            }
            mark(cs.region);
        }
        for (sl, _, terms, _) in &s.closures {
            mark(SLOT | sl);
            for &x in terms {
                mark(x);
            }
        }
    }
    for (_, cs) in &s.calls {
        if let Some(i) = ix(cs.ret) {
            rets[i] += 1;
        }
    }
    let mut shared_out = vec![true; n];
    let mut via_outer = vec![false; n];
    for &(a, b) in &s.edges {
        let Some(i) = ix(a) else { continue };
        match ix(b) {
            Some(j) if outer[j] => via_outer[i] = true,
            Some(_) => shared_out[i] = false,
            None => {}
        }
    }
    // Operand `x` at bit `b`: absolute (`abs`) or an outer slot (`outer`).
    let shared = |x: NodeId, b: u32, abs: &mut u32, out: &mut u32| match ix(x) {
        None => *abs |= 1 << b,
        Some(i) if outer[i] => *out |= 1 << b,
        Some(_) => {}
    };
    let mut out = Vec::new();
    for (k, (_, cs)) in s.calls.iter().enumerate() {
        if cs.ret == NO_NODE {
            continue;
        }
        let via_outer = match ix(cs.ret) {
            None => false,
            Some(i) if outer[i] => true,
            Some(i) if !used[i] && rets[i] == 1 && shared_out[i] => via_outer[i],
            Some(_) => continue,
        };
        let (mut abs, mut outs) = (0u32, 0u32);
        match cs.this {
            ThisArg::Node(x) => shared(x, 0, &mut abs, &mut outs),
            ThisArg::Undef | ThisArg::Tok(_) => abs |= 1,
        }
        if cs.spread.is_empty() {
            for (i, &x) in cs.args.iter().enumerate().take(31) {
                shared(x, 1 + i as u32, &mut abs, &mut outs);
            }
        }
        out.push(SinkCall {
            k: k as u32,
            via_outer,
            abs,
            outer: outs,
        });
    }
    out
}

mod map;
pub use map::*;

mod bind;
mod calls;
mod for_in;
mod layout;
mod this_arg;

impl Model {
    /// The shared body skips this rule on `n`: an effect on an observation
    /// node, or a call that belongs to a summary.
    pub(crate) fn sum_skip(&self, n: NodeId, c: &Cons) -> bool {
        if !self.sum.ready {
            return false;
        }
        if self.nodes[n as usize].obs {
            let dst = match *c {
                Cons::TopIfAny { dst, .. }
                | Cons::TopIfTop { dst, .. }
                | Cons::Guard { dst, .. }
                | Cons::Defined { dst }
                | Cons::NotNullish { dst }
                | Cons::FieldTruthy { dst, .. }
                | Cons::Fulfil { dst }
                | Cons::Falsy { dst }
                | Cons::NotBuffer { dst, .. }
                | Cons::NotObjectProto { dst }
                | Cons::NotError { dst, .. }
                | Cons::NotRegExp { dst }
                | Cons::NotNull { dst }
 | Cons::RecordEntry { dst }
 | Cons::ArrayRecordEntry { dst }
 | Cons::SpreadOther { dst }
 | Cons::SpreadPosSrc { dst }
 | Cons::SpreadForeign { dst, .. }
                | Cons::TypeIs { dst, .. }
                | Cons::Objects { dst }
                | Cons::NotUndefined { dst }
                // The gate of an own-only read runs where the read does.
                | Cons::OwnGate { dst, .. } => Some(dst),
                // Two outputs: both must be observation nodes.
                Cons::Plus { str, num, .. } => {
                    return !(self.nodes[str as usize].obs && self.nodes[num as usize].obs);
                }
                _ => read_dst(c),
            };
            return !dst.is_some_and(|d| self.nodes[d as usize].obs);
        }
        if self.sum.templates.is_empty() {
            return false;
        }
        let call = match *c {
            Cons::AnnexBLookup { call, .. }
            | Cons::Call { call }
            | Cons::CallThis { call, .. }
            | Cons::NativeThis { call, .. }
            | Cons::New { call }
            | Cons::NewProgram { call }
            | Cons::ReflectNew { call, .. }
            | Cons::ReflectNewTarget { call, .. }
            | Cons::NewNamed { call, .. }
            | Cons::MCall { call, .. }
            | Cons::IdxMCall { call, .. }
            | Cons::IdxKeyCall { call, .. }
            | Cons::ProtoMethods { call, .. }
            | Cons::SuperCtor { call, .. }
            | Cons::SuperCtorParent { call, .. }
            | Cons::CallArgs { call }
            | Cons::RequireSpec { call }
            | Cons::ForInBody { call, .. }
            | Cons::ForInKeys { call, .. } => call,
            Cons::Chain {
                act: ChainAct::Call(call),
                ..
            }
            | Cons::AnyAccessors {
                act: ChainAct::Call(call),
                ..
            }
            | Cons::PlainKey {
                act: ChainAct::Call(call),
                ..
            }
            | Cons::Super {
                act: ChainAct::Call(call),
                ..
            }
            | Cons::VisitHolders {
                act: ChainAct::Call(call),
                ..
            }
            | Cons::VisitStop {
                act: ChainAct::Call(call),
                ..
            } => call,
            _ => return false,
        };
        self.sum.templates.contains(&call)
    }

    /// The one function value `call` passes to `f`'s called parameter
    /// (`Summary::called`): the argument holds exactly one token, a
    /// function, and no primitive; else `NO_VAL` (no argument, a spread,
    /// several or unknown values).
    pub(crate) fn called_val(&mut self, call: CallId, f: FnIdx) -> u32 {
        if call == NO_NODE {
            return NO_VAL;
        }
        let Some(s) = self.sum.of.get(&f) else {
            return NO_VAL;
        };
        let Some(j) = s.called.or(s.switch.as_ref().map(|w| w.0)).or(s.numkey) else {
            return NO_VAL;
        };
        let c = &self.calls[call as usize];
        let Some(&a) = c.args.get(j as usize).filter(|_| c.spread.is_empty()) else {
            return NO_VAL;
        };
        let n = &self.nodes[a as usize];
        // Rule REQLIT: a run keyed by its parameter (no switch labels: M3
        // or `Summary::numkey`) of one Number literal of an array index
        // (`Gen::num_literal`), or of a REQLIT run's parameter passed on
        // unchanged (rule KEY-ARG), and nothing else.
        if s.called.is_none() && s.switch.as_ref().is_none_or(|w| w.1.is_empty()) {
            let lit = match n.prim == crate::model::prim::NUM && n.pts.len() == 0 {
                true => self.num_literal_index(a).or_else(|| {
                    self.key_nodes
                        .get(&a)
                        .and_then(|&k| self.atoms[k as usize].parse::<u32>().ok())
                }),
                false => None,
            };
            let only_num = s.switch.is_none();
            if let Some(i) = lit {
                return self.num_run_val(i);
            }
            if only_num {
                return NO_VAL;
            }
        }
        // Rule M1: exactly one string constant, nothing else.
        if s.called.is_none() {
            if n.prim != crate::model::prim::STR
                || n.pts.len() != 0
                || n.strs < crate::model::STRS_SET0
            {
                return NO_VAL;
            }
            return match self.str_atoms(n.strs) {
                // A switch compares constants; a keyed run (no labels)
                // reads and writes by a constant or a known prefix.
                &[x] if self.atom_infix(x).is_none()
                    && self.atom_suffix(x).is_none()
                    && (self.atom_excl(x).is_none() || self.atom_pfx_excl(x).is_some())
                    && (self.atom_prefix(x).is_none()
                        || s.switch.as_ref().is_some_and(|w| w.1.is_empty())) =>
                {
                    x
                }
                _ => NO_VAL,
            };
        }
        if n.prim != 0 || n.pts.len() != 1 {
            return NO_VAL;
        }
        let t = n.pts.to_sorted()[0];
        match self.toks[t as usize] {
            TokKind::Func(..) => t,
            _ => NO_VAL,
        }
    }

    /// Rule M1: the string constants `call` passes to `f`'s switched
    /// parameter (a switch with case labels) when the argument holds two or
    /// more of them, or one and other primitives, and no object and no
    /// string of unknown or prefix-only value; else none. A switch compares
    /// with ===: each constant selects its own clauses, every other
    /// primitive none of them (`VAL_PRIM`: one run for those).
    pub(crate) fn switch_vals(&self, call: CallId, f: FnIdx) -> Vec<u32> {
        if call == NO_NODE {
            return Vec::new();
        }
        let Some(s) = self.sum.of.get(&f) else {
            return Vec::new();
        };
        let Some(j) = s
            .switch
            .as_ref()
            .filter(|w| s.called.is_none() && !w.1.is_empty())
            .map(|w| w.0)
        else {
            return Vec::new();
        };
        let c = &self.calls[call as usize];
        let Some(&a) = c.args.get(j as usize).filter(|_| c.spread.is_empty()) else {
            return Vec::new();
        };
        let n = &self.nodes[a as usize];
        let str = crate::model::prim::STR;
        if n.pts.len() != 0 || (n.prim & str != 0 && n.strs < crate::model::STRS_SET0) {
            return Vec::new();
        }
        let xs: &[u32] = match n.prim & str {
            0 => &[],
            _ => self.str_atoms(n.strs),
        };
        if xs.iter().any(|&x| self.atom_is_mark(x)) {
            return Vec::new();
        }
        let mut v = xs.to_vec();
        // The other primitive kinds the argument holds share one run.
        if n.prim & !str != 0 {
            v.push(VAL_PRIM | (n.prim & !str) as u32);
        }
        if v.len() < 2 {
            return Vec::new();
        }
        v
    }

    /// `f` has a called parameter and the argument `call` passes there
    /// holds no value yet.
    fn called_pending(&self, call: CallId, f: FnIdx) -> bool {
        if call == NO_NODE {
            return false;
        }
        let Some(j) = self
            .sum
            .of
            .get(&f)
            .and_then(|s| s.called.or(s.switch.as_ref().map(|w| w.0)))
        else {
            return false;
        };
        let c = &self.calls[call as usize];
        c.spread.is_empty()
            && c.args.get(j as usize).is_some_and(|&a| {
                let n = &self.nodes[a as usize];
                n.prim == 0 && n.pts.len() == 0
            })
    }

    /// Once the worklist is empty: a call that waited for its argument
    /// runs the run of its one function value, or the shared run; a call
    /// that ran the run of one function
    /// value whose argument holds another value since also runs the
    /// shared run (only adds). True when one did.
    pub(crate) fn settle_val_runs(&mut self) -> bool {
        let runs = std::mem::take(&mut self.val_runs);
        let mut more = false;
        let mut keep = Vec::with_capacity(runs.len());
        let mut done: FxHashSet<(CallId, Tok, Option<Tok>, u16)> = FxHashSet::default();
        let mut bound: FxHashMap<(CallId, Tok, Option<Tok>, u16), Vec<u32>> = FxHashMap::default();
        for r in &runs {
            bound.entry((r.0, r.1, r.2, r.3)).or_default().push(r.4);
        }
        let mut rebound: FxHashSet<(CallId, Tok, Option<Tok>, u16)> = FxHashSet::default();
        for r in runs {
            let (call, ft, x, prim, val) = r;
            let k = (call, ft, x, prim);
            if rebound.contains(&k) {
                continue;
            }
            let now = self.called_val(call, self.tok_fn(ft));
            let vals = match val != NO_VAL && now != val {
                true => self.switch_vals(call, self.tok_fn(ft)),
                false => Vec::new(),
            };
            if vals.contains(&val) || (is_prim_val(val) && vals.iter().any(|&v| is_prim_val(v))) {
                if vals.iter().all(|v| bound[&k].contains(v)) {
                    keep.push(r);
                } else {
                    // Rule M1: a constant the argument holds since runs too
                    // (the bind records every constant again).
                    keep.retain(|q: &(CallId, Tok, Option<Tok>, u16, u32)| {
                        (q.0, q.1, q.2, q.3) != k
                    });
                    rebound.insert(k);
                    self.bind_layout_run(call, ft, x, prim, true);
                    more = true;
                }
            } else if val == NO_VAL && self.called_pending(call, self.tok_fn(ft)) {
                // A waiting call whose argument still holds nothing waits on:
                // no value reaches that argument, so the call never runs
                // with one (a loop arm whose source a guard holds back,
                // `settle_record_entry`). A later settle that fills it
                // binds it on the next round.
                keep.push(r);
            } else if val == NO_VAL {
                // A waiting call: bound now, by what its argument holds
                // (pushes its run's record when it takes one): the run of
                // its one function value, or (Rule M1) the run of each
                // string constant when it holds two or more and nothing
                // else (`switch_vals`); else the shared run.
                let by_val = now != NO_VAL || !self.switch_vals(call, self.tok_fn(ft)).is_empty();
                self.bind_layout_run(call, ft, x, prim, by_val);
                more = true;
            } else if now == val {
                keep.push(r);
            } else if done.insert((call, ft, x, prim)) {
                self.bind_layout_run(call, ft, x, prim, false);
                more = true;
            }
        }
        self.val_runs.extend(keep);
        more
    }

    fn closure_maker(&self, f: FnIdx, x: Option<Tok>) -> bool {
        let Some(s) = self.sum.of.get(&f) else {
            return false;
        };
        (x.is_none() || s.this == NO_NODE) && s.maker
    }

    /// E2: a rest parameter's array is born by each call (ECMA-262 10.2.11
    /// FunctionDeclarationInstantiation: CreateArrayFromList of that call's
    /// remaining arguments), so its elements are that call's arguments only.
    /// A run with no receiver layout (`LAY_NONE`) births the rest template
    /// every such run shares (`fill_instance`), merging the arguments of
    /// every call; the per-site run of rule C (kind 7, `LAY_SITE`) births one
    /// array per call site instead. Bounded as rule C: a site inside an
    /// instance is its template.
    fn rest_per_site(&self, f: FnIdx, lay: u32) -> bool {
        lay == LAY_NONE && self.funcs[f as usize].rest.is_some()
    }

    /// Apply the entries of every pending instance (a worklist: instances
    /// these entries ask for are queued behind, never built recursively).
    pub(crate) fn fill_instances(&mut self) {
        let mut i = 0;
        while i < self.sum.pending.len() {
            // Instances queue more instances: the work bound holds here too,
            // not only between worklist pops.
            if self.past_work_bound() {
                self.sum.pending.clear();
                return;
            }
            let (inst, base) = std::mem::take(&mut self.sum.pending[i]);
            i += 1;
            self.fill_instance(inst, &base);
        }
        self.sum.pending.clear();
    }

    fn fill_instance(&mut self, inst: u32, base: &[NodeId]) {
        let f = self.sum.insts[inst as usize].f;
        let s = self.sum.of[&f].clone();
        let lay = self.sum.insts[inst as usize].lay;
        let vc = self.sum.insts[inst as usize].vc;
        // Rule M1: a run of one string constant runs the clauses that
        // constant reaches: the bit of the clause it enters (the first case
        // equal to it, else the default; bit 63: none, no clause runs). The
        // run of the other primitives (`VAL_PRIM`) equals no label.
        let val = self.sum.insts[inst as usize].val;
        // Rule REQLIT: a run of one Number: its parameter and the locals
        // only it writes hold that Number (ECMA-262 10.2.1), and a computed
        // access under one of them names the one key its ToPropertyKey
        // spells (7.1.19: the canonical numeric String; `key_nodes`).
        let num = self.num_run_of(f, val);
        if let Some(num) = num {
            let a = self.atom(&num.to_string());
            for &c in &s.key_copies {
                let n = base[(c & !SLOT) as usize];
                if self.nodes[n as usize].frame == inst + 1 {
                    let lit = self.index_literal(num);
                    self.edge(lit, n);
                    self.key_nodes.insert(n, a);
                }
            }
            // A gated copy gets the Number through its gate alone.
            for &c in &s.key_gated {
                let n = base[(c & !SLOT) as usize];
                if self.nodes[n as usize].frame == inst + 1 {
                    self.key_nodes.insert(n, a);
                }
            }
        }
        let bit = match &s.switch {
            Some((_, labels)) if val != NO_VAL && !labels.is_empty() => {
                let e = labels
                    .iter()
                    .position(|l| *l == Some(val))
                    .or_else(|| labels.iter().position(|l| l.is_none()));
                1u64 << e.unwrap_or(63)
            }
            _ => REACH_ALL,
        };
        let tr = |x: NodeId| {
            if is_slot(x) {
                base[(x & !SLOT) as usize]
            } else {
                x
            }
        };
        let mut kmap = Vec::with_capacity(s.calls.len());
        for (t, cs) in s.calls.iter() {
            let id = self.calls.len() as CallId;
            self.calls.push(map_call(cs, tr));
            self.sum.tmpl_of.insert(id, *t);
            self.sum.call_inst.insert(id, inst);
            // The copy is the template's operation in this context: a
            // runtime protocol's call (`Model::protocol_calls`: the step of
            // an iterated value, ToPrimitive ...) stays one, so every rule
            // that asks gets the template's answer.
            if self.protocol_calls.contains(t) {
                self.protocol_calls.insert(id);
            }
            if let Some(&brand) = self.name_fold_calls.get(t) {
                self.name_fold_calls.insert(id, brand);
            }
            if lay != LAY_NONE || vc != NO_VC {
                self.sum.call_lay.insert(id, (lay, vc));
            }
            if let Some(&a) = self.call_lit.get(t) {
                self.call_lit.insert(id, a);
            }
            if let Some(&l) = self.str_index_len.get(t) {
                self.str_index_len.insert(id, l);
            }
            if self.code_unit_calls.contains(t) {
                self.code_unit_calls.insert(id);
            }
            kmap.push(id);
        }
        for &(i, g) in &s.expanded {
            self.sum.composed.insert((kmap[i as usize], g));
            self.activate(g, "composed");
        }
        for &(slot, ref toks, prim, refuted) in &s.seeds {
            // The summary's own slot is where the instance's seed came from
            // (the dump follows it to the ⊤'s origin).
            let saved = (self.cur_src, self.cur_why);
            self.cur_src = s.orig.get(slot as usize).copied().unwrap_or(NO_NODE);
            self.cur_why = u32::MAX;
            // The seed's Numbers are values its original node held when the
            // summary was built: that node's interval covers them (it only
            // grows).
            let saved_range = self.cur_range;
            self.cur_range = (self.cur_src != NO_NODE).then(|| self.rg(self.cur_src));
            // Its Strings likewise: that node's constants cover them
            // (`Node::strs` only grows). A seed without an original node (a
            // birth field's) is any string, as before, and so is every
            // seed with literal strings off (`literal_strings`).
            let strs = match self.cur_src {
                src if src != NO_NODE && self.literal_strings => self.nodes[src as usize].strs,
                _ => crate::model::STRS_TOP,
            };
            let pm = self.prov_mode;
            self.prov_mode = crate::provenance::PM_SEED;
            self.add_s(base[slot as usize], toks, prim, strs);
            self.prov_mode = pm;
            self.cur_range = saved_range;
            if refuted {
                self.refute_own_test(base[slot as usize]);
            }
            (self.cur_src, self.cur_why) = saved;
        }
        // Closures born here carry this instance's nodes for their outer
        // terms, in the context those cells differ by (design §14.2): its
        // lexical context when they include its own frame, its closure
        // context when they are its outer terms only, else one context.
        let ctx = match self.toks[self.sum.insts[inst as usize].tok as usize] {
            TokKind::Func(_, c) => c,
            _ => NO_CTX,
        };
        // Rule SINKBIRTH: the copies whose result reaches only nodes every
        // run shares, with their shared operands; an outer slot is one only
        // without a closure context (it is then the template's own node).
        for sc in self.sink_calls_of(f, &s).iter() {
            if !sc.via_outer || ctx == NO_CTX {
                let ok = sc.abs | if ctx == NO_CTX { sc.outer } else { 0 };
                self.sum.sink_calls.insert(kmap[sc.k as usize], ok);
            }
        }
        for (slot, g, terms, cap) in &s.closures {
            let nodes: Vec<NodeId> = terms.iter().map(|&x| tr(x)).collect();
            let (key, clay) = match *cap {
                CAP_OWN => (lay, lay),
                CAP_OUTER if ctx != NO_CTX => (CTX_KEY | ctx, self.sum.ctx_lay[ctx as usize]),
                _ => (CTX_KEY | NO_CTX, LAY_NONE),
            };
            let t = self.closure_tok(*g, key, clay, vc, &nodes);
            self.add_tok(base[*slot as usize], t);
        }
        // Literals born here: one token per (literal, maker object), or one
        // per literal in an instance no object is the context of.
        // A run's rest array is its own birth too (8.6.3: each call makes a
        // fresh array), except in a run no site or object is the context
        // of (the escaped, widened or unknown callers' run): that one is
        // the template token, which every run's arguments reach (the any
        // context, `rest_template_any`).
        for &(slot, tm) in &s.births {
            let ctx = self.made_ctx(BORN, lay, vc);
            let tt = self.tok_index.get(&TokKind::Obj(tm, NO_CTX)).copied();
            let t = match tt {
                Some(tt) if ctx == BORN && self.rest_param_tmpls.contains(&tm) => tt,
                _ => self.site_tok(tm, ctx),
            };
            self.add_tok(base[slot as usize], t);
        }
        for &(a, b) in &s.edges {
            if bit != REACH_ALL && s.edge_reach.get(&(a, b)).is_some_and(|&m| m & bit == 0) {
                continue;
            }
            // An edge sends what its source holds now (`register_copy`):
            // the bound holds inside one fill too.
            if self.past_work_bound() {
                return;
            }
            self.edge(tr(a), tr(b));
        }
        for (i, (t, cs)) in s.calls.iter().enumerate() {
            // The shared result node observes every instance's result.
            if is_slot(cs.ret) {
                let r = self.calls[kmap[i] as usize].ret;
                let orig = self.calls[*t as usize].ret;
                self.edge(r, orig);
            }
        }
        for (ci, (h, c)) in s.cons.iter().enumerate() {
            if s.cons_reach.get(ci).is_some_and(|&m| m & bit == 0) {
                continue;
            }
            // Each rule replays on what its node holds now (`replay_cons`).
            if self.past_work_bound() {
                return;
            }
            let c2 = map_cons(c, tr, |k| {
                if k != NO_NODE && k & CALL != 0 {
                    kmap[(k & !CALL) as usize]
                } else {
                    k
                }
            });
            // The copy stands where the body's rule does.
            let p = s.cons_pos.get(ci).copied();
            let saved = match (self.stop_top.as_mut(), p) {
                (Some(st), Some(p)) => Some(st.replay_at(p)),
                _ => None,
            };
            self.cons(tr(*h), c2);
            if let (Some(st), Some(saved)) = (self.stop_top.as_mut(), saved) {
                st.replay_done(saved);
            }
        }
    }

    /// The token of closure `g` made by an instance whose captured cells
    /// are keyed `key` (`SumState::ctx_of`), under lexical context `lay`
    /// and value chain `vc` (a run keyed by a value makes its own),
    /// whose nodes for `g`'s outer terms are `nodes`. The context's own
    /// nodes are those terms for every instance of that key, both ways:
    /// what the closure writes into a captured local reaches the instance
    /// that made it.
    pub(crate) fn closure_tok(
        &mut self,
        g: FnIdx,
        key: u32,
        lay: u32,
        vc: u32,
        nodes: &[NodeId],
    ) -> Tok {
        let ctx = match self.sum.ctx_of.get(&(g, key, vc)) {
            Some(&c) => c,
            None => {
                let c = self.sum.ctx_nodes.len() as CallId;
                let cn: Vec<NodeId> = (0..nodes.len())
                    .map(|j| self.node_named("ctx", || format!("ctx{c}.{j}")))
                    .collect();
                self.sum.ctx_of.insert((g, key, vc), c);
                for &x in &cn {
                    self.rest_front_watch(x, NO_FN);
                }
                self.sum.ctx_nodes.push(cn);
                self.sum.ctx_lay.push(lay);
                self.sum.ctx_vc.push(vc);
                c
            }
        };
        let cn = self.sum.ctx_nodes[ctx as usize].clone();
        for (&x, &c) in nodes.iter().zip(cn.iter()) {
            self.edge(x, c);
            self.edge(c, x);
        }
        let t = self.tok(TokKind::Func(g, ctx));
        // A generator function's per-context `prototype` is one its
        // generator objects may inherit from (`FuncInfo::gen_fn_protos`).
        if let Some(gp) = self.funcs[g as usize].gen_fn_protos {
            let pa = self.atom("prototype");
            let f = self.field(t, pa);
            self.edge(f, gp);
        }
        t
    }

    /// Arguments and result of `call` into summarized function token `ft`.
    /// A function with a `this` term binds per receiver (`this_into`), the
    /// others their one instance.
    /// The any-element node of `f`'s rest template token (gen: the rest
    /// local's `TokKind::Obj(rest, NO_CTX)`): the rest array of the run no
    /// site is the context of. Every run's arguments are its elements, so
    /// what an escaped, widened or unknown caller's run reads holds what
    /// any call passes (the merged array, as before runs had their own).
    fn rest_template_any(&mut self, f: FnIdx) -> Option<NodeId> {
        let t = self.rest_template_tok(f)?;
        Some(self.field_any(t))
    }

    /// The rest template token of `f` (`rest_template_any`).
    fn rest_template_tok(&mut self, f: FnIdx) -> Option<Tok> {
        let r = self.funcs[f as usize].rest?;
        let mut ts = Vec::new();
        self.nodes[r as usize].pts.sorted_into(&mut ts);
        ts.into_iter()
            .find(|&t| matches!(self.toks[t as usize], TokKind::Obj(tm, NO_CTX) if self.rest_param_tmpls.contains(&tm)))
    }

    pub(crate) fn bind_summarized(&mut self, call: CallId, ft: Tok) {
        if !self.has_this_term(self.tok_fn(ft)) {
            self.bind_layout(call, ft, None, 0);
        }
    }

    /// Arguments and result of `call` into instance `inst`.
    fn wire_args(&mut self, call: CallId, inst: u32) {
        let pc = self.prov_call;
        if self.prov.is_some() {
            self.prov_call = call + 1;
        }
        self.wire_args_bound(call, inst);
        self.prov_call = pc;
    }

    fn wire_args_bound(&mut self, call: CallId, inst: u32) {
        let f = self.sum.insts[inst as usize].f;
        let terms = self.sum.insts[inst as usize].params.clone();
        let fparams = self.funcs[f as usize].params.clone();
        let c = call as usize;
        let nargs = self.calls[c].args.len();
        // A hidden capture parameter holds its class environment slot,
        // not what the call passes (DECISIONS 117, 127).
        let caps: Vec<Option<NodeId>> =
            (0..terms.len()).map(|i| self.capture_param(f, i)).collect();
        // A run of one function value: its called parameter holds that
        // value, whatever else the argument gains (`settle_val_runs`
        // binds the shared run then).
        let val = self.sum.insts[inst as usize].val;
        let vj = match val {
            NO_VAL => usize::MAX,
            _ => {
                let s = &self.sum.of[&f];
                s.called
                    .or(s.switch.as_ref().map(|w| w.0))
                    .or(s.numkey)
                    .map_or(usize::MAX, |j| j as usize)
            }
        };
        let by_str = self.sum.of[&f].called.is_none();
        let by_num = self.num_run_of(f, val);
        for i in 0..terms.len() {
            if i == vj && terms[i] != NO_NODE {
                if by_num.is_some() {
                    // Rule REQLIT: the run's parameter holds its one
                    // Number (`fill_instance`), never the argument's values.
                } else if by_str && is_prim_val(val) {
                    // Rule M1: the parameter is one of those primitives.
                    self.add_s(
                        terms[i],
                        &Vec::new(),
                        (val & !VAL_PRIM) as u16,
                        crate::model::STRS_NONE,
                    );
                } else if by_str {
                    // Rule M1: the parameter is that string constant.
                    // The run is keyed by the text: a caller may pass a
                    // String born at run time (`STRS_RUN`).
                    let ss = self.str_set(&[val]);
                    let ss = self.run_born(ss);
                    self.add_s(terms[i], &Vec::new(), crate::model::prim::STR, ss);
                } else {
                    self.add_tok(terms[i], val);
                }
                if self.nodes[fparams[i] as usize].obs && i < nargs {
                    let a = self.calls[c].args[i];
                    self.edge(a, fparams[i]);
                }
                continue;
            }
            let mut dsts = Vec::with_capacity(2);
            if terms[i] != NO_NODE {
                dsts.push(terms[i]);
            }
            if self.nodes[fparams[i] as usize].obs {
                dsts.push(fparams[i]);
            }
            for &d in &dsts {
                if let Some(env) = caps[i] {
                    self.edge(env, d);
                } else if i < nargs {
                    let a = self.calls[c].args[i];
                    self.edge(a, d);
                } else {
                    self.add_prim(d, prim::UNDEF);
                }
            }
        }
        // This run's rest array holds this call's arguments after the
        // parameters (8.6.3 BindingRestElement), its `arguments` object every
        // argument (10.4.4.6), and none of another call.
        // A summary run's rest array keeps its elements merged: index
        // slots on its instance token lost the stored argument (OVMB39,
        // rest_instances: the run's read did not see the run's slot store).
        let rest = self.sum.insts[inst as usize].rest;
        let has_arguments = self.funcs[f as usize].has_arguments;
        // Rule ARGS-POS: an `arguments` object holds argument `i` at index
        // `i` as a rest array does (10.4.4.6 / 10.4.4.7 CreateDataProperty),
        // when the run's rest node is that object (not a user rest
        // parameter beside it).
        let rest_is_args = self.funcs[f as usize]
            .arguments
            .is_some_and(|a| self.funcs[f as usize].rest == Some(a.0));
        let exact = self.calls[c].spread.is_empty() && (!has_arguments || rest_is_args);
        let rest_fa = (rest != NO_NODE && !exact).then(|| self.field_any_node_of_node(rest));
        let first = if has_arguments { 0 } else { terms.len() };
        let merged = (rest != NO_NODE)
            .then(|| self.rest_template_any(f))
            .flatten();
        // DEADFN15: the template's front gets this call's first rest
        // argument (any argument where positions are not known).
        let merged_front = match merged {
            Some(_) => self.rest_template_tok(f).map(|t| self.rest_front(t)),
            None => None,
        };
        // C3 (c): a rest array of `f` in a parameter or `this` of a run of
        // `f` may be another activation's.
        for &p in &terms {
            self.rest_front_watch(p, f);
        }
        let this_term = self.sum.insts[inst as usize].this;
        self.rest_front_watch(this_term, f);
        if rest != NO_NODE {
            for i in first..nargs {
                let a = self.calls[c].args[i];
                let d = match rest_fa {
                    Some(fa) => fa,
                    None => self.rest_elem_node(rest, Some((i - first) as u32)),
                };
                self.edge(a, d);
                if let Some(m) = merged {
                    self.edge(a, m);
                }
                if let Some(mf) = merged_front {
                    if !exact || i == first {
                        self.edge(a, mf);
                    }
                }
            }
        }
        let nspread = self.calls[c].spread.len();
        for j in 0..nspread {
            let s = self.calls[c].spread[j];
            let elems = self.node_l("spread-elems");
            let ek = self.elem_key();
            self.cons(
                s,
                Cons::Load {
                    key: ek,
                    dst: elems,
                },
            );
            if let Some(fa) = rest_fa {
                self.edge(elems, fa);
            }
            if let Some(m) = merged {
                self.edge(elems, m);
            }
            if let Some(mf) = merged_front {
                self.edge(elems, mf);
            }
            let mut pos = Vec::new();
            for i in 0..terms.len() {
                if caps[i].is_some() {
                    continue;
                }
                if terms[i] != NO_NODE {
                    pos.push((i, terms[i]));
                }
                if self.nodes[fparams[i] as usize].obs {
                    pos.push((i, fparams[i]));
                }
            }
            match self.calls[c].spread_pos.filter(|_| nspread == 1) {
                Some(sp) => self.spread_pos_bind(s, sp, &pos),
                None => {
                    for (_, d) in pos {
                        self.edge(elems, d);
                    }
                }
            }
        }
        let r = self.sum.insts[inst as usize].ret;
        if r == NO_NODE {
            return;
        }
        let cret = self.call_result_dst(call, f);
        if self.ret_param_into(call, f) {
            return;
        }
        if !self.rel_into(call, inst + 1, &terms) {
            // A summary consisting only of an unwritten parameter copied
            // to its return passes this call's value back. Its shared
            // instance still observes every argument, but the caller must
            // not receive other calls' values (e.g. an identity helper
            // returning two distinct function arguments).
            let s = &self.sum.of[&f];
            let copy = match s.edges.as_slice() {
                [(from, to)]
                    if *to == s.ret
                        && is_slot(*from)
                        && is_slot(*to)
                        && s.seeds.is_empty()
                        && s.cons.is_empty()
                        && s.calls.is_empty()
                        && s.births.is_empty()
                        && s.closures.is_empty()
                        && self.calls[c].spread.is_empty() =>
                {
                    s.params
                        .iter()
                        .position(|p| p == from)
                        .filter(|&i| s.rel[i] && caps[i].is_none())
                }
                _ => None,
            };
            if let Some(i) = copy {
                match self.calls[c].args.get(i).copied() {
                    Some(a) => self.edge(a, cret),
                    None => self.add_prim(cret, prim::UNDEF),
                }
            } else {
                self.edge(r, cret);
            }
        }
    }

    /// Relative transfer (DECISIONS 44 (b)): with markers in the unit and
    /// no spread argument, what run `run`'s result returns of a relative
    /// parameter's marker family is `call`'s argument there. False when
    /// the call takes the result as it is (a copy edge).
    pub(crate) fn rel_into(&mut self, call: CallId, run: u32, params: &[NodeId]) -> bool {
        let c = call as usize;
        let n = params.len().min(self.calls[c].args.len());
        let rel: Vec<usize> = (0..n)
            .filter(|&i| params[i] != NO_NODE && self.nodes[params[i] as usize].rel)
            .collect();
        if self.param_marker.is_empty() || !self.calls[c].spread.is_empty() || rel.is_empty() {
            return false;
        }
        let r = self.run_ret(run);
        let cret = self.call_result_dst(call, self.run_fn(run));
        self.rel(|| format!("copy {r} {cret}"));
        self.cons(r, Cons::RetInto { call, run });
        for i in rel {
            let a = self.calls[c].args[i];
            self.cons(
                a,
                Cons::ArgInto {
                    call,
                    run,
                    i: i as u32,
                },
            );
        }
        true
    }

    /// The result node and the parameters of run `run`.
    fn run_ret(&self, run: u32) -> NodeId {
        match run & FN_RUN {
            0 => self.sum.insts[(run - 1) as usize].ret,
            _ => self.funcs[(run & !FN_RUN) as usize].ret,
        }
    }

    fn run_params(&self, run: u32) -> &[NodeId] {
        match run & FN_RUN {
            0 => &self.sum.insts[(run - 1) as usize].params,
            _ => &self.funcs[(run & !FN_RUN) as usize].params,
        }
    }

    /// `Cons::RetInto`: run `run`'s result values `toks` reach `call`'s
    /// result. A token of the family of the run's argument marker for
    /// parameter i (while it stays in its run) is that parameter's value at
    /// this call: for each marker `m` of the call's argument i, the same
    /// token of `m` (`Model::lift`). Every other token arrives as itself.
    pub(crate) fn ret_into(&mut self, call: CallId, run: u32, toks: Tokens<'_>, prim: u16) {
        let cret = self.call_result_dst(call, self.run_fn(run));
        let mut raw: Vec<Tok> = Vec::new();
        let mut lifted: Vec<Tok> = Vec::new();
        let mut args: Vec<Option<Vec<Tok>>> = Vec::new();
        for &t in toks {
            let (b, h) = self.fam.get(t as usize).copied().unwrap_or((0, 0));
            if h != run {
                raw.push(t);
                continue;
            }
            let Some(i) = self.param_of(run, b) else {
                raw.push(t);
                continue;
            };
            if args.len() <= i {
                args.resize(i + 1, None);
            }
            if args[i].is_none() {
                args[i] = Some(self.arg_markers(call, i));
            }
            for &m in args[i].as_ref().unwrap() {
                // Each lifted token is solve work, as a delivery is.
                self.charge_work(1);
                let x = self.lift(m, b, t);
                lifted.push(x);
            }
        }
        raw.extend(lifted);
        self.add(cret, &raw, prim);
    }

    /// `Cons::ArgInto`: argument i of `call` gains `toks`; each marker
    /// among them is what run `run`'s result returns of the parameter's
    /// marker family so far (`ret_into` lifts the later ones).
    pub(crate) fn arg_into(&mut self, call: CallId, run: u32, i: u32, toks: Tokens<'_>) {
        let ms: Vec<Tok> = toks
            .iter()
            .copied()
            .filter(|&t| self.is_marker(t))
            .collect();
        if ms.is_empty() {
            return;
        }
        let p = self.run_params(run)[i as usize];
        let Some(&b) = self.arg_marker_of.get(&p) else {
            return;
        };
        if self.fam_home(b) != run {
            return;
        }
        let r = self.run_ret(run);
        let held: Vec<Tok> = self
            .family(b)
            .into_iter()
            .filter(|&t| self.nodes[r as usize].pts.contains_tok(t))
            .collect();
        if held.is_empty() {
            return;
        }
        let mut out = Vec::with_capacity(ms.len() * held.len());
        for &m in &ms {
            for &t in &held {
                self.charge_work(1);
                out.push(self.lift(m, b, t));
            }
        }
        let cret = self.call_result_dst(call, self.run_fn(run));
        self.add(cret, &out, 0);
    }

    /// Where a run of `f` bound at `call` returns: the call's result, or
    /// for a `new` of summarized `f` its body-result node (`Model::ctor_body`:
    /// the [[Call]] result is not the `new` result, ECMA-262 10.2.2).
    fn call_result_dst(&self, call: CallId, f: FnIdx) -> NodeId {
        match self.ctor_body.get(&(call, f)) {
            Some(&b) => b,
            None => self.calls[call as usize].ret,
        }
    }

    /// The function of run `run`.
    fn run_fn(&self, run: u32) -> FnIdx {
        match run & FN_RUN {
            0 => self.sum.insts[(run - 1) as usize].f,
            _ => run & !FN_RUN,
        }
    }

    /// The parameter of run `run` whose argument marker is `b`.
    fn param_of(&self, run: u32, b: Tok) -> Option<usize> {
        self.run_params(run)
            .iter()
            .position(|p| self.arg_marker_of.get(p) == Some(&b))
    }

    /// The markers argument i of `call` holds now (none for an argument
    /// the call does not pass: the parameter is `undefined` there).
    fn arg_markers(&self, call: CallId, i: usize) -> Vec<Tok> {
        let Some(&a) = self.calls[call as usize].args.get(i) else {
            return Vec::new();
        };
        let mut v = Vec::new();
        self.nodes[a as usize].pts.sorted_into(&mut v);
        v.retain(|&t| self.is_marker(t));
        v
    }

    /// A compiled function without a summary has one body for every call:
    /// that body is its run (`FN_RUN | f`), so its parameters' markers are
    /// tokens there and its result returns them to each call relative to
    /// it (DECISIONS 44 (b)), not as a crossing marker (MRK). Each
    /// parameter gets a binding the calls write and nothing in the body
    /// does; the body's variable takes the binding and the writes (as
    /// `bind_written_params` does for a summary).
    fn run_unsummarized(&mut self) {
        let one = |m: &Self, f: FnIdx| {
            f != NO_FN && !m.summarized(f) && m.funcs[f as usize].func_id != u32::MAX
        };
        for n in 0..self.nodes.len() {
            let f = self.node_fn[n];
            if one(self, f) && !self.nodes[n].obs && self.nodes[n].frame == 0 {
                self.nodes[n].frame = FN_RUN | f;
            }
        }
        for f in 0..self.funcs.len() as FnIdx {
            if !one(self, f) {
                continue;
            }
            let run = FN_RUN | f;
            let ret = self.funcs[f as usize].ret;
            if ret != NO_NODE {
                self.nodes[ret as usize].frame = run;
                self.nodes[ret as usize].result = true;
            }
            for i in 0..self.funcs[f as usize].params.len() {
                let p = self.funcs[f as usize].params[i];
                if p == NO_NODE {
                    continue;
                }
                let b = self.node_l("param-bind");
                self.set_owner(b, f);
                self.nodes[b as usize].frame = run;
                self.nodes[b as usize].rel = true;
                self.nodes[p as usize].frame = run;
                // The binding stands at the parameter's declaration (the
                // position generation recorded for the parameter's node).
                let saved = self.stop_top.as_mut().map(|s| {
                    let at = s
                        .node_pos
                        .get(p as usize)
                        .copied()
                        .unwrap_or(crate::topstop::NOPOS);
                    std::mem::replace(&mut s.gen_pos, at)
                });
                self.edge(b, p);
                if let (Some(s), Some(g)) = (self.stop_top.as_mut(), saved) {
                    s.gen_pos = g;
                }
                self.funcs[f as usize].params[i] = b;
            }
        }
    }

    /// The result node `call` sees from `f`: none for a summarized `f`
    /// (each instance's result is wired into the call's), else its own.
    pub(crate) fn ret_for(&self, _call: CallId, ft: Tok) -> NodeId {
        let f = self.tok_fn(ft);
        if self.summarized(f) {
            NO_NODE
        } else {
            self.funcs[f as usize].ret
        }
    }

    /// Unknown code calls summarized `f`: unknown arguments, the result escapes.
    pub(crate) fn escape_summarized(&mut self, ft: Tok, reason: u32) {
        let f = self.tok_fn(ft);
        let inst = self.instance((2, 0, ft));
        let why = |m: &Self| format!("param of escaped function: {}", m.reasons[reason as usize]);
        let terms = self.sum.insts[inst as usize].params.clone();
        let fparams = self.funcs[f as usize].params.clone();
        let contract = self.contract_fns.contains(&f);
        // DECISIONS 119: published through its contract only, a parameter
        // is its marker, which stands for the whole argument (an object,
        // a function or a primitive): no ⊤ and no primitive kinds beside it.
        // The reader replays what the body does to it; emitters read it as
        // ⊤ (`Model::bare_marker`).
        let contract_only = contract && self.pub_reason == Some(reason);
        // A closed function's callers are known: what they pass, through
        // its publication only (decision 19).
        let closed = if self.closed_pub_reason == Some(reason) {
            self.closed_params.get(&f).cloned()
        } else {
            None
        };
        for (i, &p) in fparams.iter().enumerate() {
            // A hidden capture parameter holds its class environment slot
            // whoever constructs (DECISIONS 117).
            if let Some(env) = self.capture_param(f, i) {
                for d in [terms[i], p] {
                    if d != NO_NODE {
                        self.edge(env, d);
                    }
                }
                continue;
            }
            let mk = contract.then(|| self.param_marker_tok(f, i as u32));
            for d in [terms[i], p] {
                if d != NO_NODE {
                    match closed.as_ref().and_then(|c| c.get(i).copied()) {
                        Some(a) => self.edge(a, d),
                        None => {
                            if !contract_only {
                                self.add_top(d, why);
                                self.add_prim(d, prim::ALL);
                            }
                        }
                    }
                    if let Some(mk) = mk {
                        self.add_tok(d, mk);
                    }
                    // DECISIONS 148: what the running units pass, beside it.
                    if contract_only {
                        if let Some(&a) = self.method_params.get(&f).and_then(|v| v.get(i)) {
                            if a != NO_NODE {
                                self.edge(a, d);
                            }
                        }
                    }
                }
            }
        }
        // Unknown arguments are the elements of the run's fresh rest array,
        // never the array itself (as for an unsummarized function).
        let rest = self.sum.insts[inst as usize].rest;
        if rest != NO_NODE && !contract_only {
            let fa = self.field_any_node_of_node(rest);
            self.add_top(fa, why);
            self.add_prim(fa, prim::ALL);
        }
        let r = self.sum.insts[inst as usize].ret;
        if r != NO_NODE {
            if contract {
                // Design §11.2: the result is checked after the solve.
                self.contract_rets.push((f, r));
            }
            // Beyond its publication (an export or a published literal's
            // field, DECISIONS 210, or known closed callers, DECISIONS 19),
            // unknown code calls it and retains its result.
            if self.unknown_caller(f, reason) {
                self.sink_node(r, reason);
            }
        }
    }

    /// Accessor group binding of summarized `f`: the group's setter value
    /// into the first parameter, or the getter result into the group's.
    /// The group's receivers (`this`) are the instance's `this`: what the
    /// accessor reads or writes on its receiver flows through this
    /// instance, as its result and its parameter do.
    pub(crate) fn group_summarized(
        &mut self,
        ft: Tok,
        this: Option<NodeId>,
        sp: NodeId,
        ar: NodeId,
        setter: bool,
    ) {
        let f = self.tok_fn(ft);
        let inst = self.instance(if setter { (3, sp, ft) } else { (4, ar, ft) });
        let it = self.sum.insts[inst as usize].this;
        if let Some(this) = this {
            if it != NO_NODE {
                self.edge(this, it);
            }
        }
        for i in usize::from(setter)..self.funcs[f as usize].params.len() {
            let t = self.sum.insts[inst as usize].params[i];
            if t != NO_NODE {
                self.add_prim(t, prim::UNDEF);
            }
            let p = self.funcs[f as usize].params[i];
            if self.nodes[p as usize].obs {
                self.add_prim(p, prim::UNDEF);
            }
        }
        if setter {
            if let Some(&p0) = self.funcs[f as usize].params.first() {
                let t = self.sum.insts[inst as usize].params[0];
                if t != NO_NODE {
                    self.edge(sp, t);
                }
                if self.nodes[p0 as usize].obs {
                    self.edge(sp, p0);
                }
            }
        } else {
            let r = self.sum.insts[inst as usize].ret;
            if r != NO_NODE {
                self.edge(r, ar);
            }
        }
    }

    /// A summarized `f` whose `this` has values from generation: its
    /// shared instance.
    pub(crate) fn eager_this(&mut self, f: FnIdx) {
        let s = self.sum.of[&f].clone();
        if is_slot(s.this) {
            let sl = s.this & !SLOT;
            let ft = self.funcs[f as usize].token;
            let fed = s.seeds.iter().any(|x| x.0 == sl)
                || s.edges.iter().any(|e| e.1 == s.this && !is_slot(e.0));
            if fed && self.instantiable(ft) {
                self.instance((1, LAY_NONE, ft));
            }
        }
    }

    /// Queue step `d` until summaries exist, at the program position of
    /// what runs now (`StopTop::cur_pos`).
    pub(crate) fn defer(&mut self, d: Deferred) {
        if let Some(s) = self.stop_top.as_ref() {
            let p = s.cur_pos();
            self.sum.deferred_pos.push(p);
        }
        self.sum.deferred.push(d);
    }

    /// After generation: summaries, observation nodes, then every queued
    /// binding.
    pub fn summarize_and_replay(&mut self) {
        let t0 = std::time::Instant::now();
        self.sum.n_prog = self.calls.len();
        self.sum.n_prog_atoms = self.atoms.len();
        build_summaries(self);
        for n in 0..self.nodes.len() {
            if self.nodes[n].obs {
                continue;
            }
            for c in &self.nodes[n].cons {
                if let Cons::Call { call } = *c {
                    if (call as usize) < self.sum.n_prog && !self.sum.templates.contains(&call) {
                        self.sum.site_calls.insert(call);
                    } else if self.sum.templates.contains(&call) {
                        self.sum.site_tmpls.insert(call);
                    }
                }
            }
        }
        self.detach_foreign();
        self.sum.ready = true;
        self.run_unsummarized();
        self.mark_params();
        let deferred = std::mem::take(&mut self.sum.deferred);
        let deferred_pos = std::mem::take(&mut self.sum.deferred_pos);
        let nd = deferred.len();
        for (di, d) in deferred.into_iter().enumerate() {
            // The step stands where generation deferred it.
            let p = deferred_pos.get(di).copied();
            let saved = match (self.stop_top.as_mut(), p) {
                (Some(s), Some(p)) => Some(s.replay_at(p)),
                _ => None,
            };
            match d {
                Deferred::Bind(call, t) => self.bind_args(call, t),
                Deferred::Escape(f, reason) => self.escape_fn_params(f, reason),
                Deferred::Group(holder, key, f, setter) => self.group_bind(holder, key, f, setter),
                Deferred::RetObjects(call, f, dst) => self.ctor_ret_objects(call, f, dst),
                Deferred::This(call, f, x) => self.this_into(call, f, x),
                Deferred::ThisTo(f, origin) => self.this_lookup(f, origin),
                Deferred::EscapeThis(f, reason) => self.escape_this(f, reason),
                // A summary's call: its instances construct.
                Deferred::Construct(call, _)
                | Deferred::ReflectConstruct(call, _, _)
                | Deferred::NewNamed(_, call)
                    if self.sum.templates.contains(&call) => {}
                Deferred::Construct(call, t) => self.construct(call, t),
                Deferred::ReflectConstruct(call, target, new_target) => {
                    self.reflect_construct(call, target, new_target)
                }
                Deferred::NewNamed(name, call) => self.new_named(name, call),
                Deferred::ForIn(call, ft, t, l) => self.for_in_tok(call, ft, t, l),
                // A summary's call: its instances run the method.
                Deferred::Native(_, _, call) if self.sum.templates.contains(&call) => {}
                Deferred::Native(r, key, call) => self.with_native(call, |m, call| {
                    crate::builtins::native_method_at(m, r, key, call)
                }),
            }
            if let (Some(s), Some(saved)) = (self.stop_top.as_mut(), saved) {
                s.replay_done(saved);
            }
        }
        // A `this` with values from generation (static blocks, field
        // initializers, literal methods): the shared instance runs the
        // effect even when no call does.
        let mut fs: Vec<FnIdx> = self.sum.of.keys().copied().collect();
        fs.sort_unstable();
        for f in fs {
            // D2: an inert one's when it activates (`wake_activated`).
            if !self.fn_inert(f) {
                self.eager_this(f);
            }
        }
        self.fill_instances();
        self.sum.stats = format!(
            "{} replayed {} in {:.1} ms",
            self.sum.stats,
            nd,
            t0.elapsed().as_secs_f64() * 1000.0
        );
    }
}

#[path = "summary/compose.rs"]
mod compose;
pub use body::compress;
use compose::compose;
