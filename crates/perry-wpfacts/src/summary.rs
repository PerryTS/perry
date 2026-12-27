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
    /// Rule R-ARGS-RUN: the run no site, object or value keys (the
    /// no-context run) of function value `Tok` (`Inst::tok`): its rest array
    /// or `arguments` object is born per (template, function value), a real
    /// join token, never shared with another function value's run.
    /// Rule R-ARGS-FN: and the run of function value `Tok` in any other
    /// birth context; the entry's site is then that context (`run_ctx`).
    Run(Tok),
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
/// `new` of a constructible native function: its body's run (rule NEWNATIVE).
pub const MK_NATIVE_NEW: u8 = 12;
/// A call of `Reflect.apply` / `Reflect.construct` as a value
/// (`builtins::reflect_statics`).
pub const MK_REFLECT_APPLY: u8 = 13;
pub const MK_REFLECT_CONSTRUCT: u8 = 14;
/// Implicit or forwarded `super(...)` in a derived class with instance fields
/// (`Model::run_ctor_chain`).
pub const MK_SUPER_DERIVED: u8 = 15;
/// `NewPromiseCapability(C)` when a Promise static runs with a non-`%Promise%`
/// constructor as `this` (`builtins::namespace_calls::statics`).
pub const MK_PROMISE_CAP: u8 = 16;
/// The adder call of a collection constructor run with another new target
/// (`builtins::new_target_collection_adder`).
pub const MK_NEW_TARGET_ADDER: u8 = 17;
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
/// Not a closure the summary creates: the function object that runs it
/// (`Model::active_fn`).
pub const CAP_ACTIVE: u8 = 3;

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
/// a prototype's methods with `this` = the origin token, a primitive's, or
/// those of the primitive kinds ToString / unboxing makes of a receiver that
/// is no such primitive (`builtins::converted_method`).
#[derive(Clone, Copy, Debug)]
pub enum NativeRecv {
    Own(Tok),
    Proto(Tok, Tok),
    Prim(u16),
    Converted(u16),
}

/// Slot, tokens, primitive mask, own-test refutation, and the string
/// component for a synthetic slot without an observation node.
pub type Seed = (u32, Vec<Tok>, u16, bool, StrSet);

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
    pub seeds: Vec<Seed>,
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

impl Summary {
    /// The shared node of each slot an instance makes afresh: every slot
    /// but the outer ones, in slot order.
    pub(crate) fn fresh_slots(&self) -> impl Iterator<Item = NodeId> + '_ {
        let outer: crate::pts::FxHashSet<u32> = self.outer.iter().copied().collect();
        (0..)
            .zip(&self.orig)
            .filter(move |(i, _)| !outer.contains(i))
            .map(|(_, &o)| o)
    }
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
    /// The value that keys the run (`RunVal`); `RunVal::Any`: whatever the
    /// calls pass.
    pub val: RunVal,
    /// Rule SHARED-SITE-FN: the function value the kind-9 runs below this
    /// run are keyed by (`Model::shared_ctx`): a run keyed by its function
    /// value alone (kind 1, `LAY_NONE`) hands its own token, a kind-9 run
    /// the value its key holds, unchanged; every other run none.
    pub hands: Option<Tok>,
}

/// The value that keys a run beside its (kind, layout, function)
/// (`Inst::val`, the fourth key component): the one value the run's keyed
/// parameter holds for the whole call (ECMA-262 10.2.11 binds a parameter
/// to its argument; a parameter never written is that value throughout).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunVal {
    /// No value keys the run: its parameters hold whatever the calls pass
    /// (the run every other call shares).
    Any,
    /// The function value the called parameter is bound to
    /// (`Summary::called`).
    Func(Tok),
    /// The String constant (atom) the switch or key parameter is
    /// (`Summary::switch`), or a Number run's solver spelling
    /// (`Model::num_run_val`).
    Atom(u32),
    /// Rule M1: the run of every primitive value of the switched argument
    /// that is no String (its `prim` kinds): strictly equal to no
    /// string-literal case (ECMA-262 7.2.16: another type), it enters the
    /// default clause and runs on from there (14.12.4), else no clause.
    Prim(u16),
}

impl RunVal {
    /// The number the recorder's `I` line prints for the value (`None`:
    /// the shared run).
    pub(crate) fn recorder_code(self) -> Option<u32> {
        match self {
            RunVal::Any => None,
            RunVal::Func(t) => Some(t),
            RunVal::Atom(x) => Some(x),
            RunVal::Prim(kinds) => Some(0xFFFF_0000 | kinds as u32),
        }
    }
}

/// Rule PXGET: the key shape of a trap call for an access under any key.
pub const TRAP_ANY: u32 = u32::MAX;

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
    /// entry, 5 a birth run (the constructor chain or field initializer of
    /// the object token being born), 6 a for-in body's run for one key (the key's atom, FVA 4.3b),
    /// 7 a closure maker's run for one call site (rule C, `closure_maker`:
    /// the call's template, so one run per site of the program text).
    /// 8 a Proxy trap's run for one key shape (rule PXGET: `trap_ctx`).
    /// 9 a call of a shared run, for the call's template and the function
    /// value the caller's run hands down (rules SHARED-SITE-RUN and
    /// SHARED-SITE-FN, `shared_run_site`; the pair is interned,
    /// `shared_ctx`): no site run, so its own calls are template runs again.
    /// The fourth component is the function value a run's called
    /// parameter is bound to (`Summary::called`), else `RunVal::Any`.
    /// Nothing in a key is another instance: the count is (sites +
    /// object tokens + layouts) x functions, and the object tokens are the
    /// program's birth sites under their maker contexts (`made_of`).
    pub inst_key: FxHashMap<(u8, u32, Tok, RunVal), u32>,
    /// Calls that exist when summaries are built: the program's calls.
    pub n_prog: usize,
    /// Templates already allocated when summaries begin. A constructor's
    /// receiver from one of these templates at a text birth is a finite key.
    pub n_prog_tmpls: usize,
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
    /// Kind-9 run contexts: id -> (the call's template site, the function
    /// value the caller's run hands down: `Inst::hands`), interned
    /// (`Model::shared_ctx`).
    pub shared_ctx: Vec<(CallId, Option<Tok>)>,
    pub shared_ctx_of: FxHashMap<(CallId, Option<Tok>), u32>,
    /// A call an instance made -> the instance's lexical context
    /// (`Inst::lay`): what the call births is per (site, context).
    pub call_lay: FxHashMap<CallId, (u32, u32)>,
    /// Value chains (`Inst::vc`): id -> (parent chain, function, value),
    /// interned (`vctx_of`). A closure's runs extend the chain of the run
    /// that made it; a callee's run starts its own. The length is bounded
    /// by the source's closure nesting depth.
    pub vctx: Vec<(u32, FnIdx, RunVal)>,
    pub vctx_of: FxHashMap<(u32, FnIdx, RunVal), u32>,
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
    /// (site, function) for every kind-0 run: the functions that run at a
    /// site. A closure run stands at its maker's site (`Inst::lay`), so the
    /// chain NESTED-SITE-RUN walks holds these functions too.
    pub site_fns: FxHashSet<(u32, FnIdx)>,
    /// The nested-site runs of each function, and of all (NESTED-SITE-RUN).
    pub nested_runs: FxHashMap<FnIdx, u32>,
    pub nested_total: usize,
    /// Calls that belong to a summary: the shared body never runs them.
    pub templates: FxHashSet<CallId>,
    pub stats: String,
    /// Instances whose interface exists but whose entries are not applied
    /// yet: filled from the solver's top level (`fill_instances`), never
    /// nested inside the rule application that asked for them.
    pub pending: Vec<(u32, Vec<NodeId>)>,
    /// Summarized function -> the node of its `this` values no call is
    /// behind (literal methods, contract getters): each value binds its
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
    /// born there, and a maker below an object of its own template stands
    /// for that object (`recursive_maker`).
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
    /// `sink_calls` and `free_births` of each summary, with the summary
    /// they were read from.
    pub(crate) sink_of: FxHashMap<FnIdx, (Rc<Summary>, Rc<Vec<SinkCall>>, Rc<Vec<u8>>)>,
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
/// Rule R-RUN-IMAGE: a literal birth (`Summary::births`, same index) whose
/// contents at birth are run-free: every value generation writes into it at
/// the birth (`Cons::BirthField` on its slot) is an absolute node or a
/// constant (a seed slot of primitives nothing else writes or reads).
pub(crate) const RUN_FREE: u8 = 1;
/// As `RUN_FREE`, with an outer slot among the values: shared only by the
/// runs with no closure context (it is then the template's own node).
pub(crate) const RUN_FREE_OUTER: u8 = 2;

/// Per literal birth of `s`: `RUN_FREE`, `RUN_FREE_OUTER` or 0 (a value of
/// the run's own frame). Decided from the summary alone, so the same for
/// every run of it. A rest array or an `arguments` object is written by the
/// call's binding, not at its birth: `fill_instance` never takes it for
/// run-free (8.6.3, 10.4.4.6/10.4.4.7; `call_filled`).
pub(crate) fn free_births(s: &Summary) -> Vec<u8> {
    let n = s.nslots as usize;
    let ix = |x: NodeId| (x != NO_NODE && x & SLOT != 0).then(|| (x & !SLOT) as usize);
    let mut outer = vec![false; n];
    for &o in &s.outer {
        outer[o as usize] = true;
    }
    let mut konst = vec![false; n];
    for (sl, toks, ..) in &s.seeds {
        if toks.is_empty() {
            konst[*sl as usize] = true;
        }
    }
    // A constant seed slot stays one only while nothing else touches it:
    // no edge into it, no call result, no rule but a birth field's read.
    for &(_, b) in &s.edges {
        if let Some(i) = ix(b) {
            konst[i] = false;
        }
    }
    for (_, cs) in &s.calls {
        if let Some(i) = ix(cs.ret) {
            konst[i] = false;
        }
    }
    for (h, c) in &s.cons {
        if matches!(c, Cons::BirthField { .. }) {
            continue;
        }
        for x in std::iter::once(*h).chain(cons_fields(c).0) {
            if let Some(i) = ix(x) {
                konst[i] = false;
            }
        }
    }
    let mut st = vec![RUN_FREE; n];
    for (h, c) in &s.cons {
        let Cons::BirthField { src, .. } = *c else {
            continue;
        };
        let Some(h) = ix(*h) else { continue };
        st[h] = match ix(src) {
            _ if st[h] == 0 => 0,
            None => st[h],
            Some(j) if konst[j] => st[h],
            Some(j) if outer[j] => RUN_FREE_OUTER,
            Some(_) => 0,
        };
    }
    s.births.iter().map(|&(sl, _)| st[sl as usize]).collect()
}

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
mod fill;
mod for_in;
mod layout;
mod this_arg;
mod vals;
mod wire;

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
                | Cons::IterSelf { dst }
                | Cons::Falsy { dst }
                | Cons::NotBuffer { dst, .. }
                | Cons::CallableValues { dst }
                | Cons::StackOverride { dst }
                | Cons::NotObjectProto { dst }
                | Cons::NotInstance { dst, .. }
                | Cons::MemberOf { dst, .. }
                | Cons::NotRegExp { dst }
                | Cons::NotNull { dst }
 | Cons::RecordEntry { dst, .. }
 | Cons::ArrayRecordEntry { dst }
 | Cons::SpreadOther { dst }
 | Cons::SpreadPosSrc { dst }
 | Cons::EventsPart { dst, .. }
 | Cons::SpreadForeign { dst, .. }
                | Cons::TypeIs { dst, .. }
                | Cons::Objects { dst }
                | Cons::TypeofObject { dst, .. }
                | Cons::PrimEqual { dst, .. }
                | Cons::PrimNoneOf { dst, .. }
                | Cons::TypeofValue { dst }
                | Cons::Brand { dst, .. }
                | Cons::NotUndefined { dst }
                // The gate of an own-only read runs where the read does.
                | Cons::OwnGate { dst, .. } => Some(dst),
                // Rule R-OBS-IN: `k in o` answers from what `o` holds (a
                // read, ECMA-262 13.10.1, 7.3.12 HasProperty), and a test on
                // it gates the arm it selects (DEADARM). The shared body
                // answers on the tokens every call passes, so its arms open
                // where some run's do and its reads stay a superset of every
                // run's. The chain walk (a Proxy `has` trap) is an effect and
                // stays with the runs (`apply_loads`).
                Cons::HasProp { dst, .. } if dst != NO_NODE => Some(dst),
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
            | Cons::ImportSpec { call, .. }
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
                self.nodes[ret as usize].set_result(true);
            }
            for i in 0..self.funcs[f as usize].params.len() {
                let p = self.funcs[f as usize].params[i];
                if p == NO_NODE {
                    continue;
                }
                let b = self.node_l("param-bind");
                self.set_owner(b, f);
                self.nodes[b as usize].frame = run;
                self.nodes[b as usize].set_rel(true);
                self.nodes[p as usize].frame = run;
                // The binding stands at the parameter's declaration (the
                // position generation recorded for the parameter's node).
                let saved = self.stop_top.as_mut().map(|s| {
                    let at = s.origins.node_pos(p);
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
                                let bound = crate::family_reach::param_bound(self, reason);
                                let sv = self.seed_fn_enter(f);
                                self.add_top_bounded(d, bound, why);
                                self.seed_fn_leave(sv);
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
        if rest != NO_NODE {
            // Rule R-REST-LEN: unknown callers pass any number.
            self.rest_len_bind(rest, 0, i64::from(u32::MAX));
        }
        if rest != NO_NODE && !contract_only {
            let fa = self.field_any_node_of_node(rest);
            let bound = crate::family_reach::param_bound(self, reason);
            self.add_top_bounded(fa, bound, why);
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
        self.sum.n_prog_tmpls = self.tmpls.len();
        self.sum.n_prog_atoms = self.atoms.len();
        // Rule FN-SIBLING-SITE: a callee holder that is an observation node
        // only through R-FN-BIRTH's capture-free function objects (a
        // sibling's call of `verifyColorSpace` in three.js WebGLTextures)
        // is a plain callee holder still: the runs of those functions read
        // nothing of their maker's run, so its calls keep one run per site.
        // Rule R-GATE-CALLEE: so is a DEADARM gate copy of a plain holder
        // (a module binding called inside an arm whose test is per run).
        // Decided here once, from the slices, before any binding.
        let plain_obs = build_summaries(self);
        for n in 0..self.nodes.len() {
            if self.nodes[n].obs && !plain_obs.contains(&(n as NodeId)) {
                continue;
            }
            for c in self.nodes[n].cons.iter() {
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
            if self.stopped() {
                break;
            }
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
