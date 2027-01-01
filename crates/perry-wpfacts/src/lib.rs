//! Whole-program invariance facts (wpfacts), slice 1.
//!
//! An inclusion-based (Andersen-style) value-flow analysis over the final
//! HIR of every module, failing closed: anything it does not model flows to
//! one ⊤ node. It computes, per birth template (class, object-literal
//! shape, constructor-function body):
//!
//! - F1 writers / readonly-after-construction fields,
//! - F1′ definite birth keys,
//! - F2 field value kinds,
//! - F3 escape (E1–E25, B1–B4), prefix-stable and fixed-layout,
//! - F4 receiver/parameter class sets (as site verdicts),
//! - F5 single method targets.
//!
//! Slice 1 removes no check: codegen consumes only the per-module digest
//! (object-cache key) and, in contract builds, the claims section. See
//! `secret-tests/scratchpad/wpfacts-design-20261012.md`.

pub mod bindings;
mod booleans;
mod born_with;
mod builtins;
pub mod call_kinds;
pub mod canonical_numbers;
mod const_arrays;
mod const_numbers;
mod copies;
mod ctor_phase;
mod decl_units;
pub mod delta;
mod demand;
pub mod derive;
mod diagnostics;
mod dump;
mod dv_watch;
mod element_floors;
mod element_keys;
pub mod family_reach;
pub mod field_read_calls;
mod fill_births;
pub mod frame_closures;
mod r#gen;
mod gen_call;
mod gen_cjs;
mod gen_const;
mod gen_expr;
mod gen_protocol;
mod gen_rest;
mod gen_sources;
mod held_lengths;
mod hold_ledger;
pub mod host;
mod imported_consts;
mod k3_census;
mod laps;
mod ledger;
pub mod list_caps;
mod member_ops;
mod method_identity;
mod method_sites;
pub mod model;
mod named_lengths;
pub mod native_effects;
mod owner_writes;
mod provenance;
pub mod pts;
mod push_fills;
mod quiet_sites;
mod reach;
pub mod records;
mod rest_elems;
mod rest_fields;
mod shadow_writes;
mod site_reps;
mod ta_elements;
mod ta_protos;
mod ta_slice;
mod typeof_kinds;
pub mod zero_absorbs;
pub use shadow_writes::{ShadowLists, ShadowWrites};
mod int_webs;
pub mod signatures;
mod solve;
mod stored;
mod summary;
#[cfg(test)]
mod tests;
mod toint_uses;
pub mod topstop;
pub use gen_cjs::forget_disk;
pub use int_webs::IntCosts;
mod trunc_locals;
pub mod unknown_seeds;
mod unksrc;
mod value_kinds;
mod zero_sign;

pub use bindings::{
    ArrRep, BindingFacts, BodyRef, ElemRep, ElementRead, Enc, ModuleBindings, RecRep, Rep,
};
pub use derive::dispatch::{MethodCallCertificate, elide_enabled};
pub use derive::native_calls::{
    function_member_calls_of, has_own_calls_of, has_own_methods_of, native_member_calls_of,
    pure_reads_of, url_getter_reads_of,
};
pub use derive::{
    Access, ClassTarget, DispatchObligation, ElementFacts, ElementKey, ElementOp, FieldFacts,
    KindFact, KnownRead, ReceiverValue, SiteFacts, TemplateFacts, Verdict, known_reads_of,
};
pub use family_reach::{FamilyReach, FamilyVerdict, NativeDispatch};
pub use field_read_calls::{FieldReadCall, FieldReadDefault};
pub use imported_consts::ImportedConst;
pub use member_ops::{MemberForm, MemberOpFacts};
use perry_hir::Module;
pub use signatures::Signature;

/// Reserved atom for computed-key accessors ("any key").
pub(crate) const STAR_KEY: &str = "\u{1}*";

/// Reserved atom for a write of the global object under every key the realm
/// does not declare (`%Global%`): the program's own globals. Interpreted code
/// holds the global object and writes those, never a realm-declared global
/// (owner rule 2026-11-29: it writes no builtin member;
/// `builtins::interpreted_code_runs`).
pub(crate) const PROGRAM_GLOBAL_KEY: &str = "\u{1}prog";

mod native_abi;
pub use native_abi::NativeExterns;
pub use perry_api_manifest::{
    NativeParam, NativePayload, NativeRejection, NativeResult, NativeSignature,
};

/// How far an analysis is, for a thread that shows it. The number of steps has
/// no known end: it depends on what the solver finds.
#[derive(Debug, Default)]
pub struct Progress {
    /// Of the whole facts phase, the activation pass included. Rises while the
    /// solver works.
    pub steps: std::sync::atomic::AtomicU64,
    /// The solver is done; what follows reads its result.
    pub solved: std::sync::atomic::AtomicBool,
}

#[derive(Clone, Debug, Default)]
pub struct FactsConfig {
    /// Export body classifications for the compiler diagnostic mode only.
    pub verify_facts: bool,
    /// Export the classified bodies for dead-body removal (`PERRY_FACTS_DCE=1`,
    /// off by default).
    pub dce_bodies: bool,
    /// Modules the program loads besides the ones no edge enters (worker
    /// entries, bundle extensions): their bodies run whatever imports them.
    pub roots: Vec<String>,
    /// Capture observational site data for the existing facts dump only.
    pub diagnostics: bool,
    /// The target processor's costs for the integer webs (`int_webs`).
    pub int_costs: IntCosts,
    /// Record the constraint relations for the independent recomputation.
    pub relations: bool,
    /// No integer intervals (`model::range`): every Number is ⊤
    /// (`PERRY_FACTS_INT_RANGES=0`).
    pub no_int_ranges: bool,
    /// No array length intervals: every Array `length` is ⊤
    /// (`PERRY_FACTS_ARRAY_LENGTHS=0`).
    pub no_array_lengths: bool,
    /// No length floor: growth makes an Array's `length` ⊤ instead of
    /// raising its upper bound (`solve::arr_len`; `PERRY_FACTS_ARRAY_FLOOR=0`).
    pub no_array_floor: bool,
    /// No plain Array births, fused-fill birth or `Rep::Arr`
    /// (`PERRY_FACTS_ARRAY_REPS=0`, DESIGN-p4l1 PR-B).
    pub no_array_reps: bool,
    /// No immutable Arrays and no constant contents
    /// (`PERRY_FACTS_CONST_ARRAYS=0`, `const_arrays`).
    pub no_const_arrays: bool,
    /// Value records (`PERRY_FACTS_VALUE_RECORDS=1`; off unless
    /// set until VR-6): identity observations become `Cons::Identity`.
    pub value_records: bool,
    /// No record signature slots (`PERRY_FACTS_RECORD_SIGNATURES=0`,
    /// VR-3b): a record in a typed call's argument or result
    /// rejects its template.
    pub no_record_signatures: bool,
    /// MATHB1: the namespace pairs are the knob's (`PERRY_NS_PAIRS=1`, perry-hir
    /// `PatchedBuiltins::namespace_pairs`): each is walked as one call of the
    /// member (`Model::ns_pairs`). Off, the pairs a program has are main's
    /// shadow-bit guards, walked as before.
    pub namespace_pairs: bool,
    /// No `Rep::Arr` for a field and no in-floor field read call
    /// (`PERRY_FACTS_ARRAY_FIELDS=0`, DESIGN-p4l1 PR-C3).
    pub no_array_fields: bool,
    /// R1: a `Cons::Range` result widens like any node again, after
    /// `WIDEN_STEPS` growths (`PERRY_FACTS_EXACT_RULES=0`;
    /// `solve::grow_rule_range`).
    pub no_exact_rules: bool,
    /// −0 tolerance off (`PERRY_FACTS_ZERO_SIGN=0`, PR D, `zero_sign`): the
    /// strict interval rules, a possible `-0` makes the result ⊤.
    pub no_zero_sign: bool,
    /// R1: a write of a narrowed local in a branch that always leaves ends
    /// the narrowed reads after the branch again (`PERRY_FACTS_LEAVING_WRITES=0`;
    /// `gen::narrow`, "Writes on a leaving path").
    pub no_leaving_writes: bool,
    /// R-WEB-DERIVED off (`PERRY_FACTS_VERSION_RELAY=0`): the start of an
    /// R-ASSIGNED version (`gen::narrow::push_version`) is a plain copy
    /// target again and widens after `WIDEN_STEPS` growths.
    pub no_version_relay: bool,
    /// R-END-RELAY off (`PERRY_FACTS_END_RELAY=0`): the end node of a
    /// narrowing (`gen::narrow::end_relay_of`) is a copy target that widens
    /// after `WIDEN_STEPS` growths even while only its start reaches it.
    pub no_end_relay: bool,
    /// R-TRIP-BOUND off (`PERRY_FACTS_TRIP_BOUND=0`): a counter stepped in a
    /// constant-trip nest is not capped (`gen::trip_bound`).
    pub no_trip_bound: bool,
    /// An element read's past-the-end `undefined` is unconditional again
    /// (`PERRY_FACTS_ELEM_UNDEF=0`, PR-C1: `Cons::ElemUndef`).
    pub no_elem_undef: bool,
    /// N6 off (`PERRY_FACTS_CONST_NUMBERS=0`): bitwise operators keep their
    /// int32 hull and no module binding is exported as a constant Number
    /// (`const_numbers`).
    pub no_const_numbers: bool,
    /// No guard narrowing, predicate summaries or String code intervals
    /// (`gen::narrow` guards; `PERRY_FACTS_GUARD_RANGES=0`).
    pub no_guard_ranges: bool,
    /// No presence narrowing: a truthy or non-nullish guard leaves the
    /// local's `null`/`undefined` (`gen::narrow` guards;
    /// `PERRY_FACTS_GUARD_PRESENCE=0`).
    pub no_guard_presence: bool,
    /// OPTIMISTIC rule, default off, measurement only (owner 2026-11-12;
    /// `PERRY_FACTS_OPTIMISTIC_JSON_KEY=1`): `Model::json_key_optimistic`.
    pub optimistic_json_key: bool,
    /// DECISIONS 217: `--allow-computed-proto-writes`. On: a [[Set]] whose key is
    /// computed or copied may name `"__proto__"` where the key's values say so
    /// (the Node treatment, no runtime guard). Off (default): only the source
    /// literal `__proto__` stores under it; codegen guards the rest.
    pub computed_proto_writes: bool,
    /// Manifest contracts. As for primitive externs, a native function can
    /// access program objects only through values delivered to foreign code.
    pub native_externs: NativeExterns,
    /// JSON position classes (`solve::json_pos`) are on. Set (the tests'
    /// control), the objects of one parse are one token.
    pub no_json_positions: bool,
    /// The program links an approved Node-API addon (the driver's
    /// `native_addons`): perry installs the runtime's Node-API host
    /// (`js_runtime_install_node_api_host`) only then, and without it a
    /// `require` of a `.node` file loads nothing (`node_api_host::hooks::
    /// load_addon` is `None`).
    pub node_addons: bool,
    /// Test-only negative control: plant a wrong fact
    /// (`readonly:T.f`, `prefix_stable:T`, `fixed_layout:T`,
    /// `kind:T.f=num|str|bool|obj`, `definite:T.f`).
    pub sabotage: Option<String>,
    /// The worklist order (test-only, `tests::order_independence`); `None`:
    /// `PERRY_FACTS_ORDER` (`fifo` when unset).
    pub wl_order: Option<crate::model::WlOrder>,
    /// Wall-clock budget (seconds) on generation and solve; past it the
    /// program gets no facts.
    pub budget_secs: Option<u64>,
    /// Per-constraint-kind time profile in the report.
    pub profile: bool,
    /// Optional points-to limit. The node limit is one eighth of this value.
    /// On exhaustion the compiler continues without facts and
    /// [`ProgramFacts::bound_error`] names the limit. Zero disables it.
    pub max_pts: Option<u64>,
    /// Optional deterministic limit on token propagations along edges and
    /// into constraints. Exhaustion and zero behave as for `max_pts`.
    pub max_work: Option<u64>,
    /// The caller sets this flag, from another thread, to stop the analysis
    /// for a reason of its own (the compiler: memory). The analysis reads it
    /// where it reads its limits and in its long loops, drops its graph and
    /// claims nothing, as past a limit. Once set it stays set until the
    /// analysis has returned.
    pub stop: Option<&'static std::sync::atomic::AtomicBool>,
    pub progress: Option<&'static Progress>,
    /// The driver knows the program can run interpreted code (a deferred
    /// `new Function`/`eval` site or `node:vm`). Not a kill (decision 150):
    /// interpreted code is the ⊤ summary node; see
    /// [`ProgramFacts::interp`].
    pub dynamic_code: Option<String>,
    /// The program imports a computed `data:text/javascript,` URL
    /// (`uses_data_url_dynamic_import`): the driver resolves the module
    /// interpreted, at no site of the model, so interpreted code may run from
    /// the start. Every other eval-like source site runs it once its body
    /// runs (DECISIONS 225/235: a direct eval, a `node:vm` function, a call
    /// or construct that may be the Function constructor:
    /// `builtins::interpreted_code_runs`). The link decision
    /// (`dynamic_code`) does not feed the facts.
    pub data_url_import: bool,
    pub dynamic_code_reach: perry_hir::dynamic_code::DynamicCodeReach,
    /// Diagnostics: name where ⊤ came from in each ⊤ site verdict.
    pub explain: bool,
    /// The driver's resolution of every `export … from "src"` source: a
    /// re-export has no import of its source to resolve it by.
    pub export_sources: ExportSources,
    /// Dump only (with `diagnostics`): the birth census records (`birth-*`
    /// lines: arrivals, escapes, the reads and writes of intrinsic keys and
    /// the receiver of a missed intrinsic method call). The compiler sets it
    /// from `PERRY_FACTS_BIRTH_CENSUS`. Facts do not depend on it.
    pub birth_census: bool,
    /// HOSTSURF: the host-surface manifests the link includes for the
    /// compile target, loaded (`host::load`). `None`: perry's realm alone.
    pub host: Option<&'static host::HostTable>,
    /// Module path -> (the WRAPPED source text perry parsed, the newlines of
    /// the wrapper prefix) for CJS modules. Only the STOP diagnostics read it,
    /// to name a position's line in the file (`topstop::pos_text`).
    pub wrap_sources: std::collections::HashMap<String, (String, u32)>,
}

impl FactsConfig {
    /// Points-to, work and node limits. Zero means unlimited.
    pub(crate) fn solve_bounds(&self) -> (u64, u64, usize) {
        let max_pts = self.max_pts.unwrap_or(0);
        let max_work = self.max_work.unwrap_or(0);
        (max_pts, max_work, (max_pts / 8) as usize)
    }
}

/// Module path → `export … from` source → the module path it resolves to.
pub type ExportSources =
    std::collections::HashMap<String, std::collections::HashMap<String, String>>;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub modules: usize,
    pub templates: usize,
    pub fact_units: usize,
    pub nodes: usize,
    pub constraints: u64,
    pub tokens: usize,
    pub functions: usize,
    pub gen_ms: f64,
    pub solve_ms: f64,
    pub derive_ms: f64,
    /// Wall time of each step of the derive, in the order they ran
    /// (`laps::Laps`).
    pub derive_steps: Vec<(&'static str, f64)>,
    pub pops: u64,
    /// Summary instances, the shared ones among them, and calls expanded
    /// into their caller's summary.
    pub instances: u64,
    pub shared_instances: u64,
    pub composed: u64,
    /// Calls the solver made (a builtin calling back, a bound target, a
    /// protocol step: `Model::solver_call`).
    pub solver_calls: u64,
    /// Rule R-SHARED-RELAY: store relays made, and store applications that
    /// were one edge into a relay.
    pub store_relays: u64,
    pub store_relay_uses: u64,
    /// Rule R-SHARED-RELAY for reads: relays made, and applications of a
    /// read whose own-field edges were one edge out of a relay.
    pub load_relays: u64,
    pub load_relay_uses: u64,
    /// Of those, by an application that covered a part of its set.
    pub load_relay_part_uses: u64,
    /// Rule KEY-REPLAY: replays of a computed read's key rule that took the
    /// key node's kept answer.
    pub key_replays: u64,
    /// Closure contexts made (design §14.2).
    pub contexts: u64,
    /// Rule REQLIT: summary runs of one Number literal.
    pub num_runs: u64,
    /// Solve work done (see `FactsConfig::max_work`).
    pub work: u64,
    /// The facts phase's work: `work` and every earlier pass's (the
    /// activation pass, earlier rounds, a restart), what the budget counts.
    pub phase_work: u64,
    /// The solve hit its budget: no facts were claimed.
    pub aborted: bool,
    /// Legacy report field. An exhausted budget aborts the solve.
    pub widened: bool,
    /// Legacy report field retained for readers of solver statistics.
    pub widened_stop: bool,
    /// Contract checks run after the solve (§11.2): none past a limit.
    pub top_calls: u64,
    /// Rule G2 filters (`Cons::FieldTruthy`): rules, and the rules whose
    /// result left out at least one object token of their host.
    pub field_truthy: (u64, u64),
    /// Dump only: `# ftr` rows (`field_truthy_rows`).
    pub field_truthy_rows: Vec<String>,
    /// Dump only: solve counters (`solve_counters`).
    pub solve_counters: Vec<String>,
    /// (constraint kind, applications, ms), most expensive first.
    pub profile: Vec<(String, u64, f64)>,
    pub pts_entries: u64,
    /// The largest points-to sets: (node label, size, token-kind mix).
    pub big_nodes: Vec<(String, usize, String)>,
    /// Rule R1: how many program fields of built-in objects, the largest
    /// first (`holder.key`, set size), the sinks (`Model::r1_sinks`).
    pub builtin_fields: (usize, Vec<(String, usize)>, [u64; 4]),
}

/// Stable body identity at the canonical HIR boundary: canonical module
/// path, HIR function/body id, and the existing synthetic-context name.
/// Ordinary bodies use an empty name; synthetic holding contexts preserve
/// their existing name identity. No model node, frame or instance id enters
/// this identity. Module indices are remapped to paths when exporting it.
pub type BodyIdentity = (String, u32, String);

/// The single exported reach projection: admitted/walked bodies together
/// with synthetic contexts holding sites, produced by existing activation.
/// An interrupted solve (including any bound or early stop) is incomplete.
/// Consumers must treat an incomplete projection as everything active.
/// Absence is useful only for actual bodies of the same canonical HIR;
/// unknown or newly minted identities never establish inactivity.
#[derive(Clone, Debug, Default)]
pub struct BodyReach {
    pub bodies: std::collections::BTreeSet<BodyIdentity>,
    /// Every body the activation pass classified (active or not). Only an
    /// identity in this set can be called inactive; a missing or new
    /// identity is active.
    pub seen: std::collections::BTreeSet<BodyIdentity>,
    pub complete: bool,
}

impl BodyReach {
    /// The one inactive predicate (the complement of the activate
    /// predicate): the solve completed, the pass classified this body and
    /// no path reaches it. Dead-body removal and the claim check read
    /// only this.
    pub fn inactive(&self, id: &BodyIdentity) -> bool {
        self.complete && self.seen.contains(id) && !self.bodies.contains(id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProgramFacts {
    /// Dump-only JSON records, scoped by emitting analysis-unit identity.
    pub diagnostics: Vec<(String, Vec<String>)>,
    /// Dump-only: the addresses of the HIR sites the analyses recorded
    /// (`ledger::census` compares them with the HIR).
    pub(crate) diagnostic_sites: Vec<(usize, String, &'static str, u32)>,
    /// DECISIONS 225: the activation pass's count (the whole program).
    pub activation: Option<String>,
    /// DECISIONS 225: escaped functions of the final solve whose body was
    /// not walked (`Model::escaped_inactive`); must be 0.
    pub escaped_inactive: Option<usize>,
    /// DECISIONS 225: transfers of the final solve that reached a body the
    /// activation pass left inactive (`Act::missed`); must be 0. Above 0 the
    /// body reach is incomplete and the solve claims nothing (`stats.aborted`).
    pub activation_missed: Option<usize>,
    /// Precise solves over a supplied activation set, zero for inferred activation.
    pub activation_rounds: usize,
    /// Diagnostic for an explicit solve limit. No facts are claimed (`stats.aborted`).
    pub bound_error: Option<String>,
    /// Diagnostic-only export of the activation pass's seen body classifications.
    pub verification_bodies: Option<std::collections::BTreeMap<(String, u32, String), bool>>,
    /// Completed whole-program reach, or an incomplete conservative view
    /// when activation was unavailable or the solve stopped early.
    pub body_reach: BodyReach,
    /// Per runtime family, whether the program may ever create or observe a
    /// value of it (`family_reach`). `None`: not computed
    /// (`PERRY_FACTS_FAMILY_REACH=0`), so every family is live.
    /// Nothing reads it yet but the dump.
    pub family_reach: Option<FamilyReach>,
    /// DESIGN-native-dispatch PR 1: whether every route into the runtime's
    /// generic method dispatcher is a member-call site stating its
    /// obligation (`family_reach::NativeDispatch`). `None` exactly where
    /// `family_reach` is: every stage is live. Nothing reads it but the
    /// dump.
    pub native_dispatch: Option<NativeDispatch>,
    /// NDISP2: the site record of every HIR-specialized member op
    /// (`member_ops`): its dispatcher obligation. Empty where
    /// `native_dispatch` is `None`.
    pub member_ops: Vec<MemberOpFacts>,
    pub module_paths: Vec<String>,
    pub templates: Vec<TemplateFacts>,
    /// The Arr templates linked to a record template (R6), for
    /// the `records` ledger.
    pub record_arrays: Vec<records::RecordArray>,
    pub sites: Vec<SiteFacts>,
    /// Computed member sites in the program.
    pub elements: Vec<ElementFacts>,
    pub stats: Stats,
    /// Interpreted code can run (decision 150), and why: a report, never a
    /// gate. Its data flow is the ⊤ summary node (everything it can receive
    /// already escapes there). Owner rule 2026-11-29: interpreted code is a
    /// second-class citizen and never a blocker to fact proving; it writes
    /// no prototype member of any builtin or program class or object, and
    /// anything else it could do that would break a fact is a program design
    /// flaw. No fact reads this and no proof is guarded on it.
    pub interp: Option<String>,
    /// Compiled code may write `%Function.prototype%.bind` (or the
    /// `name`/`length` bind reads), and why; `None`: it is the builtin's own
    /// data property for the whole run as far as compiled code goes (an
    /// aborted solve answers `Some`). Interpreted code writes none (owner
    /// rule 2026-11-29).
    pub fnproto_bind_written: Option<String>,
    /// Direct native calls and their claimed ABI, by module and source offset.
    pub native_extern_sites: Vec<(String, Option<u32>, NativeSignature)>,
    /// #13645: an array's `@@iterator` may not be the builtin, and why
    /// (`Model::array_iteration_writes`); `None`: compiled code never
    /// changes it. Interpreted code writes none (owner rule 2026-11-29).
    pub array_iteration_written: Option<String>,
    /// Interpreted code may run (`Model::interp_reachable`), and may give an
    /// Array it holds an own `@@iterator` or another prototype: the claim
    /// above is then one of the Arrays of [`BindingFacts::unheld_arrays`].
    pub arrays_may_be_held: bool,
    /// GUARDS1: compiled code may write a typed view's metadata accessors
    /// (`length`, `byteLength`, `byteOffset`, `buffer`) on a typed-array or
    /// Buffer prototype or change such a prototype's [[Prototype]], and why
    /// (`builtins::typed_metadata_writes`); `None`: it never does, and the
    /// runtime's `PERRY_TYPED_NAMED_PROPS_INVALIDATED` stays clear for compiled
    /// code. Interpreted code writes none (owner rule 2026-11-29).
    pub typed_metadata_written: Option<String>,
    /// GUARDS1: compiled code may modify `%Array.prototype%` or
    /// `%Object.prototype%` (any key, or the [[Prototype]]), and why
    /// (`builtins::array_methods_writes`); `None`: it never does, and the
    /// runtime's `ARRAY_METHODS_MODIFIED` bit stays clear for compiled code.
    pub array_methods_written: Option<String>,
    /// #13645: `%ArrayIteratorPrototype%`'s chain may gain or change `next`
    /// or `return`, and why; `None`: compiled code never does.
    pub array_iterator_close_written: Option<String>,
    /// Constructors whose live [[Prototype]] cannot be relinked by any reachable operation,
    /// with the class their evaluated `extends` value is (DEC 251 B; `None`: no class parent,
    /// a base class or a native one). A class whose `extends` value settle could not link
    /// to one class is absent: its construction follows the live superclass.
    pub super_unrelinked: std::collections::BTreeMap<u32, Option<u32>>,
    /// Compiled code may replace Function.prototype.call/apply; fail closed.
    pub fnproto_borrow_written: Option<String>,
    pub dynamic_code_reach: perry_hir::dynamic_code::DynamicCodeReach,
    pub sabotage: Option<String>,
    pub relations: Option<Vec<String>>,
    /// The dump's `# rep` probe lines (`bindings::rep_probe`), with the
    /// dump only.
    pub rep_probe: Vec<String>,
    /// −0 tolerance (PR D, `zero_sign`): Number nodes that keep an integer
    /// interval although they may hold `-0`, which no use can observe.
    /// Check mode's int32 witnesses admit `-0` when it is nonzero (a
    /// tolerated value computed as a double is `-0`, and that is no false
    /// proof); the sign witness is codegen's.
    pub zero_sign_tolerated: u32,
    /// The tolerated nodes among the Array element nodes
    /// (`Model::all_fields`): check mode's I32 element witness admits `-0`
    /// only when one exists (VFZERO1; the element rep carries no bit).
    pub zero_sign_tolerated_elems: u32,
    pub tok_names: Vec<String>,
    /// Receiver facts per binding, per module (slice 2: codegen elision).
    pub bindings: Vec<ModuleBindings>,
    /// No solved native-prototype/global write in the program.
    pub indexed_metadata_unwritten: bool,
    /// GUARDS3: per class id, what a program write may give its instances
    /// or its prototype (`shadow_writes`): the shadow-test proof codegen
    /// reads. Empty when the solve aborted.
    pub shadow_writes: std::collections::BTreeMap<u32, ShadowWrites>,
    /// GUARDS3: the program-wide name lists a class's `shadow_writes` entry
    /// includes by its `*_top`/`*_num` bits (`ShadowWrites::inst_named`,
    /// `proto_named`), held once. Empty when the solve aborted.
    pub shadow_lists: ShadowLists,
    /// FRAMECL S0: the closure literals passed as arguments, judged by the
    /// whole-program parameter fates (`frame_closures`). Census only.
    pub frame_closures: frame_closures::FrameClosures,
    /// The literal methods whose function object the program never reads, as
    /// `(module, func_id)` (`method_identity`).
    pub unread_methods: std::collections::BTreeSet<(u32, u32)>,
}

/// Run the analysis over every module (paths must be the keys the caller
/// uses for `digest_for` / `contract_section`).
pub fn compute(modules: &[(String, &Module)], cfg: &FactsConfig) -> ProgramFacts {
    compute_with(modules, cfg, None)
}

/// [`compute`] over the bodies `given` says can run (the compile's one
/// activation pass, [`Activation`]); `None`: the pass runs here.
pub fn compute_with(
    modules: &[(String, &Module)],
    cfg: &FactsConfig,
    given: Option<Activation>,
) -> ProgramFacts {
    let mut pf = compute_act(modules, cfg, given);
    pf.frame_closures = frame_closures::solve(&pf, modules);
    if cfg.diagnostics {
        let mut sorted: Vec<(&str, &Module)> =
            modules.iter().map(|(p, m)| (p.as_str(), *m)).collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        pf.diagnostics.push((
            "<census>".into(),
            ledger::census(&sorted, &pf.diagnostic_sites),
        ));
    }
    pf
}

mod cjs_fresh_key;
mod json_names;
#[path = "lib/program_facts.rs"]
mod program_facts;
use program_facts::{
    big_nodes, builtin_fields, field_truthy_filters, field_truthy_rows, solve_counters,
};

/// When the analysis holds the realm (`Model::restart_on_hold`).
#[derive(Clone, PartialEq, Eq)]
enum Hold {
    /// At the first hold, wherever the solve meets it (the activation pass).
    Midway,
    /// The first hold met in generation or the solve stops the analysis,
    /// which then runs again `Seeded`.
    Once,
    /// Held from the seed, for the first hold's unknown code when its site
    /// named it (`Model::hold_why`), and with what the stopped solve had
    /// derived about interpreted code in force from the seed.
    Seeded(Option<String>, InterpCause),
    /// Rule R-HOLD-FIRST: held from the seed with the interpreter's effects
    /// in force and no site named (`Model::dyn_eval` unset), before any
    /// unheld solve. A provenance or ledger run (they trace the first hold
    /// of the unheld solve) takes it as `Once`.
    First,
}

/// Rule R-HOLD-CAUSE: what the solve that stopped at its first hold had
/// derived about interpreted code. The hold came through it whenever
/// `Model::interp_runs` is set (`builtins::interpreted_code_runs` sets it
/// before it holds the realm). The stopped solve derived that from fewer
/// values than the seeded one has, and every rule is monotone, so it holds
/// in the seeded solve too: the seed states it. A seeded solve that had to
/// find the site again could miss it (the Function constructor, held from
/// the seed, is dropped beside an unknown callee) and publish facts solved
/// as if no interpreted code ran. Negative control `holdcause`: the seeded
/// solve starts without it.
#[derive(Clone, PartialEq, Eq)]
enum InterpCause {
    /// The hold did not come through interpreted code.
    None,
    /// Interpreted code runs; no site named itself.
    Runs,
    /// Interpreted code runs at this site (`Model::dyn_eval`).
    Site(String),
}

impl InterpCause {
    fn of(m: &mut model::Model, cfg: &FactsConfig) -> Self {
        if !m.interp_runs || sabotage_names(cfg, "holdcause") {
            return Self::None;
        }
        match m.dyn_eval.take() {
            Some(why) => Self::Site(why),
            None => Self::Runs,
        }
    }
}

/// The control `name` is in `PERRY_FACTS_SABOTAGE`, read as a comma list:
/// a control whose claim two rules answer switches both off.
fn sabotage_names(cfg: &FactsConfig, name: &str) -> bool {
    cfg.sabotage
        .as_deref()
        .is_some_and(|s| s.split(',').any(|x| x == name))
}

/// Generation and the summaries for one analysis of `sorted` (with `act`,
/// DECISIONS 225: only the bodies that can run are walked; an unfixed set
/// is the activation pass, which walks each body once it is activated).
fn generate<'a>(
    sorted: &[(&'a str, &'a Module)],
    cfg: &FactsConfig,
    act: Option<model::Act>,
    hold: Hold,
    t0: std::time::Instant,
    work_before: u64,
) -> (Box<r#gen::Gen<'a>>, f64, std::time::Instant) {
    let loud = act.as_ref().is_none_or(|a| a.fixed || a.inert);
    // Node IDs name the final observed model. Never apply its diagnostic
    // suppression selector to intermediate liveness models with other IDs.
    let birth_census = cfg.diagnostics && loud && cfg.birth_census;
    let mut g = Box::new(r#gen::Gen::new_observed(
        sorted.to_vec(),
        cfg.relations && loud,
        cfg.explain && loud,
        birth_census,
    ));
    r#gen::narrow::set_case_ends(if sabotage_names(cfg, "caseends") {
        r#gen::narrow::CaseEnds::Off
    } else if sabotage_names(cfg, "casefalls") {
        r#gen::narrow::CaseEnds::NoFall
    } else {
        r#gen::narrow::CaseEnds::Rule
    });
    g.m.cjs_compiled =
        cjs_fresh_key::compiled_names(sorted, cfg.sabotage.as_deref() == Some("cjsfreshkey"));
    g.m.json_names = json_names::text_names(sorted);
    // DECISIONS 225: a body is walked once its function can run.
    g.m.act = act;
    if sabotage_names(cfg, "sitetoken") {
        g.m.source_text_off = true;
        g.m.source_text_bits.clear();
    }
    let hold = match hold {
        Hold::First if g.m.prov.is_some() || g.m.ledger.is_some() => Hold::Once,
        h => h,
    };
    match &hold {
        Hold::First => {
            let r =
                g.m.reason("an intrinsic of the realm: unknown code holds the realm");
            g.m.hold_realm(r);
            g.m.held_first = true;
        }
        Hold::Once => g.m.restart_on_hold = loud && g.m.prov.is_none(),
        Hold::Seeded(why, _) => {
            let r = match why {
                Some(w) => g.m.reason(&format!(
                    "an intrinsic of the realm: unknown code holds the realm ({w})"
                )),
                None => {
                    g.m.reason("an intrinsic of the realm: unknown code holds the realm")
                }
            };
            g.m.hold_realm(r);
        }
        Hold::Midway => {}
    }
    if cfg.diagnostics && loud {
        g.diagnostic = Some(Default::default());
        g.m.diagnostic.get_or_insert_with(Default::default);
    }
    g.export_sources = cfg.export_sources.clone();
    g.default_ns_sabotage = cfg.sabotage.as_deref() == Some("defaultns");
    g.roots = cfg.roots.clone();
    g.dynimport_sabotage = cfg.sabotage.as_deref() == Some("dynimport");
    g.import_parent_written_sabotage = cfg.sabotage.as_deref() == Some("importparentwritten");
    g.value_parent_two_sabotage = cfg.sabotage.as_deref() == Some("valueparenttwo");
    g.import_parent_star_sabotage = cfg.sabotage.as_deref() == Some("importparentstar");
    g.dead_arm_call_sabotage = cfg.sabotage.as_deref() == Some("deadarmcall");
    g.chain_call_sabotage = cfg.sabotage.as_deref() == Some("chaincall");
    g.native_export_sabotage = cfg.sabotage.as_deref() == Some("nativeexport");
    g.ns_var_early_sabotage = cfg.sabotage.as_deref() == Some("nsvarearly");
    g.ext_result_sabotage = cfg.sabotage.as_deref() == Some("extresult");
    g.ext_bytes_sabotage = cfg.sabotage.as_deref() == Some("extbytes");
    g.ui_row_sabotage = cfg.sabotage.as_deref() == Some("uirow");
    g.step_reason_sabotage = cfg.sabotage.as_deref() == Some("stepreason");
    g.ui_stack_sabotage = cfg.sabotage.as_deref() == Some("uistack");
    g.ui_shape_sabotage = cfg.sabotage.as_deref() == Some("uishape");
    g.m.ext_callee_sabotage = cfg.sabotage.as_deref() == Some("extcallee");
    g.m.nb_truthy_sabotage = cfg.sabotage.as_deref() == Some("nbtruthy");
    g.m.px_iter_self_sabotage = cfg.sabotage.as_deref() == Some("px_iter_self");
    g.m.px_key_num_sabotage = cfg.sabotage.as_deref() == Some("px_key_num");
    g.m.px_arm_sabotage = cfg.sabotage.as_deref() == Some("px_arm");
    g.m.px_native_this_sabotage = cfg.sabotage.as_deref() == Some("px_native_this");
    g.sitew_sabotage = cfg.sabotage.as_deref() == Some("sitew-accessor");
    g.exportskey_sabotage = cfg.sabotage.as_deref() == Some("exportskey-guard");
    if let Some(s) = g.m.stop_top.as_mut() {
        for (i, p) in s.paths.iter().enumerate() {
            if let Some(w) = cfg.wrap_sources.get(p) {
                s.wrapped.insert(i as u32, w.clone());
            }
        }
    }
    g.m.run_own_sabotage = match cfg.sabotage.as_deref() {
        Some("runown-once") => crate::model::RunOwnSabotage::Once,
        Some("runown-first") => crate::model::RunOwnSabotage::First,
        Some("runown-written") => crate::model::RunOwnSabotage::Written,
        Some("runown-record") => crate::model::RunOwnSabotage::Record,
        Some("runown-other") => crate::model::RunOwnSabotage::Other,
        _ => crate::model::RunOwnSabotage::None,
    };
    g.m.range_sabotage = cfg.sabotage.as_deref() == Some("range");
    g.m.implicit_super_sabotage = sabotage_names(cfg, "implicitsuper");
    g.m.rerun_sabotage = cfg.sabotage.as_deref() == Some("rerunlists");
    g.m.guard_once_sabotage = match cfg.sabotage.as_deref() {
        Some("guardonce-test") => crate::model::guard::GuardOnceSabotage::Test,
        Some("guardonce-attach-fired") => crate::model::guard::GuardOnceSabotage::AttachFired,
        Some("guardsplit-drop") => crate::model::guard::GuardOnceSabotage::SplitDrop,
        Some("guardsplit-plain") => crate::model::guard::GuardOnceSabotage::SplitPlain,
        Some("guardattach-stale") => crate::model::guard::GuardOnceSabotage::AttachStale,
        _ => crate::model::guard::GuardOnceSabotage::None,
    };
    g.m.eq_presence_sabotage = cfg.sabotage.as_deref() == Some("eqpresence");
    g.m.absent_key_sabotage = cfg.sabotage.as_deref() == Some("absentkey");
    g.m.escrows_sabotage = cfg.sabotage.as_deref() == Some("escrows");
    g.m.escrow_top_sabotage = cfg.sabotage.as_deref() == Some("escrowtop");
    g.m.prim_eq_sabotage = cfg.sabotage.as_deref() == Some("primeq");
    g.m.prim_eq_sym_sabotage = cfg.sabotage.as_deref() == Some("primeqsym");
    g.m.switch_total_sabotage = cfg.sabotage.as_deref() == Some("switchtotal");
    g.m.switch_total_off = std::env::var("PERRY_FACTS_SWITCH_TOTAL").as_deref() == Ok("0");
    g.m.typeof_str_sabotage = cfg.sabotage.as_deref() == Some("typeofstr");
    g.m.process_ipc_sabotage = cfg.sabotage.as_deref() == Some("processipc");
    g.m.wl_order = cfg.wl_order.unwrap_or_else(crate::model::WlOrder::from_env);
    g.m.arr_len_sabotage = cfg.sabotage.as_deref() == Some("arrlen");
    g.m.seal_name_sabotage = cfg.sabotage.as_deref() == Some("sealname");
    g.m.held_state_sabotage = cfg.sabotage.as_deref() == Some("heldstate");
    g.m.held_pool_sabotage = cfg.sabotage.as_deref() == Some("heldpool");
    g.m.thrown_call_sabotage = cfg.sabotage.as_deref() == Some("throwncall");
    g.m.protodef_sabotage = sabotage_names(cfg, "protodef");
    g.m.work_sabotage = cfg.sabotage.as_deref() == Some("work");
    g.m.proxy_fwd_sabotage = cfg.sabotage.as_deref() == Some("proxyfwd");
    g.m.sets.stale_id_sabotage = matches!(
        cfg.sabotage.as_deref(),
        Some("submemo-stale" | "offered-stale")
    );
    g.m.sets.offered_off = std::env::var("PERRY_FACTS_OFFERED").as_deref() == Ok("0");
    g.m.offered_node_sabotage = cfg.sabotage.as_deref() == Some("offered-other-node");
    g.m.offered_epoch_sabotage = cfg.sabotage.as_deref() == Some("offered-epoch");
    g.m.offered_pop_sabotage = cfg.sabotage.as_deref() == Some("offered-pop-late");
    g.m.esc_pop_sabotage = match cfg.sabotage.as_deref() {
        Some("esc-pop-mark") => 1,
        Some("esc-pop-top") => 2,
        _ => 0,
    };
    g.m.copy_edge_sabotage = match cfg.sabotage.as_deref() {
        Some("copyedge-foreign") => crate::model::CopyEdgeSabotage::Foreign,
        Some("copyedge-late") => crate::model::CopyEdgeSabotage::Late,
        Some("copyedge-woken") => crate::model::CopyEdgeSabotage::Woken,
        Some("submemo-dropped") => crate::model::CopyEdgeSabotage::Dropped,
        Some("submemo-size") => crate::model::CopyEdgeSabotage::Size,
        _ => crate::model::CopyEdgeSabotage::None,
    };
    g.m.assign_pairs_sabotage = cfg.sabotage.as_deref() == Some("assignpairs");
    g.m.proto_may_sabotage = cfg.sabotage.as_deref() == Some("protomay");
    g.m.assign_key_sabotage = cfg.sabotage.as_deref() == Some("assignkey");
    g.m.shared_capture_sabotage = cfg.sabotage.as_deref() == Some("sharedcapture");
    g.m.elem_undef = !cfg.no_elem_undef;
    g.m.elem_undef_sabotage = cfg.sabotage.as_deref() == Some("arrundef");
    g.m.copy_len_sabotage = cfg.sabotage.as_deref() == Some("copylen");
    g.m.rest_len_sabotage = cfg.sabotage.as_deref() == Some("restlen");
    g.m.str_finite_sabotage = cfg.sabotage.as_deref() == Some("strfinite");
    g.m.replace_sabotage = ["replrecv", "replentry"]
        .into_iter()
        .find(|s| cfg.sabotage.as_deref() == Some(*s));
    g.m.split_const_sabotage = cfg.sabotage.as_deref() == Some("splitconst");
    g.m.text_sabotage = [
        "htmltag",
        "htmlrun",
        "textthis",
        "normkeep",
        "keyprogtext",
        "keyprogleaf",
    ]
    .into_iter()
    .find(|s| cfg.sabotage.as_deref() == Some(*s));
    g.m.idx_self.sabotage = cfg.sabotage.as_deref() == Some("idxself");
    g.m.rest_spread_sabotage = match cfg.sabotage.as_deref() {
        Some("restspread") => 1,
        Some("restspread-other") => 2,
        Some("restspread-any") => 3,
        Some("restspread-swap") => 4,
        _ => 0,
    };
    g.m.index_copy_sabotage = match cfg.sabotage.as_deref() {
        Some("slicepos") => 1,
        Some("slicepos-next") => 2,
        Some("slicepos-spreads") => 3,
        _ => 0,
    };
    g.m.born_iter_sabotage = cfg.sabotage.as_deref() == Some("borniter");
    g.m.iter_own_sabotage = cfg.sabotage.as_deref() == Some("iterown");
    g.m.numkey_sabotage = cfg.sabotage.as_deref() == Some("numkey");
    g.m.passed_this_sabotage = cfg.sabotage.as_deref() == Some("passedthis");
    g.m.fnproto_noenum_sabotage = match cfg.sabotage.as_deref() {
        Some("fnprotoarrow") => 1,
        Some("fnprotorecv") => 2,
        _ => 0,
    };
    g.m.globget_sabotage = cfg.sabotage.as_deref() == Some("globget");
    g.m.ns_own_acc_sabotage = cfg.sabotage.as_deref() == Some("nsownacc");
    g.m.retown_sabotage = cfg.sabotage.as_deref() == Some("retown");
    g.m.retmeet_sabotage = cfg.sabotage.as_deref() == Some("retmeet");
    g.m.stopown_sabotage = cfg.sabotage.as_deref() == Some("stopown");
    g.m.stopvisit_sabotage = cfg.sabotage.as_deref() == Some("stopvisit");
    g.m.forininst_sabotage = cfg.sabotage.as_deref() == Some("forininst");
    g.m.enum_member_sabotage = cfg.sabotage.as_deref() == Some("forinmember");
    g.m.enum_keys_sabotage = cfg.sabotage.as_deref() == Some("forinkeys");
    g.m.enumdefine_sabotage = cfg.sabotage.as_deref() == Some("enumdefine");
    g.m.namesdefine_sabotage = cfg.sabotage.as_deref() == Some("namesdefine");
    g.m.nsinherit_sabotage = cfg.sabotage.as_deref() == Some("nsinherit");
    g.m.defcls_sabotage = cfg.sabotage.as_deref() == Some("defcls");
    g.m.no_inst_proto_sabotage = cfg.sabotage.as_deref() == Some("noinstproto");
    g.m.no_concat_get_sabotage = cfg.sabotage.as_deref() == Some("noconcatget");
    g.m.late_accessor_sabotage = cfg.sabotage.as_deref() == Some("lateaccessor");
    g.m.late_symbol_sabotage = cfg.sabotage.as_deref() == Some("latesymbol");
    g.m.late_define_sabotage = cfg.sabotage.as_deref() == Some("latedefine");
    g.m.del_definite_sabotage = cfg.sabotage.as_deref() == Some("delkeydefinite");
    g.m.literal_layout_sabotage = cfg.sabotage.as_deref() == Some("litlayout");
    g.m.numkey_wrong = cfg.sabotage.as_deref() == Some("numkey-wrong");
    g.m.mapkeys_sabotage = cfg.sabotage.as_deref() == Some("mapkeys");
    g.var_map_sabotage =
        ["varmap1", "varmap2", "varmap3", "varmap4"].map(|name| sabotage_names(cfg, name));
    g.m.acc_replay_sabotage = sabotage_names(cfg, "accreplay");
    g.m.nogetter_sabotage = cfg.sabotage.as_deref() == Some("nogetter");
    g.m.store_relay_sabotage = match cfg.sabotage.as_deref() {
        Some("storerelay") => 1,
        Some("storerelay-nogrow") => 2,
        Some("storerelay-nojoin") => 3,
        Some("storerelay-early") => 4,
        Some("storerelay-anyobj") => 5,
        Some("storerelay-noregion") => 6,
        Some("storerelay-nosite") => 7,
        Some("storerelay-held") => 8,
        _ => 0,
    };
    g.m.load_relay_sabotage = match cfg.sabotage.as_deref() {
        Some("loadrelay") => 1,
        Some("loadrelay-noconfirm") => 2,
        Some("loadrelay-nocheck") => 3,
        Some("loadrelay-nolate") => 4,
        Some("loadrelay-noclause") => 5,
        Some("loadrelay-held") => 6,
        _ => 0,
    };
    g.m.desckey_sabotage = cfg.sabotage.as_deref() == Some("desckey");
    g.m.desckey_wrong = cfg.sabotage.as_deref() == Some("desckey-wrong");
    g.m.desc_obj_sabotage = cfg.sabotage.as_deref() == Some("descobj");
    g.m.accrecv_sabotage = cfg.sabotage.as_deref() == Some("accrecv");
    g.m.thiscallable_sabotage = cfg.sabotage.as_deref() == Some("thiscallable");
    g.m.gencallee_sabotage = cfg.sabotage.as_deref() == Some("gencallee");
    g.m.gencall_sabotage = cfg.sabotage.as_deref() == Some("gencall");
    g.m.effectread_sabotage = cfg.sabotage.as_deref() == Some("effectread");
    g.m.concat_sabotage = cfg.sabotage.as_deref() == Some("concat");
    g.m.key_concat_sabotage = cfg.sabotage.as_deref() == Some("keyconcat");
    g.m.sum_const_sabotage = ["sumconst", "sumconst-drop"]
        .into_iter()
        .find(|s| cfg.sabotage.as_deref() == Some(s));
    g.m.pfx_head_sabotage = cfg.sabotage.as_deref() == Some("pfxhead");
    g.m.one_mask_sabotage = cfg.sabotage.as_deref() == Some("onemask");
    g.m.mapkeys_wrong = cfg.sabotage.as_deref() == Some("mapkeys-wrong");
    g.m.dv_kind_sabotage = cfg.sabotage.as_deref() == Some("dvkind");
    g.m.symfor_sabotage = cfg.sabotage.as_deref() == Some("symfor");
    g.m.fn_kind_sabotage = cfg.sabotage.as_deref() == Some("fnkindproto");
    g.m.ns_prim_call_sabotage = cfg.sabotage.as_deref() == Some("nsprimcall");
    g.m.ns_prim_call_wrong = cfg.sabotage.as_deref() == Some("nsprimcall-wrong");
    g.m.spread_key_sabotage = cfg.sabotage.as_deref() == Some("spreadkey");
    g.m.rfam_off = cfg.sabotage.as_deref() == Some("fam")
        || std::env::var("PERRY_FACTS_RFAM").is_ok_and(|v| v == "0");
    g.m.iset_off = std::env::var("PERRY_FACTS_ISET").is_ok_and(|v| v == "0");
    g.m.iset_read_sabotage = cfg.sabotage.as_deref() == Some("isetread");
    g.m.forin_arr_sabotage = cfg.sabotage.as_deref() == Some("forinarr");
    g.m.freshroot_off = matches!(cfg.sabotage.as_deref(), Some("freshroot" | "births"));
    g.m.runimage_off = matches!(cfg.sabotage.as_deref(), Some("runimage" | "births"));
    g.m.birth_toks_off = cfg.sabotage.as_deref() == Some("birthtoks");
    g.m.argsbirth_off = cfg.sabotage.as_deref() == Some("argsbirth")
        || std::env::var("PERRY_FACTS_ARGSBIRTH").is_ok_and(|v| v == "0");
    g.m.fromargs_off = cfg.sabotage.as_deref() == Some("fromargs")
        || std::env::var("PERRY_FACTS_FROMARGS").is_ok_and(|v| v == "0");
    g.m.spawn_off = cfg.sabotage.as_deref() == Some("spawn")
        || std::env::var("PERRY_FACTS_SPAWN").is_ok_and(|v| v == "0");
    g.m.fnbirth_off = cfg.sabotage.as_deref() == Some("fnbirth")
        || std::env::var("PERRY_FACTS_FNBIRTH").is_ok_and(|v| v == "0");
    g.m.worker_report_off = cfg.sabotage.as_deref() == Some("workerreport");
    g.m.env_run_off = cfg.sabotage.as_deref() == Some("envrun");
    g.m.arm_copy_off = cfg.sabotage.as_deref() == Some("armcopy");
    g.m.gate_callee_off = cfg.sabotage.as_deref() == Some("gatecallee")
        || std::env::var("PERRY_FACTS_GATE_CALLEE").is_ok_and(|v| v == "0");
    g.m.argsrun_off = cfg.sabotage.as_deref() == Some("argsrun")
        || std::env::var("PERRY_FACTS_ARGSRUN").is_ok_and(|v| v == "0");
    g.m.argsfn_off = cfg.sabotage.as_deref() == Some("argsfn")
        || std::env::var("PERRY_FACTS_ARGSFN").is_ok_and(|v| v == "0");
    g.m.argskey_off = cfg.sabotage.as_deref() == Some("argskey")
        || std::env::var("PERRY_FACTS_ARGSKEY").is_ok_and(|v| v == "0");
    g.m.constsrc_off = cfg.sabotage.as_deref() == Some("constsrc")
        || std::env::var("PERRY_FACTS_CONSTSRC").is_ok_and(|v| v == "0");
    g.m.lazydst_off = cfg.sabotage.as_deref() == Some("lazydst")
        || std::env::var("PERRY_FACTS_LAZYDST").is_ok_and(|v| v == "0");
    g.m.litpos_off = cfg.sabotage.as_deref() == Some("litpos")
        || std::env::var("PERRY_FACTS_LITPOS").is_ok_and(|v| v == "0");
    g.m.symdef_off = cfg.sabotage.as_deref() == Some("symdef")
        || std::env::var("PERRY_FACTS_SYMDEF").is_ok_and(|v| v == "0");
    g.m.obsbirth_off = matches!(cfg.sabotage.as_deref(), Some("obsbirth" | "sharedalone"))
        || std::env::var("PERRY_FACTS_OBS_BIRTH").is_ok_and(|v| v == "0");
    g.m.obsall_off = matches!(
        cfg.sabotage.as_deref(),
        Some("obsall" | "obsbirth" | "sharedalone")
    ) || std::env::var("PERRY_FACTS_OBS_ALL").is_ok_and(|v| v == "0");
    g.m.mixed_key_sabotage = cfg.sabotage.as_deref() == Some("mixedkey");
    g.m.key_union_sabotage = match cfg.sabotage.as_deref() {
        Some("keyunion-each") => 1,
        Some("keyunion-drop") => 2,
        _ => 0,
    };
    g.m.key_object_sabotage = cfg.sabotage.as_deref() == Some("keyobject");
    g.m.define_key_sabotage = match cfg.sabotage.as_deref() {
        Some("defkey-throws") => 1,
        Some("defkey-never") => 2,
        Some("defkey-original") => 3,
        Some("defkey-noname") => 4,
        Some("defkey-nowiden") => 5,
        Some("defkey-nosetter") => 6,
        Some("defkey-onerule") => 7,
        Some("defkey-realm") => 8,
        _ => 0,
    };
    g.m.key_replay_sabotage = match cfg.sabotage.as_deref() {
        Some("keyreplay") => 1,
        Some("keyreplay-nogeneral") => 2,
        Some("keyreplay-noroute") => 3,
        Some("keyreplay-noopen") => 4,
        Some("keyreplay-stale") => 5,
        _ => 0,
    };
    g.m.acc_bfn_sabotage = cfg.sabotage.as_deref() == Some("accbfn");
    g.m.groups_arg_sabotage = cfg.sabotage.as_deref() == Some("groupsarg");
    g.m.args_iterator_sabotage = cfg.sabotage.as_deref() == Some("argsiterator");
    g.m.match_indices_sabotage = cfg.sabotage.as_deref() == Some("nomatchindices");
    g.m.new_target_adder_sabotage = cfg.sabotage.as_deref() == Some("nonewtargetadder");
    g.m.birth_proto_sabotage = cfg.sabotage.as_deref() == Some("nobirthproto");
    g.m.ta_member_sabotage = cfg
        .sabotage
        .as_deref()
        .and_then(|s| s.strip_prefix("tamember:"))
        .map(str::to_string);
    g.m.copy_holes_sabotage = cfg.sabotage.as_deref() == Some("copyholes");
    g.m.number_call_sabotage = cfg.sabotage.as_deref() == Some("numbercall");
    g.m.const_numbers = !cfg.no_const_numbers;
    g.m.const_number_sabotage = cfg.sabotage.as_deref() == Some("constnum");
    g.m.dv_readonly_off = !dv_watch::enabled();
    g.m.dv_readonly_sabotage = cfg.sabotage.as_deref() == Some("dvreadonly");
    g.m.ta_slice_off = !ta_slice::enabled();
    g.m.ta_proto_sabotage = cfg.sabotage.as_deref() == Some("taproto");
    g.m.ta_slice_sabotage = cfg.sabotage.as_deref() == Some("sliceowner");
    g.m.view_species_sabotage = cfg.sabotage.as_deref() == Some("viewspecies");
    g.m.ns_tag_sabotage = sabotage_names(cfg, "nstag");
    g.m.null_end_sabotage = sabotage_names(cfg, "nullend");
    g.m.plain_proto_sabotage = cfg
        .sabotage
        .as_deref()
        .and_then(|s| s.strip_prefix("protoeq:"))
        .map(str::to_string);
    g.m.ta_len_chain_sabotage = sabotage_names(cfg, "talenchain");
    g.m.reflect_define_sabotage = sabotage_names(cfg, "reflectdefine");
    g.m.desc_class_proto_sabotage = sabotage_names(cfg, "descclassproto");
    g.m.static_callee_sabotage = sabotage_names(cfg, "staticcallee");
    g.m.ns_default_name_sabotage = sabotage_names(cfg, "nsdefaultname");
    g.m.err_proto_sabotage = sabotage_names(cfg, "errproto");
    g.m.holder_written_sabotage = sabotage_names(cfg, "holderwritten");
    g.m.held_arrival_sabotage = sabotage_names(cfg, "heldarrival");
    g.m.species_realm_sabotage = sabotage_names(cfg, "speciesrealm");
    g.m.ta_source_off = cfg.sabotage.as_deref() == Some("tasource");
    g.m.ta_from_sabotage = cfg.sabotage.as_deref() == Some("tafrom");
    g.m.bytes_operand_off = !perry_hir::fact_flags::switch_on("PERRY_FACTS_BYTES_OPERAND");
    g.m.bytes_operand_sabotage = cfg.sabotage.as_deref() == Some("bytesoperand");
    g.m.ta_birth_len_sabotage = cfg.sabotage.as_deref() == Some("tabirthlen");
    g.m.owner_props_sabotage = cfg.sabotage.as_deref() == Some("ownermeta");
    g.m.abuf_len_off = std::env::var("PERRY_FACTS_ABUF_LEN").is_ok_and(|v| v == "0");
    g.m.abuf_view_sabotage = cfg.sabotage.as_deref() == Some("abufview");
    g.m.arr_cap_sabotage = matches!(cfg.sabotage.as_deref(), Some("arrcap" | "densebirth"));
    g.m.arr_floor_sabotage = cfg.sabotage.as_deref() == Some("arrfloor");
    g.m.arr_append_sabotage = cfg.sabotage.as_deref() == Some("arrappend");
    g.m.arr_fwd_sabotage = cfg.sabotage.as_deref() == Some("arrfwd");
    g.m.arr_floor_off = cfg.no_array_floor;
    g.m.array_reps = !cfg.no_array_reps;
    g.m.arr_dense_sabotage = cfg.sabotage.as_deref() == Some("arrdense");
    g.m.arr_elem_sabotage = cfg.sabotage.as_deref() == Some("arrelem");
    g.m.arr_lazy_sabotage = cfg.sabotage.as_deref() == Some("arrlazy");
    g.m.arr_front_sabotage = cfg.sabotage.as_deref() == Some("arrfront");
    g.m.const_arrays = g.m.array_reps && !cfg.no_const_arrays;
    g.m.arr_const_sabotage = cfg.sabotage.as_deref() == Some("arrconst");
    g.m.value_records = cfg.value_records;
    g.m.ns_pairs = cfg.namespace_pairs;
    g.m.record_signatures = cfg.value_records && !cfg.no_record_signatures;
    g.m.array_fields = !cfg.no_array_fields;
    g.m.k3_held = std::env::var_os("PERRY_K3_CENSUS").map(|_| Default::default());
    g.m.arr_field_sabotage = cfg.sabotage.as_deref() == Some("arrfield");
    g.m.rest_field_sabotage = cfg.sabotage.as_deref() == Some("restfield");
    g.m.rest_elems = rest_elems::enabled();
    g.m.rest_capacity = rest_elems::capacity_enabled();
    g.m.fill_births = fill_births::enabled();
    g.m.push_fills = push_fills::enabled();
    g.m.push_fill_sabotage = cfg.sabotage.as_deref() == Some("restpush");
    g.m.recv_chain_sabotage = if sabotage_names(cfg, "recvchain-gen") {
        1
    } else if sabotage_names(cfg, "recvchain-solved") {
        2
    } else {
        0
    };
    g.m.rest_elem_sabotage = cfg.sabotage.as_deref() == Some("restelem");
    g.m.rest_fields = rest_fields::enabled();
    g.m.key_sign = element_keys::sign_enabled();
    g.m.key_sign_sabotage = cfg.sabotage.as_deref() == Some("keysign");
    g.m.wide_keys = element_keys::wide_enabled();
    g.m.slice_births = builtins::slice_births_enabled();
    g.m.inbounds_store = r#gen::in_bounds::enabled();
    g.m.inbounds_sabotage = cfg.sabotage.as_deref() == Some("inbounds");
    r#gen::in_bounds::configure_read(&mut g.m, cfg.sabotage.as_deref());
    g.m.no_hole_sabotage = cfg.sabotage.as_deref() == Some("nohole");
    g.m.no_absent_sabotage = cfg.sabotage.as_deref() == Some("noabsent");
    g.m.slice_hole_sabotage = cfg.sabotage.as_deref() == Some("slicehole");
    g.m.verify_named_delete = cfg.verify_facts;
    g.verify_values = cfg.verify_facts;
    g.m.named_delete_sabotage = cfg.verify_facts && cfg.sabotage.as_deref() == Some("nameddelete");
    g.m.path_copy_sabotage = cfg.sabotage.as_deref() == Some("pathcopy");
    g.m.forin_own_get_sabotage = cfg.sabotage.as_deref() == Some("forinownget");
    g.m.forin_self_sabotage = match cfg.sabotage.as_deref() {
        Some("forinself") => 1,
        Some("forinself-drop") => 2,
        _ => 0,
    };
    g.m.assign_index_sabotage = cfg.sabotage.as_deref() == Some("assignindex");
    g.m.forin_meet_sabotage = cfg.sabotage.as_deref() == Some("forinmeet");
    g.m.json_wild_parent_sabotage = cfg.sabotage.as_deref() == Some("jsonwildparent");
    g.m.json_name_text_sabotage = cfg.sabotage.as_deref() == Some("jsonnametext");
    g.m.iter_record_sabotage = cfg.sabotage.as_deref() == Some("iterrecord");
    g.m.json_own_sabotage = cfg.sabotage.as_deref() == Some("jsonown");
    g.m.using_dispose_sabotage = cfg.sabotage.as_deref() == Some("usingdispose");
    g.m.declined_sabotage = cfg.sabotage.as_deref() == Some("declined");
    g.m.feed_core_error_own(cfg.sabotage.as_deref() == Some("ceown"));
    g.m.chan_sabotage = cfg.sabotage.as_deref() == Some("nochan");
    g.m.proto_recv_sabotage = cfg.sabotage.as_deref() == Some("protorecv");
    g.m.slice_birth_sabotage = cfg.sabotage.as_deref() == Some("slicebirth");
    g.m.wide_key_sabotage = cfg.sabotage.as_deref() == Some("widekey");
    g.m.held_lengths = held_lengths::enabled();
    g.m.instance_nodes = bindings::instance_nodes_enabled()
        && !matches!(cfg.sabotage.as_deref(), Some("instlit" | "sharedalone"));
    g.m.named_lengths = named_lengths::enabled();
    g.m.map_values = solve::map_vals::enabled();
    g.m.map_values_sabotage = cfg.sabotage.as_deref() == Some("mapvals");
    g.m.map_get_key_sabotage = cfg.sabotage.as_deref() == Some("mapgetkey");
    g.m.map_obj_keys = g.m.map_values && solve::map_vals::object_keys();
    g.m.key_sabotage = summary::KeySabotage::named(cfg.sabotage.as_deref());
    booleans::configure(&mut g.m, cfg.sabotage.as_deref());
    g.m.rest_lane_sabotage = cfg.sabotage.as_deref() == Some("restlane");
    g.m.exact_rules = !cfg.no_exact_rules;
    g.m.exact_rule_sabotage = cfg.sabotage.as_deref() == Some("exactrule");
    g.m.zero_sign = !cfg.no_zero_sign && !cfg.no_int_ranges && demand::at_rest_demand();
    g.m.zero_sign_sabotage = cfg.sabotage.as_deref() == Some("zerosign");
    g.m.zero_sign_top_sabotage = cfg.sabotage.as_deref() == Some("zerosign-top");
    g.m.zero_sign_nz_sabotage = cfg.sabotage.as_deref() == Some("zerosign-nz");
    g.m.zs_record = cfg.verify_facts;
    g.leaving_writes = !cfg.no_leaving_writes;
    g.version_relay = !cfg.no_version_relay;
    g.end_relay = !cfg.no_end_relay;
    g.end_relay_sabotage = cfg.sabotage.as_deref() == Some("endrelay");
    g.trip_bound = !cfg.no_trip_bound;
    g.leaving_write_sabotage = cfg.sabotage.as_deref() == Some("leavingwrite");
    g.narrow_else_sabotage = cfg.sabotage.as_deref() == Some("narrowelse");
    g.loop_step_sabotage = cfg.sabotage.as_deref() == Some("loopstep");
    g.var_decl_write_sabotage = cfg.sabotage.as_deref() == Some("vardeclwrite");
    g.exit_narrow_sabotage = cfg.sabotage.as_deref() == Some("exitnarrow");
    g.arg_write_sabotage = cfg.sabotage.as_deref() == Some("assertw");
    g.bound_web_sabotage = cfg.sabotage.as_deref() == Some("boundweb");
    g.alias_write_sabotage = cfg.sabotage.as_deref() == Some("aliaswrite");
    g.diff_clip_sabotage = r#gen::narrow::DiffSab::of(cfg.sabotage.as_deref());
    g.cell_guard_on = std::env::var("PERRY_FACTS_CELL_GUARD").as_deref() != Ok("0");
    g.cell_guard_sabotage = cfg.sabotage.as_deref() == Some("cellguard");
    g.and_join_sabotage = cfg.sabotage.as_deref() == Some("andjoin");
    g.lit_eq_sabotage = cfg.sabotage.as_deref() == Some("liteq");
    g.g1_sabotage = cfg.sabotage.as_deref() == Some("g1true");
    g.elem_guard_sabotage = cfg.sabotage.as_deref() == Some("elemguard");
    g.sum_guard_on =
        g.cell_guard_on && std::env::var("PERRY_FACTS_SUM_GUARD").as_deref() != Ok("0");
    g.int_ranges = !cfg.no_int_ranges;
    g.m.len_u32 = !cfg.no_int_ranges && std::env::var("PERRY_FACTS_LEN_U32").as_deref() != Ok("0");
    g.arr_lengths = g.int_ranges && !cfg.no_array_lengths;
    g.guard_ranges = g.int_ranges && !cfg.no_guard_ranges;
    g.guard_presence = !cfg.no_guard_presence;
    g.m.optimistic_json_key = cfg.optimistic_json_key;
    g.m.computed_proto_writes = cfg.computed_proto_writes;
    g.m.native_externs = cfg.native_externs.clone();
    if cfg.verify_facts && cfg.sabotage.as_deref() == Some("nativeabi") {
        for sig in g.m.native_externs.values_mut() {
            sig.result = match sig.result {
                NativeResult::Number => NativeResult::String,
                _ => NativeResult::Number,
            };
        }
    }
    // Negative control `paykind`: a raw slot claimed a read-only span (no
    // escape); the verifier's boundary check stops the call (exit 86).
    if cfg.verify_facts && cfg.sabotage.as_deref() == Some("paykind") {
        for sig in g.m.native_externs.values_mut() {
            for p in &mut sig.params {
                if *p == NativeParam::Foreign {
                    *p = NativeParam::Bytes;
                }
            }
        }
    }
    g.m.json_positions = !cfg.no_json_positions;
    g.m.node_addons = cfg.node_addons;
    reach::configure(&mut g, cfg.sabotage.as_deref());
    let interp = cfg.dynamic_code.clone().unwrap_or_else(|| "-".into());
    let dynamic_reach = cfg.dynamic_code_reach.globals as u8;
    g.m.rel(|| format!("dynamicreach {dynamic_reach}"));
    g.m.rel(|| format!("interp {}", interp.replace(' ', "\\s")));
    // The activation pass profiles too (same env): its work, curve and
    // top kinds / nodes are reported when it ends or stops at a bound.
    if cfg.profile {
        g.m.profile = Some(Default::default());
        g.m.prof = Some(Default::default());
    }
    // The bounds are in force from the first constraint: generation already
    // solves online (`Model::cons` and `Model::edge` apply each rule to what
    // its node holds), so it is part of the solve they bound.
    if let Some(secs) = cfg.budget_secs {
        g.m.budget = Some((t0, std::time::Duration::from_secs(secs)));
    }
    g.m.family_reach.on = family_reach::enabled();
    (g.m.max_pts, g.m.max_work, g.m.max_nodes) = cfg.solve_bounds();
    g.m.work_before = work_before;
    g.m.stop = cfg.stop;
    g.m.progress = cfg.progress;
    g.m.gen_budget = true;
    // Interpreted code reads and writes any global (E20; the prototype-write
    // guard does not cover it) and catches what compiled code throws. Code
    // runs only in a body that runs (DECISIONS 225): an eval-like source
    // site runs it once its body does (`Cons::InterpRuns`, a solved call of
    // a `node:vm` function or of what may be the Function constructor:
    // DECISIONS 235). A computed `import(...)` loads compiled modules (the
    // driver resolves the specifier set) except a `data:` URL, which runs
    // interpreted at no site, from the start.
    g.m.interp_linked =
        cfg.dynamic_code.is_some() || cfg.dynamic_code_reach.globals || cfg.data_url_import;
    g.m.dyn_src = dyn_src_on() && cfg.sabotage.as_deref() != Some("dynsrc");
    // Rule THROW-EXTENT (`Model::extent_region`): with the interpreter
    // linked, the program's catches read CAUGHT, which `thrown` feeds; the
    // throws attributed to a region stay out of `thrown`.
    if g.m.interp_linked && throw_extent_on() && cfg.sabotage.as_deref() != Some("throwext") {
        let c = g.m.node_l("CAUGHT");
        let t = g.m.thrown;
        g.m.edge(t, c);
        g.m.caught = c;
    }
    if cfg.data_url_import {
        builtins::interpreted_code_runs(&mut g.m);
    }
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if cfg.profile {
        let pass = if loud { "" } else { "activation pass " };
        eprintln!("perry: wpfacts {pass}after generation {}", g.m.size_line());
    }
    let t1 = std::time::Instant::now();
    g.m.log_seed_accessors();
    for s in &g.read_sites {
        let (m0, o, k, r, c) = (s.module, s.byte_offset, s.key, s.recv, s.is_call as u8);
        g.m.rel(|| format!("readsite {m0} {o} {k} {r} {c}"));
    }
    g.m.prof_mark(crate::model::NO_NODE, "generation");
    if !loud || cfg.sabotage.as_deref() == Some("onerun") {
        // The activation pass: one body for every call of each function,
        // the sound coarser analysis, enough to say which bodies can run.
        // (`onerun` is no wrong fact: a test sees a shared run with it.)
        for f in g.m.funcs.iter_mut() {
            f.no_summary = true;
        }
    }
    // An unwalked body is no evidence, even if its token reached a guard.
    let pending: Vec<_> =
        g.m.funcs
            .iter()
            .filter_map(|f| match f.own_test {
                model::OwnTestBody::Pending(n) => Some(n),
                _ => None,
            })
            .collect();
    for n in pending {
        g.m.refute_own_test(n);
    }
    // The nodes the binding facts read keep their instance slots
    // (`summary::compress`).
    let reads = bindings::binding_reads(&g);
    g.m.binding_reads = reads;
    g.m.summarize_and_replay();
    if unksrc::on() {
        let gm = &g;
        unksrc::flush(if loud { "loud" } else { "quiet" }, |f| {
            gm.m.funcs
                .get(f as usize)
                .map(|fi| {
                    let p = gm
                        .modules
                        .get(fi.module as usize)
                        .map(|(p, _)| p.to_string())
                        .unwrap_or_default();
                    format!("{}@{}", fi.name, p)
                })
                .unwrap_or_else(|| "-".into())
        });
    }
    g.m.prof_mark(crate::model::NO_NODE, "summaries");
    // Each function stands at its declaration (`this`, the result).
    if let Some(s) = g.m.stop_top.as_mut() {
        for (i, fi) in g.m.funcs.iter().enumerate() {
            let sp = g
                .modules
                .get(fi.module as usize)
                .and_then(|(_, m)| m.closure_source_text.get(&fi.func_id))
                .and_then(|x| x.source_span);
            if let Some(sp) = sp {
                s.fn_pos.insert(i as u32, (fi.module, sp.0));
            }
        }
    }
    if (cfg.profile || cfg.explain) && loud {
        eprintln!("perry: wpfacts {}", g.m.sum.stats);
    }
    // R-HOLD-CAUSE, R-HOLD-FIRST: interpreted code runs from the first step
    // of the solve. Stated here, after generation, it meets what a site met
    // in the solve meets: every global and field generation made. The place
    // decides no fact: a global made later is handed over as it is made
    // (`builtins::global_field` under `global_in_top`), and a store of a
    // global solved after this statement still takes the global's field
    // (`Model::store_into`), so the facts are those of stating it before
    // generation.
    match &hold {
        Hold::Seeded(_, InterpCause::Site(why)) => builtins::set_dyn_eval(&mut g.m, why),
        Hold::Seeded(_, InterpCause::Runs) | Hold::First => {
            builtins::interpreted_code_runs(&mut g.m)
        }
        _ => {}
    }
    (g, gen_ms, t1)
}

/// DECISIONS 225's activation pass over the whole program, run ONCE per
/// compile: dynamic reach (right after collection) reads its live `import()`
/// sites, then the facts, over the final HIR, take its set of bodies that can
/// run ([`compute_with`]). `act` is `None` past the wall budget or an explicit
/// limit (every body can run, every site may load; at a limit the compile
/// fails: [`Activation::bound_error`]).
///
/// The invariant this hand-over rests on: the HIR passes between dynamic
/// reach and the facts may NOT mint or renumber a function, and may NOT add a
/// call edge (or an escape) to a function the pass saw. A pass that needs to
/// must extend the Act instead (activate what it makes reachable). A minted
/// function the pass never saw is walked (`Act::seen`, sound); a removed call
/// leaves a superset (sound; segview's for-of rewrite removes iterator calls).
/// The detector is the activation-identity measurement: the one pass's active
/// count and key digest equal the facts' own pass over the final HIR.
pub struct Activation {
    /// The pass stopped at its limit (`FactsConfig::max_work`, `max_pts`):
    /// the line that names it. The facts phase then claims nothing.
    bound_error: Option<String>,
    /// The pass's generation and solve work: the facts' work budget is one for the whole
    /// phase, this pass included (`Model::work_before`).
    work: u64,
    /// The pass's wall time (the stop message names it).
    secs: f64,
    act: Option<model::Act>,
    /// The module paths the pass's keys index (sorted).
    modules: Vec<String>,
    live: Option<std::collections::BTreeSet<(String, String)>>,
}

impl Activation {
    /// The pass stopped at a limit. The driver skips the precise solve.
    pub fn bound_error(&self) -> Option<&str> {
        self.bound_error.as_deref()
    }

    /// The pass's generation and solve work (part of the facts phase's one budget).
    pub fn work(&self) -> u64 {
        self.work
    }

    /// The pass's wall time in seconds.
    pub fn secs(&self) -> f64 {
        self.secs
    }

    /// The dynamic `import()` / `require(expr)` specifiers a body that can
    /// run holds, as (module path, specifier); `None` past the wall budget
    /// or an explicit limit (every site may run). A site no body that can run holds never imports
    /// its target.
    pub fn live_dynamic_imports(&self) -> Option<&std::collections::BTreeSet<(String, String)>> {
        self.live.as_ref()
    }

    /// Recompute reach on the final HIR for the activation check, retaining
    /// the work already spent on the initial pass.
    pub fn recheck(mut self) -> Self {
        self.act = None;
        self
    }

    /// The set over `sorted`, a subset of the pass's modules (dynamic reach
    /// drops only modules dynamic-only sites load: the pass never walked
    /// them, so no active key names them).
    fn over(self, sorted: &[(&str, &Module)]) -> Option<model::Act> {
        let mut act = self.act?;
        let index: std::collections::HashMap<&str, u32> = sorted
            .iter()
            .enumerate()
            .map(|(i, (p, _))| (*p, i as u32))
            .collect();
        let modules = &self.modules;
        let to = |s: crate::pts::FxHashSet<(u32, u32, String)>| {
            s.into_iter()
                .filter_map(|(m, id, name)| match modules.get(m as usize) {
                    Some(path) => Some((*index.get(path.as_str())?, id, name)),
                    // A synthetic function's key names no module.
                    None => Some((m, id, name)),
                })
                .collect()
        };
        act.on = to(std::mem::take(&mut act.on));
        act.walked = to(std::mem::take(&mut act.walked));
        act.seen = to(std::mem::take(&mut act.seen));
        Some(act)
    }
}

/// The activation pass over `modules` ([`Activation`]): the module bodies
/// run; a body is walked once an active body's transfer solves to its
/// function or the function escapes, until none is left.
pub fn activation(modules: &[(String, &Module)], cfg: &FactsConfig) -> Activation {
    let _host = host::table::install(cfg.host);
    let mut sorted: Vec<(&str, &Module)> = modules.iter().map(|(p, m)| (p.as_str(), *m)).collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let t0 = std::time::Instant::now();
    let mut work = 0;
    let (result, bound_error) = match activation_pass(&sorted, cfg, t0, &mut work) {
        Ok(r) => (r, None),
        Err(e) => (None, Some(e)),
    };
    let (act, live) = match result {
        Some((a, seen)) => (
            Some(a),
            Some(
                seen.into_iter()
                    .map(|(mi, spec)| (sorted[mi as usize].0.to_owned(), spec))
                    .collect(),
            ),
        ),
        None => (None, None),
    };
    Activation {
        bound_error,
        work,
        secs: t0.elapsed().as_secs_f64(),
        act,
        modules: sorted.iter().map(|(p, _)| (*p).to_owned()).collect(),
        live,
    }
}

/// The set the activation pass found and the bodies it walked.
type ActivationRun = (model::Act, crate::pts::FxHashSet<(u32, String)>);

fn activation_pass<'a>(
    sorted: &[(&'a str, &'a Module)],
    cfg: &FactsConfig,
    t0: std::time::Instant,
    work: &mut u64,
) -> Result<Option<ActivationRun>, String> {
    let sabotage = cfg
        .sabotage
        .as_deref()
        .and_then(|s| s.strip_prefix("activation:"))
        .map(str::to_string);
    let act = model::Act {
        sabotage,
        ..Default::default()
    };
    let (mut g, _, _) = generate(sorted, cfg, Some(act), Hold::Midway, t0, 0);
    crate::diagnostics::keysnap_plan(&mut g);
    g.m.solve();
    while !g.m.aborted && g.walk_activated() {
        g.m.solve();
    }
    *work = g.m.phase_work();
    if cfg.profile {
        // One line per pass; the key digest compares two passes' sets.
        let digest = g.m.act.as_ref().map_or(0u64, |a| {
            a.on.iter().fold(0u64, |h, (m, id, name)| {
                let mut x = std::collections::hash_map::DefaultHasher::new();
                let path = sorted.get(*m as usize).map_or("", |s| s.0);
                std::hash::Hash::hash(&(path, id, name), &mut x);
                h ^ std::hash::Hasher::finish(&x)
            })
        });
        eprintln!(
            "perry: wpfacts activation pass: {} active of {} functions, keys {digest:016x}{} ({:.0} ms)",
            g.m.act.as_ref().map_or(0, |a| a.on.len()),
            g.m.funcs.len(),
            if g.m.aborted { ", stopped" } else { "" },
            t0.elapsed().as_secs_f64() * 1000.0
        );
    }
    if cfg.profile {
        eprintln!(
            "perry: wpfacts activation pass profile: {}",
            g.m.size_line()
        );
        g.m.prof_mark(crate::model::NO_NODE, "activation end");
        g.m.prof_report();
        let mut v: Vec<_> = g.m.label_work.iter().map(|(k, v)| (*k, *v)).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1.0 + a.1.1));
        for (k, (es, ec, pops)) in v.iter().take(25) {
            eprintln!(
                "perry: wpfacts activation pass labelwork {k} succ={es} cons={ec} pops={pops}"
            );
        }
    }
    if g.m.work_exceeded() {
        return Err(g.m.bound_error("activation pass", t0));
    }
    if g.m.aborted {
        return Ok(None);
    }
    let seen = (0..g.m.funcs.len() as u32)
        .map(|f| g.m.act_key(f))
        .collect();
    let Some(mut a) = g.m.act.take() else {
        return Ok(None);
    };
    a.fixed = true;
    a.queue.clear();
    a.seen = seen;
    Ok(Some((a, std::mem::take(&mut g.dynimport_seen))))
}

/// What an analysis returns that its caller stopped (`FactsConfig::stop`) or
/// whose budget ended after the solve: no
/// fact, `Stats::aborted`, and how far it got. The graph is dropped here.
fn stopped_facts(g: Box<r#gen::Gen>, t0: std::time::Instant, rounds: usize) -> ProgramFacts {
    ProgramFacts {
        activation_rounds: rounds,
        bound_error: Some(g.m.bound_error("precise solve", t0)),
        stats: Stats {
            modules: g.modules.len(),
            nodes: g.m.nodes.len(),
            work: g.m.work_total(),
            phase_work: g.m.phase_work(),
            pops: g.m.pops,
            aborted: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn compute_act<'a>(
    modules: &'a [(String, &'a Module)],
    cfg: &FactsConfig,
    given: Option<Activation>,
) -> ProgramFacts {
    let _host = host::table::install(cfg.host);
    let t0 = std::time::Instant::now();
    let mut sorted: Vec<(&str, &Module)> = modules.iter().map(|(p, m)| (p.as_str(), *m)).collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    // A restart shares the activation pass's work budget even if the input
    // modules changed and its activation set cannot be reused.
    let mut spent = given.as_ref().map_or(0, |a| a.work);
    let mut act = Some(given.and_then(|a| a.over(&sorted)).unwrap_or_else(|| {
        model::Act {
            inert: true,
            sabotage: cfg
                .sabotage
                .as_deref()
                .and_then(|s| s.strip_prefix("activation:"))
                .map(str::to_string),
            ..Default::default()
        }
    }));
    // R-ACT-CLOSE-ITER: the pass seeds D2. Prepare even the dormant
    // bodies before summary planning freezes slots and birth contexts.
    // Reaching one then wakes its deferred transfers in this same solve.
    let rounds = usize::from(act.as_ref().is_some_and(|a| a.fixed));
    if let Some(a) = act.as_mut().filter(|a| a.fixed) {
        let off = cfg
            .sabotage
            .as_deref()
            .and_then(|s| s.strip_prefix("activation:"))
            .is_some_and(|s| s.split('+').any(|p| p == "close-iter" || p == "act-closed"));
        if !off {
            a.inert = true;
        }
    }
    // An explicit limit stopped the solve (`ProgramFacts::bound_error`).
    let mut bound_error = None;
    let (mut g, gen_ms, t1, activation, first_solve_ms) = {
        let activation = act.as_ref().map(|a| a.on.len());
        let again = act.clone();
        // Rule R-HOLD-FIRST (the whole program, the interpreter linked): the
        // held analysis is solved first, the realm held and the
        // interpreter's effects in force from the seed. A held analysis is
        // sound for every program: it only withdraws premises.
        // - A site of interpreted code ran in it (`Model::dyn_eval`; a held
        //   realm runs none by itself, `solve/escape.rs`), or the program
        //   imports a `data:` URL: it is the result. The unheld solve, which
        //   would meet that site, stop and start again held, is never made.
        //   Where the unheld solve would meet no site, the held result is
        //   kept all the same: sound, and coarser there only.
        // - No site ran: the unheld analysis below, unchanged. With no call
        //   of an unknown callee either, the unheld solve cannot hold: each
        //   of its values is a value of the held one or covered by an unknown
        //   value there, and a covered callee is a call of an unknown callee.
        // Negative control `holdfirst`: the unheld analysis only.
        let hold_first = (cfg.dynamic_code.is_some() || cfg.dynamic_code_reach.globals)
            && act.as_ref().is_none_or(|a| a.fixed || a.inert)
            && !sabotage_names(cfg, "holdfirst");
        let (mut g, mut gen_ms, mut t1) = generate(
            &sorted,
            cfg,
            act.take(),
            if hold_first { Hold::First } else { Hold::Once },
            t0,
            spent,
        );
        crate::diagnostics::keysnap_plan(&mut g);
        let solved = g.m.held_first;
        if solved {
            g.m.solve();
            let kept = g.m.dyn_eval.is_some() || cfg.data_url_import || g.m.work_exceeded();
            if !kept {
                let never_holds = g.m.top_calls == 0;
                spent = g.m.phase_work();
                drop(g);
                let t2 = std::time::Instant::now();
                let (g2, _, t3) = generate(&sorted, cfg, again.clone(), Hold::Once, t2, spent);
                g = g2;
                gen_ms += t3.duration_since(t2).as_secs_f64() * 1000.0;
                t1 = t3;
                crate::diagnostics::keysnap_plan(&mut g);
                g.m.solve();
                debug_assert!(
                    !(never_holds && g.m.hold_restart),
                    "R-HOLD-FIRST: the held solve met no site and no unknown callee, the unheld one holds"
                );
            }
        }
        let activation =
            activation.map(|n| format!("active={n} functions={} rounds={rounds}", g.m.funcs.len()));
        // The whole program: a hold met in generation or the solve restarts the
        // analysis with the realm held from the seed (`Model::restart_on_hold`).
        // Provenance runs (they trace the first hold) keep the one analysis.
        if !solved {
            g.m.solve();
        }
        if g.m.hold_restart && !g.m.work_exceeded() {
            let why = g.m.hold_why.take();
            let cause = InterpCause::of(&mut g.m, cfg);
            spent = g.m.phase_work();
            drop(g);
            let t2 = std::time::Instant::now();
            let (g2, _, t3) = generate(&sorted, cfg, again, Hold::Seeded(why, cause), t2, spent);
            g = g2;
            gen_ms += t3.duration_since(t2).as_secs_f64() * 1000.0;
            t1 = t3;
            crate::diagnostics::keysnap_plan(&mut g);
            g.m.solve();
        }
        let first_solve_ms = t1.elapsed().as_secs_f64() * 1000.0;
        if g.m.work_exceeded() {
            // The driver reports the stop and compiles without facts.
            if cfg.profile {
                g.m.prof_mark(crate::model::NO_NODE, "at the limit");
                g.m.prof_report();
            }
            bound_error = Some(g.m.bound_error("precise solve", t0));
            g.m.aborted = true;
        }
        (g, gen_ms, t1, activation, first_solve_ms)
    };
    // The caller asked to stop, or the budget ended in a pass after the
    // solve: nothing more is computed, so the graph can go at once.
    macro_rules! stop_point {
        () => {
            if g.m.derive_over() {
                return stopped_facts(g, t0, rounds);
            }
        };
    }
    stop_point!();
    g.m.tell_progress();
    if let Some(progress) = cfg.progress {
        progress
            .solved
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    g.m.native_values_unknown_to_verdicts();
    // D2: the set at the fixpoint is final: the walked bodies outside it
    // were inert.
    let mut activation = activation;
    if g.m.act.as_ref().is_some_and(|a| a.inert) {
        let a = g.m.act.as_ref().unwrap();
        let live: Vec<model::FnIdx> = a
            .walked_fns
            .iter()
            .copied()
            .filter(|&f| a.state.get(f as usize) != Some(&model::FN_INERT))
            .collect();
        let walked = live.into_iter().map(|f| g.m.act_key(f)).collect();
        // Keep the supplied classification universe. A later HIR pass
        // may have introduced functions the activation pass never saw.
        let seen = (!a.fixed).then(|| {
            (0..g.m.funcs.len() as u32)
                .map(|f| g.m.act_key(f))
                .collect()
        });
        // An inert body's sites get no verdict (generic code), as an
        // unwalked body's never had one.
        let inert = |m: &model::Model, f: model::FnIdx| m.fn_inert(f);
        let m = &g.m;
        g.read_sites.retain(|s| !inert(m, s.func));
        g.store_sites.retain(|s| !inert(m, s.func));
        let walks = std::mem::take(&mut g.inert_walks);
        g.unwalked.extend(
            walks
                .into_iter()
                .filter(|(f, _)| m.fn_inert(*f))
                .map(|(_, w)| w),
        );
        let a = g.m.act.as_mut().unwrap();
        a.walked = walked;
        if let Some(seen) = seen {
            a.seen = seen;
        }
        a.fixed = true;
        let inert = a.state.iter().filter(|&&s| s == model::FN_INERT).count();
        activation = Some(format!(
            "active={} functions={} inert={inert} rounds={rounds}",
            a.on.len(),
            g.m.funcs.len()
        ));
        if cfg.profile {
            eprintln!(
                "perry: wpfacts activation (final solve): {} active of {} functions, {} walked, {inert} inert",
                a.on.len(),
                g.m.funcs.len(),
                a.walked.len()
            );
        }
    }
    let escaped_inactive = g.m.act.is_some().then(|| g.m.escaped_inactive());
    g.settle_parent_layouts();
    g.m.prof_mark(crate::model::NO_NODE, "after solve");
    if cfg.profile {
        g.m.prof_report();
        eprintln!(
            "perry: wpfacts post-solve: first solve {first_solve_ms:.0} ms, settle {:.0} ms",
            t1.elapsed().as_secs_f64() * 1000.0 - first_solve_ms
        );
    }
    if cfg.profile || cfg.explain {
        // One count per instance key kind (`Summaries::inst_key`).
        let mut kinds = [0usize; 10];
        let mut fnkeyed = 0;
        let mut fnval = 0;
        for &(k, l, _, v) in g.m.sum.inst_key.keys() {
            kinds[k as usize] += 1;
            fnval += (v != summary::RunVal::Any) as usize;
            fnkeyed += (k == 1 && l == summary::LAY_NONE) as usize;
        }
        eprintln!(
            "perry: wpfacts instances {} (site {} layout {} of them function-keyed {}, birth {}, entry {} group {} for-in {}), program calls {}, calls {}, value runs {}",
            g.m.sum.insts.len(),
            kinds[0],
            kinds[1],
            fnkeyed,
            kinds[5],
            kinds[2],
            kinds[3] + kinds[4],
            kinds[6],
            g.m.sum.n_prog,
            g.m.calls.len(),
            fnval
        );
    }
    if cfg.profile {
        let mut v: Vec<_> = g.m.label_work.iter().map(|(k, v)| (*k, *v)).collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.1.0 + a.1.1));
        for (k, (es, ec, pops)) in v.iter().take(25) {
            eprintln!("perry: wpfacts labelwork {k} succ={es} cons={ec} pops={pops}");
        }
        let m = &g.m;
        let mut gs: Vec<_> = m
            .acc_groups
            .iter()
            .map(|((h, k), gr)| {
                let ng = match k {
                    model::Key::Named(a) => m.accessors.get(&(*h, *a)).map_or(0, |x| x.0.len()),
                    model::Key::Any(_) => m.accessor_keys.get(h).map_or(0, |x| x.len()),
                };
                let sum = |f: &dyn Fn(&model::AccSub) -> usize| -> usize {
                    gr.subs.values().map(f).sum()
                };
                (
                    sum(&|s| m.nodes[s.ar as usize].pts.len()),
                    sum(&|s| m.nodes[s.gt as usize].pts.len()),
                    gr.subs.len(),
                    ng,
                    *h,
                    *k,
                )
            })
            .collect();
        gs.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        for (ar, gt, succ, ng, h, k) in gs.iter().take(12) {
            eprintln!(
                "perry: wpfacts accgroup {} key={} ar={ar} gt={gt} subs={succ} accessors={ng}",
                m.tok_name(*h),
                m.key_name(*k)
            );
        }
    }
    g.m.dump_meta();
    g.webs_report();
    // Whether the analysis runs beside code it does not see
    // (`Model::foreign_code`): every rule that keeps a whole-program premise
    // reads it.
    if std::env::var("PERRY_FACTS_REPORT").is_ok_and(|v| v == "1") {
        eprintln!(
            "perry: wpfacts: foreign code {} (unseen module {} interpreter linked {} runs {})",
            g.m.foreign_code() as u8,
            g.m.unseen_module_runs as u8,
            g.m.interp_linked as u8,
            g.m.interp_runs as u8
        );
    }
    #[cfg(test)]
    tests::delivery_boundaries::record(&g.m);
    #[cfg(test)]
    tests::amp_flow::record(&g);
    #[cfg(test)]
    tests::computed_key_members::record(&g.m);
    #[cfg(test)]
    tests::box_computed_read::record(&g.m);
    #[cfg(test)]
    tests::described_holder_computed_read::record(&g.m);
    #[cfg(test)]
    tests::family_summary::record(&g.m);
    if g.m.explain && !g.m.bf_mints.is_empty() {
        let mut v: Vec<(&str, u32)> = g.m.bf_mints.iter().map(|(k, n)| (*k, *n)).collect();
        v.sort_unstable_by_key(|a| std::cmp::Reverse(a.1));
        eprintln!("perry: wpfacts explain: builtin-fn minted: {v:?}");
    }
    let solve_ms = t1.elapsed().as_secs_f64() * 1000.0;
    // Decision 150: interpreted code is the ⊤ summary node, never a
    // program-wide kill. Every value it can receive (arguments and results
    // of ⊤ calls, globals (E20), the scope object of a direct eval) already
    // escapes to ⊤; a ⊤ call that may be the Function constructor only
    // connects already-⊤ values. It writes no prototype member (owner rule
    // 2026-11-29); `ProgramFacts::interp` only reports that it may run.
    let mut interp = None;
    if let Some(linked) = &cfg.dynamic_code
        && (g.m.interp_runs || g.m.dyn_eval.is_some() || g.m.top_calls > 0)
    {
        interp = Some(format!(
            "E14 interpreter linked ({linked}) and reachable ({})",
            g.m.dyn_eval
                .clone()
                .unwrap_or_else(|| format!("{} calls of unknown function values", g.m.top_calls))
        ));
    }
    if cfg.dynamic_code_reach.globals && interp.is_none() {
        let first = cfg
            .dynamic_code_reach
            .sites
            .iter()
            .next()
            .cloned()
            .unwrap_or_default();
        interp = Some(format!("E14 dynamic_code_reach: {first}"));
    }
    // R-ACT-CLOSED: the final solve reached a body the activation pass left
    // inactive (`Act::missed`), so it solved without what that body does: no
    // fact holds. Claim nothing, as past the budget (sound: generic code).
    if g.m.act.as_ref().is_some_and(|a| a.missed > 0) {
        g.m.aborted = true;
    }
    let t2 = std::time::Instant::now();
    let mut laps = laps::Laps::new();
    g.resolve_param_guards();
    g.m.release_solver_storage();
    g.copies = copies::Copies::new(&g.m);
    laps.lap("copies");
    stop_point!();
    // I32 at rest (PR A): a field's representation (`FieldFacts::rep`, a
    // Number field's I32 or an `Arr` field's `elem`) reads int demand, so
    // demand is solved before the derive. It reads only the solved graph.
    // −0 tolerance (PR D): settle every interval that may hold `-0` before
    // anything reads one (demand, the derive, the bindings).
    if g.m.aborted && std::env::var_os("PERRY_FACTS_ABORT_TOP").is_some() {
        g.m.abort_top();
    }
    let zero_sign_tolerated = if g.m.aborted {
        0
    } else {
        zero_sign::solve(&mut g.m, &g.copies, cfg.diagnostics)
    };
    laps.lap("zero-sign");
    stop_point!();
    let zero_sign_tolerated_elems =
        g.m.all_fields
            .values()
            .filter(|&&e| g.m.nodes[e as usize].zs_tol())
            .count() as u32;
    let demand_first = demand::at_rest_demand();
    if demand_first && !g.m.aborted && g.int_ranges && demand::enabled() {
        demand::solve(&mut g.m, &g.copies);
    }
    laps.lap("int-demand");
    stop_point!();
    let (mut templates, mut sites) = if g.m.aborted {
        (Vec::new(), Vec::new())
    } else {
        derive::derive(&mut g, &mut laps)
    };
    stop_point!();
    k3_census::write(&g);
    // Value records: a verdict per literal template, after
    // the templates and sites, before any representation reads them.
    g.m.record_array_join_sabotage = cfg.sabotage.as_deref() == Some("vrarrjoin");
    let record_arrays = records::derive(&g, &mut templates, &sites, cfg.sabotage.as_deref());
    g.m.records = templates
        .iter()
        .filter(|t| t.record.is_ok())
        .map(|t| t.id)
        .collect();
    g.m.record_arrays = record_arrays
        .iter()
        .filter(|a| a.verdict.is_ok() && g.m.records.contains(&a.elems_of))
        .map(|a| (a.tmpl, a.elems_of))
        .collect();
    records::mark_fields(&g.m, &mut templates);
    laps.lap("records");
    if g.m.value_records && std::env::var("PERRY_VALUE_RECORDS_TRACE").as_deref() == Ok("1") {
        for l in records::ledger_lines(&templates, &record_arrays) {
            eprintln!("perry: wpfacts: {}", l.trim_start_matches("# "));
        }
    }
    let mut elements = if g.m.aborted {
        Vec::new()
    } else {
        derive::element_facts(&g)
    };
    laps.lap("elements");
    if !demand_first && !g.m.aborted && g.int_ranges && demand::enabled() {
        demand::solve(&mut g.m, &g.copies);
    }
    // I32 at rest (PR B): the at-rest templates, which `ArrRep::at_rest`
    // (`bindings::collect`) reads. After demand: an element rep reads it.
    if !g.m.aborted {
        let (rest, refused) = rest_elems::admit(&g);
        (g.m.rest_tmpls, g.m.rest_refused) = (rest, refused);
        rest_elems::mark_fields(&g.m, &mut templates);
    }
    laps.lap("rest-elems");
    stop_point!();
    let mut bindings = bindings::collect(&g, cfg.verify_facts);
    laps.lap("bindings");
    stop_point!();
    // NXETAG1: TRUNC-ONLY locals take the facts of the program whose
    // writes of them are `| 0` (`trunc_locals`); before every pass that
    // reads a binding's representation.
    let mut trunc_probe = Vec::new();
    if !g.m.aborted && g.int_ranges {
        trunc_locals::collect(
            &g.modules,
            &mut bindings,
            cfg.diagnostics.then_some(&mut trunc_probe),
        );
    }
    // R-TOINT-USES: the locals no use can tell from their ToInt32.
    if !g.m.aborted && g.int_ranges {
        let sabotage = cfg.sabotage.as_deref() == Some("toint");
        toint_uses::collect(&g.modules, &mut bindings, sabotage);
    }
    // INT64D: the integer webs decide which admissible locals are carried as
    // integers; after every pass that changes a local's representation,
    // before every pass that reads one (`signatures`).
    if !g.m.aborted && g.int_ranges && int_webs::enabled() {
        let borders = signatures::call_borders(&g, &sites);
        int_webs::collect(
            &g.modules,
            &mut bindings,
            cfg.int_costs,
            &borders,
            cfg.diagnostics.then_some(&mut trunc_probe),
        );
    }
    rest_elems::export(&g, &mut bindings);
    laps.lap("int-webs");
    stop_point!();
    records::export(&g, &mut bindings);
    fill_births::export(&g.m, &mut bindings);
    push_fills::export(&g.m, &mut bindings);
    // I32 at rest (PR C): the I32 field lanes (`FieldFacts::rest`).
    let rest_lanes = if g.m.aborted {
        Vec::new()
    } else {
        rest_fields::admit(&g, &mut templates)
    };
    rest_fields::export_reads(&g, &templates, &mut bindings);
    laps.lap("rest-fields");
    let mut rep_probe = if cfg.diagnostics && !g.m.aborted {
        let mut p = bindings::rep_probe(&g);
        p.extend(rest_lanes);
        p.extend(std::mem::take(&mut trunc_probe));
        p.extend(booleans::probe(&g, &templates));
        if g.m.zero_sign {
            p.push(format!("# zero-sign tolerated={zero_sign_tolerated}"));
        }
        p
    } else {
        Vec::new()
    };
    if !g.m.aborted && field_read_calls::enabled() {
        field_read_calls::collect(
            &g,
            &sites,
            &mut bindings,
            cfg.sabotage.as_deref() == Some("fieldreadcall"),
            cfg.sabotage.as_deref() == Some("arrb1"),
        );
        laps.lap("field-read-calls");
    }
    if canonical_numbers::enabled() {
        canonical_numbers::collect(
            &g,
            &mut bindings,
            cfg.sabotage.as_deref(),
            cfg.diagnostics.then_some(&mut rep_probe),
        );
        laps.lap("canonical-numbers");
    }
    if call_kinds::enabled() {
        call_kinds::collect(
            &g,
            &mut bindings,
            cfg.sabotage.as_deref(),
            cfg.diagnostics.then_some(&mut rep_probe),
        );
        laps.lap("call-kinds");
    }
    list_caps::collect(&g, &mut bindings, cfg.diagnostics.then_some(&mut rep_probe));
    laps.lap("list-caps");
    if cfg.verify_facts {
        element_floors::collect(&g, &mut bindings);
        laps.lap("element-floors");
        let sabotage = cfg.sabotage.as_deref() == Some("valuekinds");
        value_kinds::collect(&g, &mut bindings, sabotage);
        laps.lap("value-kinds");
        let (on_sites, flagged) = zero_absorbs::collect(&g, &mut bindings);
        laps.lap("zero-absorbs");
        if cfg.diagnostics && g.m.zero_sign {
            let [binary, step, other] = g.m.zs_absorb_kinds;
            rep_probe.push(format!(
                "# zero-sign absorbs claims={} binary={binary} on_sites={on_sites} flagged={flagged} step={step} other={other}",
                g.m.zs_absorbs.len()
            ));
        }
    }
    if g.m.const_numbers {
        const_numbers::collect(&g, &mut bindings);
        laps.lap("const-numbers");
    }
    for &(mi, f, ret) in &g.m.switch_totals {
        let open = g.m.nodes[ret as usize].prim & model::prim::UNDEF != 0;
        bindings[mi as usize]
            .switch_totals
            .push((g.m.funcs[f as usize].func_id, open));
    }
    for b in bindings.iter_mut() {
        b.switch_totals.sort_unstable();
        b.switch_totals.dedup();
    }
    const_arrays::collect(&g, &mut bindings);
    laps.lap("const-arrays");
    held_lengths::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref() == Some("heldlen"),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("held-lengths");
    stop_point!();
    named_lengths::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref() == Some("namedlen"),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("named-lengths");
    gen_sources::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref() == Some("gensrc"),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("gen-sources");
    quiet_sites::collect(
        &g,
        &sites,
        &mut bindings,
        cfg.sabotage.as_deref(),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("quiet-sites");
    method_sites::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref(),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("method-sites");
    ta_elements::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref() == Some("taelement"),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("ta-elements");
    site_reps::collect(
        &g,
        &mut bindings,
        cfg.sabotage.as_deref() == Some("sitearr"),
        cfg.diagnostics.then_some(&mut rep_probe),
    );
    laps.lap("site-reps");
    element_keys::collect(&g, &mut bindings);
    laps.lap("element-keys");
    element_keys::collect_signs(&g, &mut bindings);
    laps.lap("element-keys-signs");
    element_keys::collect_wide(&g, &mut bindings);
    laps.lap("element-keys-wide");
    r#gen::in_bounds::collect(&g, &mut bindings);
    laps.lap("in-bounds");
    r#gen::in_bounds::collect_reads(&g, &mut bindings);
    laps.lap("in-bounds-reads");
    if !g.m.aborted && signatures::enabled() {
        signatures::collect(
            &g,
            &sites,
            &mut bindings,
            cfg.sabotage.as_deref(),
            cfg.diagnostics.then_some(&mut rep_probe),
        );
        laps.lap("signatures");
    }
    // Last: the linked names take the facts every pass above gave the
    // exporters' bindings.
    imported_consts::collect(&g, &mut bindings);
    laps.lap("imported-consts");
    // The last one: every loop that left early on the flag ran before it.
    stop_point!();
    if g.m.aborted {
        // Over budget: claim nothing (sound), keep the shapes for the dump.
        templates.clear();
        sites.clear();
        elements.clear();
        bindings.clear();
    }
    if let Some(spec) = &cfg.sabotage {
        dump::apply_sabotage(&mut templates, spec);
    }
    let derive_ms = t2.elapsed().as_secs_f64() * 1000.0;
    if cfg.profile {
        eprintln!("perry: wpfacts post-solve: derive {derive_ms:.0} ms");
    }
    let stats = Stats {
        modules: sorted.len(),
        templates: g.m.tmpls.len(),
        fact_units: templates.len(),
        nodes: g.m.nodes.len(),
        constraints: g.m.stats_cons,
        tokens: g.m.toks.len(),
        functions: g.m.funcs.len(),
        gen_ms,
        solve_ms,
        derive_ms,
        derive_steps: laps.steps,
        pops: g.m.pops,
        instances: g.m.sum.insts.len() as u64,
        shared_instances: g
            .m
            .sum
            .inst_key
            .keys()
            .filter(|k| k.0 == 1 && k.1 == summary::LAY_NONE && k.3 == summary::RunVal::Any)
            .count() as u64,
        composed: g.m.sum.ncomposed as u64,
        solver_calls: g.m.solver_made,
        store_relays: g.m.store_relay_made,
        store_relay_uses: g.m.store_relay_uses,
        load_relays: g.m.load_relay_made,
        load_relay_uses: g.m.load_relay_uses,
        load_relay_part_uses: g.m.load_relay_part_uses,
        key_replays: g.m.key_replays,
        contexts: g.m.sum.ctx_nodes.len() as u64,
        num_runs: g
            .m
            .sum
            .insts
            .iter()
            .filter(|i| g.m.num_run_of(i.val).is_some())
            .count() as u64,
        work: g.m.work_total(),
        phase_work: g.m.phase_work(),
        aborted: g.m.aborted,
        widened: false,
        widened_stop: false,
        pts_entries: g.m.pts_entries,
        big_nodes: dump_only(cfg, &g.m, big_nodes),
        builtin_fields: dump_only(cfg, &g.m, builtin_fields),
        top_calls: g.m.top_calls,
        field_truthy: dump_only(cfg, &g.m, field_truthy_filters),
        field_truthy_rows: dump_only(cfg, &g.m, field_truthy_rows),
        solve_counters: dump_only(cfg, &g.m, solve_counters),
        profile: {
            let mut v: Vec<(String, u64, f64)> =
                g.m.profile
                    .iter()
                    .flatten()
                    .map(|(k, (n, d))| (k.to_string(), *n, d.as_secs_f64() * 1000.0))
                    .collect();
            v.sort_by(|a, b| b.2.total_cmp(&a.2));
            v
        },
    };
    let tok_names = if cfg.relations {
        (0..g.m.toks.len() as u32)
            .map(|t| g.m.tok_name(t))
            .collect()
    } else {
        Vec::new()
    };
    let (typed_metadata_written, array_methods_written) = if stats.aborted {
        (
            Some("solve aborted".to_string()),
            Some("solve aborted".to_string()),
        )
    } else {
        (
            builtins::typed_metadata_writes(&g.m),
            builtins::array_methods_writes(&g.m),
        )
    };
    let (array_iteration_written, array_iterator_close_written) = if stats.aborted {
        (
            Some("solve aborted".to_string()),
            Some("solve aborted".to_string()),
        )
    } else {
        g.m.array_iteration_writes()
    };
    let native_extern_sites =
        g.m.native_extern_fired
            .iter()
            .map(|(mi, off, sig)| {
                (
                    sorted
                        .get(*mi as usize)
                        .map_or(String::new(), |s| s.0.to_owned()),
                    *off,
                    sig.clone(),
                )
            })
            .collect();
    let fnproto_bind_written = if stats.aborted {
        Some("solve aborted".to_string())
    } else {
        g.m.fnproto_write.map(|r| g.m.reasons[r as usize].clone())
    };
    let super_unrelinked = if stats.aborted {
        Default::default()
    } else {
        g.m.toks
            .iter()
            .enumerate()
            .filter_map(|(t, kind)| {
                let model::TokKind::ClassObj(tm) = kind else {
                    return None;
                };
                let model::TmplKind::Class { class_id, .. } = g.m.tmpls[*tm as usize].kind else {
                    return None;
                };
                if g.m.parent_unsettled.contains(tm) {
                    return None;
                }
                let parent =
                    g.m.tmpls[*tm as usize]
                        .parent
                        .and_then(|p| match g.m.tmpls[p as usize].kind {
                            model::TmplKind::Class { class_id, .. } => Some(class_id),
                            _ => None,
                        });
                let origin = g.m.constructor_origin(*tm);
                let owner =
                    g.m.tok_index
                        .get(&model::TokKind::ClassObj(origin))
                        .copied()
                        .unwrap_or(t as u32);
                (!g.m.is_escaped(owner) && !g.m.super_relink.contains(&owner))
                    .then_some((class_id, parent))
            })
            .collect()
    };
    let (shadow_writes, shadow_lists) = if stats.aborted {
        Default::default()
    } else {
        shadow_writes::shadow_writes(&g.m)
    };
    let diagnostics = if cfg.diagnostics {
        vec![("<whole>".to_owned(), { diagnostics::collect(&g) })]
    } else {
        Vec::new()
    };
    let diagnostic_sites = if cfg.diagnostics {
        diagnostics::recorded(&g)
    } else {
        Vec::new()
    };
    // Every body the analysis walked, and every body holding a site (a
    // context generation enters without a walk of its own).
    let bodies =
        g.m.act
            .as_ref()
            .map(|a| {
                let holding = g
                    .read_sites
                    .iter()
                    .filter(|s| !g.m.fn_inert(s.func))
                    .map(|s| g.m.act_key(s.func));
                // `on` is the activate predicate itself; a body it admits is
                // reached even when generation walked it under no pending entry.
                a.walked
                    .iter()
                    .cloned()
                    .chain(a.on.iter().cloned())
                    .chain(holding)
                    .filter_map(|(mi, id, name)| {
                        Some((sorted.get(mi as usize)?.0.to_owned(), id, name))
                    })
                    .collect()
            })
            .unwrap_or_default();
    // The field-initializer body of a class without instance fields is empty:
    // a construction skips it (`Model::runs_field_inits`), so that it was not
    // walked does not say that it never runs. It stays unclassified.
    let empty: crate::pts::FxHashSet<_> = g
        .field_init_fn
        .iter()
        .filter(|(tm, _)| !g.m.fielded_tmpls.contains(tm))
        .map(|(_, f)| g.m.act_key(*f))
        .collect();
    let seen: std::collections::BTreeSet<BodyIdentity> =
        g.m.act
            .as_ref()
            .map(|a| {
                a.seen
                    .iter()
                    .filter(|k| !empty.contains(k))
                    .filter_map(|(mi, id, name)| {
                        Some((sorted.get(*mi as usize)?.0.to_owned(), *id, name.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();
    // R-ACT-CLOSED: the set is a superset of what runs only if no transfer
    // of this solve reached a body the activation pass left inactive (a miss
    // also aborted the facts above).
    let activation_missed = g.m.act.as_ref().map(|a| a.missed);
    let activation_rounds = rounds;
    let body_reach = BodyReach {
        bodies,
        seen,
        complete: activation_missed == Some(0) && !stats.aborted,
    };
    let fnproto_borrow_written = if stats.aborted {
        Some("solve aborted".to_string())
    } else {
        g.m.fnproto_borrow_write
            .map(|r| g.m.reasons[r as usize].clone())
    };
    let verification_bodies = if (cfg.verify_facts || cfg.dce_bodies) && body_reach.complete {
        Some(
            body_reach
                .seen
                .iter()
                .map(|k| (k.clone(), !body_reach.inactive(k)))
                .collect(),
        )
    } else {
        None
    };
    let family_reach = (family_reach::enabled()).then(|| family_reach::derive(&g, cfg));
    let native_dispatch = family_reach
        .is_some()
        .then(|| family_reach::derive_dispatch(&g));
    let member_ops = match native_dispatch {
        Some(_) => derive::member_op_facts(&g, &bindings),
        None => Vec::new(),
    };
    let mut pf = ProgramFacts {
        verification_bodies,
        family_reach,
        native_dispatch,
        member_ops,
        diagnostics,
        diagnostic_sites,
        activation,
        escaped_inactive,
        activation_missed,
        activation_rounds,
        bound_error,
        body_reach,
        super_unrelinked,
        fnproto_bind_written,
        native_extern_sites,
        array_iteration_written,
        arrays_may_be_held: g.m.interp_reachable(),
        array_iterator_close_written,
        typed_metadata_written,
        array_methods_written,
        shadow_writes,
        shadow_lists,
        fnproto_borrow_written,
        module_paths: sorted.iter().map(|(p, _)| p.to_string()).collect(),
        templates,
        record_arrays,
        sites,
        elements,
        stats,
        interp,
        dynamic_code_reach: cfg.dynamic_code_reach.clone(),
        sabotage: cfg.sabotage.clone(),
        relations: {
            crate::diagnostics::keyread(&g);
            g.m.prov_finish();
            g.m.relations.take()
        },
        rep_probe,
        zero_sign_tolerated,
        zero_sign_tolerated_elems,
        tok_names,
        bindings,
        indexed_metadata_unwritten: !g.m.aborted && g.m.native_writes.is_empty(),
        frame_closures: Default::default(),
        unread_methods: method_identity::unread(&g.m, &sorted),
    };
    derive::dispatch::certify(&mut pf, &g, cfg);
    pf
}

/// A statistic only the facts dump prints: read off the model for a run that
/// writes one.
fn dump_only<T: Default>(cfg: &FactsConfig, m: &model::Model, read: fn(&model::Model) -> T) -> T {
    if cfg.diagnostics {
        read(m)
    } else {
        T::default()
    }
}

impl ProgramFacts {
    /// DESIGN-native-dispatch PR 1: every dispatcher obligation, each owned
    /// by its site: a named member call ([`SiteFacts`]) or a HIR-specialized
    /// member op ([`MemberOpFacts`]). The list is every route into the
    /// dispatcher only when [`ProgramFacts::native_dispatch`] is complete.
    pub fn dispatch_obligations(&self) -> impl Iterator<Item = DispatchObligation<'_>> {
        self.sites
            .iter()
            .filter_map(SiteFacts::dispatch_obligation)
            .chain(
                self.member_ops
                    .iter()
                    .map(MemberOpFacts::dispatch_obligation),
            )
    }
}

/// `PERRY_FACTS_QUIET_SITES=0` turns the quiet-site facts off
/// (`quiet_sites`).
pub fn quiet_sites_enabled() -> bool {
    quiet_sites::enabled()
}

/// `PERRY_FACTS_SITE_ARR_REPS=0` turns rule R-SITE-ARR-NULLISH off
/// (`site_reps`).
pub fn site_arr_reps_enabled() -> bool {
    site_reps::enabled()
}

/// `PERRY_FACTS_TA_ELEMENTS=0` turns the typed-array element-site fact off
/// (`ta_elements`).
pub fn ta_elements_enabled() -> bool {
    ta_elements::enabled()
}

/// `PERRY_FACTS_TYPED_ARRAY_SITES=0` turns the typed-array receiver fact
/// off (`method_sites`).
pub fn typed_array_sites_enabled() -> bool {
    method_sites::typed_array_enabled()
}

/// `--facts off` turns the pass off (every fact off; digest 0).
pub fn enabled() -> bool {
    !perry_hir::compile_settings::get().no_program_facts
}

/// Rule DYN-SRC is on unless `PERRY_FACTS_DYNSRC=0` (its A/B arm).
fn dyn_src_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_DYNSRC").map_or(true, |v| v != "0"))
}

/// Rule THROW-EXTENT is on unless `PERRY_FACTS_THROWEXT=0` (its A/B arm).
fn throw_extent_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_THROWEXT").map_or(true, |v| v != "0"))
}

/// R-UNSTATED (UNMODEL3): what a builtin description does not state is
/// unknown. `dst` reads a key a wpfacts description calls absent that no
/// self-checked realm declaration confirms absent: it holds ⊤ and every
/// primitive beside `undefined`, as the unknown-member arm does.
pub(crate) fn unstated_value(m: &mut model::Model, dst: model::NodeId, what: &str) {
    m.add_top(dst, |_| format!("unstated absent key {what}"));
    m.add_prim(dst, model::prim::ALL);
}
