//! Constraint generation, part 1: program setup (modules, classes,
//! functions, imports/exports) and statements. Expressions live in
//! `gen_expr.rs`; the exhaustive variant list in `gen_rest.rs`.

use crate::ctor_phase::CtorPhase;
use crate::model::*;
use crate::pts::FxHashMap;
use perry_hir::{Class, Export, Function, Global, Import, ImportSpecifier, Module, Stmt};

mod bool_value;
mod compare;
mod define_keys;
mod export;
mod heritage;
pub(crate) use export::UNDESCRIBED;
mod exports_key;
mod for_in;
mod glue;
pub(crate) mod in_bounds;
pub(crate) mod narrow;
mod native_result;
mod once;
mod own_guard;
mod own_store;
mod owner_cv;
mod param_key;
pub(crate) mod ret_param;
pub(crate) mod settled;
pub(crate) mod trip_bound;
pub(crate) use own_guard::Region;
mod primitives;
mod private_methods;
mod proto_first;
mod shared_closures;
mod view;
mod walk;
pub(crate) mod webs;
pub(crate) mod zero_sign;
pub(crate) use walk::variant_name;

/// A read site the precision report can match against the dynamic census:
/// `recv.key` with a source byte offset.
#[derive(Clone, Debug)]
pub struct ReadSite {
    pub module: u32,
    pub byte_offset: u32,
    pub key: Atom,
    pub recv: NodeId,
    pub is_call: bool,
    /// A call through a value (`f(x)`): `recv` is the callee node, `key`
    /// the atom `()`.
    pub value_call: bool,
    /// S8: a bare call of a name the main realm declares neither on the
    /// global object nor on its chain (`Gen::bare_user_global`), outside a
    /// module a Worker may run: `recv` is [[Get]](globalThis, name), the
    /// callee (`value_call`). An `undefined` / `null` there is the absent
    /// name's ReferenceError (9.1.1.4.6, 9.1.1.2.6) or Call's TypeError
    /// (7.3.14): nothing is called, the site's throw arm.
    pub global_get: bool,
    pub func: FnIdx,
    /// ACCSITE1 D2: the access the record names (a read or call, a store,
    /// a compound's GetValue).
    pub access: crate::derive::Access,
}

/// A folded builtin-method node (`perry_hir::folded_call`): the call
/// `recv.key(..)` at the site its receiver names (`method_sites`).
pub(crate) struct FoldedSite {
    pub module: u32,
    pub site: perry_hir::folded_call::Site,
    pub key: Atom,
    pub recv: NodeId,
}

/// A computed member operation over nodes already generated for the solve.
#[derive(Clone, Debug)]
pub(crate) struct ElementSite {
    pub module: u32,
    pub byte_offset: u32,
    pub op: crate::derive::ElementOp,
    pub recv: NodeId,
    pub idx: NodeId,
    pub key: Key,
}

/// Another unit's module namespace object as this unit holds it (§18.2,
/// DECISIONS 115-CWL3). A key holds what a named import of it binds, and
/// that value exists in this unit once the unit names the key: `ns.k` read
/// or called (`Gen::ns_member`) makes key `k`; any other use of the
/// namespace value (passed, stored, a computed key, a receiver its callee
/// uses) lets it reach code that may read every key, so it makes all of
/// them (`Gen::ns_whole`). The unit's code is all there is: a key it never
/// names under a namespace that never leaves those reads is no value of
/// this unit.
pub struct NsStandIn<'a> {
    pub node: NodeId,
    tok: Tok,
    mi: u32,
    /// The module's path, and the source text its reasons name.
    path: &'a str,
    src: &'a str,
    local: String,
    /// The keys made, each with the value node it holds.
    made: FxHashMap<String, NodeId>,
    whole: bool,
    /// Its keys that hold another unit's value are made (`Gen::ns_escape`).
    escaped: bool,
}

/// Whether unknown code holding another unit's function `c` reaches
/// anything its defining unit does not grant it already: a closed function
/// or one using its receiver is reported (`Gen::reports`), a result with
/// layouts is (`Gen::ns_escape`).
fn escape_carries(c: &crate::units::FnContract) -> bool {
    c.closed.is_some() || !c.lexical_this || c.ret.as_ref().is_some_and(|r| !r.is_empty())
}

/// The candidates a parameter's TS type picks for its entry guard: one
/// class, or the object type's keys (resolved after the census).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ParamGuard {
    Class(TmplId),
    Keys(Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum StepSlot {
    Value(bool),
    Fulfilled,
    Rejected,
}

pub(crate) struct ModInfo {
    pub path: String,
    pub locals: FxHashMap<u32, NodeId>,
    /// The dead-zone value of a local's cell (`Gen::dead_zone`).
    pub dead_zones: FxHashMap<u32, NodeId>,
    pub globals: FxHashMap<u32, NodeId>,
    pub funcs: FxHashMap<u32, FnIdx>,
    pub classes: FxHashMap<String, TmplId>,
    /// import local name → binding node
    pub imports: FxHashMap<String, NodeId>,
    /// module-scope names → value node (init `Let`s, functions, classes)
    pub scope: FxHashMap<String, NodeId>,
    pub ns_tok: Tok,
    pub site_counter: u32,
    /// Shared step driver inputs. Each continuation has its own local.
    pub iterres: FxHashMap<(FnIdx, StepSlot), NodeId>,
    pub iterout: FxHashMap<FnIdx, NodeId>,
    /// Per for-of loop (its value local): what its step yields
    /// (`Gen::step_yield_node`).
    pub stepyield: FxHashMap<(FnIdx, u32), NodeId>,
}

/// A body generation walks once its function is active (DECISIONS 225).
pub(crate) enum PendingWalk<'a> {
    Fn(
        u32,
        FnIdx,
        &'a perry_hir::Function,
        Option<TmplId>,
        Option<TmplId>,
    ),
    Fields(u32, &'a perry_hir::Class),
    /// A closure's body (its emitted definition) in its creation context.
    Closure(crate::r#gen::Fx, &'a perry_hir::Expr),
    #[cfg(test)]
    OwnedClosure(crate::r#gen::Fx, Box<perry_hir::Expr>),
    /// A module only `import()` loads: its body runs once an `import()`
    /// site a body that can run holds names it (or a module it loads
    /// imports it).
    Module(u32),
}

pub struct Gen<'a> {
    pub m: Model,
    pub(crate) diagnostic: Option<crate::diagnostics::Capture>,
    /// The output node of the `iteratorStep` whose arguments are being
    /// generated: what the `iteratorStepOutput` among them reads.
    pub(crate) step_out: Option<NodeId>,
    /// The function whose `if (IterResultGetDone)` arm is being walked:
    /// the `IterResultGetValue` there reads the slot a `return` wrote.
    pub(crate) iter_done_arm: Option<FnIdx>,
    pub modules: Vec<(&'a str, &'a Module)>,
    pub(crate) mods: Vec<ModInfo>,
    pub path_index: FxHashMap<String, u32>,
    pub exports: FxHashMap<(u32, Atom), NodeId>,
    /// U8: the key value each `js_object_literal_to_property_key` result
    /// converts (7.1.19 ToPropertyKey: a String key is itself), for the
    /// literal's computed own key (`Cons::OwnComputedKey`).
    pub(crate) prop_key_of: FxHashMap<NodeId, NodeId>,
    pub thrown: NodeId,
    /// The plain-async step closures and their error carriers (`StepSplits`).
    pub(crate) step: StepSplits,
    /// The realm error a failed runtime operation throws (`Model::runtime_error`,
    /// held by `thrown`), for a site that throws it into its own region.
    pub runtime_error: Tok,
    /// Registry summary: only dynamic lookups read every publication.
    pub cjs_registry: NodeId,
    /// Canonical module path -> the publications for that path.
    pub cjs_paths: FxHashMap<String, NodeId>,
    /// Nonliteral publications may replace any named path.
    pub cjs_unknown_path: NodeId,
    pub read_sites: Vec<ReadSite>,
    /// ACCSITE1: the named store sites (`o.k = v`, a compound's PutValue and
    /// GetValue). Kept apart from `read_sites`, which the read-side passes
    /// walk; `derive::site_facts` judges both.
    pub store_sites: Vec<ReadSite>,
    /// The folded method nodes that have a site (`method_sites`).
    pub(crate) folded_sites: Vec<FoldedSite>,
    /// NDISP2: every HIR-specialized member op (`member_ops`).
    pub(crate) member_ops: Vec<crate::member_ops::MemberOp>,
    pub(crate) element_sites: Vec<ElementSite>,
    /// Every run's copy of each shared body node, for the derive: empty
    /// until the solve has ended (`copies::Copies`).
    pub(crate) copies: crate::copies::Copies,
    /// Check mode: every `+`, `-`, `*` operation (`zero_absorbs`).
    pub(crate) binary_sites: Vec<crate::zero_absorbs::BinarySite>,
    /// `(module, element_offset, value node)` of every `IndexGet` copy
    /// (`canonical_numbers`, P3 B1).
    pub(crate) element_values: Vec<(u32, u32, NodeId)>,
    /// The result node of every named property read codegen lowers as a
    /// property read (a `PropertyGet`, a `PropertyUpdate`'s read): the reads
    /// `rest_fields`' use record admits (I32 at rest, PR C).
    pub(crate) field_reads: Vec<NodeId>,
    /// Check mode only (`Model::verify_values`): each located read or call
    /// and its value node (`value_kinds`).
    pub(crate) value_sites: Vec<crate::value_kinds::ValueSite>,
    pub(crate) verify_values: bool,
    /// VR-4b: each named read with a source offset, `(module, offset, key,
    /// result node)`. A member chain's reads share their offset, so the key
    /// tells them apart.
    pub(crate) load_sites: Vec<(u32, u32, Atom, NodeId)>,
    /// VR-4b: the holder of the array literal about to be walked
    /// (`Model::arr_birth_holder`); the literal's arm takes it.
    pub(crate) direct_arr: Option<crate::records::ArrBirth>,
    /// Exports whose value is a class declaration (design §11.2).
    pub export_class: FxHashMap<(u32, Atom), TmplId>,
    /// Exports whose value is a function declaration, and the published
    /// ones with a contract.
    pub export_fn: FxHashMap<(u32, Atom), FnIdx>,
    pub fn_contracts: Vec<((u32, Atom), FnIdx)>,
    /// Contract results accepted so far (their fields were sunk once).
    pub ret_ok: crate::pts::FxHashSet<Tok>,
    /// Published literals of this unit whose fields leave key by key
    /// (design §18.7): a field holding only literal layouts of this unit is
    /// described by them (`field_layouts`, per template and key; whether it
    /// may hold primitives too: `field_prims`); any other field is sunk
    /// (`sunk_fields`, its nodes `sunk_field_toks`). `all_sunk`: the
    /// published objects whose fields all leave.
    pub leaving: Vec<Tok>,
    /// This unit's literals handed to another unit's closed function
    /// (decision 13) and the literals of this unit their described fields
    /// hold: the argument contract describes their fields as a published
    /// literal's (`nested_fields`), but nothing of them leaves: the closed
    /// callee's uses come back through its contract.
    pub handed: Vec<Tok>,
    pub field_layouts: FxHashMap<(TmplId, Atom), Vec<TmplId>>,
    pub field_prims: crate::pts::FxHashSet<(TmplId, Atom)>,
    /// A field holding other units' stand-ins (builtins, unknown values)
    /// and nothing of this unit (DECISIONS 88): its nodes over the
    /// instances that left, published as one value contract.
    pub field_values: FxHashMap<(TmplId, Atom), Vec<NodeId>>,
    /// DECISIONS 126: a field holding only this unit's typed arrays, none
    /// escaped or hard: published as the owner's typed arrays (their one
    /// element kind, the primitives beside them). `ta_reported`: the fields
    /// a reader's census reported (`ta <key> of <display>`): sunk.
    pub field_tas: FxHashMap<(TmplId, Atom), (Option<u8>, u16)>,
    pub ta_reported: crate::pts::FxHashSet<(String, String)>,
    /// DECISIONS 126: the stand-ins of other units' typed-array fields
    /// (report, token), one per class and key.
    pub stand_in_tas: Vec<(String, Tok)>,
    /// Stable source-allocation ordinals, independent of imported stand-ins.
    pub indexed_allocation_sites: FxHashMap<(u32, usize), u32>,
    /// Design §17.16 (b): the cells this unit names (key, node), the cells
    /// whose values no contract describes (sunk, published unknown), and
    /// the cells it reads.
    pub cells: Vec<(String, NodeId)>,
    pub cell_bad: crate::pts::FxHashSet<NodeId>,
    /// DECISIONS 162: (function, parameter, array cell key) the function
    /// stores its argument into, and the markers in those cells that stand
    /// for such arguments (published by the flow, not in the cell).
    pub cell_flows: std::collections::BTreeSet<(FnIdx, u32, String)>,
    pub cell_flow_toks: crate::pts::FxHashSet<Tok>,
    pub cells_read: Vec<String>,
    /// The node each read cell's other-unit writes are seeded into, by the
    /// cell's node (`seed_cell_now`): what the unit read there, which its
    /// own write leaves to their writers.
    pub cell_seeds: FxHashMap<NodeId, NodeId>,
    /// DECISIONS 171: the cells seeded once their node is consumed.
    pub cells_deferred: Vec<(String, NodeId)>,
    /// The other units' layouts it looked up by display (DECISIONS 103).
    pub layouts_read: Vec<(String, u64)>,
    /// The other units' functions it took by contract name (DECISIONS 106).
    pub fns_read: Vec<(String, u64)>,
    /// DECISIONS 94: the arrays whose elements are a cell (key, token),
    /// and the stand-ins of other units' arrays by display.
    pub arr_cells: Vec<(String, Tok)>,
    pub stand_in_arrs: FxHashMap<String, Tok>,
    pub sunk_fields: crate::pts::FxHashSet<(TmplId, Atom)>,
    pub sunk_field_toks: crate::pts::FxHashSet<(Tok, Atom)>,
    pub all_sunk: crate::pts::FxHashSet<Tok>,
    pub ret_top: crate::pts::FxHashSet<FnIdx>,
    /// The arguments of calls through a parameter marker the contract
    /// cannot describe (DECISIONS 140): sunk, ⊤ to the reader.
    pub call_arg_top: crate::pts::FxHashSet<NodeId>,
    /// Stand-ins of other units' functions (by name): value node, token.
    /// By (name, the stand-in template it is a field of, if any).
    pub stand_in_fns: FxHashMap<(String, Option<(TmplId, bool)>), (NodeId, Tok)>,
    /// Stand-in namespaces of other units' modules (§18.2), by module path.
    pub stand_in_nss: FxHashMap<String, NsStandIn<'a>>,
    /// An import of another unit's export or module namespace not yet
    /// named by this unit's code, by (module, local): the import and the
    /// export name, `None` for the namespace (DECISIONS 115-CWL3,
    /// `Gen::bind_import`).
    pub(crate) unnamed_imports: FxHashMap<(u32, String), (&'a Import, Option<String>)>,
    /// DECISIONS 45: what other units' functions let escape, or touch, of
    /// what their arguments reach: one node each for the unit.
    pub reach_escape: Option<NodeId>,
    /// Per set of protocols (`MARK_TOUCH*` bits) the touch runs.
    pub reach_touch: Vec<(u8, NodeId)>,
    /// The contracts behind the stand-ins: a stand-in template's class or
    /// layout contract, a stand-in function token's function contract.
    pub(crate) stand_in_cc: FxHashMap<TmplId, crate::units::ClassContract>,
    /// This unit's classes (not literal shapes) by display, the first
    /// declared of a display (`own_class`).
    own_classes: FxHashMap<String, TmplId>,
    /// The stand-ins of closed classes (design §18.13): their key
    /// (`ClassContract::closed`), template and constructor token.
    pub(crate) closed_ctors: Vec<((String, String), TmplId, Tok)>,
    /// Store effects of other units performed here (decision 17): the
    /// (instance, key) pairs done, the unknown value and the writer site.
    effects_done: crate::pts::FxHashSet<(Tok, Atom)>,
    effect_site: Option<SiteId>,
    effect_srcs: FxHashMap<(TmplId, Atom), NodeId>,
    /// Stored values of this unit's store effects that no contract
    /// describes: they escaped, the effect publishes an unknown value.
    pub(crate) effect_bad: crate::pts::FxHashSet<NodeId>,
    /// This unit's writes of other units' module-scope bindings
    /// (`local_write`): per binding (HIR id) the node of what it stores,
    /// and the bindings whose stored values no contract describes
    /// (`Gen::contract_check`: they escaped).
    pub(crate) binding_writes: FxHashMap<u32, NodeId>,
    /// While a for-of binding is walked (`Gen::stmts`): its value local
    /// reads the value the loop's `arrayRecordForValue` just wrote.
    pub(crate) for_binding: Option<(u32, u32, NodeId)>,
    /// Rule RP2: the (module, local) of each guarded iterator record
    /// source (`arrayRecordNeedsIterator(s = s)`) and payload
    /// (`arrayRecordPayload(.., p = ..)`), whose protocol arm never sees a
    /// held Array (`Cons::RecordEntry`).
    pub(crate) record_locals: crate::pts::FxHashSet<(u32, u32)>,
    /// Rule RP2 through a mode local: an immutable local holding
    /// `arrayRecordNeedsIterator(s = s)` -> `s` (`narrow_guard_skip`).
    pub(crate) needs_iter_locals: crate::pts::FxHashMap<(u32, u32), u32>,
    /// The (module, local, value node, `Fx::guard`) of the last local
    /// write walked (`narrow::Gen::narrow_assigned`).
    pub(crate) last_local_set: Option<(u32, u32, NodeId, Option<(NodeId, u8)>)>,
    /// Rule STMT-COMMA: the comma expression that is the whole expression
    /// of the statement being walked (`Gen::stmts`), and how many local
    /// versions its leading elements pushed for the statements after it.
    pub(crate) stmt_seq: Option<*const perry_hir::Expr>,
    pub(crate) stmt_seq_kept: usize,
    /// The def-use web of `last_local_set`'s write (rule WEB).
    pub(crate) last_local_set_web: Option<u32>,
    /// Rule CU: the `charCodeAt` call being generated reads a code unit
    /// (`Gen::code_unit_read`), decided before its arguments are walked.
    pub(crate) code_unit_arg: bool,
    /// Loop-test narrowings being walked (`gen/narrow.rs`).
    pub(crate) narrow: Vec<narrow::Narrow>,
    /// Rule DA collectors of the `if`/`switch` statements being walked
    /// (module, local, function body, node): `narrow::Gen::def_assign_begin`.
    pub(crate) def_collect: Vec<(u32, u32, FnIdx, NodeId)>,
    /// Beside `def_collect`: the def-use web of each collector's writes
    /// (rule WEB).
    pub(crate) def_collect_web: Vec<Option<u32>>,
    /// The one argument of the `new Array(x)` being walked is never a
    /// Number (`Gen::expr_construct`, `never_number`): taken by
    /// `new_builtin`.
    pub(crate) new_array_elem: bool,
    /// In-bounds index stores (`gen/in_bounds.rs`).
    pub(crate) in_bounds: in_bounds::InBounds,
    /// The function body being walked and its locals a guard may narrow
    /// (`narrow::scope_locals`).
    pub(crate) narrow_scope: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    /// Rule R-CELL-GUARD (`gen/narrow.rs`): the body being walked and its
    /// cells (bindings it captures, or declares and a closure writes) a
    /// guard may narrow up to the first interleaving point.
    pub(crate) narrow_cells: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    /// The cell the guard test being applied may narrow (`cell_test`).
    pub(crate) cell_guard: Option<u32>,
    /// `PERRY_FACTS_CELL_GUARD=0` turns rule R-CELL-GUARD off.
    pub cell_guard_on: bool,
    /// Rule R-SUM-GUARD (`gen/narrow.rs`); `PERRY_FACTS_SUM_GUARD=0` turns
    /// it off.
    pub sum_guard_on: bool,
    /// Rule R-SUM-GUARD: per module, the bindings its top-level body
    /// declares (`Gen::module_bindings`).
    pub(crate) module_lets: crate::pts::FxHashMap<u32, std::rc::Rc<crate::pts::FxHashSet<u32>>>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=cellguard`): a cell
    /// narrowing never ends (it narrows past calls).
    pub cell_guard_sabotage: bool,
    /// Negative control of rule AND-JOIN (`gen/narrow.rs`,
    /// `PERRY_FACTS_SABOTAGE=andjoin`): the right operand's side alone.
    pub and_join_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=g1true`): a failed
    /// `x.f === true` is taken for a falsy `x.f`.
    pub g1_sabotage: bool,
    /// Negative control of rule R-ELEM-GUARD (`gen/narrow.rs`,
    /// `PERRY_FACTS_SABOTAGE=elemguard`): every element
    /// read of a rest array is taken for one no use of the array precedes.
    pub elem_guard_sabotage: bool,
    /// Rule R-ELEM-GUARD: the reads `p[c]` of the bodies being walked that
    /// run before any use of the rest array `p` (`clean_stmts`), by address.
    pub(crate) elem_clean: crate::pts::FxHashSet<usize>,
    /// Rule R-ELEM-GUARD: the narrowing id of element `(module, p, c)`.
    pub(crate) elem_ids: crate::pts::FxHashMap<(u32, u32, u32), u32>,
    /// Rule R-ELEM-GUARD: the node of the last such read walked.
    pub(crate) elem_nodes: crate::pts::FxHashMap<(u32, u32, u32), NodeId>,
    /// The parameters of the body being walked that a sloppy mapped
    /// `arguments` aliases (ECMA-262 10.4.4.7): a write of `arguments[i]`
    /// writes one at no write of it in the text (rule FOR-ASSIGN).
    pub(crate) mapped_params: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    /// Rule WEB (`gen/webs.rs`): the def-use webs of the body being walked
    /// and their nodes; `None` with `PERRY_FACTS_WEBS=0`.
    pub(crate) webs: Option<Box<webs::WebsCount>>,
    /// The `const` bindings the bodies being walked declare
    /// (`narrow::Consts`): a body a closure creates may narrow the ones it
    /// captures.
    pub(crate) narrow_consts: crate::pts::FxHashSet<(u32, u32)>,
    /// `(module, byte offset, argument nodes)` of each method call site
    /// (`bindings::ModuleBindings::call_arg_ranges`).
    pub(crate) call_args_at: Vec<(u32, u32, Vec<NodeId>)>,
    /// `(module, byte offset, result node)` of each call site with a source
    /// offset (`bindings::ModuleBindings::number_calls`).
    pub(crate) call_results_at: Vec<(u32, u32, NodeId)>,
    /// `(module, byte offset, callee node)` of each `new f(..)` whose callee
    /// is a value (`bindings::ModuleBindings::constructed`). R-NEW-CLASS
    /// (`new_classes`) takes the `Expr::NewDynamic` sites, whose offset is
    /// not 0.
    pub(crate) new_callees_at: Vec<(u32, u32, NodeId)>,
    /// Rule R-OWNER-CV (`gen/owner_cv.rs`), per module, computed on first use.
    pub(crate) owner_facts: FxHashMap<u32, owner_cv::OwnerFacts>,
    /// `(module, byte offset, byte end, result node)` of every call with a
    /// source offset, whatever its callee (`call_kinds`).
    pub(crate) call_kinds_at: Vec<(u32, u32, u32, NodeId)>,
    /// The spread nodes of the `CallSpread` being lowered whose first
    /// argument no spread precedes (`CallSite::first_arg_fixed`): a call
    /// made with exactly these is fixed when it is made, before a builtin
    /// model (the console formatter, `builtin_args_view`) reads it.
    pub(crate) spread_operand: std::collections::HashMap<NodeId, crate::model::SpreadOperand>,
    pub(crate) fixed_spreads: Option<Vec<NodeId>>,
    /// Rule SPREAD-POS: the positional reads of a last spread, by its
    /// spread node (`call_args`); `new_call` puts them on the call.
    pub(crate) spread_pos_of: std::collections::HashMap<NodeId, crate::model::SpreadPosArgs>,
    /// The list births and the push sites of the bodies walked, the body
    /// the walk is in (a serial; its loop depth is `loop_depth`) and the
    /// number of bodies entered so far (`list_caps`).
    pub(crate) list_births: Vec<crate::list_caps::Birth>,
    pub(crate) list_pushes: Vec<crate::list_caps::Push>,
    pub(crate) list_body: u32,
    pub(crate) list_bodies: u32,
    /// P2: every call site with a source offset: its HIR
    /// identity (the callee expression's address), whether it spreads, and
    /// for a direct call its callee node (`signatures::typed_calls`).
    pub(crate) call_sites_at: Vec<crate::signatures::CallSiteRec>,
    /// One-unit String literal nodes by code (`Gen::str_literal`).
    pub(crate) str_lits: FxHashMap<i64, NodeId>,
    /// The counted walks HIR lowers a for-of over an ordinary array to
    /// (`perry_hir::lower::for_of_guard`, `Gen::stmt`): (module, array
    /// local, counter local). Their `array[k]` binding is what the
    /// iteration yields, as the IteratorRecord loop's element is.
    pub(crate) for_of_walks: crate::pts::FxHashSet<(u32, u32, u32)>,
    /// The `const` bindings walked with an initializer (module, HIR id).
    pub(crate) initialized_consts: crate::pts::FxHashSet<(u32, u32)>,
    pub(crate) write_top: crate::pts::FxHashSet<u32>,
    pub(crate) stand_in_fc: FxHashMap<Tok, &'a crate::units::FnContract>,
    /// DECISIONS 241: stores on a published function no contract describes
    /// (`contract_check`): sunk, published unknown.
    pub(crate) fn_store_top: crate::pts::FxHashSet<NodeId>,
    /// Classes with a parent value (§17.2), fed after the bodies.
    pub(crate) parent_values: Vec<(u32, TmplId, Option<String>)>,
    /// Classes whose evaluated parent fed the parent value.
    pub(crate) parent_fed: std::collections::BTreeSet<TmplId>,
    /// Published module-scope value bindings (export, export node), checked
    /// after the solve (`Gen::contract_check`, design §12 value contracts).
    pub value_contracts: Vec<((u32, Atom), NodeId)>,
    /// A published class's named static members (class, key, field node),
    /// checked after the solve as value bindings are (DECISIONS 173).
    pub static_values: Vec<(TmplId, Atom, NodeId)>,
    /// Fields of published literals that hold only functions of this unit
    /// not escaped before: those functions are contracts (`contract_check`).
    pub field_fns: FxHashMap<(Tok, Atom), Vec<FnIdx>>,
    /// Parameters with a TS type that picks entry-guard candidates
    /// (design §11.4), by parameter node.
    pub(crate) param_guard: FxHashMap<NodeId, ParamGuard>,
    param_ty: Vec<(NodeId, u32, perry_hir::types::Type)>,
    /// Published class exports: (export, export node, class), checked after
    /// the solve (`Gen::contract_check`). No export: a class whose instance
    /// a contract result or value gives out (DECISIONS 116), no binding.
    pub class_contracts: Vec<(Option<(u32, Atom)>, NodeId, TmplId)>,
    /// Per-unit run: what the unit publishes and the contracts it imports.
    pub(crate) unit_in: Option<&'a crate::units::Published>,
    /// A declaration unit's view of its module (design §12.6): the other
    /// units' declarations it names, bound to their imports.
    pub(crate) view: Option<&'a crate::decl_units::UnitView<'a>>,
    /// Stand-ins of other units' classes (by template display), with the
    /// tokens whose use beyond the contract is a census report.
    pub stand_ins: FxHashMap<String, (NodeId, TmplId, Vec<Tok>)>,
    pub ctor_phase: FxHashMap<TmplId, CtorPhase>,
    /// R9BIRTH3 rule M: classes whose instances run another method at an
    /// ancestor constructor's followed `this.m()` call (a class from them up
    /// to that ancestor defines `m`): that ancestor's constructor leaks
    /// `this` for them (`Gen::settle_rule_m`).
    pub m_override_leaks: crate::pts::FxHashSet<TmplId>,
    pub field_init_fn: FxHashMap<TmplId, FnIdx>,
    pub static_init_fn: FxHashMap<TmplId, FnIdx>,
    pub prim_const: [NodeId; 9],
    /// One node per integer literal value, holding that Number with its
    /// point interval (`Gen::num_literal`); shared like `prim_const`.
    pub num_lits: FxHashMap<i64, NodeId>,
    /// The `ClassExprFresh` node (its address) that evaluates each class
    /// template: rule ONCE holds for a template with one such node only.
    pub(crate) class_eval_site: FxHashMap<TmplId, usize>,
    pub(crate) shared_closures: shared_closures::SharedClosures<'a>,
    pub walked: crate::pts::FxHashSet<FnIdx>,
    /// DECISIONS 225: the bodies not walked yet because they are not
    /// active (`Gen::walk_activated` walks each once it is).
    pub(crate) pending_walk: FxHashMap<FnIdx, Vec<PendingWalk<'a>>>,
    /// DECISIONS 225: the bodies never walked (the activation set is final
    /// and does not hold them): `family_reach` reads their text.
    pub(crate) unwalked: Vec<PendingWalk<'a>>,
    /// D2: the walks of bodies inert when generated; the ones still inert
    /// at the fixpoint become `unwalked` (their code never runs).
    pub(crate) inert_walks: Vec<(FnIdx, PendingWalk<'a>)>,
    pub class_envs: FxHashMap<String, NodeId>,
    /// The driver's resolution of each module's `export … from "src"`
    /// sources (module path → source → module path). A re-export declares
    /// no import of its source, so the module's imports cannot resolve it.
    pub export_sources: crate::ExportSources,
    /// Sabotage `defaultns`: an `import x from` a module without `default`
    /// binds the empty export node.
    pub(crate) default_ns_sabotage: bool,
    /// Negative control `importparentwritten`: an assigned class declaration
    /// counts as never assigned (R-IMPORT-PARENT, `gen/heritage.rs`).
    pub import_parent_written_sabotage: bool,
    /// Negative control `importparentstar`: the first `export *` source that
    /// names a class wins, whatever the other sources export under the name.
    pub import_parent_star_sabotage: bool,
    /// The negative control (`PERRY_FACTS_SABOTAGE=dynimport`): `import()`
    /// sites skip their module mapping (DECISIONS 226).
    pub dynimport_sabotage: bool,
    /// The negative control (`PERRY_FACTS_SABOTAGE=chaincall`): a
    /// handle-free hash call is read as a member of the `crypto` namespace
    /// again (rule CHAIN-IS-CALL off; `gen_call.rs`).
    pub chain_call_sabotage: bool,
    /// Sabotage `deadarmcall`: an arm's calls, constructs and throws are
    /// not gated (the negative control of `Gen::callee_gate`).
    pub dead_arm_call_sabotage: bool,
    /// Negative control `nativeexport`: an import of a body-less extern
    /// binds nothing (the pre-NATRET1 empty callee), `link_exports`.
    pub native_export_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=nsvarearly` (negative control): rule
    /// R-NS-VAR-EARLY (`link_exports`) gives no export its `undefined`.
    pub ns_var_early_sabotage: bool,
    /// Negative control `extresult` (`Gen::native_call`).
    pub ext_result_sabotage: bool,
    /// Negative control `extbytes` (`native_call`).
    pub ext_bytes_sabotage: bool,
    /// Negative control `uirow`: a perry/ui callback is called with no
    /// arguments (R-UI-ROW).
    pub ui_row_sabotage: bool,
    /// Negative control `stepreason`: a step's value parameter node does
    /// not take the error carrier (`StepSplits`).
    pub step_reason_sabotage: bool,
    /// Negative control `uistack`: a stack's children that are no array
    /// literal are not walked (`ArgKind::Widgets`).
    pub ui_stack_sabotage: bool,
    /// Sabotage `uishape`: a table call is read by position, not by the slot
    /// each argument fills, and a config that is no literal is not read.
    pub ui_shape_sabotage: bool,
    /// The birth of each manifest extern's function value: one function
    /// object per link symbol (the linker binds a symbol to one address),
    /// as a module export has one birth. Its identity, not a memo: two
    /// reads of one extern are the same value (`Gen::native_fn_value`).
    pub extern_births: std::collections::BTreeMap<String, Tok>,
    /// Integer intervals are generated (`FactsConfig::no_int_ranges`).
    pub int_ranges: bool,
    /// Array literals record their birth length (`solve::arr_len`;
    /// `FactsConfig::no_array_lengths`).
    pub arr_lengths: bool,
    /// The source site of the last `new Array(...)` of the builtin
    /// (`new_builtin`), which the fused fill (`call_with`) marks hole-free.
    pub new_array_site: Option<SiteId>,
    /// The push-filled births and their fill pushes (`push_fills`), by
    /// expression identity.
    pub(crate) push_fill: crate::push_fills::Fills,
    /// The fill whose birth is the `new Array()` being generated.
    pub(crate) push_fill_new: Option<u32>,
    /// Guards narrow locals and one-unit Strings carry codes
    /// (`FactsConfig::no_guard_ranges`).
    pub guard_ranges: bool,
    /// Guards narrow locals by presence: a truthy or non-nullish test
    /// filters out `null`/`undefined` (`FactsConfig::no_guard_presence`).
    pub guard_presence: bool,
    /// Rule ALIAS-GUARD: the `(v, x)` pairs of `let v = x` right before
    /// the early-exit guard being narrowed (`narrow::guard_aliases`).
    pub(crate) guard_aliases: Vec<(u32, u32)>,
    /// Rule R-DIFF-CLIP: the `(v, d, x)` of `let v = d - x` in the same
    /// run (`narrow::guard_aliases`' second list).
    /// The fourth member are the webs (rule WEB) of the let's reads of `d`
    /// and `x`: the test need not read them, and nothing writes them in
    /// between, so a read of either at the test would be of that web.
    pub(crate) guard_diffs: Vec<(u32, narrow::Bound, u32, Vec<(u32, Option<u32>)>)>,
    /// The negative control of rule R-DIFF-CLIP in force
    /// (`PERRY_FACTS_SABOTAGE=diffclip-<kind>`).
    pub diff_clip_sabotage: narrow::DiffSab,
    /// Rule EXIT-ARM (`Gen::exit_arm_begin`): while the early-exit guard
    /// after an `if` is narrowed, the locals the arm that completes may
    /// write, each with the collector of the writes the `if` made.
    pub(crate) exit_arm_written: Vec<(u32, NodeId)>,
    /// Rule EXIT-ARM for cells (`narrow::arm_cells_kept`): while the
    /// early-exit guard after an `if` is narrowed, `Some(kept)` when the
    /// completing arm may run code outside the body's text; a cell of the
    /// body not in `kept` is then not narrowed (that code may write it).
    pub(crate) exit_arm_cells: Option<Vec<u32>>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=exitnarrow`): the early-exit
    /// guard narrows a local the completing arm wrote as if the arm had not
    /// run.
    pub exit_narrow_sabotage: bool,
    /// A name-keyed fold (`Expr::WeakRefDeref`, the FinalizationRegistry
    /// pair) is also the ordinary method call its helper makes on a
    /// receiver of another kind (`reach::name_folds`).
    pub name_folds: bool,
    /// R1: a write of a narrowed local in a branch that always leaves past
    /// the narrowing's code does not end its narrowed reads after the branch
    /// (`gen::narrow`, "Writes on a leaving path";
    /// `FactsConfig::no_leaving_writes`).
    pub leaving_writes: bool,
    /// R-WEB-DERIVED: the start of a version (`narrow::push_version`) is a
    /// relay (`FactsConfig::no_version_relay`).
    pub version_relay: bool,
    /// R-END-RELAY: a narrowing's end no write reaches is a relay of its
    /// start (`narrow::end_relay_of`; `FactsConfig::no_end_relay`).
    pub end_relay: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=endrelay`): a write of a
    /// narrowed local does not reach the narrowing's end.
    pub end_relay_sabotage: bool,
    /// R-TRIP-BOUND on (`FactsConfig::no_trip_bound`).
    pub trip_bound: bool,
    /// R-TRIP-BOUND: the capped increments of the walked body
    /// (`trip_bound::trip_caps`), saved and restored with its scope.
    pub trip_caps: trip_bound::TripCaps,
    /// −0 tolerance (`zero_sign`): the expression `expr` evaluates next is
    /// an operand whose parent classifies its use (a compare, an integer
    /// rule, a copy, a store, a call argument); any other is a
    /// sign-observing use (`gen/zero_sign.rs`). Taken by `expr`.
    pub zs_ok: bool,
    /// Rule R-B1-CONV: the expression `expr` evaluates next is an operand
    /// of a numeric operator (ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator,
    /// 13.5.4-13.5.6 unary `+` `-` `~`, 13.10.1 relational comparison,
    /// 13.4 `++`/`--`): its value meets ToPrimitive / ToNumeric only and
    /// is held by nothing after the operator. Taken by `expr`.
    pub conv_operand: bool,
    /// Rule R-KEY-CONCAT: the address of the `+` (or template part) whose
    /// value is directly a computed member key (`Gen::key_expr`), or of a
    /// direct sum operand of one; 0 = none. Taken by the `+` it names.
    pub(crate) key_sum: usize,
    /// R-DV-READONLY: the `.buffer` read node (and its offset) of the
    /// `new DataView` being generated (`gen_expr/classes/construct.rs`).
    pub(crate) dv_buf_arg: Option<(NodeId, u32)>,
    /// DECISIONS 217: the expression being generated is a [[Set]] whose key
    /// the program checks (`Gen::expr`); its store sites get
    /// `StoreSite::proto_checked`.
    pub(crate) set_checked: bool,
    /// R-B1-CONV: the expression being walked is such an operand and an
    /// element read (`IndexGet` & co.): set by `expr` from `conv_operand`,
    /// taken by the element read's own arm (`Cons::IdxLoad::conv`).
    pub conv_here: bool,
    /// R-B1-CONV: the expression being walked is such an operand and a
    /// transparent value wrapper (`Sequence`, `Conditional`, `Logical`):
    /// the arm takes it and forwards `conv_operand` to the operands whose
    /// value is the wrapper's value.
    pub conv_wrap: bool,
    /// BOOLVAL (`gen/bool_value.rs`): the operand node of the `typeof`
    /// `expr` walked last; a compare of it with "undefined" takes it.
    pub(crate) typeof_operand: Option<NodeId>,
    /// R-DEAD-REGION (B): the test of the `if` statement walked last
    /// (`Gen::if_stmt`): its node, the then and else tests, and whether it
    /// is a plain-async step arm. `Gen::stmts` takes it after an `if`.
    pub(crate) last_if_test: Option<(NodeId, u8, u8, bool)>,
    /// R-LOOP-EXIT: the test node of the `while`, `do`-`while` or `for`
    /// statement walked last (a `for` without a test: the `true` node).
    /// `Gen::stmts` takes it after a loop.
    pub(crate) last_loop_test: Option<NodeId>,
    /// The compound `o.k op= v` read being walked (13.15.3 step 2): the
    /// PropertySet's value's `PropertyGet` of the same key at the store's
    /// offset. It is the compound's `UpdateGet` site, not a read site.
    pub(crate) compound_get: Option<*const perry_hir::Expr>,
    /// Negative control (`PERRY_FACTS_SABOTAGE=leavingwrite`): every
    /// branch's writes are dropped from the reads after it, also a branch
    /// that falls through to them.
    pub leaving_write_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=narrowelse`: exclusive arms (`narrow_arms_join`) keep only the last arm's writes.
    pub narrow_else_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=loopstep`: a `for` update's write of a narrowed local leaves the narrowing to the update's later reads (rule LOOP-STEP).
    pub loop_step_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=vardeclwrite`): a loop's
    /// `var` declarators are not writes of the local
    /// (`Gen::narrow_enter_loop`).
    pub var_decl_write_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=assertw`): an asserting or
    /// predicate call narrows a local its own argument list wrote (rule
    /// ARG-WRITE, `narrow::holds_past_args`).
    pub arg_write_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=boundweb`): a read of
    /// a split local takes a guard of another web (`Gen::narrowed_read`,
    /// `Gen::web_read`, `Gen::in_bounds_holds`).
    pub bound_web_sabotage: bool,
    /// Negative control (`PERRY_FACTS_SABOTAGE=aliaswrite`): rule
    /// ALIAS-GUARD carries a fact over from a copy other code can write
    /// (`narrow::guard_aliases`).
    pub alias_write_sabotage: bool,
    /// The loops and `switch`es (`jumps`) and `try` statements (`tries`)
    /// the walk is inside: where an unlabeled `break`/`continue` lands, and
    /// whether a `throw` or a `finally` stays inside a narrowing's code.
    pub jumps: u32,
    /// Rule R-SWITCH-TOTAL: the `switch` the body being walked completes
    /// only by leaving unmatched (`narrow::completes_only_past_switch`, the
    /// statement's address), and whether its walk made the body's
    /// `undefined` result the rule's (`Cons::PrimNoneOf`).
    pub total_switch: Option<(usize, bool)>,
    pub tries: u32,
    /// The `import()` / `require(expr)` specifiers of the bodies walked, by
    /// module (`live_dynamic_imports`): in the activation pass, the sites a
    /// body that can run holds.
    pub dynimport_seen: crate::pts::FxHashSet<(u32, String)>,
    /// Activation: the modules only `import()` loads (`dynamic_only`), and
    /// every module's body function once they exist.
    pub dynamic_only: crate::pts::FxHashSet<u32>,
    /// `FactsConfig::roots`: modules loaded whatever imports them.
    pub roots: Vec<String>,
    pub init_fn_of: FxHashMap<u32, FnIdx>,
    /// RPG1b: per module, its once closures and functions
    /// (`once::once_closures`): ordered ones (`Once::Ordered`) go to
    /// `Model::once_fns`, every at-most-once body (rule ONCE) to
    /// `FuncInfo::at_most_once`.
    pub(crate) once_ids: Vec<FxHashMap<u32, once::Once>>,
    /// Rule R-EXPORTS-KEY: per module, the reads tied to one `require_x()`
    /// (`exports_key::module_exports`), emitted as `Cons::ExportsLoad`.
    pub(crate) exports_keys: Vec<exports_key::ModuleExports>,
    /// Sabotage `exportskey-guard`: R-EXPORTS-KEY skips its cycle guard (G).
    pub exportskey_sabotage: bool,
    /// Negative control for SITEW. Omit the literal's accessor installation.
    pub sitew_sabotage: bool,
    /// RPG1b: the walk is at a statement of a function body (`order_ok`),
    /// inside that many loops of it (`StoreSite::in_loop`).
    pub order_ok: bool,
    pub loop_depth: u32,
    /// Rule ONCE: the body the walk is in runs at most once
    /// (`FuncInfo::at_most_once`; the module's top level): at loop depth 0 a
    /// class expression of it is evaluated at most once.
    pub at_most_once_pos: bool,
    /// Object-literal IIFE (module, function id) → the literal template it births.
    pub iife_birth: FxHashMap<(u32, u32), TmplId>,
    /// Construction-phase analysis of plain functions used as constructors.
    pub fn_phase: FxHashMap<FnIdx, CtorPhase>,
    /// DECISIONS 149b: the receiver-rooted stores (`rooted.rs`), by
    /// expression address.
    pub rooted_stores: std::collections::BTreeMap<usize, bool>,
    /// Locals (module, local) bound to the home object of a class element:
    /// `ClassMethodHome`, or the class of a static element. `super` through
    /// such a home starts at the home's prototypes, exactly like
    /// `SuperPropertyGet`.
    pub class_homes: crate::pts::FxHashSet<(u32, u32)>,
    /// The unpublished object of each enclosing chunked literal birth
    /// (`Expr::LiteralChunks`), innermost last: what its chunk calls'
    /// `Expr::LiteralChunkObject` arguments pass.
    pub(crate) chunk_objects: Vec<NodeId>,
    /// Array-typed `let` bindings: the HIR's shared-mutable capture
    /// rewriting turns such a binding into a one-element cell, read and
    /// written as `x[0]` (an evaluation owner is written the same way).
    pub cell_locals: crate::pts::FxHashSet<(u32, u32)>,
    /// Literal birth templates by expression (compiler data, `new_lit`).
    pub(crate) lit_births: FxHashMap<usize, (TmplId, Tok)>,
    /// Rule SYM-ID: the key atom of each `Symbol(desc)` expression
    /// (`Gen::site_symbol`), by the expression, as `lit_births`.
    pub(crate) sym_sites: FxHashMap<usize, Atom>,
    /// A defaulted parameter's argument node by (module, local): what the
    /// calls pass, before the default replaces `undefined` (compiler data,
    /// `params_inner`).
    pub(crate) default_args: FxHashMap<(u32, u32), NodeId>,
    /// Rule PARAM-ENTRY: a parameter the body writes, by (module, local):
    /// its argument node, what the calls pass (`register_fn`); the body's
    /// reads before its first write see it (`narrow_enter`).
    pub(crate) entry_args: FxHashMap<(u32, u32), NodeId>,
    /// The constant first argument of the call `call_expr` is lowering,
    /// taken by `call_with` (`Model::call_lit`).
    pub(crate) call_lit_arg: Option<Atom>,
    /// MATHB1B: while a namespace pair's intrinsic arm is walked, the
    /// generic arm's arguments and the node each one evaluated to there
    /// (`Gen::namespace_pair`).
    /// Each slot holds the node and the walk position (`expr_seq`) of the
    /// match.
    pub(crate) pair_args: Option<Vec<(perry_hir::Expr, Option<(NodeId, usize)>)>>,
    /// The number of expressions `Gen::expr` has entered: orders a namespace
    /// pair's argument matches (`Gen::expr`).
    pub(crate) expr_seq: usize,
    /// Reads guarded by an own-property test (the `IndexGet`'s address)
    /// and the invalidation node watched by `Cons::OwnGate`.
    pub(crate) own_reads: FxHashMap<usize, NodeId>,
    /// Reads after a store of the same object and key (`gen/own_store.rs`,
    /// the `IndexGet`'s address).
    pub(crate) own_store_reads: crate::pts::FxHashSet<usize>,
    /// The last call's callee (`f(o,k)`), or method receiver (`H` of
    /// `H.call(o,k)`, `o` of `o.hasOwnProperty(k)`).
    pub(crate) own_test_recv: Option<NodeId>,
    /// FVA 4.3b: (module, `__keys` local) -> the `__forin_obj` local whose
    /// `ForInKeys` it holds; or (E1) the for-of source local (and its
    /// `__forof_lit_arr_` copy) holding `Object.keys(o)` /
    /// `Object.getOwnPropertyNames(o)` of local `o`, with the key list.
    pub(crate) for_in_keys_of: FxHashMap<(u32, u32), for_in::KeysOf>,
    /// A keys local made by a namespace pair (`namespace_pair`): the node of
    /// its generic arm's result (what a replaced member returns).
    pub(crate) keys_generic: FxHashMap<(u32, u32), NodeId>,
    /// Rule SF-PAIR (`Gen::symbol_for_pair`): a local bound to the pair
    /// `NamespacePatched(Symbol) ? globalThis.Symbol.for(s) : Symbol.for(s)`
    /// and the node of what its generic arm returns.
    pub(crate) sf_pair_generic: FxHashMap<(u32, u32), NodeId>,
    /// The generic arm's result of the last namespace pair walked.
    pub(crate) last_ns_generic: Option<NodeId>,
    /// Outlined key loops: module, loop variable, key parameter and, for
    /// for-in, the local holding the object evaluated at the loop head.
    pub(crate) for_in_key: Vec<(u32, u32, NodeId, Option<u32>)>,
    /// The locals each body of `for_in_key` writes, closures in it included
    /// (`Gen::same_key_copy`).
    pub(crate) for_in_body_writes: Vec<crate::pts::FxHashSet<u32>>,
    /// ENUM1: the for-in loops being walked, outlined or not, whose key and
    /// iterated binding are never written: (module, loop variable, the
    /// local `__forin_obj` copies) (`Gen::enum_read`).
    pub(crate) for_in_reads: Vec<(u32, u32, for_in::EnumSubject)>,
    /// F-A: (module, `__forin_obj` local) -> the side-effect-free path
    /// it is initialized from (`for (k in a.b.c)`).
    pub(crate) for_in_paths: FxHashMap<(u32, u32), for_in::SubjPath>,
    /// `let a = b` of locals: (module, a) -> b (the `__forin_obj` copy).
    pub(crate) local_copies: FxHashMap<(u32, u32), u32>,
    /// Per module: locals written anywhere (`=`, `++`).
    pub(crate) written: FxHashMap<u32, crate::pts::FxHashSet<u32>>,
    /// ENUM-HEAD: per module, the locals a closure captures (read or
    /// written) (`Gen::enum_src_held`).
    pub(crate) closure_captured: FxHashMap<u32, crate::pts::FxHashSet<u32>>,
    /// SKINROOT11: `const v = S[k]` lowered so far: (module, v) -> (k, S,
    /// the function that holds the binding).
    pub(crate) same_key_reads: FxHashMap<(u32, u32), (u32, perry_hir::Expr, FnIdx)>,
    /// Constant bindings' initializers: (module, global, id) -> init
    /// (`Gen::note_define_keys`, `Gen::const_key`).
    pub(crate) const_inits: FxHashMap<(u32, bool, u32), define_keys::ConstInit>,
    /// Per module: locals written or captured anywhere (`Gen::for_in_of`).
    pub(crate) unstable: FxHashMap<u32, crate::pts::FxHashSet<u32>>,
    /// Per module: locals written other than by a for-in head binding
    /// (`Gen::rebound_locals`).
    pub(crate) rebound: FxHashMap<u32, crate::pts::FxHashSet<u32>>,
    /// Per module: its call-only functions' parameters and calls
    /// (`Gen::key_shape_of`).
    pub(crate) param_calls: FxHashMap<u32, param_key::ParamCalls<'a>>,
}

/// A plain-async step closure `(__step_value, __step_is_error)` resumes its
/// body with a normal completion (`__step_is_error` false: the awaited value,
/// 27.7.5.3 Await step 3, `gen.next(v)`) or with a throw completion (true: the
/// awaited promise's reason, step 5, `gen.throw(e)`). One parameter carries
/// both at run time, so the parameter's node holds both; what a read of it
/// sees the solve keeps apart. The error carrier is one node per step, read
/// wherever `__step_value` is read under `if (__step_is_error)` and written
/// by every resume with `true` (`AsyncStepChain`'s reason,
/// `__step_self(e, true)`). The value carrier is one node per step, read in
/// the `else` arm of that `if`: what the calls pass (the first call's
/// `undefined`, a fulfilled value) and what the step itself assigns (the
/// admitted value of a resume in place). A read under neither arm sees the
/// parameter's node.
#[derive(Default)]
pub(crate) struct StepSplits {
    /// (module, `__step_value`) -> the step's error carrier.
    pub(crate) by_value: FxHashMap<(u32, u32), NodeId>,
    /// (module, `__step_value`) -> the step's value carrier.
    pub(crate) value: FxHashMap<(u32, u32), NodeId>,
    /// (module, `__step_is_error`) -> its `__step_value`.
    pub(crate) by_flag: FxHashMap<(u32, u32), u32>,
    /// (module, `__step_self`) -> the step's error carrier.
    pub(crate) by_self: FxHashMap<(u32, u32), NodeId>,
    /// The arms of `if (__step_is_error)` being walked, innermost last:
    /// (module, `__step_value`, whether it is the error arm).
    pub(crate) arms: Vec<(u32, u32, bool)>,
}

/// Per-function walking context.
#[derive(Clone)]
pub(crate) struct Fx {
    pub module: u32,
    pub f: FnIdx,
    pub this: NodeId,
    pub ret: NodeId,
    /// Class whose method/ctor this is (for `super`).
    pub class: Option<TmplId>,
    /// Constructor of this class template (construction-phase tracking).
    pub ctor_of: Option<TmplId>,
    /// The function `new` may call whose body (or an arrow in it) this is.
    pub new_target: Option<FnIdx>,
    /// A plain function / function expression that `new` may call.
    pub fn_ctor: bool,
    /// The innermost `if` branch being walked: its test node and the test
    /// that selects it. An assignment to a local there reaches the local
    /// only when the test can select the branch (`Cons::Guard`); every
    /// other effect of the branch stays unconditional.
    pub guard: Option<(NodeId, u8)>,
    /// DEADARM (ECMA-262 14.6.2): the node that holds a value once the
    /// innermost enclosing `if` arm can run (its test can select it and
    /// its own enclosing arm can run); `None` outside every arm. A read of
    /// a local or of `this`, a local write and a `return` in the arm pass
    /// only once it holds one (`Gen::live_gate`).
    pub live: Option<NodeId>,
    /// R-LOOP-EXIT (ECMA-262 14.7.3.2, 14.7.4.2, 14.7.2.2): the node that
    /// holds a value once the statements walked can be reached past the
    /// break-free loops before them in their lists, each of which ends
    /// only when its test is falsy. A `return` passes only once it holds
    /// one (`Gen::ret_gate`); `None` when no such loop precedes.
    pub ret_live: Option<NodeId>,
}

#[path = "gen/import_values.rs"]
mod import_values;

#[path = "gen/class_values.rs"]
mod class_values;
mod indexed_owner;

impl<'a> Gen<'a> {
    #[cfg(test)]
    pub(crate) fn packet_generator_effect(
        &mut self,
        f: FnIdx,
        object: NodeId,
        is_async: bool,
        publish: impl FnOnce(&mut Self),
    ) {
        let mode = self.m.packet_generator_action(f, object, is_async);
        if mode.unwrap_or(true) {
            publish(self);
        }
        if mode.is_some() {
            self.m.packet_protocol_depth -= 1;
        }
    }

    #[cfg(test)]
    pub(crate) fn packet_class_effect(
        &mut self,
        mi: u32,
        name: &str,
        action: crate::summary::packet::ClassAction<NodeId>,
        publish: impl FnOnce(&mut Self),
    ) {
        let mode = self
            .m
            .packet_class_action(self.modules[mi as usize].0, name, action);
        if mode.unwrap_or(true) {
            publish(self);
        }
        if mode.is_some() {
            self.m.packet_protocol_depth -= 1;
        }
    }

    #[cfg(test)]
    pub fn new(modules: Vec<(&'a str, &'a Module)>, relations: bool, explain: bool) -> Self {
        Self::new_observed(modules, relations, explain, false, false)
    }

    pub(crate) fn new_observed(
        modules: Vec<(&'a str, &'a Module)>,
        relations: bool,
        explain: bool,
        birth_census: bool,
        finite_fallback: bool,
    ) -> Self {
        let mut m = Model::default();
        m.finite_fallback = finite_fallback;
        m.widened = finite_fallback;
        m.fb_recv =
            finite_fallback && std::env::var("PERRY_FACTS_FBRECV").ok().as_deref() != Some("0");
        m.fb_bind =
            finite_fallback && std::env::var("PERRY_FACTS_FBBIND").ok().as_deref() != Some("0");
        m.fb_one_run =
            finite_fallback && std::env::var("PERRY_FACTS_FBONERUN").ok().as_deref() != Some("0");
        m.fb_walk =
            finite_fallback && std::env::var("PERRY_FACTS_FBWALK").ok().as_deref() != Some("0");
        m.cur_fn = NO_FN;
        m.explain = explain;
        if crate::hold_ledger::on() {
            m.explain = true;
            m.ledger = Some(crate::hold_ledger::HoldLedger::new());
        }
        m.cur_src = NO_NODE;
        m.cur_why = u32::MAX;
        m.stop_top =
            crate::topstop::StopTop::from_env(modules.iter().map(|(p, _)| p.to_string()).collect());
        m.rel_phase = b'G';
        // Capture initialization origins too, before any solver propagation.
        // This state exists only for an explicitly requested diagnostic dump.
        if birth_census {
            let mut d = crate::diagnostics::Trace::default();
            d.census = Some(crate::diagnostics::BirthCensus {
                suppress: (std::env::var("PERRY_FACTS_ONLY").ok().as_deref() == Some("1"))
                    .then(|| std::env::var("PERRY_FACTS_SUPPRESS_BIRTH").ok())
                    .flatten(),
                ..Default::default()
            });
            m.diagnostic = Some(d);
        }
        if relations {
            m.relations = Some(Vec::new());
        }
        m.prov = crate::provenance::Prov::from_env(relations, || {
            modules.iter().map(|(p, _)| p.to_string()).collect()
        });
        let top = m.tok(TokKind::Top);
        debug_assert_eq!(top, TOP);
        m.top_node = m.node_l("TOPNODE");
        let top_tok_node = m.node_l("TOPVAL");
        m.add_tok(top_tok_node, TOP);
        m.add_prim(top_tok_node, prim::ALL);
        m.top_tok_node = top_tok_node;
        let mut prim_const = [0; 9];
        for (i, p) in [
            prim::NUM,
            prim::STR,
            prim::BOOL,
            prim::NULL,
            prim::UNDEF,
            prim::BIGINT,
            prim::SYMBOL,
            prim::TRUE,
            prim::FALSE,
        ]
        .into_iter()
        .enumerate()
        {
            let n = m.node_named("PRIM", || format!("PRIM{p}"));
            m.add_prim(n, p);
            prim_const[i] = n;
        }
        let all = m.node_l("PRIMALL");
        m.add_prim(all, prim::ALL);
        m.all_prim_node = all;
        m.reflect_new_targets = m.node_l("REFLECT-NEW-TARGETS");
        let thrown = m.node_l("THROWN");
        // What a `catch` (or a rejection handler) receives beside the values
        // the program throws (edges): the error object a failed runtime
        // operation makes (`exception::throw_core`; codegen inserts such
        // throws the model never sees, so every program can catch one). It is
        // also the region of every call made outside generation (DESIGN SEEDE
        // section 8); ⊤ reaches it only through such a region.
        let rterr = m.runtime_error();
        m.add_tok(thrown, rterr);
        m.thrown = thrown;
        m.caught = thrown;
        m.extent_last = (u32::MAX, u32::MAX);
        let esc = m.node_l("ESCRAISE");
        let r = m.reason("thrown into unknown code");
        m.sink_node(esc, r);
        m.esc_raise = esc;
        let host = m.node_l("HOSTREPORT");
        crate::builtins::host_report_readers(&mut m, host);
        m.host_report = host;
        let process = m.tok(TokKind::Builtin(BuiltinNs::Process));
        let event = crate::builtins::internal_atom(&mut m, "ProcessEvent");
        m.process_event = m.field_r(process, event);
        m.host_promises = m.node_l("HOSTPROMISES");
        let acc = m.node_l("ESCACCESSORS");
        let r = m.reason("accessor function of a value unknown code holds");
        m.sink_node(acc, r);
        m.esc_accessors = acc;
        m.lazy_raise = m.node_l("LAZYRAISE");
        m.escaped_classes = m.node_l("ESCCLASSES");
        let cjs_registry = m.node_l("CJSREG");
        let cjs_unknown_path = m.node_l("CJSUNKNOWNPATH");
        m.cjs_union = cjs_registry;
        m.cjs_unknown = cjs_unknown_path;
        m.cjs_cache = m.node_l("CJSCACHE");
        m.cjs_ext = m.node_l("CJSEXT");
        m.import_hook_url = m.node_l("IMPORTHOOKURL");
        // An ESM entry installs no main record: `require.main` is undefined.
        m.cjs_main = m.node_l("CJSMAIN");
        m.add_prim(m.cjs_main, prim::UNDEF);
        m.process_arrays = m.process_string_arrays();
        let _ = m.tok(TokKind::ObjectProto);
        let mut path_index = FxHashMap::default();
        for (i, (p, _)) in modules.iter().enumerate() {
            path_index.insert(p.to_string(), i as u32);
        }
        Gen {
            m,
            diagnostic: None,
            step_out: None,
            iter_done_arm: None,
            modules,
            mods: Vec::new(),
            path_index,
            exports: FxHashMap::default(),
            prop_key_of: FxHashMap::default(),
            thrown,
            step: StepSplits::default(),
            runtime_error: rterr,
            cjs_registry,
            cjs_paths: Default::default(),
            cjs_unknown_path,
            read_sites: Vec::new(),
            store_sites: Vec::new(),
            folded_sites: Vec::new(),
            member_ops: Vec::new(),
            copies: Default::default(),
            element_sites: Vec::new(),
            binary_sites: Vec::new(),
            element_values: Vec::new(),
            field_reads: Vec::new(),
            value_sites: Vec::new(),
            verify_values: false,
            load_sites: Vec::new(),
            direct_arr: None,
            export_class: FxHashMap::default(),
            export_fn: FxHashMap::default(),
            fn_contracts: Vec::new(),
            ret_ok: Default::default(),
            leaving: Vec::new(),
            handed: Vec::new(),
            field_layouts: FxHashMap::default(),
            field_prims: Default::default(),
            field_values: FxHashMap::default(),
            field_tas: FxHashMap::default(),
            ta_reported: Default::default(),
            stand_in_tas: Vec::new(),
            indexed_allocation_sites: FxHashMap::default(),
            cells: Vec::new(),
            cell_bad: Default::default(),
            cell_flows: Default::default(),
            cell_flow_toks: Default::default(),
            cells_read: Vec::new(),
            cell_seeds: FxHashMap::default(),
            cells_deferred: Vec::new(),
            layouts_read: Vec::new(),
            fns_read: Vec::new(),
            arr_cells: Vec::new(),
            stand_in_arrs: FxHashMap::default(),
            sunk_fields: Default::default(),
            sunk_field_toks: Default::default(),
            all_sunk: Default::default(),
            ret_top: Default::default(),
            call_arg_top: Default::default(),
            stand_in_fns: FxHashMap::default(),
            stand_in_nss: FxHashMap::default(),
            unnamed_imports: FxHashMap::default(),
            reach_escape: None,
            reach_touch: Vec::new(),
            stand_in_cc: FxHashMap::default(),
            own_classes: FxHashMap::default(),
            closed_ctors: Vec::new(),
            effects_done: Default::default(),
            effect_site: None,
            effect_srcs: Default::default(),
            effect_bad: Default::default(),
            binding_writes: FxHashMap::default(),
            for_binding: None,
            record_locals: Default::default(),
            needs_iter_locals: Default::default(),
            last_local_set: None,
            stmt_seq: None,
            stmt_seq_kept: 0,
            last_local_set_web: None,
            code_unit_arg: false,
            narrow: Vec::new(),
            def_collect: Vec::new(),
            def_collect_web: Vec::new(),
            new_array_elem: false,
            in_bounds: Default::default(),
            narrow_scope: None,
            narrow_cells: None,
            cell_guard: None,
            cell_guard_on: false,
            sum_guard_on: false,
            module_lets: Default::default(),
            cell_guard_sabotage: false,
            and_join_sabotage: false,
            g1_sabotage: false,
            elem_guard_sabotage: false,
            elem_clean: Default::default(),
            elem_ids: Default::default(),
            elem_nodes: Default::default(),
            mapped_params: None,
            webs: webs::WebsCount::from_env(),
            narrow_consts: Default::default(),
            call_args_at: Vec::new(),
            call_results_at: Vec::new(),
            new_callees_at: Vec::new(),
            owner_facts: Default::default(),
            call_kinds_at: Vec::new(),
            spread_operand: Default::default(),
            fixed_spreads: None,
            spread_pos_of: Default::default(),
            list_births: Vec::new(),
            list_pushes: Vec::new(),
            list_body: 0,
            list_bodies: 0,
            call_sites_at: Vec::new(),
            str_lits: Default::default(),
            for_of_walks: Default::default(),
            initialized_consts: Default::default(),
            write_top: Default::default(),
            stand_in_fc: FxHashMap::default(),
            parent_values: Vec::new(),
            parent_fed: Default::default(),
            value_contracts: Vec::new(),
            static_values: Vec::new(),
            field_fns: FxHashMap::default(),
            param_guard: FxHashMap::default(),
            param_ty: Vec::new(),
            class_contracts: Vec::new(),
            fn_store_top: Default::default(),
            unit_in: None,
            import_parent_written_sabotage: false,
            import_parent_star_sabotage: false,
            view: None,
            stand_ins: FxHashMap::default(),
            ctor_phase: FxHashMap::default(),
            m_override_leaks: crate::pts::FxHashSet::default(),
            field_init_fn: FxHashMap::default(),
            static_init_fn: FxHashMap::default(),
            prim_const,
            num_lits: FxHashMap::default(),
            class_eval_site: FxHashMap::default(),
            walked: Default::default(),
            pending_walk: Default::default(),
            unwalked: Vec::new(),
            inert_walks: Vec::new(),
            shared_closures: Default::default(),
            class_envs: FxHashMap::default(),
            export_sources: Default::default(),
            default_ns_sabotage: false,
            dynimport_sabotage: false,
            chain_call_sabotage: false,
            dead_arm_call_sabotage: false,
            native_export_sabotage: false,
            ns_var_early_sabotage: false,
            ext_result_sabotage: false,
            ext_bytes_sabotage: false,
            ui_row_sabotage: false,
            step_reason_sabotage: false,
            ui_stack_sabotage: false,
            ui_shape_sabotage: false,
            extern_births: Default::default(),
            int_ranges: true,
            arr_lengths: true,
            new_array_site: None,
            push_fill: Default::default(),
            push_fill_new: None,
            guard_ranges: true,
            guard_presence: true,
            guard_aliases: Vec::new(),
            guard_diffs: Vec::new(),
            diff_clip_sabotage: narrow::DiffSab::Off,
            exit_arm_written: Vec::new(),
            exit_arm_cells: None,
            exit_narrow_sabotage: false,
            name_folds: true,
            leaving_writes: true,
            version_relay: true,
            end_relay: true,
            end_relay_sabotage: false,
            trip_bound: true,
            trip_caps: Default::default(),
            zs_ok: false,
            conv_operand: false,
            key_sum: 0,
            dv_buf_arg: None,
            set_checked: false,
            conv_here: false,
            conv_wrap: false,
            typeof_operand: None,
            last_if_test: None,
            last_loop_test: None,
            compound_get: None,
            leaving_write_sabotage: false,
            narrow_else_sabotage: false,
            loop_step_sabotage: false,
            var_decl_write_sabotage: false,
            arg_write_sabotage: false,
            bound_web_sabotage: false,
            alias_write_sabotage: false,
            jumps: 0,
            total_switch: None,
            tries: 0,
            dynimport_seen: Default::default(),
            dynamic_only: Default::default(),
            roots: Vec::new(),
            init_fn_of: FxHashMap::default(),
            once_ids: Vec::new(),
            exports_keys: Vec::new(),
            exportskey_sabotage: false,
            sitew_sabotage: false,
            order_ok: false,
            loop_depth: 0,
            at_most_once_pos: false,
            iife_birth: FxHashMap::default(),
            fn_phase: FxHashMap::default(),
            rooted_stores: Default::default(),
            class_homes: crate::pts::FxHashSet::default(),
            chunk_objects: Vec::new(),
            cell_locals: Default::default(),
            lit_births: FxHashMap::default(),
            sym_sites: FxHashMap::default(),
            default_args: FxHashMap::default(),
            entry_args: FxHashMap::default(),
            call_lit_arg: None,
            pair_args: None,
            expr_seq: 0,
            own_reads: FxHashMap::default(),
            own_store_reads: Default::default(),
            own_test_recv: None,
            for_in_keys_of: FxHashMap::default(),
            keys_generic: FxHashMap::default(),
            sf_pair_generic: FxHashMap::default(),
            last_ns_generic: None,
            for_in_key: Vec::new(),
            for_in_body_writes: Vec::new(),
            for_in_reads: Vec::new(),
            local_copies: FxHashMap::default(),
            for_in_paths: FxHashMap::default(),
            written: FxHashMap::default(),
            closure_captured: FxHashMap::default(),
            same_key_reads: FxHashMap::default(),
            const_inits: FxHashMap::default(),
            unstable: FxHashMap::default(),
            rebound: FxHashMap::default(),
            param_calls: FxHashMap::default(),
        }
    }

    // ------------------------------------------------------------ registry

    /// Register every module's functions, classes and scope before any body
    /// is walked, so cross-references resolve in one pass.
    pub fn register_all(&mut self) {
        self.index_emitted_closures();
        self.note_const_inits();
        self.note_indexed_allocation_sites();
        let modules = self.modules.clone();
        for (mi, (path, module)) in modules.iter().enumerate() {
            let mi = mi as u32;
            let ns_tok = self.m.tok(TokKind::ModNs(mi));
            self.mods.push(ModInfo {
                path: path.to_string(),
                locals: FxHashMap::default(),
                dead_zones: FxHashMap::default(),
                globals: FxHashMap::default(),
                funcs: FxHashMap::default(),
                classes: FxHashMap::default(),
                imports: FxHashMap::default(),
                scope: FxHashMap::default(),
                ns_tok,
                site_counter: 0,
                iterres: FxHashMap::default(),
                iterout: FxHashMap::default(),
                stepyield: FxHashMap::default(),
            });
            self.register_shared_captures(mi);
            for f in self.functions_of(mi as usize) {
                let kind = Some(perry_hir::fn_proto::FnProtoKind::of_function(
                    self.modules[mi as usize].1,
                    f,
                ));
                let fx =
                    self.register_fn(mi, f.id, &f.name, &f.params, &f.body, false, false, kind);
                // R-FNPROTO-NOENUM: a function declaration, a generator and
                // an async generator are born with an own `prototype`
                // (ECMA-262 10.2.5 MakeConstructor, 15.5.x, 15.6.x); an
                // async function and a method are not (15.8, 15.4).
                if kind != Some(perry_hir::fn_proto::FnProtoKind::Async)
                    && !self.modules[mi as usize]
                        .1
                        .non_constructor_funcs
                        .contains(&f.id)
                {
                    self.m.born_proto_fns.insert(fx);
                }
                let suspends = f.is_async || f.is_generator || f.was_plain_async;
                self.m.funcs[fx as usize].ret_param =
                    ret_param::ret_param(&f.params, &f.body, suspends);
                self.m.decls.insert(fx);
            }
            for c in self.classes_of(mi as usize) {
                self.register_class(mi, c);
            }
            // Closures are registered when the walker meets them.
            let _ = module;
        }
        // Keys a for-in body may define, before any lookup is generated.
        self.note_for_in_define_keys();
        // Keys a definition names by a constant, before any lookup too.
        self.note_define_keys();
        // Class parents and native parents (second pass: names resolve).
        for mi in 0..modules.len() {
            for c in self.classes_of(mi) {
                self.link_class(mi as u32, c);
            }
        }
        // Module scope names (top-level Lets, functions, classes).
        for mi in 0..modules.len() {
            let mi = mi as u32;
            for s in self.init_of(mi as usize) {
                if let Stmt::Let { id, name, .. } = s {
                    let n = self.local(mi, *id);
                    self.mods[mi as usize].scope.insert(name.clone(), n);
                }
            }
            for f in self.functions_of(mi as usize) {
                let fx = self.mods[mi as usize].funcs[&f.id];
                let tok = self.m.funcs[fx as usize].token;
                let n = self.m.node_named("fnval", || format!("fnval({})", f.name));
                self.m.add_tok(n, tok);
                self.mods[mi as usize]
                    .scope
                    .entry(f.name.clone())
                    .or_insert(n);
            }
            for c in self.classes_of(mi as usize) {
                let tm = self.mods[mi as usize].classes[&c.name];
                let tok = self.m.tok(TokKind::ClassObj(tm));
                let n = self
                    .m
                    .node_named("classval", || format!("classval({})", c.name));
                self.m.add_tok(n, tok);
                self.mods[mi as usize]
                    .scope
                    .entry(c.name.clone())
                    .or_insert(n);
                for a in &c.aliases {
                    self.mods[mi as usize].scope.entry(a.clone()).or_insert(n);
                }
            }
            for g in self.globals_of(mi as usize) {
                let n = self.global(mi, g.id);
                self.mods[mi as usize]
                    .scope
                    .entry(g.name.clone())
                    .or_insert(n);
            }
        }
        // Imports bind to the exporting module's export nodes.
        for mi in 0..modules.len() {
            let mi = mi as u32;
            for imp in self.imports_of(mi as usize) {
                if imp.type_only {
                    continue;
                }
                let target = imp
                    .resolved_path
                    .as_ref()
                    .and_then(|p| self.path_index.get(p).copied());
                // A resolved script outside the whole program can write the
                // global object at load (rule G). A native binding loads no
                // script. Calling it can hand values to foreign code. A
                // compiled sibling unit publishes its own writes.
                if target.is_none()
                    && !self.m.unit_mode
                    && !imp.runtime_erased
                    && !imp.is_native
                    && imp.module_kind != perry_hir::ModuleKind::NativeRust
                    && !self.unresolved_import(imp)
                    && !crate::builtins::is_builtin_module(&imp.source)
                    && crate::builtins::builtin_module_tok(&mut self.m, &imp.source).is_none()
                {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    let what = format!("module {} runs unseen", imp.source);
                    crate::builtins::note_native_write(&mut self.m, t, None, &what);
                    self.m.unseen_module_runs = true;
                    crate::builtins::note_global_in_top(&mut self.m);
                }
                for spec in &imp.specifiers {
                    let (local, node) = match (spec, target) {
                        (ImportSpecifier::Named { imported, local }, Some(t)) => {
                            if self.native_import(imp, t, imported).is_some()
                                && !self.native_export_sabotage
                            {
                                // A direct call needs only the ABI. Materialize
                                // the foreign function on a value use.
                                self.unnamed_imports
                                    .insert((mi, local.clone()), (imp, Some(imported.clone())));
                                continue;
                            }
                            let a = self.m.atom(imported);
                            (local.clone(), self.export_node(t, a))
                        }
                        // No `default` export: the namespace, as the
                        // compiler binds it (`require` of an ES module).
                        (ImportSpecifier::Default { local }, Some(t))
                            if self.default_binds_namespace(t) =>
                        {
                            let tok = self.mods[t as usize].ns_tok;
                            let n = self
                                .m
                                .node_named("ns-import", || format!("ns-import({local})"));
                            self.m.add_tok(n, tok);
                            (local.clone(), n)
                        }
                        (ImportSpecifier::Default { local }, Some(t)) => {
                            let a = self.m.atom("default");
                            (local.clone(), self.export_node(t, a))
                        }
                        (ImportSpecifier::Namespace { local }, Some(t)) => {
                            let tok = self.mods[t as usize].ns_tok;
                            let n = self
                                .m
                                .node_named("ns-import", || format!("ns-import({local})"));
                            self.m.add_tok(n, tok);
                            (local.clone(), n)
                        }
                        // Another unit's export: its contract (§11.2), or ⊤;
                        // its module as a namespace (§18.2). Each is made
                        // when the unit's code names it (115-CWL3).
                        (ImportSpecifier::Named { imported, local }, None) => {
                            let k = (mi, local.clone());
                            self.unnamed_imports
                                .insert(k, (imp, Some(imported.clone())));
                            continue;
                        }
                        (ImportSpecifier::Default { local }, None) => {
                            let k = (mi, local.clone());
                            self.unnamed_imports
                                .insert(k, (imp, Some("default".into())));
                            continue;
                        }
                        (ImportSpecifier::Namespace { local }, None)
                            if imp
                                .resolved_path
                                .as_deref()
                                .and_then(|p| self.ns_keys_for(p))
                                .is_some() =>
                        {
                            self.unnamed_imports
                                .insert((mi, local.clone()), (imp, None));
                            continue;
                        }
                        // A builtin module: the namespace object the realm
                        // declares for it (the value of `require(m)`).
                        (ImportSpecifier::Namespace { local }, None)
                            if !self.m.unit_mode
                                && crate::builtins::builtin_module_tok(
                                    &mut self.m,
                                    &imp.source,
                                )
                                .is_some() =>
                        {
                            let v = self
                                .builtin_module_value(&imp.source)
                                .expect("declared module");
                            let n = self
                                .m
                                .node_named("ns-import", || format!("ns-import({local})"));
                            self.m.edge(v, n);
                            (local.clone(), n)
                        }
                        (ImportSpecifier::Namespace { local }, None)
                            if self.unresolved_import(imp) =>
                        {
                            (local.clone(), self.unresolved_import_value(local))
                        }
                        // Native modules and files outside the program: ⊤ values.
                        (ImportSpecifier::Namespace { local }, None) => {
                            let why =
                                format!("import from native/unresolved module {}", imp.source);
                            (local.clone(), self.m.top_val(&why))
                        }
                    };
                    self.mods[mi as usize].imports.insert(local, node);
                }
            }
        }
    }

    /// A stand-in of another unit's function that unknown code may hold
    /// (design §18.9, DECISIONS 67): an open contract function (no
    /// argument contract, decision 19) whose receiver is unused. Its
    /// defining unit already runs it for any caller with ⊤ arguments and
    /// checks its result; an escape here sinks the result (its layouts
    /// still get their census reports), so it is no report of its own.
    /// DECISIONS 224: a function published to a known closed callee is not
    /// open: its owner runs it with what its runners pass beside the
    /// markers (`FnContract::callable`), so unknown code holding it is this
    /// unit's report, which breaks it (its parameters are then ⊤).
    pub(crate) fn open_fn(&self, t: Tok) -> bool {
        self.stand_in_fc
            .get(&t)
            .is_some_and(|c| c.closed.is_none() && !c.callable && c.lexical_this)
    }

    /// Resolve the typed parameters' entry-guard candidates (every class and
    /// import is known by now).
    pub(crate) fn resolve_param_guards(&mut self) {
        for (n, mi, ty) in std::mem::take(&mut self.param_ty) {
            if let Some(gd) = self.guard_of(mi, &ty) {
                self.param_guard.insert(n, gd);
            }
        }
    }

    /// The candidates parameter type `ty` of module `mi` picks for an entry
    /// guard (design §11.4): a class (this unit's or another's through a
    /// contract), or the keys of an object type / interface / alias.
    /// A parameter type naming an import names it (`import_value`).
    pub(crate) fn guard_of(&mut self, mi: u32, ty: &perry_hir::types::Type) -> Option<ParamGuard> {
        use perry_hir::types::Type;
        match ty {
            Type::Named(n) => {
                if let Some(&tm) = self.mods[mi as usize].classes.get(n) {
                    return Some(ParamGuard::Class(tm));
                }
                if let Some(node) = self.import_value(mi, n) {
                    return self.m.nodes[node as usize]
                        .pts
                        .to_sorted()
                        .iter()
                        .find_map(|&t| match self.m.toks[t as usize] {
                            TokKind::ClassObj(tm) => Some(ParamGuard::Class(tm)),
                            _ => None,
                        });
                }
                let module = self.modules[mi as usize].1;
                if let Some(i) = module.interfaces.iter().find(|i| &i.name == n) {
                    if !i.extends.is_empty() || !i.type_params.is_empty() {
                        return None;
                    }
                    let keys: Vec<String> = i
                        .properties
                        .iter()
                        .filter(|p| !p.optional)
                        .map(|p| p.name.clone())
                        .collect();
                    return (!keys.is_empty()).then_some(ParamGuard::Keys(keys));
                }
                let a = module
                    .type_aliases
                    .iter()
                    .find(|a| &a.name == n && a.type_params.is_empty())?;
                self.guard_of(mi, &a.ty)
            }
            Type::Object(o) => {
                let mut keys: Vec<String> = o
                    .properties
                    .iter()
                    .filter(|(_, p)| !p.optional)
                    .map(|(k, _)| k.clone())
                    .collect();
                keys.sort();
                (!keys.is_empty()).then_some(ParamGuard::Keys(keys))
            }
            _ => None,
        }
    }

    /// The keys a class method is found under. HIR names a well-known-symbol
    /// method `@@<name>` (`[Symbol.iterator]()` is `@@iterator`); a read
    /// names the symbol `@@__perry_wk_<name>` (`Gen::read_key`). Both: the
    /// runtime binds the method to the symbol, and the string key stays
    /// what HIR registered.
    fn method_keys(&mut self, name: &str) -> Vec<Atom> {
        let mut v = vec![self.m.atom(name)];
        if let Some(wk) = name.strip_prefix("@@") {
            if !name.starts_with(crate::builtins::WK_PREFIX) {
                v.push(self.m.atom(&format!("{}{wk}", crate::builtins::WK_PREFIX)));
            }
        }
        v
    }

    pub(crate) fn register_fn(
        &mut self,
        mi: u32,
        id: u32,
        name: &str,
        params: &[perry_hir::Param],
        body: &[Stmt],
        lexical_this: bool,
        is_closure: bool,
        proto: Option<perry_hir::fn_proto::FnProtoKind>,
    ) -> FnIdx {
        if let Some(&f) = self.mods[mi as usize].funcs.get(&id) {
            return f;
        }
        let once = self
            .once_ids
            .get(mi as usize)
            .and_then(|o| o.get(&id))
            .copied();
        if let (true, Some(once::Once::Ordered { reload })) = (is_closure, once) {
            let f = self.m.funcs.len() as FnIdx;
            self.m.once_fns.insert(f, (mi, reload));
        }
        let at_most_once = once.and_then(once::Once::at_most_once);
        let fx = self.m.funcs.len() as FnIdx;
        #[cfg(test)]
        let packet_prior = self.m.packet_header(
            fx,
            crate::summary::packet::Identity(self.modules[mi as usize].0.into(), id, String::new()),
            params,
        );
        let tok = self.m.tok(TokKind::Func(fx, NO_CTX));
        if is_closure {
            self.m.closures.insert(fx);
        }
        let this = self.m.node_named("this", || format!("this({name})"));
        let ret = self.m.node_named("ret", || format!("ret({name})"));
        let args_all = self.m.node_named("args", || format!("args({name})"));
        // Predicate evidence is global: a bad closure context invalidates
        // all callers, even when its body is summarized.
        let own_test = self.m.node_l("own-test");
        // Parameters and the result belong to the new function's body.
        let outer_fn = std::mem::replace(&mut self.m.cur_fn, fx);
        self.m.own(ret);
        // `this` is the function's own interface term, like a parameter.
        self.m.own(this);
        let mut ps = Vec::new();
        let mut rest = None;
        let mut mapped = None;
        let mut arguments = None;
        let mut args_tm = None;
        // DEADFN15 C3 (c): `this` and the parameters but the rest one.
        self.m.rest_front_watch(this, fx);
        let entry = narrow::entry_params(params, body);
        let rebound = narrow::rebound_lists(params, body);
        for (pi, p) in params.iter().enumerate() {
            let n = self.local(mi, p.id);
            if self.m.prov.is_some() {
                self.m.why_param(n, name, &p.name, pi);
            }
            if !p.is_rest {
                self.m.rest_front_watch(n, fx);
            }
            // `arguments` beside a user rest parameter is no rest itself
            // (the HIR appends it after `...r`), but the same object: every
            // argument, never a positional one.
            if p.is_rest || p.arguments_object.is_some() {
                // The rest local holds a fresh array whose elements are the
                // extra arguments (and, for `arguments`, every argument).
                let arr = match &p.arguments_object {
                    Some(_) => {
                        let t = self.new_args_template(mi);
                        args_tm = Some(t);
                        t
                    }
                    None => {
                        let t = self.new_arr_template(mi, "rest");
                        self.m.rest_param_tmpls.insert(t);
                        // A rest parameter is CreateArrayFromList (ECMA-262
                        // 10.2.11 step 26): an ordinary Array (rule RP2).
                        self.m.ordinary_arrays.insert(t);
                        self.m.rest_owner.insert(t, self.m.cur_fn);
                        t
                    }
                };
                let at = self.m.tok(TokKind::Obj(arr, NO_CTX));
                // Rule R-REST-OWN (ECMA-262 10.2.11, 8.6.3
                // BindingRestElement): a call writes its arguments into the
                // object it makes and only then binds the local to it. A
                // local the body assigns holds other objects as well, so the
                // calls write to a node of the made object alone.
                let made = match rebound.contains(&p.id) {
                    true => {
                        let made = self
                            .m
                            .node_named("rest-made", || format!("rest-made({name})"));
                        self.m.own(made);
                        self.m.edge(made, n);
                        made
                    }
                    false => n,
                };
                self.m.add_tok(made, at);
                let fa = self.m.field_any(at);
                if let Some(ao) = &p.arguments_object {
                    arguments = Some((made, ao.strict));
                    self.m.edge(args_all, fa);
                    // Its own `length` is the argument count until code
                    // stores another value; sloppy `callee` is the function
                    // (strict `callee` is an accessor that throws).
                    let la = self.m.atom("length");
                    let lf = self.m.field(at, la);
                    self.m.add_prim(lf, prim::NUM);
                    crate::builtins::arguments_iterator(&mut self.m, at);
                    if !ao.strict {
                        let ca = self.m.atom("callee");
                        let cf = self.m.field(at, ca);
                        self.m.add_tok(cf, tok);
                    }
                    // Sloppy mapped `arguments` aliases the params: writes
                    // through it reach them (E24). The synthetic parameter
                    // may come before the named ones, so the edges are added
                    // once every parameter is known.
                    // Only the parameters 10.4.4.7 maps: none for a
                    // non-simple parameter list (10.4.4.6 unmapped object).
                    if !ao.strict && ao.simple_parameters {
                        let ids: Vec<_> = ao.mapped_parameter_ids.iter().map(|&(_, l)| l).collect();
                        mapped = Some((fa, self.m.all_fields(at), ids));
                    }
                }
                if p.is_rest {
                    rest = Some(made);
                }
            } else if rest.is_some() && params.iter().all(|q| q.arguments_object.is_none()) {
                // A parameter after a rest parameter is a capture slot the
                // HIR appends to a class constructor (`...a, cap`): the rest
                // takes every user argument, the `new` site in the model
                // passes nothing for the slot (DECISIONS 49).
                self.m.add_prim(n, prim::UNDEF);
            } else {
                if matches!(
                    p.ty,
                    perry_hir::types::Type::Named(_) | perry_hir::types::Type::Object(_)
                ) {
                    self.param_ty.push((n, mi, p.ty.clone()));
                }
                if p.default.is_some() {
                    // A defaulted parameter: the calls pass to its own
                    // argument node; the local is that value without
                    // `undefined`, plus the default (`params_inner`).
                    let a = self.m.node_named("arg", || format!("arg({name})"));
                    self.m.own(a);
                    self.default_args.insert((mi, p.id), a);
                    ps.push(a);
                } else if entry.contains(&p.id) {
                    // Rule PARAM-ENTRY: a parameter the body writes. The
                    // calls pass to its own argument node; the local holds
                    // it and every write (`narrow_enter`).
                    let a = self.m.node_named("arg", || format!("arg({name})"));
                    self.m.own(a);
                    self.m.edge(a, n);
                    self.entry_args.insert((mi, p.id), a);
                    ps.push(a);
                } else {
                    ps.push(n);
                }
            }
        }
        self.m.cur_fn = outer_fn;
        // Rule ARGS-POS: an unmapped `arguments` object (10.4.4.6), or a
        // mapped one with no formal parameter to alias (10.4.4.7 maps the
        // indices below the formals' count only), holds argument `i` at
        // index `i` alone.
        if let (Some(tm), Some((_, strict))) = (args_tm, arguments) {
            if strict || ps.is_empty() {
                self.m.args_exact_tmpls.insert(tm);
            }
        }
        if let Some((fa, all, ids)) = mapped {
            // Both directions: a write to `arguments[i]` reaches the
            // parameter, and an assignment to the parameter is read back
            // through `arguments[i]`. A write under a constant index lands
            // in that index's field, so the write direction reads every
            // field of the arguments object; the read direction feeds the
            // any-field node, which reaches every named field.
            for l in ids {
                let q = self.local(mi, l);
                self.m.edge(all, q);
                self.m.edge(q, fa);
            }
        }
        self.m.funcs.push(FuncInfo {
            #[cfg(test)]
            body_packet: Default::default(),
            module: mi,
            func_id: id,
            raise: u32::MAX,
            name: format!("{}:{}", self.mods[mi as usize].path_short(), name),
            params: ps,
            rest,
            this,
            ret,
            args_all,
            has_arguments: params.iter().any(|p| p.arguments_object.is_some()),
            arguments,
            own_test: OwnTestBody::Pending(own_test),
            token: tok,
            ctor_of: None,
            lexical_this,
            no_summary: false,
            foreign_params: false,
            gen_proto: None,
            gen_fn_protos: None,
            gen_async: false,
            gen_reyields: false,
            proto,
            captures: Vec::new(),
            forwards_super: false,
            at_most_once,
            parent: if is_closure { outer_fn } else { NO_FN },
            forwarded: false,
            ret_param: None,
        });
        #[cfg(test)]
        self.m.packet_end(packet_prior, false);
        self.mods[mi as usize].funcs.insert(id, fx);
        if self.modules[mi as usize]
            .1
            .non_constructor_funcs
            .contains(&id)
        {
            self.m.method_fns.insert(fx);
        }
        fx
    }

    fn register_class(&mut self, mi: u32, c: &Class) {
        let module = self.modules[mi as usize].1;
        let tm = self.m.tmpls.len() as TmplId;
        let display = format!("{}:{}", self.mods[mi as usize].path_short(), c.name);
        // The instance's accessor keys: those of the prototype. A static
        // accessor is an own property of the class object (ECMA-262 15.7.14
        // ClassDefinitionEvaluation: static elements are defined on F), a key
        // of another object: it never intercepts an instance's [[Get]] or
        // [[Set]] (R-STATICNAME). Its holder is the class object below.
        let mut accessor_keys = Vec::new();
        for (n, _) in c.proto_getters().chain(c.proto_setters()) {
            let a = self.accessor_atom(mi, c, n);
            if !accessor_keys.contains(&a) {
                accessor_keys.push(a);
            }
        }
        let named: Vec<Option<(Atom, bool)>> = c
            .computed_members
            .iter()
            .map(|cm| self.named_computed(mi, cm))
            .collect();
        for (cm, n) in c.computed_members.iter().zip(&named) {
            if let (false, Some((a, _))) = (cm.is_static, n) {
                push_unique(&mut accessor_keys, *a);
            }
        }
        // A method under a computed key that names one property key
        // (`*[Symbol.iterator]()`, `["k"]()`) is defined under exactly that
        // key (ECMA-262 15.4.4 MethodDefinitionEvaluation, 10.2.8
        // DefineMethodProperty): it is a named method, as `k()` is.
        let method_named: Vec<Option<Atom>> = c
            .computed_members
            .iter()
            .map(|cm| {
                if !matches!(cm.kind, perry_hir::ClassComputedMemberKind::Method) {
                    return None;
                }
                match self.read_key(mi, &cm.key_expr) {
                    Key::Named(a) => Some(a),
                    Key::Any(_) => None,
                }
            })
            .collect();
        let proto_members = {
            let mut v = accessor_keys.clone();
            for meth in &c.methods {
                let a = self.m.atom(&meth.name);
                push_unique(&mut v, a);
            }
            for (cm, a) in c.computed_members.iter().zip(&method_named) {
                if let (false, Some(a)) = (cm.is_static, a) {
                    push_unique(&mut v, *a);
                }
            }
            // A literal has no own `constructor`: it reads
            // `Object.prototype`'s, which a store into ⊤ may replace. Nor
            // has a declared-keys record (rule CJS-NULLPROTO-CTOR: the
            // program's `require.cache` is a plain runtime allocation with
            // exactly its declared keys).
            if !c.is_literal_shape() && !c.is_declared_keys_record() {
                let a = self.m.atom("constructor");
                push_unique(&mut v, a);
            }
            v
        };
        // CLS-ACC-ANY: an accessor under a computed key that names no one
        // property key stands under a key not known (`STAR_KEY`), on the
        // template as on its home object (`Gen::class_methods`).
        if c.computed_members.iter().zip(&named).any(|(cm, n)| {
            !cm.is_static
                && n.is_none()
                && !matches!(cm.kind, perry_hir::ClassComputedMemberKind::Method)
        }) {
            let star = self.m.atom(crate::STAR_KEY);
            push_unique(&mut accessor_keys, star);
        }
        if !c.is_literal_shape() {
            self.own_classes.entry(display.clone()).or_insert(tm);
        }
        // An object literal's shape: every birth evaluates all its values
        // first and defines every key before the object can be seen, so its
        // keys are present (the fields of a class are not: its constructor
        // can read them before they are stored).
        let literal_keys: Vec<Atom> = if c.is_literal_shape() {
            c.fields
                .iter()
                .filter(|f| f.key_expr.is_none())
                .map(|f| self.m.atom(&f.name))
                .collect()
        } else {
            Vec::new()
        };
        self.m.tmpls.push(Template {
            kind: TmplKind::Class {
                module: mi,
                name: c.name.clone(),
                class_id: c.id,
                literal_shape: c.is_literal_shape(),
            },
            display,
            birth_keys: Vec::new(),
            definite: literal_keys,
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: c.native_extends.clone(),
            accessor_keys: accessor_keys.clone(),
            named_writes: false,
            has_computed_members: named
                .iter()
                .zip(&method_named)
                .any(|(n, m)| n.is_none() && m.is_none()),
            field_init: None,
            proto_members,
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: c.declared_keys_null_proto(),
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        self.mods[mi as usize].classes.insert(c.name.clone(), tm);
        for a in &c.aliases {
            self.mods[mi as usize]
                .classes
                .entry(a.clone())
                .or_insert(tm);
        }
        // Functions of the class.
        if let Some(ctor) = &c.constructor {
            let f = self.register_fn(
                mi,
                ctor.id,
                &ctor.name,
                &ctor.params,
                &ctor.body,
                false,
                false,
                None,
            );
            self.m.funcs[f as usize].ctor_of = Some(tm);
            self.m.funcs[f as usize].forwards_super = forwards_super(ctor);
            self.m.tmpls[tm as usize].ctor = Some(f);
            // Only an environment-publishing constructor takes its hidden
            // arguments from that environment. Instance captures forward the
            // actual argument, which their ClassCaptureValue rebind prefers
            // over the declaration snapshot (including an unseeded snapshot).
            let publishes_environment = ctor.body.iter().any(|s| {
                matches!(s, perry_hir::Stmt::Expr(perry_hir::Expr::ClassEnvSet {
                    class_name, publish: true, ..
                }) if class_name == &c.name)
            });
            let caps = ctor
                .params
                .iter()
                .rev()
                .take_while(|p| perry_hir::cap_fields::is_cap_field_name(&p.name))
                .count();
            if publishes_environment {
                self.m.funcs[f as usize].captures =
                    (0..caps).map(|i| self.class_env(mi, &c.name, i)).collect();
            }
        }
        let proto = self.m.tok(TokKind::Proto(tm));
        let cobj = self.m.tok(TokKind::ClassObj(tm));
        // An object literal's layout is no class: its `constructor` is
        // Object's, found up the chain; nothing reaches its class object
        // (decision 17). Nor is a declared-keys record's (rule
        // CJS-NULLPROTO-CTOR): nothing makes a class object of it.
        if !c.is_literal_shape() && !c.is_declared_keys_record() {
            let pa = self.m.atom("prototype");
            let pf = self.m.field_r(cobj, pa);
            self.m.add_tok(pf, proto);
            let ca = self.m.atom("constructor");
            let cf = self.m.field_r(proto, ca);
            self.m.add_tok(cf, cobj);
        }
        let members = self.m.funcs.len() as FnIdx;
        // DECISIONS 108: a function's name is its identity: contracts are
        // published and read under it (`units::run`). A class member is
        // named by its class, as the constructor is (`R::constructor`):
        // `Set::contains` and `IdentitySet::contains` are two functions.
        for meth in &c.methods {
            let name = format!("{}::{}", c.name, meth.name);
            let f = self.register_fn(
                mi,
                meth.id,
                &name,
                &meth.params,
                &meth.body,
                false,
                false,
                Some(perry_hir::fn_proto::FnProtoKind::of_function(module, meth)),
            );
            let t = self.m.funcs[f as usize].token;
            for a in self.method_keys(&meth.name) {
                let n = self.m.field_r(proto, a);
                self.m.add_tok(n, t);
            }
            let this = self.m.funcs[f as usize].this;
            self.m.this_class.insert(this, tm);
        }
        for meth in &c.static_methods {
            let name = format!("{}::static {}", c.name, meth.name);
            let f = self.register_fn(
                mi,
                meth.id,
                &name,
                &meth.params,
                &meth.body,
                false,
                false,
                Some(perry_hir::fn_proto::FnProtoKind::of_function(module, meth)),
            );
            let t = self.m.funcs[f as usize].token;
            for a in self.method_keys(&meth.name) {
                let n = self.m.field_r(cobj, a);
                self.m.add_tok(n, t);
                self.m.tmpls[tm as usize].static_methods.push(a);
            }
        }
        for (name, g) in &c.getters {
            let fname = format!("{}::get {name}", c.name);
            let f = self.register_fn(
                mi,
                g.id,
                &fname,
                &g.params,
                &g.body,
                false,
                false,
                Some(perry_hir::fn_proto::FnProtoKind::of_function(module, g)),
            );
            // A static accessor is an own property of the class object;
            // its `this` is whatever reads it (a subclass, `Object.create`).
            let holder = if c.is_static_accessor(g) {
                cobj
            } else {
                let this = self.m.funcs[f as usize].this;
                self.m.this_class.insert(this, tm);
                proto
            };
            let a = self.accessor_atom(mi, c, name);
            self.m.add_accessor_atom(a);
            let ft = self.m.funcs[f as usize].token;
            self.m.accessors.entry((holder, a)).or_default().0.push(ft);
            push_unique(self.m.accessor_keys.entry(holder).or_default(), a);
            self.m.declared_accessor(holder, a, ft, false);
        }
        for (name, s) in &c.setters {
            let fname = format!("{}::set {name}", c.name);
            let f = self.register_fn(
                mi,
                s.id,
                &fname,
                &s.params,
                &s.body,
                false,
                false,
                Some(perry_hir::fn_proto::FnProtoKind::of_function(module, s)),
            );
            // A static accessor is an own property of the class object;
            // its `this` is whatever reads it (a subclass, `Object.create`).
            let holder = if c.is_static_accessor(s) {
                cobj
            } else {
                let this = self.m.funcs[f as usize].this;
                self.m.this_class.insert(this, tm);
                proto
            };
            let a = self.accessor_atom(mi, c, name);
            self.m.add_accessor_atom(a);
            let ft = self.m.funcs[f as usize].token;
            self.m.accessors.entry((holder, a)).or_default().1.push(ft);
            push_unique(self.m.accessor_keys.entry(holder).or_default(), a);
            self.m.declared_accessor(holder, a, ft, true);
        }
        for ((cm, named), method_key) in c.computed_members.iter().zip(named).zip(method_named) {
            let f = self.register_fn(
                mi,
                cm.function.id,
                &format!("{}::{}#{}", c.name, cm.function.name, cm.function.id),
                &cm.function.params,
                &cm.function.body,
                false,
                false,
                Some(perry_hir::fn_proto::FnProtoKind::of_function(
                    module,
                    &cm.function,
                )),
            );
            // Rule CLS-ACC-ANY: under a key that names no one property key
            // it is the accessor of its home object under that key's value
            // (ECMA-262 15.4.4 MethodDefinitionEvaluation: DefinePropertyOrThrow
            // of the home object under ToPropertyKey of the key, evaluated
            // with the class): an accessor under a key not known
            // (`STAR_KEY`), as `Object.defineProperty` under a computed key
            // installs one. It runs only where a [[Get]] / [[Set]] reaches the
            // home object (10.1.8.1 step 7), with that receiver as `this`.
            let named = named.or(match cm.kind {
                perry_hir::ClassComputedMemberKind::Getter => {
                    Some((self.m.atom(crate::STAR_KEY), false))
                }
                perry_hir::ClassComputedMemberKind::Setter => {
                    Some((self.m.atom(crate::STAR_KEY), true))
                }
                perry_hir::ClassComputedMemberKind::Method => None,
            });
            if let Some((a, setter)) = named {
                // Under a constant key: that key's accessor, on the class
                // object when it is static.
                let holder = if cm.is_static {
                    cobj
                } else {
                    let this = self.m.funcs[f as usize].this;
                    self.m.this_class.insert(this, tm);
                    proto
                };
                self.m.add_accessor_atom(a);
                let ft = self.m.funcs[f as usize].token;
                let e = self.m.accessors.entry((holder, a)).or_default();
                if setter { &mut e.1 } else { &mut e.0 }.push(ft);
                push_unique(self.m.accessor_keys.entry(holder).or_default(), a);
                self.m.declared_accessor(holder, a, ft, setter);
                continue;
            }
            let holder = if cm.is_static { cobj } else { proto };
            let t = self.m.funcs[f as usize].token;
            if let Some(a) = method_key {
                let n = self.m.field_r(holder, a);
                self.m.add_tok(n, t);
                if cm.is_static {
                    self.m.tmpls[tm as usize].static_methods.push(a);
                } else {
                    let this = self.m.funcs[f as usize].this;
                    self.m.this_class.insert(this, tm);
                }
                continue;
            }
            // A method under a computed key that names no one key.
            let any = self.m.field_any(holder);
            self.m.add_tok(any, t);
        }
        let end = self.m.funcs.len() as FnIdx;
        self.m.method_fns.extend(members..end);
        // Synthetic field-initializer and static-initializer contexts.
        let fi = self.synthetic_fn(mi, &format!("{}::<fields>", c.name));
        self.field_init_fn.insert(tm, fi);
        self.m.tmpls[tm as usize].field_init = Some(fi);
        if !c.fields.is_empty() {
            self.m.fielded_tmpls.insert(tm);
        }
        let si = self.synthetic_fn(mi, &format!("{}::<static>", c.name));
        let sthis = self.m.funcs[si as usize].this;
        self.m.add_tok(sthis, cobj);
        self.static_init_fn.insert(tm, si);
    }

    pub(crate) fn synthetic_fn(&mut self, mi: u32, name: &str) -> FnIdx {
        let fx = self.m.funcs.len() as FnIdx;
        #[cfg(test)]
        let packet_prior = self.m.packet_header(
            fx,
            crate::summary::packet::Identity(
                self.modules[mi as usize].0.into(),
                u32::MAX,
                name.into(),
            ),
            &[],
        );
        let tok = self.m.tok(TokKind::Func(fx, NO_CTX));
        let this = self.m.node_named("this", || format!("this({name})"));
        let ret = self.m.node_named("ret", || format!("ret({name})"));
        let args_all = self.m.node_named("args", || format!("args({name})"));
        self.m.funcs.push(FuncInfo {
            #[cfg(test)]
            body_packet: Default::default(),
            module: mi,
            func_id: u32::MAX,
            raise: u32::MAX,
            name: format!("{}:{}", self.mods[mi as usize].path_short(), name),
            params: vec![],
            rest: None,
            this,
            ret,
            args_all,
            has_arguments: false,
            arguments: None,
            own_test: OwnTestBody::Unknown,
            token: tok,
            ctor_of: None,
            lexical_this: false,
            no_summary: false,
            foreign_params: false,
            gen_proto: None,
            gen_fn_protos: None,
            gen_async: false,
            gen_reyields: false,
            proto: None,
            captures: Vec::new(),
            forwards_super: false,
            at_most_once: None,
            parent: NO_FN,
            forwarded: false,
            ret_param: None,
        });
        #[cfg(test)]
        self.m.packet_end(packet_prior, false);
        fx
    }

    fn link_class(&mut self, mi: u32, c: &Class) {
        let tm = self.mods[mi as usize].classes[&c.name];
        if let Some(origin) = c
            .specialized_from
            .as_deref()
            .and_then(|name| self.resolve_class_name(mi, name))
        {
            self.m.constructor_origins.insert(tm, origin);
            self.m.rel(|| format!("ctororigin {tm} {origin}"));
        }
        // The name a member heritage carries (`extends O.Base`, `O["Base"]`)
        // is its property key, which names no binding: the parent is the
        // value the heritage evaluated to, whatever class elsewhere carries
        // that name (§17.2). A global name (`extends Error`) is a read of
        // the global object (`GlobalGet(0)`), a binding.
        let member = match c.extends_expr.as_deref() {
            Some(perry_hir::Expr::PropertyGet { object, .. }) => {
                !matches!(object.as_ref(), perry_hir::Expr::GlobalGet(0))
            }
            Some(
                perry_hir::Expr::IndexGet { .. }
                | perry_hir::Expr::RegionOut { .. }
                | perry_hir::Expr::StaticFieldGet { .. },
            ) => true,
            _ => false,
        };
        let binding = c.extends_name.as_deref().filter(|_| !member);
        let parent = binding.and_then(|n| self.resolve_class_name(mi, n));
        let builtin_parent =
            binding.filter(|n| parent.is_none() && crate::builtins::native_parent_summarized(n));
        if let Some(p) = parent {
            self.m.tmpls[tm as usize].parent = Some(p);
        } else if let Some(n) = builtin_parent {
            // The binding's module when HIR resolved it to an import of a
            // node module (`import { EventEmitter } from "events"`), else
            // the global object's built-in.
            let module = c
                .native_extends
                .as_ref()
                .filter(|(_, name)| name == n)
                .map_or("builtin", |(m, _)| m.as_str());
            self.m.tmpls[tm as usize].native_parent = Some((module.into(), n.to_string()));
        } else if c.extends_name.as_deref() == Some("Object") && c.extends_expr.is_none() {
            // `extends Object`: the ordinary chain.
        } else if c.extends_expr.is_some()
            || (c.extends_name.is_some() && c.native_extends.is_none())
        {
            // The parent is the value of the `extends` expression (§17.2,
            // DECISIONS 46): the evaluated parent of the class expression
            // or the binding `extends_name` names feeds it
            // (`feed_parent_values`); the proto nodes read it.
            let pv = self
                .m
                .node_named("parentval", || format!("parentval({})", c.name));
            let pa = self.m.atom("prototype");
            let pp = self.load(pv, Key::Named(pa));
            self.m.tmpls[tm as usize].parent_value = Some((pv, pp));
            if let Some(identity) = binding.and_then(|n| self.realm_parent_named(mi, c, n)) {
                self.m.realm_parent.insert(tm, identity);
            }
            self.parent_values
                .push((mi, tm, binding.map(str::to_string)));
        }
    }

    /// The realm constructor heritage binding `n` statically names: the node
    /// module export HIR resolved it to (`import { Readable } from
    /// "stream"`), else the global object's (`extends EventTarget`), when
    /// the realm declares what `super(...)` into it does and its
    /// `prototype`. The name is resolved by static scope (ECMA-262 9.1.2.1
    /// GetIdentifierReference): only a name no module-level binding or
    /// import of module `mi` holds reaches the global binding (a lexical
    /// local takes HIR's `extends_expr` and names no binding here). Linked
    /// like a program parent named in `extends`: the evaluated value is
    /// checked after the solve (`settle_parent_values`).
    fn realm_parent_named(&mut self, mi: u32, c: &Class, n: &str) -> Option<&'static str> {
        if self.m.unit_mode {
            return None;
        }
        let ns = match c.native_extends.as_ref().filter(|(_, name)| name == n) {
            Some((module, _)) => crate::builtins::node_module_ns(module)?,
            None if self.module_binds(mi as usize, n) => return None,
            None => crate::model::BuiltinNs::GlobalThis,
        };
        let identity = self.m.namespace_property(ns, n)?.native?;
        (crate::builtins::declared_super_construct(identity).is_some()
            && crate::builtins::realm_ctor_prototype(identity).is_some())
        .then_some(identity)
    }

    /// Does a binding of module `mi` (a top-level declaration, function,
    /// class, global or a value import) hold name `n`, so that `n` does not
    /// reach the global object there?
    fn module_binds(&self, mi: usize, n: &str) -> bool {
        use perry_hir::ImportSpecifier as S;
        self.init_of(mi)
            .iter()
            .any(|s| matches!(s, Stmt::Let { name, .. } if name == n))
            || self.functions_of(mi).iter().any(|f| f.name == n)
            || self
                .classes_of(mi)
                .iter()
                .any(|c| c.name == n || c.aliases.iter().any(|a| a == n))
            || self.globals_of(mi).iter().any(|g| g.name == n)
            || self.imports_of(mi).iter().any(|imp| {
                !imp.type_only
                    && imp.specifiers.iter().any(|sp| match sp {
                        S::Named { local, .. } | S::Default { local } | S::Namespace { local } => {
                            local == n
                        }
                    })
            })
    }

    /// DECISIONS 95/96: per unit, a class and the evaluation of its parent
    /// may be cut apart (`RegisterClassParentDynamic` in a CommonJS factory,
    /// or a class expression whose template another unit holds). The
    /// evaluated parent `v` is then cell `parent:<module>:<class>`, which the
    /// class's unit reads (`feed_parent_values`). False: this unit holds the
    /// class and `feed_parent` takes `v`.
    pub(crate) fn parent_to_cell(
        &mut self,
        mi: u32,
        class_name: &str,
        tm: Option<TmplId>,
        v: NodeId,
    ) -> bool {
        if self.unit_in.is_none() || tm.is_some_and(|tm| !self.stand_in_cc.contains_key(&tm)) {
            return false;
        }
        let key = format!(
            "parent:{}:{class_name}",
            self.mods[mi as usize].path_short()
        );
        let n = self.m.node_named("cell", || format!("cell({key})"));
        self.m.edge(v, n);
        self.cells.push((key, n));
        true
    }

    /// Class `tm`'s parent is the evaluated value `v` (§17.2). A class with
    /// no parent value (its `extends` resolved statically, or none) cannot
    /// take one: its instances escape and `v` is sunk, as before.
    pub(crate) fn feed_parent(&mut self, v: NodeId, tm: Option<TmplId>, why: &str) {
        let native = tm.and_then(|tm| crate::builtins::native_parent_value(&mut self.m, tm));
        match tm.and_then(|tm| Some((tm, self.m.tmpls[tm as usize].parent_value?))) {
            Some((tm, (pv, _))) => {
                self.m.edge(v, pv);
                self.parent_fed.insert(tm);
            }
            // The class is linked to its parent by name; the evaluated
            // `extends` value is that parent unless the binding changed.
            // The value is checked after the solve (`settle_parent_values`),
            // not given to unknown code (§17.4, DECISIONS 48).
            //
            // Rule REBOUND: until the check, the solve still runs what
            // ClassDefinitionEvaluation does with `v` (ECMA-262 15.7.14
            // steps 5-8): the class object's [[Prototype]] is `v` and its
            // `prototype` object's is `v.prototype`. A heritage binding the
            // program rebound (`P = class extends P0 {}; class K extends P
            // {}`) then reaches `super()` and the inherited members through
            // every class the binding holds, not only the linked one. With
            // the binding unchanged `v` is the linked class, which the
            // static link already put there: nothing new.
            None if tm.is_some_and(|tm| self.m.tmpls[tm as usize].parent.is_some()) => {
                let tm = tm.unwrap();
                let chk = self.m.node_l("parent-check");
                self.m.edge(v, chk);
                self.m.parent_checks.push((tm, chk));
                let c = self.m.tok(TokKind::ClassObj(tm));
                let cp = self.m.proto_node(c);
                self.m.edge(v, cp);
                let pa = self.m.atom("prototype");
                let vp = self.load(v, Key::Named(pa));
                let p = self.m.tok(TokKind::Proto(tm));
                let pp = self.m.proto_node(p);
                self.m.edge(vp, pp);
            }
            // A class linked by name to a built-in parent (`extends Error`):
            // `super()` runs the evaluated `extends` value with `this` = the
            // instance. The native summary (`native_parent_ctor`) is that run
            // only when the value is the constructor the global object
            // declares under the name; whether it is depends on what the
            // solve finds (a program or an unseen module may write the
            // global, rule G), and anything else runs before the solve ends,
            // so the value is checked during the solve (`Cons::NativeParent`).
            None if native.is_some() => {
                let tm = tm.unwrap();
                // The evaluated value is a built-in constructor, no class:
                // no static construction through a parent is published
                // (`super_unrelinked`); `super()` follows the live edge,
                // which is where the native run happens.
                self.m.parent_unsettled.insert(tm);
                let chk = self.m.node_l("native-parent-check");
                self.m.edge(v, chk);
                // The class object's [[Prototype]] is the evaluated `extends`
                // value (ClassDefinitionEvaluation), as for any parent value:
                // a static read or call on the class (`X.g()`) reaches what
                // the program stored on that constructor.
                let c = self.m.tok(TokKind::ClassObj(tm));
                let cp = self.m.proto_node(c);
                self.m.edge(v, cp);
                let reason = self.m.reason(why);
                self.m.cons(
                    chk,
                    Cons::NativeParent {
                        tm,
                        expected: native.unwrap(),
                        reason,
                    },
                );
            }
            None => {
                self.to_sink(v, why);
                if let Some(tm) = tm {
                    let inst = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    let r = self.m.reason(why);
                    self.m.escape(inst, r);
                    self.m.mark_hard(inst, Hard::E11ReflectConstruct, r);
                }
            }
        }
    }

    /// After the bodies: a parent value no evaluated parent fed takes the
    /// binding `extends_name` names; with none, the parent is unknown code
    /// (⊤ runs the unknown constructor: E11 as before).
    pub(crate) fn feed_parent_values(&mut self) {
        for (mi, tm, name) in std::mem::take(&mut self.parent_values) {
            if self.parent_fed.contains(&tm) {
                continue;
            }
            let (pv, _) = self.m.tmpls[tm as usize].parent_value.unwrap();
            let bound = name.as_deref().and_then(|n| {
                self.import_value(mi, n)
                    .or_else(|| self.mods[mi as usize].scope.get(n).copied())
            });
            let cname = match &self.m.tmpls[tm as usize].kind {
                TmplKind::Class { name, .. } => Some(name.clone()),
                _ => None,
            };
            match bound {
                Some(b) => self.m.edge(b, pv),
                // DECISIONS 95: per unit, another unit may evaluate the
                // parent (`RegisterClassParentDynamic` in the CommonJS
                // factory): what it evaluates is cell `parent:<module>:<class>`.
                None if self.unit_in.is_some() && cname.is_some() => {
                    let key = format!(
                        "parent:{}:{}",
                        self.mods[mi as usize].path_short(),
                        cname.unwrap()
                    );
                    self.seed_cell(&key, pv);
                }
                // The class is defined only where its definition runs, and
                // that definition evaluates the heritage there
                // (`RegisterClassParentDynamic`, a class expression's
                // evaluated parent): a definition in a body not walked yet
                // (an inactive CommonJS factory, DECISIONS 225) feeds the
                // parent value when its body activates, and one that never
                // runs defines no class. Nothing is unknown here.
                None if self.parent_evaluated_in_body(mi, tm) => {}
                None => {
                    let r = self
                        .m
                        .reason("E11 class with a dynamic/unresolved `extends`");
                    let what = format!(
                        "{}:{}",
                        self.mods[mi as usize].path_short(),
                        cname.as_deref().unwrap_or("<anonymous class>")
                    );
                    self.m.add_top(pv, move |_| {
                        format!("unresolved `extends` of {what} (heritage {name:?})")
                    });
                    let inst = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    self.m.escape(inst, r);
                    self.m.mark_hard(inst, Hard::E11ReflectConstruct, r);
                }
            }
        }
    }

    /// Does module `mi` evaluate the heritage of class `tm` at its
    /// definition (`RegisterClassParentDynamic`, or a class expression with
    /// an evaluated parent) in some body, so that the walk of that body
    /// feeds the parent value (`feed_parent`)?
    fn parent_evaluated_in_body(&mut self, mi: u32, tm: TmplId) -> bool {
        let mut names: Vec<String> = Vec::new();
        let module = self.modules[mi as usize].1;
        perry_hir::tdz_check::for_each_module_expr(module, &mut |e| match e {
            perry_hir::Expr::RegisterClassParentDynamic { class_name, .. } => {
                names.push(class_name.clone())
            }
            perry_hir::Expr::ClassExprFresh {
                template,
                evaluated_parent: Some(_),
                ..
            } => names.push(template.clone()),
            _ => {}
        });
        names.sort_unstable();
        names.dedup();
        names
            .into_iter()
            .any(|n| self.resolve_class_name(mi, &n) == Some(tm))
    }

    /// The key accessor `name` of class `c` is held under: a private one
    /// (`get #x()`) under the dispatch key its guarded access reads
    /// (`Expr::PrivateGuard` keeps the `perry_hir::private_names` key), named
    /// by the class it was specialized from, as its fields are.
    fn accessor_atom(&mut self, mi: u32, c: &Class, name: &str) -> Atom {
        if !name.starts_with('#') {
            return self.m.atom(name);
        }
        let k = perry_hir::private_names::private_member_key(self.private_class_id(mi, c), name);
        self.m.atom(&k)
    }

    /// The class whose private elements class `c` of module `mi` carries:
    /// the one it was specialized from (codegen `element_class_id_in`).
    fn private_class_id(&self, mi: u32, c: &Class) -> u32 {
        let module = self.modules[mi as usize].1;
        let mut cur = c;
        for _ in 0..module.classes.len() {
            match cur
                .specialized_from
                .as_deref()
                .and_then(|o| module.classes.iter().find(|k| k.name == o))
            {
                Some(o) => cur = o,
                None => break,
            }
        }
        cur.id
    }

    /// The storage key of private field `name` (`#x`) declared by class `c`
    /// of module `mi`: the class its private elements belong to, the one it
    /// was specialized from (codegen `element_class_id_in`), names it.
    pub(crate) fn private_field_key(&self, mi: u32, c: &Class, name: &str) -> String {
        perry_hir::private_names::private_value_key(self.private_class_id(mi, c), name)
    }

    /// The key of static field `field_name` of class `class_name`: a `#x`
    /// is the class's private static (codegen `static_field_meta`).
    pub(crate) fn static_field_atom(
        &mut self,
        mi: u32,
        class_name: &str,
        field_name: &str,
    ) -> Atom {
        if field_name.starts_with('#') {
            let module = self.modules[mi as usize].1;
            if let Some(c) = module.classes.iter().find(|c| c.name == class_name) {
                let key = self.private_field_key(mi, c, field_name);
                return self.m.private_atom(&key);
            }
        }
        self.m.atom(field_name)
    }

    /// A class name visible in module `mi`: its own classes, then an import
    /// binding that resolves to one class declaration nothing assigns (rule
    /// R-IMPORT-PARENT, `gen/heritage.rs`).
    pub(crate) fn resolve_class_name(&mut self, mi: u32, name: &str) -> Option<TmplId> {
        if let Some(&tm) = self.mods[mi as usize].classes.get(name) {
            return Some(tm);
        }
        if self.m.unit_mode || self.unit_in.is_some() {
            // A unit sees another unit's export as its contract stand-in:
            // the class is the one token that binding holds.
            let imp = self.import_value(mi, name)?;
            return self.static_class_of_node(imp);
        }
        self.binding_class(mi, name)
    }

    fn static_class_of_node(&self, n: NodeId) -> Option<TmplId> {
        let toks = self.m.nodes[n as usize].pts.to_sorted();
        let mut found = None;
        for t in toks {
            if let TokKind::ClassObj(tm) = self.m.toks[t as usize] {
                if found.is_some() {
                    return None;
                }
                found = Some(tm);
            }
        }
        found
    }

    /// What a local's cell holds before its declaration runs: the TDZ seed
    /// (`Stmt::PreallocateTdzBoxes`) writes `undefined` here, not into the
    /// local. The seed is not a value of the binding: a program read that
    /// finds it throws a ReferenceError (`js_box_get_bits`), so only
    /// initialized values flow out of a read. Only the compiler's own
    /// capture snapshots read a cell in its dead zone without throwing
    /// (`js_tdz_suppress_begin`): they take `undefined` (`snapshot_read`).
    pub(crate) fn dead_zone(&mut self, mi: u32, id: u32) -> NodeId {
        if let Some(&n) = self.mods[mi as usize].dead_zones.get(&id) {
            return n;
        }
        let n = self
            .m
            .node_named("dead zone", || format!("dead_zone({mi},{id})"));
        self.mods[mi as usize].dead_zones.insert(id, n);
        n
    }

    /// A class capture snapshot's read of `e` (codegen brackets it in a
    /// TDZ-suppression window): what the read sees, and when `e` reads a
    /// local, the `undefined` its cell holds in the dead zone.
    pub(crate) fn snapshot_read(&mut self, fx: &Fx, e: &perry_hir::Expr) -> NodeId {
        // Rule R-OWNER-CV: an owner read after its store is initialized.
        if let Some(n) = self.owner_post_store_read(fx, e) {
            return n;
        }
        let v = self.expr(fx, e);
        let perry_hir::Expr::LocalGet(id) = e else {
            return v;
        };
        let z = self.dead_zone(fx.module, *id);
        let out = self.tmp("capture snapshot");
        self.m.edge(v, out);
        self.m.edge(z, out);
        out
    }

    pub(crate) fn local(&mut self, mi: u32, id: u32) -> NodeId {
        if let Some(n) = self.for_in_key_param(mi, id) {
            return n;
        }
        if let Some(name) = self.view.and_then(|v| v.foreign_locals.get(&id)) {
            return self.extern_value(mi, name);
        }
        if let Some(&n) = self.mods[mi as usize].locals.get(&id) {
            #[cfg(test)]
            self.m.packet_cell(n, id);
            if self.m.node_fn[n as usize] != self.m.cur_fn {
                if self.m.cur_fn != NO_FN {
                    let f = self.m.cur_fn;
                    self.m.captures.insert((n, f));
                    // DEADFN15 C3 (a): a captured variable is shared.
                    self.m.rest_front_watch(n, NO_FN);
                }
            }
            return n;
        }
        let n = self.m.node_named("local", || format!("local({mi},{id})"));
        // A declared local (a parameter too) stands at its declaration.
        if self.m.stop_top.is_some() {
            if let Some(sp) = self.modules[mi as usize].1.local_source_spans.get(&id) {
                let s = self.m.stop_top.as_mut().unwrap();
                s.origins.set_node_pos(n, (mi, sp.start));
            }
        }
        self.m.own(n);
        self.mods[mi as usize].locals.insert(id, n);
        #[cfg(test)]
        self.m.packet_cell(n, id);
        n
    }

    /// The node a write of local `id` stores into. Another unit's
    /// module-scope binding (`UnitView::written`) is written through its
    /// write effect: what this unit stores goes into one node, which this
    /// unit's reads of the binding see and which is published as a value
    /// contract, checked as a published binding's is (`contract_check`); the
    /// binding's unit holds what every unit's contract describes
    /// (`hold_binding_writes`), and publishes the binding with it.
    pub(crate) fn local_write(&mut self, mi: u32, id: u32) -> NodeId {
        let written = self
            .view
            .is_some_and(|v| v.written.iter().any(|(i, _)| *i == id));
        if !written {
            return self.local(mi, id);
        }
        if let Some(&w) = self.binding_writes.get(&id) {
            return w;
        }
        let l = self.local(mi, id);
        let w = self.at_module_scope(|g| {
            let w = g.m.node_named("written", || format!("written({id})"));
            g.m.edge(w, l);
            w
        });
        self.binding_writes.insert(id, w);
        w
    }

    /// Other units' writes of this unit's module-scope bindings: each
    /// binding holds what their contracts describe (stand-ins of the layouts,
    /// classes and functions, ⊤, the kinds), as an import of that value
    /// would. After the walk, as the closed functions' parameters
    /// (`closed_params`), before the boundary publishes the bindings.
    pub(crate) fn hold_binding_writes(&mut self) {
        let (Some(v), Some(u)) = (self.view, self.unit_in) else {
            return;
        };
        let path = crate::decl_units::unit_path(self.modules[0].0, v.unit);
        let mut seen: crate::pts::FxHashSet<u32> = Default::default();
        let lets: Vec<(u32, &'a str)> = self
            .init_of(0)
            .iter()
            .filter_map(|s| match s {
                Stmt::Let { id, name, .. } => Some((*id, name.as_str())),
                _ => None,
            })
            .collect();
        for (id, name) in lets {
            if !seen.insert(id) {
                continue;
            }
            let Some(c) = u.binding_write(&path, name) else {
                continue;
            };
            let n = self.local(0, id);
            let w = self.at_module_scope(|g| g.stand_in_value(0, name, c));
            self.m.edge(w, n);
        }
    }

    pub(crate) fn global(&mut self, mi: u32, id: u32) -> NodeId {
        if let Some(name) = self.view.and_then(|v| v.foreign_globals.get(&id)) {
            return self.extern_value(mi, name);
        }
        if let Some(&n) = self.mods[mi as usize].globals.get(&id) {
            return n;
        }
        let n = self.m.node_named("global", || format!("global({mi},{id})"));
        self.mods[mi as usize].globals.insert(id, n);
        n
    }

    pub(crate) fn new_arr_template(&mut self, mi: u32, what: &str) -> TmplId {
        self.new_arr_birth(mi, what, false, false)
    }

    /// An array born with every index below its length (`TmplKind::Arr`
    /// `hole_free`) or not. `plain`: a program literal or spread literal
    /// (`TmplKind::Arr::plain`), set only with `Model::array_reps` on.
    pub(crate) fn new_arr_birth(
        &mut self,
        mi: u32,
        what: &str,
        hole_free: bool,
        plain: bool,
    ) -> TmplId {
        let site = self.next_site(mi);
        let kind = TmplKind::Arr {
            module: mi,
            site,
            hole_free,
            plain: plain && self.m.array_reps,
        };
        self.new_indexed_template(mi, kind, what, site)
    }

    /// A function's `arguments` object: not an Array (`TmplKind::Args`).
    pub(crate) fn new_args_template(&mut self, mi: u32) -> TmplId {
        let site = self.next_site(mi);
        self.new_indexed_template(mi, TmplKind::Args { module: mi, site }, "arguments", site)
    }

    fn new_indexed_template(
        &mut self,
        mi: u32,
        kind: TmplKind,
        what: &str,
        site: SiteId,
    ) -> TmplId {
        let tm = self.m.tmpls.len() as TmplId;
        self.note_birth_fn(tm);
        self.m.tmpls.push(Template {
            kind,
            display: format!("{}:[{what}#{site}]", self.mods[mi as usize].path_short()),
            birth_keys: vec![],
            definite: vec![],
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: vec![],
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: vec![],
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        tm
    }

    /// A generation-time birth template belongs to the body making it.
    pub(crate) fn note_birth_fn(&mut self, tm: TmplId) {
        #[cfg(test)]
        if let Some(b) = &mut self.m.packet_scope {
            b.packet.births.push(crate::summary::packet::Birth {
                template: tm,
                module: String::new(),
                kind: None,
                keys: Vec::new(),
            });
        }
        if self.m.cur_fn != NO_FN {
            let f = self.m.cur_fn;
            self.m.tmpl_fn.insert(tm, f);
        }
    }

    pub(crate) fn new_bobj_template(&mut self, mi: u32, what: &'static str) -> TmplId {
        let site = self.next_site(mi);
        let tm = self.m.tmpls.len() as TmplId;
        self.note_birth_fn(tm);
        self.m.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: mi,
                site,
                what,
            },
            display: format!("{}:{what}#{site}", self.mods[mi as usize].path_short()),
            birth_keys: vec![],
            definite: vec![],
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: vec![],
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: vec![],
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        tm
    }

    /// `#u<k>` of this unit's key in unit mode (a generation-local site
    /// ordinal is unique within its unit only), else empty.
    pub(crate) fn unit_suffix(&self) -> &'a str {
        match self.view {
            Some(v) if self.unit_in.is_some() => v.key.rfind('#').map_or("", |i| &v.key[i..]),
            _ => "",
        }
    }

    pub(crate) fn next_site(&mut self, mi: u32) -> SiteId {
        let s = self.mods[mi as usize].site_counter;
        self.mods[mi as usize].site_counter += 1;
        s
    }
}

impl ModInfo {
    pub fn path_short(&self) -> String {
        short_path(&self.path)
    }
}

pub fn short_path(p: &str) -> String {
    // The module's path: a display names a function, class or array across
    // units (one name, one contract, DECISIONS 106), so it names its module.
    // A shortened one did not: two versions of a package (jose@6.0.11 and
    // jose@6.2.9: `jose/dist/webapi/jwks/local.js`), or files of one name in
    // two directories (`instructions.ts`), published one function contract
    // name twice, and its readers saw one owner's contract and the other's
    // at the end of every round (opencode: 13 units solved in every round).
    p.to_string()
}

/// Rule LIT-ACC-KEY (ECMA-262 13.2.5.5 PropertyDefinitionEvaluation, 15.4.4
/// MethodDefinitionEvaluation of `get [k]() {}` in an object literal:
/// DefinePropertyOrThrow of the object under ToPropertyKey of `k`): a computed key that names one
/// property key (a well-known symbol, a constant; `Gen::accessor_key`)
/// installs the accessor under that key alone, as a class's
/// `get [k]()` does, not under a key not known (`STAR_KEY`), which every
/// named [[Get]] of the object and its heirs would run. pino's
/// `get [Symbol.toStringTag]() { return 'Pino' }` gave
/// `this[serializersSym]` the String 'Pino'. `PERRY_FACTS_LITACCKEY=0`:
/// off (every computed literal accessor under `STAR_KEY`, as before).
pub(crate) fn lit_acc_key_rule() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_LITACCKEY").as_deref() != Ok("0"))
}

pub(crate) fn push_unique(v: &mut Vec<Atom>, a: Atom) {
    if !v.contains(&a) {
        v.push(a);
    }
}

/// `constructor(...a) { super(...a) }` (with the capture slots and their
/// rebind / stash statements the HIR adds around it): the first parameter
/// is a rest parameter, used once, as the whole argument list of a
/// top-level `super(...a)` (DECISIONS 49).
pub(crate) fn forwards_super(f: &Function) -> bool {
    let Some(p) = f.params.first() else {
        return false;
    };
    if !p.is_rest
        || p.default.is_some()
        || f.params.iter().any(|q| q.arguments_object.is_some())
        || f.is_async
        || f.is_generator
    {
        return false;
    }
    let forwards = f.body.iter().filter(|s| is_forward_of(s, p.id)).count() == 1;
    let mut refs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for s in &f.body {
        perry_hir::analysis::collect_local_refs_stmt(s, &mut refs, &mut seen);
    }
    forwards && refs.iter().filter(|&&r| r == p.id).count() == 1
}

/// `super(...a)` as a statement, `a` being local `rest`.
pub(crate) fn is_forward_of(s: &Stmt, rest: perry_hir::types::LocalId) -> bool {
    use perry_hir::{CallArg, Expr};
    matches!(s, Stmt::Expr(Expr::SuperCallSpread(args))
        if matches!(args.as_slice(), [CallArg::Spread(Expr::LocalGet(id))] if *id == rest))
}
