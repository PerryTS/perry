//! LLVM IR module builder — the top-level `.ll` file.
//!
//! Port of `anvil/src/llvm/module.ts`. Tracks:
//! - external function declarations (deduped; skipped in output if the same
//!   name is also defined in the module, to avoid declare+define conflicts)
//! - string constants (pooled, UTF-8 encoded with a null terminator)
//! - global variables (external, internal, initialized)
//! - function definitions
//!
//! `to_ir()` assembles the pieces into a complete `.ll` file with the target
//! triple header.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::block::FpFlags;
use crate::function::LlFunction;
use crate::native_value::NativeRepRecord;
use crate::types::LlvmType;

mod inline_copies;
mod linkage;
mod native_records;
mod runtime_table;
mod spooled_text;
mod unit_graph;
mod unit_locality;
#[cfg(test)]
mod unit_locality_inline_copy_tests;
pub(crate) use linkage::*;
mod metadata;
mod module_asm;
pub use metadata::BufferAliasScopes;

#[cfg(test)]
mod unit_partition_tests;

fn push_statepoint_declarations(ir: &mut String) {
    ir.push_str(
        "declare token @llvm.experimental.gc.statepoint.p0(i64 immarg, i32 immarg, ptr, \
         i32 immarg, i32 immarg, ...)\n\
         declare ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token, i32 immarg, \
         i32 immarg)\n",
    );
    for (suffix, ty) in [
        ("i1", "i1"),
        ("i8", "i8"),
        ("i16", "i16"),
        ("i32", "i32"),
        ("i64", "i64"),
        ("i128", "i128"),
        ("f32", "float"),
        ("f64", "double"),
        ("p0", "ptr"),
    ] {
        ir.push_str(&format!(
            "declare {ty} @llvm.experimental.gc.result.{suffix}(token)\n"
        ));
    }
}

pub struct LlModule {
    pub(crate) callable_worker: bool,
    /// Per-compile module-state ownership, copied from CompileOptions.
    pub(crate) program_has_worker: bool,
    pub target_triple: String,
    /// The runtime's functions, declared for every module (`runtime_table`).
    runtime_declarations: Arc<runtime_table::RuntimeDeclarations>,
    /// What this module declares besides: (name, full "declare …" line).
    declarations: Vec<(String, String)>,
    declared_names: HashSet<String>,
    functions: Vec<LlFunction>,
    defined_names: HashSet<String>,
    globals: Vec<String>,
    /// How many of `globals`, from the first, `external_names` accounts for.
    externals_seen: usize,
    /// Names some line of `globals` may declare `external`: every such name
    /// among the first `externals_seen` lines, and possibly names since defined.
    external_names: HashSet<String>,
    /// Globals whose same-named definitions own one linker COMDAT.
    comdat_globals: HashSet<String>,
    /// Globals no code references that the link must keep (`@llvm.used`):
    /// records the runtime finds only by walking their section.
    used_globals: BTreeSet<String>,
    /// The definition of every coalesced global in this module, by name. A
    /// coalesced name is content-derived (an atom or image string spelled by
    /// its bytes), so independent emitters of one module (its own literals,
    /// the realm image, the runtime layouts) may define it again; the module
    /// keeps one definition and rejects a different one under the same name.
    coalesced_definitions: HashMap<String, String>,
    string_constants: Vec<String>,
    /// The names of the `add_string_constant` literals, by content.
    literal_names: HashMap<String, String>,
    literal_name_digits: crate::strings::ContentNames,
    /// Module symbol prefix folded into every anonymous rodata constant this
    /// module mints (`add_string_constant` → `@<prefix>_.str.N`). Empty (the
    /// bare `@.str.N`) only for modules that never call
    /// [`Self::set_symbol_prefix`] — unit tests and other single-module
    /// fixtures.
    ///
    /// Load-bearing under codegen-unit splitting: `render_codegen_units`
    /// promotes every `private` constant so sibling units can reference it,
    /// and on ELF/COFF the owning unit's copy is a plain STRONG global. The
    /// `.str.N` counter restarts at 0 per module, so two split modules used to
    /// export the same `.str.375` with different contents — GNU ld rejects
    /// that as a multiple definition, and ld64's weak coalescing silently kept
    /// whichever copy it saw first. The prefix makes the name module-unique,
    /// exactly as `strings.rs` already does for `<prefix>_.str.N.bytes`.
    symbol_prefix: String,
    /// Extra numbered metadata nodes emitted after `!0 = !{}`. Used by
    /// the buffer alias-scope system to declare per-buffer scopes and
    /// noalias sets so LLVM's LoopVectorizer can prove different buffers
    /// don't alias.
    metadata_lines: Vec<String>,
    /// Module-level assembler lines (`module_asm`), printed once per module.
    module_asm: Vec<String>,
    /// Module-wide number of the next closure birth table
    /// (`FnCtx::birth_table_counter`).
    pub birth_table_counter: u32,
    /// Names of the closure birth tables a callable worker defined. Their
    /// numbers count from the worker's zero; the merge moves them behind the
    /// owning module's.
    birth_tables: Vec<String>,
    /// The module's one numbered-metadata id counter (`!0 = !{}` is fixed;
    /// ids start at 1). Every numbered node the module emits takes its id
    /// from here: buffer alias scopes (three ids each, see
    /// [`BufferAliasScopes`]), the alias domain, and loop IDs
    /// ([`Self::number_loop_metadata`]). No table has a fixed base, so no
    /// two tables can overlap however many nodes they hold.
    next_metadata_id: u32,
    /// Scope-node ids of every buffer alias scope committed by a lowered
    /// function, in allocation order (closes #71: one module-wide table).
    buffer_alias_scopes: Vec<u32>,
    pub(crate) native_rep_records: Vec<NativeRepRecord>,
    native_rep_retention: native_records::NativeRepRetention,
    discarded_native_rep_records: usize,
    discarded_native_rep_inline_bytes: usize,
    fp_flags: FpFlags,
    /// #8175: symbols that must be defined, declared, AND called with the
    /// `preserve_nonecc` calling convention — recursion-participating
    /// specialized clones. One shared cell, injected into every function's
    /// `RegCounter` at `define_function` time; population happens once, after
    /// the specialization plan is final (`codegen/mod.rs`), and reads happen
    /// at call-emission/render time, so define order never matters.
    preserve_none_fns: Rc<RefCell<HashSet<String>>>,
    /// The module's `JsFunctionInfo` requests and facts (`crate::fn_info`),
    /// shared with every function's register counter; emitted by
    /// [`Self::emit_fn_infos`] once every function exists.
    fn_infos: Rc<RefCell<crate::fn_info::FnInfoState>>,
    /// The compilation's runtime call-effect table, installed on every
    /// function this module defines. `None` outside a compilation (tests).
    thread_guards: Option<crate::codegen::thread_guard::ThreadGuards>,
    /// This module's slots of which every agent has its own, for its walker
    /// (`codegen::thread_guard`).
    pub(crate) agent_slots: Vec<crate::codegen::thread_guard::AgentSlot>,
    gc_effects: Option<Arc<crate::gc_call_effects::GcEffects>>,
    /// Whether this module's own thread-locals use the local-exec model
    /// ([`Self::use_local_exec_tls`]). Module state: the output kind of the
    /// compile that built this module decides it, never a process global.
    local_exec_tls: bool,
    function_spool: Option<Arc<crate::function_spool::FunctionSpool>>,
    spool_finalizing: Rc<Cell<bool>>,
}

/// The `source_filename` every Perry-emitted module records.
///
/// Without it, LLVM records whatever path the caller handed the assembler. The
/// textual pipeline writes each module to a per-call temp file
/// (`perry_llvm_<nonce>.ll`), so the recorded name carried a random nonce,
/// while native construction recorded its in-memory module id instead. ELF
/// stores that name as an `STT_FILE` symbol, so the two construction paths
/// could never produce byte-identical objects and neither was reproducible
/// across runs. Mach-O records no such symbol, which is why this was invisible
/// on macOS hosts and only ever failed on Linux (#8087).
pub(crate) const MODULE_SOURCE_NAME: &str = "perry_module";

impl LlModule {
    pub(crate) fn declaration_lines(&self) -> impl Iterator<Item = (&str, &str)> {
        self.runtime_declarations
            .lines
            .iter()
            .chain(&self.declarations)
            .map(|(name, line)| (name.as_str(), line.as_str()))
    }

    /// Generated data definitions are authoritative for declarations in every
    /// unit, including the complete declaration stream used by native emission.
    pub(crate) fn global_definition_lines(&self) -> impl Iterator<Item = &str> {
        self.string_constants
            .iter()
            .chain(&self.globals)
            .map(String::as_str)
            .filter(|line| !is_external_global(line))
    }

    /// #10399: names of the globals this module DEFINES thread-local.
    ///
    /// The TLS specifier is part of a symbol's identity. A stale non-TLS
    /// `external` declaration for one of these — import metadata can register
    /// one before the defining pass runs — makes the linker reject the object
    /// with "TLS definition ... mismatches non-TLS reference". The native
    /// unit path pushes the whole declaration table into every unit, so the
    /// table itself has to agree with the definitions.
    pub(crate) fn thread_local_global_names(&self) -> std::collections::HashSet<String> {
        self.globals
            .iter()
            .filter(|g| g.contains(" thread_local ") || g.contains(" thread_local("))
            .filter_map(|g| global_symbol_name(g).map(|s| s.trim_start_matches('@').to_string()))
            .collect()
    }

    pub fn new(target_triple: impl Into<String>) -> Self {
        Self::new_with_fp_flags(target_triple, FpFlags::default())
    }

    pub fn new_with_fp_flags(target_triple: impl Into<String>, fp_flags: FpFlags) -> Self {
        Self {
            callable_worker: false,
            target_triple: target_triple.into(),
            program_has_worker: false,
            declarations: Vec::new(),
            runtime_declarations: Default::default(),
            externals_seen: 0,
            external_names: HashSet::new(),
            declared_names: HashSet::new(),
            functions: Vec::new(),
            defined_names: HashSet::new(),
            globals: Vec::new(),
            comdat_globals: HashSet::new(),
            used_globals: BTreeSet::new(),
            coalesced_definitions: HashMap::new(),
            string_constants: Vec::new(),
            literal_names: HashMap::new(),
            literal_name_digits: Default::default(),
            symbol_prefix: String::new(),
            metadata_lines: Vec::new(),
            module_asm: Vec::new(),
            birth_table_counter: 0,
            birth_tables: Vec::new(),
            next_metadata_id: 1,
            buffer_alias_scopes: Vec::new(),
            native_rep_records: Vec::new(),
            native_rep_retention: native_records::NativeRepRetention::default(),
            discarded_native_rep_records: 0,
            discarded_native_rep_inline_bytes: 0,
            fp_flags,
            preserve_none_fns: Rc::new(RefCell::new(HashSet::new())),
            fn_infos: Rc::new(RefCell::new(crate::fn_info::FnInfoState::default())),
            gc_effects: None,
            thread_guards: None,
            agent_slots: Vec::new(),
            local_exec_tls: false,
            function_spool: None,
            spool_finalizing: Rc::new(Cell::new(false)),
        }
    }

    /// An executable's generated data cannot be preempted. Encode that in
    /// its definitions before splitting; library output keeps exported data
    /// visible. Private/internal definitions stay local until unit promotion.
    pub(crate) fn bind_generated_globals_to_image(&mut self) {
        for line in self.string_constants.iter_mut().chain(&mut self.globals) {
            *line = hidden_global_definition(line);
        }
    }

    /// Address the module's own thread-locals as fixed offsets from the
    /// thread pointer: the local-exec model, exact only in an ELF executable,
    /// whose TLS block is the static one every thread starts with.
    ///
    /// Module state is thread-local when the program starts a Worker (#10399),
    /// and the units are compiled position-independent, where LLVM must assume
    /// a thread-local can live in any loaded image: every access became a
    /// general-dynamic `__tls_get_addr` call that the register allocator
    /// treated as a call clobbering every caller-saved register.
    ///
    /// Every definition and declaration is rewritten, the runtime's own
    /// thread-locals included: the runtime archive is linked into the same
    /// executable, so `PERRY_AGENT_PTRS` (declared `initialexec`, the model
    /// any other output may use) sits at a fixed offset in the same static
    /// TLS block, and its stack-limit slot folds into the prologue's compare
    /// (`expr/stack_guard.rs`). The model is written into the module itself,
    /// so the IR text (and the object-cache key derived from it) states it,
    /// and an emitter running on another thread needs no outside input.
    pub(crate) fn use_local_exec_tls(&mut self) {
        self.local_exec_tls = true;
        let lines = self
            .globals
            .iter_mut()
            .chain(self.declarations.iter_mut().map(|(_, line)| line));
        for line in lines {
            if let Some(rewritten) = crate::module::linkage::with_local_exec_tls(line) {
                *line = rewritten;
            }
        }
    }

    /// Let the backend read 64-bit NaN-box operands from the runtime's
    /// operand table rather than encode them as immediates
    /// (`inprocess/nanbox_operands.rs`). Only for an image the runtime archive
    /// is linked into: the table is referenced `hidden`. Marks every function
    /// the module defines; the mark is a function attribute, so each emitted
    /// unit states it in its own IR.
    /// The runtime's GC marking byte (`@PERRY_GC_SATB_MARKING`) binds inside
    /// this image: the declaration becomes `external hidden global`, so the
    /// SATB gate of an unproven store is one RIP-relative compare with memory
    /// and its branch, the owner-approved two instructions, instead of a GOT
    /// load (which the linker relaxes to a `mov` of the address), the compare
    /// and the branch. Only for an image the runtime archive is linked into:
    /// the fact [`Self::use_local_exec_tls`] rests on.
    pub(crate) fn bind_gc_marking_flag_here(&mut self) {
        const DECL: &str = "@PERRY_GC_SATB_MARKING = external global i8";
        for line in &mut self.globals {
            if line == DECL {
                *line = "@PERRY_GC_SATB_MARKING = external hidden global i8".to_string();
            }
        }
    }

    pub(crate) fn read_nanbox_operands_from_runtime(&mut self) {
        for f in &mut self.functions {
            f.nanbox_operands = true;
        }
    }

    /// The TLS specifier a declaration this module adds later must carry to
    /// agree with its definitions ([`Self::use_local_exec_tls`]).
    pub(crate) fn thread_local_specifier(&self) -> &'static str {
        if self.local_exec_tls {
            "thread_local(localexec)"
        } else {
            "thread_local"
        }
    }

    /// Install the per-module symbol prefix that [`Self::add_string_constant`]
    /// folds into every anonymous constant it mints. Must run before the
    /// first string constant is added — a prefix that only covers part of
    /// the pool would leave the earlier `.str.N` names colliding across
    /// modules again.
    pub fn set_symbol_prefix(&mut self, prefix: &str) {
        debug_assert!(
            self.string_constants.is_empty() && self.functions.is_empty(),
            "set_symbol_prefix must precede the first add_string_constant/define_function"
        );
        self.symbol_prefix = prefix.to_string();
    }

    /// Name (no `@`) of this module's null-guard global — the zeroed `i32`
    /// that `LlBlock::safe_load_i32_from_ptr` reads instead of a bad handle.
    /// The caller defines it (`add_internal_global(.., I32, "0")`); every
    /// function defined afterwards references it by this name. Module-prefixed
    /// for the same reason as `add_string_constant`'s names: unit splitting
    /// promotes it to a strong link-visible symbol on ELF/COFF, and the bare
    /// `perry_null_guard_zero` in two split modules is a GNU ld
    /// `multiple definition`.
    pub fn null_guard_global(&self) -> String {
        if self.symbol_prefix.is_empty() {
            crate::block::DEFAULT_NULL_GUARD_GLOBAL.to_string()
        } else {
            format!(
                "{}_{}",
                crate::block::DEFAULT_NULL_GUARD_GLOBAL,
                self.symbol_prefix
            )
        }
    }

    /// Register the module's `preserve_nonecc` symbols (#8175). Must be
    /// called before any call site to one of them is emitted — in practice,
    /// right after the specialization plan is selected and before any user
    /// function body compiles. The shared cell means functions defined
    /// earlier (init preludes, string pools) see the same registry.
    pub(crate) fn set_preserve_none_fns(&mut self, fns: impl IntoIterator<Item = String>) {
        self.preserve_none_fns.borrow_mut().extend(fns);
    }

    /// Install the compilation's call-effect table (`CompileOptions::
    /// gc_effects`). Must precede every function definition so each function's
    /// counter reads it from its first block.
    pub(crate) fn set_gc_effects(&mut self, effects: Arc<crate::gc_call_effects::GcEffects>) {
        self.gc_effects = Some(effects);
    }

    /// Guard file-level slots in every function defined from here on
    /// (`codegen::thread_guard`).
    pub(crate) fn enable_thread_guards(&mut self) {
        self.thread_guards = Some(Default::default());
    }

    pub(crate) fn has_thread_guards(&self) -> bool {
        self.thread_guards.is_some()
    }

    /// Guard slot `symbol` (without `@`), called `what` in its error. Nothing
    /// in a module without guards.
    pub(crate) fn guard_slot(
        &mut self,
        symbol: &str,
        what: &str,
        read: crate::codegen::thread_guard::ReadGuard,
    ) {
        let Some(guards) = self.thread_guards.clone() else {
            return;
        };
        use crate::codegen::thread_guard::ReadGuard;
        let read = if self.program_has_worker && read != ReadGuard::Free {
            ReadGuard::Copy
        } else {
            read
        };
        let guard = crate::codegen::thread_guard::SlotGuard::new(self, what, read, false);
        guards
            .borrow_mut()
            .entry(format!("@{symbol}"))
            .or_insert(guard);
    }

    /// Guard slots of which every agent has its own.
    pub(crate) fn guard_agent_slots(&mut self, symbols: Vec<String>, what: &str) {
        let Some(guards) = self.thread_guards.clone().filter(|_| !symbols.is_empty()) else {
            return;
        };
        let read = crate::codegen::thread_guard::ReadGuard::Copy;
        let guard = crate::codegen::thread_guard::SlotGuard::new(self, what, read, true);
        for symbol in symbols {
            guards
                .borrow_mut()
                .insert(format!("@{symbol}"), guard.clone());
        }
    }

    /// Note a slot this module defines that is a thread-local, so a perry/thread
    /// worker starts with a copy in it. Nothing in a module without guards.
    pub(crate) fn note_agent_slot(&mut self, symbol: &str, class_id: u32, index: i32) {
        if self.thread_guards.is_some() {
            self.agent_slots
                .push(crate::codegen::thread_guard::AgentSlot {
                    symbol: symbol.to_string(),
                    class_id,
                    index,
                });
        }
    }

    /// The call-effect table this module is compiled under.
    pub(crate) fn gc_effects(&self) -> Arc<crate::gc_call_effects::GcEffects> {
        self.gc_effects
            .clone()
            .unwrap_or_else(crate::gc_call_effects::GcEffects::outside_compilation)
    }

    /// Append a raw metadata definition line (e.g. `!1 = distinct !{!1}`).
    /// Emitted after `!0 = !{}` in the module IR.
    pub fn add_metadata_line(&mut self, line: String) {
        self.metadata_lines.push(line);
    }

    /// Declare an external function (FFI import). Deduped by name — later
    /// calls with the same name are no-ops. If a function with the same name
    /// is later *defined* in this module, the declaration is dropped at
    /// `to_ir` time so LLVM doesn't see both.
    pub fn declare_function(
        &mut self,
        name: &str,
        return_type: LlvmType,
        param_types: &[LlvmType],
    ) {
        if self.is_declared(name) {
            return;
        }
        self.declared_names.insert(name.to_string());
        let param_str = param_types.join(", ");
        // Runtime helpers get `nounwind` from the linked archive's table and
        // the audited memory contracts (#6082); see `helper_decl_attrs`. The
        // lookup is name-keyed here in the single declaration funnel so
        // every declaration path agrees on the attributes.
        let attrs = crate::web_ffi::declaration_attrs(name)
            .unwrap_or_else(|| helper_decl_attrs(&self.gc_effects(), name).to_string());
        self.declarations.push((
            name.to_string(),
            format!("declare {} @{}({}){}", return_type, name, param_str, attrs),
        ));
    }

    /// SEH funclets (#7302): true when this module targets windows-msvc AND
    /// contains try/catch, i.e. when its EH lowering is
    /// `catchswitch`/`catchpad`/`catchret` rather than Itanium landing pads.
    ///
    /// Invoke-EH (#7302): declare the personality routine referenced by
    /// every `define ... personality ptr @perry_eh_personality`. Declared
    /// varargs — the symbol is only ever *named* on define lines and in the
    /// unwind tables; generated code never calls it.
    pub fn declare_personality(&mut self) {
        let name = if self.target_triple.starts_with("wasm32") {
            "__gxx_wasm_personality_v0"
        } else {
            "perry_eh_personality"
        };
        if !self.is_declared(name) {
            self.declared_names.insert(name.to_string());
            self.declarations
                .push((name.to_string(), format!("declare i32 @{name}(...)")));
        }
    }

    /// [`Self::declare_function`] with LLVM *return* parameter attributes
    /// (`nonnull`, `noalias`, …), which sit before the return type and so
    /// cannot be expressed through the trailing attribute-group string.
    ///
    /// Used for `js_shadow_frame_enter`, whose `nonnull` return is what lets
    /// LLVM fold away the null-state fallback arm that every inline shadow-slot
    /// store emits (#7088). The attribute is true by construction: the runtime
    /// returns the address of a `thread_local!`.
    pub fn declare_function_with_ret_attrs(
        &mut self,
        name: &str,
        return_type: LlvmType,
        param_types: &[LlvmType],
        ret_attrs: &str,
    ) {
        if self.is_declared(name) {
            return;
        }
        self.declared_names.insert(name.to_string());
        let param_str = param_types.join(", ");
        let attrs = helper_decl_attrs(&self.gc_effects(), name);
        self.declarations.push((
            name.to_string(),
            format!(
                "declare {} {} @{}({}){}",
                ret_attrs, return_type, name, param_str, attrs
            ),
        ));
    }

    pub fn is_declared(&self, name: &str) -> bool {
        self.declared_names.contains(name) || self.runtime_declarations.position(name).is_some()
    }

    /// Define (add) a function. Returns a mutable reference for block
    /// creation.
    pub fn define_function(
        &mut self,
        name: impl Into<String>,
        return_type: LlvmType,
        params: Vec<(LlvmType, String)>,
    ) -> &mut LlFunction {
        let name = name.into();
        self.defined_names.insert(name.clone());
        let mut func = LlFunction::new_with_fp_flags(name, return_type, params, self.fp_flags);
        // #8175: every function shares the module's preserve_nonecc registry,
        // so its call sites and its own define header agree on the convention.
        func.set_preserve_none_fns(Rc::clone(&self.preserve_none_fns));
        func.set_fn_infos(Rc::clone(&self.fn_infos));
        func.set_gc_effects(self.gc_effects());
        func.set_spool_finalizing(Rc::clone(&self.spool_finalizing));
        func.set_null_guard_global(&self.null_guard_global());
        func.set_thread_guards(self.thread_guards.clone());
        self.functions.push(func);
        self.functions.last_mut().unwrap()
    }

    /// Publish one shared cold lowering per module, keeping the caller's
    /// existing per-site cache as an explicit argument.
    pub(crate) fn add_outlined_helper(&mut self, mut func: LlFunction) {
        if !self.defined_names.insert(func.name.clone()) {
            return;
        }
        func.set_preserve_none_fns(Rc::clone(&self.preserve_none_fns));
        func.set_fn_infos(Rc::clone(&self.fn_infos));
        func.set_gc_effects(self.gc_effects());
        func.set_spool_finalizing(Rc::clone(&self.spool_finalizing));
        func.set_null_guard_global(&self.null_guard_global());
        func.set_thread_guards(self.thread_guards.clone());
        self.functions.push(func);
    }

    /// Replace a lowered implementation with an ABI adapter, retaining the
    /// module-owned function-info and call-convention authorities.
    pub(crate) fn replace_defined_function(&mut self, mut func: LlFunction) {
        let i = self
            .functions
            .iter()
            .position(|f| f.name == func.name)
            .expect("defined body");
        func.set_preserve_none_fns(Rc::clone(&self.preserve_none_fns));
        func.set_fn_infos(Rc::clone(&self.fn_infos));
        func.set_gc_effects(self.gc_effects());
        func.set_spool_finalizing(Rc::clone(&self.spool_finalizing));
        func.set_null_guard_global(&self.null_guard_global());
        func.set_thread_guards(self.thread_guards.clone());
        self.functions[i] = func;
    }

    /// Record a fact about `body`, a JS body this module defines, in its
    /// `JsFunctionInfo` (`crate::fn_info`).
    pub(crate) fn note_fn_info(
        &self,
        body: &str,
        note: impl FnOnce(&mut crate::fn_info::FnInfoFacts),
    ) {
        note(self.fn_infos.borrow_mut().facts_mut(body));
    }

    /// Attach retained source directly to an ordinary compiled JS body's
    /// static info. Raw method/accessor ABIs deliberately decline: their
    /// reflected function objects run shared runtime thunks and still use the
    /// copying/borrowing registry path in `string_pool`.
    pub(crate) fn can_attach_fn_source(&self, body: &str) -> bool {
        // The source planner includes method entries emitted after string
        // preparation. Their canonical infos are rendered after all bodies.
        !body.is_empty()
    }

    /// A body whose retained text was dropped (no execution reads it) keeps
    /// its function kind: the info records non-strict ordinary on its own.
    pub(crate) fn mark_fn_non_strict_ordinary(&self, body: &str) -> bool {
        if !self.can_attach_fn_source(body) {
            return false;
        }
        self.fn_infos
            .borrow_mut()
            .facts_mut(body)
            .set_non_strict_ordinary();
        true
    }

    pub(crate) fn attach_fn_source(
        &self,
        body: &str,
        global: &str,
        offset: usize,
        framed: bool,
        byte_len: usize,
        is_non_strict_ordinary: bool,
    ) -> bool {
        if body.is_empty() {
            return false;
        }
        self.fn_infos
            .borrow_mut()
            .facts_mut(body)
            .set_source(crate::fn_info::RetainedSource {
                global: global.to_string(),
                offset,
                framed,
                byte_len,
                is_non_strict_ordinary,
            });
        true
    }

    pub(crate) fn request_static_seed_body(&mut self, body: &str) {
        self.fn_infos.borrow_mut().request_static_seed_body(body);
    }

    /// Emit the module's `JsFunctionInfo` globals (`crate::fn_info`): one
    /// definition per body this module defines that is allocated here, has
    /// recorded facts, or is an external-linkage value wrapper another module
    /// may allocate; an `external` declaration for every allocated body
    /// another module defines. Runs once, after every function exists.
    pub(crate) fn emit_fn_infos(&mut self, permanent_image: bool) {
        self.emit_function_metadata_owner();
        let exported: Vec<String> = self
            .functions
            .iter()
            .filter(|f| {
                f.linkage.is_empty() && f.name.starts_with("__perry_wrap_") && is_js_body(f)
            })
            .map(|f| f.name.clone())
            .collect();
        let entries = self.fn_infos.borrow().entry_bodies(&exported);
        for body in entries {
            let Some(function) = self.function_named(&body).filter(|f| has_js_call_abi(f)) else {
                continue;
            };
            let params = function.params.len() - 2;
            let facts = self.fn_infos.borrow().facts(&body);
            let entry = crate::call_entry::emit(self, &body, params, &facts);
            let ilp32 = crate::target_layout::target_is_ilp32(&self.target_triple);
            self.note_fn_info(&body, |facts| facts.set_call_entry(entry, ilp32));
        }
        let lines = {
            let functions = &self.functions;
            let by_name: std::collections::HashMap<&str, &LlFunction> =
                functions.iter().map(|f| (f.name.as_str(), f)).collect();
            let exported = functions
                .iter()
                .filter(|f| {
                    f.linkage.is_empty() && f.name.starts_with("__perry_wrap_") && is_js_body(f)
                })
                .map(|f| f.name.clone());
            let infos = self.fn_infos.borrow();
            let mut lines = infos.render_globals(
                |body| {
                    let f = by_name.get(body)?;
                    Some(crate::fn_info::DefinedBody {
                        params: f.params.len().saturating_sub(2),
                        linkage: f.linkage.clone(),
                    })
                },
                exported,
                permanent_image,
            );
            lines.extend(infos.render_source_symbols(|body| by_name.contains_key(body)));
            lines
        };
        self.globals.extend(lines);
    }

    pub(crate) fn function_metadata_owner_symbol(&self) -> String {
        format!("__perry_function_metadata_{}", self.symbol_prefix)
    }

    fn emit_function_metadata_owner(&mut self) {
        let owner = self.function_metadata_owner_symbol();
        // entry_bodies is a BTreeSet union: ordinals precede link layout and
        // never depend on hash iteration, text lengths, or reflection order.
        let exported: Vec<_> = self
            .functions
            .iter()
            .filter(|f| {
                f.linkage.is_empty() && f.name.starts_with("__perry_wrap_") && is_js_body(f)
            })
            .map(|f| f.name.clone())
            .collect();
        let mut bodies: Vec<_> = self
            .fn_infos
            .borrow()
            .entry_bodies(&exported)
            .into_iter()
            .filter(|body| self.has_function(body))
            .collect();
        // Module frames append to the existing callable inventory so their
        // publication cannot change a callable's owner ordinal.
        bodies.sort_by_key(|body| self.fn_infos.borrow().facts(body).module_frame);
        let publishes_callables = bodies
            .iter()
            .any(|body| !self.fn_infos.borrow().facts(body).module_frame);
        // The bodies the runtime names in a stack trace (a published info
        // with a non-empty name) are the JS text section's functions.
        let named: std::collections::HashSet<&str> = bodies
            .iter()
            .filter(|b| {
                self.fn_infos
                    .borrow()
                    .facts(b)
                    .name
                    .as_ref()
                    .is_some_and(|n| n.byte_len > 0)
            })
            .map(String::as_str)
            .collect();
        for function in &mut self.functions {
            function.js_text = named.contains(function.name.as_str());
        }
        // A value wrapper whose only call is its function's counting body
        // (R-ARGC) adds no frame: the body, which keeps its own frame when it
        // can record one, is the function's frame. Left in the JS text, a
        // wrapper that cannot absorb the body would list the function twice.
        let counted_forwarders: Vec<String> = self
            .functions
            .iter()
            .filter(|f| f.js_text)
            .filter(|f| {
                f.name.strip_prefix("__perry_wrap_").is_some_and(|public| {
                    let counted = crate::codegen::arguments::arguments_length_method_name(public);
                    self.has_function(&counted) && calls_only(f, &counted)
                })
            })
            .map(|f| f.name.clone())
            .collect();
        for function in &mut self.functions {
            if counted_forwarders.contains(&function.name) {
                function.js_text = false;
            }
        }
        let format = crate::fn_record::RecordFormat::of(&self.target_triple);
        // Stack-only records are read through static image bounds on demand;
        // they do not create a startup registration for an empty owner. The
        // runtime cannot bind those bounds on Mach-O (`static_record_bounds`),
        // so there the registration is the only way a module frame is named.
        let registers_frames =
            format == crate::fn_record::RecordFormat::MachO && !bodies.is_empty();
        if !publishes_callables && !registers_frames {
            for function in &mut self.functions {
                for block in function.blocks_mut() {
                    block.insts_mut().retain(|inst| !matches!(inst, crate::inst::LlInst::Call { callee, .. } if callee == "js_register_function_metadata"));
                }
            }
        }
        // One record per body, tied to the body's own section: the link keeps
        // it exactly when it keeps the body (`fn_record_line`). No table names
        // the bodies, so nothing here roots a function.
        for (ordinal, body) in bodies.iter().enumerate() {
            self.note_fn_info(body, |f| f.metadata = Some((owner.clone(), ordinal as u32)));
            self.add_raw_global(crate::fn_record::record_line(format, body));
        }
        if !bodies.is_empty() {
            for (name, line) in crate::fn_record::image_lines(format) {
                if is_external_global(&line) {
                    self.add_raw_global(line);
                } else {
                    self.add_coalesced_global(&name, line);
                }
            }
        }
        // One writable word per image; no per-function mutable allocation.
        // `count` bounds the ordinals assigned here (the link may drop some);
        // the last field is the self-relative offset to the image's records
        // (0: none), so registration passes nothing more than before.
        let bounds = if bodies.is_empty() {
            "i32 0".to_string()
        } else {
            format!(
                "i32 trunc (i64 sub (i64 ptrtoint (ptr @{} to i64), i64 ptrtoint (ptr getelementptr inbounds ({{ i32, i32, ptr, i32 }}, ptr @{owner}, i32 0, i32 3) to i64)) to i32)",
                crate::fn_record::BOUNDS_SYMBOL
            )
        };
        self.add_raw_global(format!(
            "@{owner} = internal global {{ i32, i32, ptr, i32 }} {{ i32 {}, i32 0, ptr null, {bounds} }}",
            bodies.len()
        ));
    }

    /// A defined function by symbol name.
    pub(crate) fn function_named(&self, name: &str) -> Option<&LlFunction> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn function_mut(&mut self, idx: usize) -> Option<&mut LlFunction> {
        self.functions.get_mut(idx)
    }

    /// Render-free body-size estimate for an already-lowered function.
    ///
    /// Guarded entry wrappers are emitted after their private specialization
    /// bodies.  They use this lookup to decide whether flattening that body
    /// before statepoint rewriting stays inside the explicit native-roots
    /// code-size budget.
    pub(crate) fn function_named_mut(&mut self, name: &str) -> Option<&mut LlFunction> {
        self.functions
            .iter_mut()
            .find(|function| function.name == name)
    }

    pub(crate) fn function_estimated_ir_bytes(&self, name: &str) -> Option<usize> {
        self.functions
            .iter()
            .find(|function| function.name == name)
            .map(LlFunction::estimated_ir_bytes)
    }

    /// Every defined function, mutably — for the whole-module passes that run
    /// after lowering and before any rendering path. See
    /// [`crate::root_reload`], and note that "before ANY rendering path" is the
    /// load-bearing part: the text renderer (`to_ir`, `render_codegen_units`)
    /// and the in-process constructor (`for_each_final_line`) are separate
    /// consumers, so a pass living inside one of them would silently not apply
    /// to the other.
    pub(crate) fn diagnostic_functions(&self) -> impl Iterator<Item = &LlFunction> {
        self.functions.iter()
    }

    pub(crate) fn diagnostic_globals(&self) -> impl Iterator<Item = &str> {
        self.globals.iter().map(String::as_str)
    }

    pub(crate) fn functions_mut(&mut self) -> impl Iterator<Item = &mut LlFunction> {
        self.functions.iter_mut()
    }

    /// Remove unreachable module-local capabilities before unit splitting
    /// promotes their linkage. Public bodies and globals are reachability roots.
    pub(crate) fn prune_private_capabilities(&mut self, candidates: &HashSet<String>) {
        let candidates: HashSet<_> = self
            .functions
            .iter()
            .filter(|f| f.linkage == "internal" && candidates.contains(&f.name))
            .map(|f| f.name.clone())
            .collect();
        if candidates.is_empty() {
            return;
        }
        let mut live = HashSet::new();
        for line in self.globals.iter().chain(&self.string_constants) {
            collect_symbol_refs(line, &mut live);
        }
        // The IR scanner returns @-prefixed references; definitions store
        // bare names. Only capability edges matter to this scoped pass.
        live = live
            .into_iter()
            .filter_map(|name| {
                candidates
                    .contains(&name[1..])
                    .then(|| name[1..].to_string())
            })
            .collect();
        let mut edges = HashMap::new();
        for f in &self.functions {
            let mut refs = HashSet::new();
            if let Some(cached) = f.spooled_capability_refs() {
                refs.extend(cached.iter().cloned());
            } else {
                f.for_each_final_line::<std::convert::Infallible>(&mut |line| {
                    collect_symbol_refs(line, &mut refs);
                    Ok(())
                })
                .unwrap();
            }
            refs = refs
                .into_iter()
                .filter_map(|name| {
                    candidates
                        .contains(&name[1..])
                        .then(|| name[1..].to_string())
                })
                .collect();
            refs.remove(&f.name);
            if candidates.contains(&f.name) {
                edges.insert(f.name.clone(), refs);
            } else {
                live.extend(refs);
            }
        }
        let mut pending: Vec<_> = live.iter().cloned().collect();
        while let Some(name) = pending.pop() {
            if let Some(refs) = edges.get(&name) {
                for target in refs {
                    if live.insert(target.clone()) {
                        pending.push(target.clone());
                    }
                }
            }
        }
        self.functions
            .retain(|f| !candidates.contains(&f.name) || live.contains(&f.name));
        self.defined_names
            .retain(|name| !candidates.contains(name) || live.contains(name));
    }

    /// Number of functions defined so far. Used to recover the index of a
    /// just-`define_function`ed function (whose `&mut` borrow must be released
    /// before the index can be read) when emitting a sequence of functions —
    /// e.g. the chunked string-pool init (#5391 function splitting).
    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Render-free size estimate for the function bodies that LLVM will see.
    /// Used after lowering to size codegen units by actual generated IR rather
    /// than HIR callable count (a poor proxy for minified/generated programs).
    pub(crate) fn estimated_function_ir_bytes(&self) -> usize {
        self.deduped_function_refs()
            .iter()
            .map(|f| f.estimated_ir_bytes())
            .sum()
    }

    /// True if a function with the given name has already been *defined*
    /// in this module. Used by the #461 export-stub pass to avoid
    /// redefining a symbol that an earlier emission path (function body,
    /// value-getter, #460 forwarding wrapper) already claimed.
    pub fn has_function(&self, name: &str) -> bool {
        self.defined_names.contains(name)
    }

    /// Every symbol this module defines, in no particular order.
    pub fn defined_function_names(&self) -> impl Iterator<Item = &str> {
        self.defined_names.iter().map(String::as_str)
    }

    pub fn add_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        self.globals
            .push(format!("@{} = global {} {}", name, ty, init));
    }

    /// An external thread-local global with an explicit TLS model
    /// (`initialexec`, ...; empty: the default, general-dynamic): a runtime
    /// `#[thread_local]` generated code names.
    pub fn add_external_tls_global(&mut self, name: &str, ty: &str, model: &str) {
        let tls = if model.is_empty() {
            "thread_local".to_string()
        } else {
            format!("thread_local({model})")
        };
        self.globals
            .push(format!("@{name} = external {tls} global {ty}"));
    }

    /// A `weak` definition: another object's strong definition replaces it at
    /// link (CTEVAL: the image unit's module globals and attach flags).
    pub fn add_weak_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        self.globals
            .push(format!("@{name} = weak global {ty} {init}"));
    }

    pub fn add_external_global(&mut self, name: &str, ty: LlvmType) {
        self.globals
            .push(format!("@{} = external global {}", name, ty));
    }

    pub fn add_internal_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        self.globals
            .push(format!("@{} = internal global {} {}", name, ty, init));
    }

    /// #10399: the thread-local form of [`Self::add_global`]. Emitted only
    /// when the program constructs a `worker_threads` Worker
    /// (`program_has_worker`), so every thread instantiates its own copy of
    /// the module graph the way Node and bun do. A program with no worker
    /// keeps the process-wide form and pays nothing.
    ///
    /// The TLS model is not spelled here: the units are compiled
    /// position-independent, where LLVM must assume the general-dynamic model.
    /// In an executable the in-process emitter switches every such global to
    /// local-exec (`inprocess::optimize_emit::use_local_exec_tls`).
    pub fn add_thread_local_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        self.globals
            .push(format!("@{} = thread_local global {} {}", name, ty, init));
    }

    /// #10399: the thread-local form of [`Self::add_internal_global`].
    pub fn add_internal_thread_local_global(&mut self, name: &str, ty: &str, init: &str) {
        self.globals.push(format!(
            "@{} = internal thread_local global {} {}",
            name, ty, init
        ));
    }

    /// #10399: a global that **module init writes**.
    ///
    /// When the program constructs a `worker_threads` Worker every thread
    /// runs its own module init (the `__perry_init_done_*` guard is
    /// thread-local), so each of these slots must be per-thread too —
    /// otherwise a worker's init would overwrite the main thread's slot with
    /// a pointer into the worker's own arena and corrupt the main thread.
    /// The two properties travel together and must never be split.
    ///
    /// External linkage is preserved: module-global slots are deliberately
    /// non-`internal` so clang cannot constant-fold reads to 0.0 across TUs.
    pub fn add_module_state_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        if self.program_has_worker {
            self.add_thread_local_global(name, ty, init);
        } else {
            self.add_global(name, ty, init);
        }
    }

    /// Has every agent its own instance of the slots that hold objects of its
    /// heap and that code of any agent fills?
    pub(crate) fn slots_per_agent(&self) -> bool {
        self.program_has_worker || self.thread_guards.is_some()
    }

    /// A global of [`Self::slots_per_agent`].
    pub(crate) fn add_agent_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        if self.slots_per_agent() {
            self.add_thread_local_global(name, ty, init);
        } else {
            self.add_global(name, ty, init);
        }
    }

    /// Declare an [`Self::add_agent_global`] that another module defines.
    pub(crate) fn add_external_agent_global(&mut self, name: &str, ty: LlvmType) {
        let tls = if self.slots_per_agent() {
            "thread_local "
        } else {
            ""
        };
        self.add_external_declaration(format!("@{name} = external {tls}global {ty}"));
    }

    /// `internal`-linkage sibling of [`Self::add_module_state_global`].
    pub fn add_internal_module_state_global(&mut self, name: &str, ty: LlvmType, init: &str) {
        if self.program_has_worker {
            self.add_internal_thread_local_global(name, ty, init);
        } else {
            self.add_internal_global(name, ty, init);
        }
    }

    /// #10399: declare a module-state global that ANOTHER module defines.
    /// The TLS specifier is part of the symbol's identity, so a declaration
    /// must match the definition or the link fails with
    /// "TLS definition ... mismatches non-TLS reference".
    ///
    /// Several callers can name one global (an imported object that has
    /// methods and is read as the exporter's global): they share the one
    /// declaration, in `globals`, where the owner bookkeeping sees it.
    pub fn add_external_module_state_global(&mut self, name: &str, ty: LlvmType) {
        let tls = if self.program_has_worker {
            "thread_local "
        } else {
            ""
        };
        self.add_external_declaration(format!("@{name} = external {tls}global {ty}"));
    }

    /// Module-private read-only constant. Goes into `.rodata` instead of
    /// `.data` and the linker may merge identical copies across compilation
    /// units. Used by the ExternFuncRef-as-value path to emit static
    /// `ClosureHeader` records pointing at `__perry_wrap_extern_*` thunks
    /// — those are pure data and never mutated at runtime.
    pub fn add_internal_constant(&mut self, name: &str, ty: LlvmType, init: &str) {
        self.globals
            .push(format!("@{} = internal constant {} {}", name, ty, init));
    }

    /// Push a fully-formed `@<name> = ...` line into the module's globals
    /// list. Used for constants whose type is not in the `LlvmType` enum
    /// (e.g. `[N x i32]` flat constant arrays for issue #50's folded
    /// module-level 2D int arrays).
    pub fn add_raw_global(&mut self, line: String) {
        self.globals.push(line);
    }

    /// Define a global a lowered function owns. Everything
    /// `FnCtx::ic_globals` and `FnCtx::typed_parse_rodata` hold comes through
    /// here. A site's global is named by its function and ordinal and needs
    /// nothing else; a closure birth table carries a number of the module, so
    /// a callable worker's merge must know it.
    pub(crate) fn add_site_global(&mut self, line: String) {
        if self.callable_worker {
            let name = global_symbol_name(&line).expect("a site global is a definition");
            let name = name.trim_start_matches('@');
            if name.starts_with(crate::closure_births::BIRTH_TABLES) {
                self.birth_tables.push(name.to_string());
            }
        }
        self.globals.push(line);
    }

    /// Fail the build when two globals of this module share a name, or two
    /// sites an operand. Both are computed ([`crate::expr::FnCtx::site_global`],
    /// [`crate::expr::site_operands`]), so an equal pair would silently make two
    /// sites share their state. Run once, when the module's functions are
    /// lowered.
    pub(crate) fn check_sites(&self) -> anyhow::Result<()> {
        let mut defined = HashSet::with_capacity(self.globals.len());
        for line in self.globals.iter().filter(|line| !is_external_global(line)) {
            if let Some(name) = global_symbol_name(line)
                && !defined.insert(name)
            {
                anyhow::bail!("codegen defined the global {name} twice");
            }
        }
        let mut operands = HashSet::new();
        for function in &self.functions {
            for operand in crate::expr::site_operands(&self.symbol_prefix, function) {
                if !operands.insert(operand) {
                    anyhow::bail!(
                        "codegen gave two sites the operand {operand}, one of them in {}",
                        function.name
                    );
                }
            }
        }
        Ok(())
    }

    /// Give the global `name`, defined earlier with a zero initializer
    /// (`... global <ty> 0`), the constant `init` instead. Its linkage, TLS
    /// form and type stay as defined. Panics when no such definition exists:
    /// the caller decides the value of a global it defined itself.
    pub(crate) fn set_zero_global_initializer(&mut self, name: &str, init: &str) {
        let head = format!("@{name} = ");
        let line = self
            .globals
            .iter_mut()
            .find(|line| line.starts_with(&head))
            .unwrap_or_else(|| panic!("no global @{name} to initialize"));
        let stem = line
            .strip_suffix(" 0")
            .unwrap_or_else(|| panic!("global @{name} is not zero-initialized: {line}"))
            .to_string();
        *line = format!("{stem} {init}");
    }

    /// The position the next global line takes. With `insert_raw_global` a
    /// definition can precede globals that were pushed after this mark.
    pub(crate) fn global_mark(&self) -> usize {
        self.globals.len()
    }

    /// Put a definition at `mark`, ahead of every global pushed since. The
    /// globals print in this order, and an assembler resolves a linked-to
    /// (SHF_LINK_ORDER) symbol only once its definition has been seen.
    pub(crate) fn insert_raw_global(&mut self, mark: usize, line: String) {
        // Behind the accounted lines the insertion moves nothing it counts.
        if mark < self.externals_seen {
            self.note_external(&line);
            self.externals_seen += 1;
        }
        self.globals.insert(mark, line);
    }

    fn note_external(&mut self, line: &str) {
        if let Some((name, _)) = line
            .strip_prefix('@')
            .and_then(|rest| rest.split_once(" = external "))
        {
            self.external_names.insert(name.to_string());
        }
    }

    /// `false` only when no line of `globals` declares `name` as `external`.
    /// Lines are appended in many places and looked at once, here.
    fn may_be_declared_external(&mut self, name: &str) -> bool {
        for i in self.externals_seen..self.globals.len() {
            let line = std::mem::take(&mut self.globals[i]);
            self.note_external(&line);
            self.globals[i] = line;
        }
        self.externals_seen = self.globals.len();
        self.external_names.contains(name)
    }

    /// Declare an external global once: every key that names the same
    /// runtime symbol shares the one declaration (LLVM rejects a second).
    /// A name this module also defines keeps only its definition, in either
    /// order (a runtime atom that the program's own literals define as well).
    pub(crate) fn add_external_declaration(&mut self, line: String) {
        debug_assert!(is_external_global(&line), "{line}");
        let defined = global_symbol_name(&line).is_some_and(|name| {
            self.coalesced_definitions
                .contains_key(name.trim_start_matches('@'))
        });
        let known = global_symbol_name(&line)
            .is_some_and(|name| self.may_be_declared_external(name.trim_start_matches('@')));
        if !defined && !(known && self.globals.contains(&line)) {
            self.globals.push(line);
        }
    }

    /// Keep global `name` through the link (`@llvm.used`; on ELF its section
    /// is retained under `-z start-stop-gc`, which keeps no section only for
    /// the `__start_` bounds the runtime walks).
    pub(crate) fn add_used_global(&mut self, name: &str) {
        self.used_globals.insert(format!("@{name}"));
    }

    fn push_used<'a>(ir: &mut String, names: impl Iterator<Item = &'a String>) {
        let list: Vec<_> = names.map(|name| format!("ptr {name}")).collect();
        if !list.is_empty() {
            ir.push_str(&format!(
                "@llvm.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"\n",
                list.len(),
                list.join(", ")
            ));
        }
    }

    /// Fold the entire same-named weak data definition, including its section
    /// bytes. Mach-O already coalesces weak symbols at subsection boundaries;
    /// ELF, COFF and Wasm need a COMDAT: resolving weak symbol references
    /// alone leaves duplicate bytes in a mixed live section.
    pub(crate) fn add_coalesced_global(&mut self, name: &str, line: String) {
        let mark = self.global_mark();
        self.insert_coalesced_global(mark, name, line);
    }

    /// [`Self::add_coalesced_global`] in the COMDAT of coalesced global
    /// `leader` instead of its own: a cell tied to `leader` (`!associated`)
    /// is kept or discarded with it. In its own COMDAT a linker could keep
    /// one object's cell and another object's leader, and the cell's linked
    /// section would be gone (GNU ld: "sh_link ... points to discarded
    /// section"). Codegen units place the member with its leader.
    pub(crate) fn add_coalesced_global_in(&mut self, name: &str, line: String, leader: &str) {
        let mark = self.global_mark();
        self.insert_coalesced_global_in(mark, name, line, leader);
    }

    /// [`Self::add_coalesced_global`] at `mark` (see [`Self::insert_raw_global`]).
    /// A trailing `!associated` attachment stays last: the
    /// COMDAT goes before it.
    pub(crate) fn insert_coalesced_global(&mut self, mark: usize, name: &str, line: String) {
        self.insert_coalesced_global_in(mark, name, line, name);
    }

    fn insert_coalesced_global_in(
        &mut self,
        mark: usize,
        name: &str,
        mut line: String,
        leader: &str,
    ) {
        if let Some(defined) = self.coalesced_definitions.get(name) {
            assert_eq!(
                defined, &line,
                "coalesced global @{name} defined twice with different contents"
            );
            return;
        }
        self.coalesced_definitions
            .insert(name.to_string(), line.clone());
        let mut before = 0;
        if self.may_be_declared_external(name) {
            let declaration = format!("@{name} = external ");
            before = self.globals[..mark]
                .iter()
                .filter(|existing| existing.starts_with(&declaration))
                .count();
            self.globals
                .retain(|existing| !existing.starts_with(&declaration));
            self.externals_seen = self.globals.len();
        }
        if !self.target_triple.contains("apple") {
            if leader == name {
                self.comdat_globals.insert(format!("@{name}"));
            }
            let comdat = format!(", comdat(${leader})");
            // Only a trailing attachment: a literal initializer may spell
            // the same bytes, but never ends the line after its quote.
            let attachment = line
                .rfind(", !associated !{")
                .filter(|&at| line.ends_with('}') && !line[at..].contains('"'));
            match attachment {
                Some(at) => line.insert_str(at, &comdat),
                None => line.push_str(&comdat),
            }
        }
        self.insert_raw_global(mark - before, line);
    }

    fn push_global_definition(&self, ir: &mut String, line: &str) {
        if let Some((name, rhs)) = line.split_once(" = ")
            && self.comdat_globals.contains(name)
            && !rhs.starts_with("external ")
        {
            ir.push_str(&format!("${} = comdat any\n", &name[1..]));
            // Wasm section bounds do not keep otherwise-unreferenced
            // COMDAT atoms. Iteration is a real use; this directive marks
            // the resolved symbol live without adding linear-memory data.
            if self.target_triple.contains("wasm")
                && rhs
                    .split_once(", section \"")
                    .is_some_and(|(_, attrs)| attrs.starts_with("perry_atoms\""))
            {
                ir.push_str(&format!("module asm \".no_dead_strip {}\"\n", &name[1..]));
            }
            // COFF section bounds do not retain unreferenced COMDATs.
            // Atom iteration is a real use: retain one resolved symbol
            // with a linker directive, without adding runtime data.
            let image_atom = rhs.starts_with("weak_odr constant ")
                && rhs
                    .split_once(", section \"")
                    .is_some_and(|(_, attrs)| attrs.starts_with(".perryatm$m\""));
            if self.target_triple.contains("windows")
                && (rhs.starts_with("weak_odr global ") || image_atom)
            {
                ir.push_str(&format!(
                    concat!(
                        "module asm \".section .drectve,\\22yni\\22\\0A.ascii ",
                        "\\22 /INCLUDE:{}\\22\\0A.text\"\n"
                    ),
                    &name[1..]
                ));
            }
        }
        ir.push_str(line);
    }

    /// Add a string constant with a caller-controlled name. Used by the
    /// `StringPool` so that emission order matches the pool's interned
    /// indices and the bytes globals can be referenced by name from
    /// `__perry_init_strings`.
    ///
    /// `escaped_lit` is the full LLVM IR literal *including* the surrounding
    /// `c"…"` and the trailing `\00`. `total_bytes` is the array length
    /// (= byte_len + 1 for the null terminator).
    pub fn add_named_string_constant(&mut self, name: &str, total_bytes: usize, escaped_lit: &str) {
        self.string_constants.push(format!(
            "@{} = private unnamed_addr constant [{} x i8] {}",
            name, total_bytes, escaped_lit
        ));
    }

    /// Emit the module's one cold retained-source blob outside the ordinary
    /// literal pages. This is a byte blob, not a C string: every consumer
    /// carries an explicit byte length, so no terminator is emitted.
    pub fn add_retained_source_constant(&mut self, value: &str) -> (String, usize) {
        self.add_retained_source_bytes(value.as_bytes(), "")
    }

    pub fn add_compressed_retained_source_constant(&mut self, value: &[u8]) -> (String, usize) {
        self.add_retained_source_bytes(value, ".deflate")
    }

    fn add_retained_source_bytes(&mut self, value: &[u8], suffix: &str) -> (String, usize) {
        let name = if self.symbol_prefix.is_empty() {
            ".perry.retained_source".to_string()
        } else {
            format!("{}_.perry.retained_source", self.symbol_prefix)
        };
        let name = format!("{name}{suffix}");
        let bytes = value;
        let mut lit = String::with_capacity(bytes.len() + 8);
        lit.push_str("c\"");
        for &byte in bytes {
            if (32..127).contains(&byte) && byte != b'"' && byte != b'\\' {
                lit.push(byte as char);
            } else {
                lit.push('\\');
                lit.push_str(&format!("{byte:02X}"));
            }
        }
        lit.push('"');
        let section = linkage::retained_source_section(&self.target_triple);
        self.string_constants.push(format!(
            "@{name} = private constant [{} x i8] {lit}, section \"{section}\", align 1",
            bytes.len()
        ));
        (name, bytes.len())
    }

    /// Add a UTF-8 string constant to the module's constant pool, once per
    /// content. Returns
    /// `(global_name, byte_length)` — the byte length is what Perry passes as
    /// the `len` argument to `js_string_from_bytes`.
    ///
    /// The name is `@<prefix>_.str.N` once [`Self::set_symbol_prefix`] has
    /// run (bare `@.str.N` otherwise). The constant is `private` here, but
    /// codegen-unit splitting promotes it to a link-visible symbol, so the
    /// name must already be unique across the whole program — see the
    /// `symbol_prefix` field.
    pub fn add_string_constant(&mut self, value: &str) -> (String, usize) {
        let bytes = value.as_bytes();
        let len = bytes.len();
        let (name, new) = self.literal_name(value, crate::strings::fnv1a(bytes));
        if !new {
            return (name, len);
        }
        let array_type = format!("[{} x i8]", len + 1);

        // Encode as an LLVM IR C-style string: printable ASCII pass through,
        // everything else becomes `\xx` hex escapes. Then append `\00` for
        // the C null terminator.
        let mut lit = String::with_capacity(len + 8);
        lit.push_str("c\"");
        for &b in bytes {
            if (32..127).contains(&b) && b != b'"' && b != b'\\' {
                lit.push(b as char);
            } else {
                lit.push('\\');
                lit.push_str(&format!("{:02X}", b));
            }
        }
        lit.push_str("\\00\"");

        self.string_constants.push(format!(
            "@{} = private unnamed_addr constant {} {}",
            name, array_type, lit
        ));
        (name, len)
    }

    /// The name of the literal `value`, and whether this call made it. Equal
    /// contents have one name, and the content alone chooses it
    /// ([`crate::strings::ContentNames`]).
    pub(crate) fn literal_name(&mut self, value: &str, content_hash: u64) -> (String, bool) {
        if let Some(name) = self.literal_names.get(value) {
            return (name.clone(), false);
        }
        let content = self.literal_name_digits.name(content_hash);
        let name = if self.symbol_prefix.is_empty() {
            format!(".str.{content}")
        } else {
            format!("{}_.str.{content}", self.symbol_prefix)
        };
        self.literal_names.insert(value.to_string(), name.clone());
        (name, true)
    }

    /// Functions to emit, each symbol AT MOST ONCE (first occurrence wins).
    ///
    /// Minified bundles can contain two distinct classes that sanitize to the
    /// same name (e.g. two classes `j`), producing colliding mangled method
    /// symbols (`perry_method_..._j__getElementsByTagName` defined twice). LLVM
    /// rejects the redefinition. Emitting each symbol once lets the module
    /// compile; calls to the duplicate resolve to the first definition (a
    /// dispatch ambiguity limited to genuinely name-colliding members — proper
    /// disambiguation by class id is a separate concern). Shared by [`to_ir`]
    /// and [`render_codegen_units`] so both paths agree on the symbol set.
    pub(crate) fn deduped_function_refs(&self) -> Vec<&LlFunction> {
        let mut seen: HashSet<&str> = HashSet::with_capacity(self.functions.len());
        self.functions
            .iter()
            .filter(|f| seen.insert(f.name.as_str()))
            .collect()
    }

    /// The module *skeleton*: everything [`to_ir`] emits EXCEPT function
    /// definitions — header, string constants, globals, declarations,
    /// attribute groups and metadata. Locally-defined functions are emitted
    /// as declarations so globals with relative function references resolve
    /// when the skeleton is parsed on its own.
    ///
    /// This is the only text the native construction path
    /// (`PERRY_LLVM_INPROCESS=native`) still parses: a few KB of module
    /// scaffolding, while every function body is built in memory. It must
    /// stay in lockstep with [`to_ir`] — both are thin loops over the same
    /// fields, and `native_emit`'s differential mode diffs the two paths'
    /// printed modules to catch drift.
    #[cfg(feature = "llvm-inprocess")]
    pub(crate) fn skeleton_ir(&self) -> String {
        let mut ir = String::new();
        ir.push_str("; Generated by perry-codegen\n");
        ir.push_str(&format!("source_filename = \"{MODULE_SOURCE_NAME}\"\n"));
        ir.push_str(&format!("target triple = \"{}\"\n\n", self.target_triple));
        if crate::codegen::helpers::native_stack_roots_enabled()
            && self.target_triple.contains("apple")
        {
            ir.push_str("module asm \".no_dead_strip __LLVM_StackMaps\"\n\n");
        }
        self.push_module_asm(&mut ir);
        for sc in &self.string_constants {
            ir.push_str(sc);
            ir.push('\n');
        }
        ir.push('\n');
        for g in &self.globals {
            self.push_global_definition(&mut ir, g);
            ir.push('\n');
        }
        crate::fn_record::push_compiler_used(&mut ir, self.globals.iter().map(String::as_str));
        Self::push_used(&mut ir, self.used_globals.iter());
        ir.push('\n');
        let funcs = self.deduped_function_refs();
        let defined: HashSet<&str> = funcs.iter().map(|f| f.name.as_str()).collect();
        for (name, decl) in self.declaration_lines() {
            if defined.contains(name) {
                continue;
            }
            ir.push_str(decl);
            ir.push('\n');
        }
        if crate::codegen::helpers::native_stack_roots_enabled() {
            push_statepoint_declarations(&mut ir);
        }
        for f in funcs {
            ir.push_str(&declare_line_for(f));
            ir.push('\n');
        }
        ir.push('\n');
        self.push_metadata(&mut ir);
        ir
    }

    /// Serialize the module to a complete `.ll` file.
    pub fn to_ir(&self) -> String {
        let mut ir = String::new();
        ir.push_str("; Generated by perry-codegen\n");
        ir.push_str(&format!("source_filename = \"{MODULE_SOURCE_NAME}\"\n"));
        ir.push_str(&format!("target triple = \"{}\"\n\n", self.target_triple));
        if crate::codegen::helpers::native_stack_roots_enabled()
            && self.target_triple.contains("apple")
        {
            // LLVM emits one local `__LLVM_StackMaps` atom per object. Perry's
            // normal `-dead_strip` link otherwise discards those unreferenced
            // atoms. This Mach-O directive marks each local atom live without
            // globalizing the repeated symbol (which would collide across
            // codegen units).
            ir.push_str("module asm \".no_dead_strip __LLVM_StackMaps\"\n\n");
        }
        self.push_module_asm(&mut ir);

        for sc in &self.string_constants {
            ir.push_str(sc);
            ir.push('\n');
        }
        ir.push('\n');

        for g in &self.globals {
            self.push_global_definition(&mut ir, g);
            ir.push('\n');
        }
        crate::fn_record::push_compiler_used(&mut ir, self.globals.iter().map(String::as_str));
        Self::push_used(&mut ir, self.used_globals.iter());
        ir.push('\n');

        let funcs = self.deduped_function_refs();
        let gc_leaf_callees = if crate::codegen::helpers::native_stack_roots_enabled() {
            crate::gc_call_effects::transitive_leaf_functions(&self.gc_effects(), &funcs)
        } else {
            HashSet::new()
        };

        let declares_at = ir.len();
        if crate::codegen::helpers::native_stack_roots_enabled() {
            push_statepoint_declarations(&mut ir);
        }
        ir.push('\n');

        for func in &funcs {
            ir.push_str(&func.to_ir_with_gc_leaf_callees(&gc_leaf_callees));
            ir.push('\n');
        }

        self.push_metadata(&mut ir);

        let mut referenced = HashSet::new();
        collect_symbol_refs(&ir, &mut referenced);
        ir.insert_str(declares_at, &self.referenced_declares(&referenced, &funcs));

        ir
    }

    /// The `declare` lines of a module rendered as one unit: the names its text
    /// refers to, as in [`Self::codegen_unit_parts`]. The whole list (~4,600
    /// runtime functions) would be parsed by LLVM in every module. A name
    /// `define`d here is left out, since LLVM rejects declare+define.
    fn referenced_declares(&self, referenced: &HashSet<String>, funcs: &[&LlFunction]) -> String {
        let defined: HashSet<&str> = funcs.iter().map(|f| f.name.as_str()).collect();
        let mut declares = String::new();
        let mut push = |name: &str, decl: &str| {
            if !defined.contains(name) {
                declares.push_str(decl);
                declares.push('\n');
            }
        };
        // The runtime's in table order, found from the names the text holds.
        let mut runtime: Vec<usize> = referenced
            .iter()
            .filter_map(|symbol| {
                self.runtime_declarations
                    .position(symbol.strip_prefix('@')?)
            })
            .collect();
        runtime.sort_unstable();
        for i in runtime {
            let (name, decl) = &self.runtime_declarations.lines[i];
            push(name, decl);
        }
        for (name, decl) in &self.declarations {
            if referenced.contains(&format!("@{name}")) {
                push(name, decl);
            }
        }
        declares
    }

    /// Emit the `!0`/buffer-alias metadata tail. Factored out of [`to_ir`]
    /// so each codegen unit can replicate the same metadata (so `!N`
    /// references resolve in every unit).
    fn push_metadata(&self, ir: &mut String) {
        // Issue #52: `!0 = !{}` referenced by `!invariant.load !0`, plus the
        // buffer alias-scope metadata. LICM/GVN hoist invariant loads out of
        // loops only with these present.
        ir.push_str("\n!0 = !{}\n");
        for ml in &self.metadata_lines {
            ir.push_str(ml);
            ir.push('\n');
        }
    }

    /// Emit only metadata nodes reachable from one codegen unit's function
    /// bodies. Buffer alias metadata is numbered module-wide; replicating its
    /// complete table into every unit gave full Claude a ~15 MiB per-unit floor
    /// and duplicated gigabytes of parse input. References between metadata
    /// nodes are closed transitively (scope lists -> scopes -> domain), while
    /// preserving original definition order for deterministic output.
    fn push_referenced_metadata_ids(&self, ir: &mut String, mut needed: HashSet<u32>) {
        ir.push_str("\n!0 = !{}\n");
        needed.remove(&0);
        // Named module metadata is shared by every unit. Its numbered
        // operands must survive the same transitive closure as body refs.
        for line in &self.metadata_lines {
            if metadata_definition_id(line).is_none() {
                collect_metadata_refs(line, &mut needed);
            }
        }
        let mut by_id: HashMap<u32, &str> = HashMap::with_capacity(self.metadata_lines.len());
        for line in &self.metadata_lines {
            if let Some(id) = metadata_definition_id(line) {
                by_id.insert(id, line);
            }
        }
        let mut work: Vec<u32> = needed.iter().copied().collect();
        while let Some(id) = work.pop() {
            let Some(line) = by_id.get(&id) else { continue };
            let mut refs = HashSet::new();
            collect_metadata_refs(line, &mut refs);
            for referenced in refs {
                if referenced != id && referenced != 0 && needed.insert(referenced) {
                    work.push(referenced);
                }
            }
        }
        for line in &self.metadata_lines {
            if metadata_definition_id(line).is_none_or(|id| needed.contains(&id)) {
                ir.push_str(line);
                ir.push('\n');
            }
        }
    }

    /// Render on demand from owned parts, releasing each function graph as
    /// its text enters the bounded LLVM work queue.
    pub(crate) fn into_codegen_unit_texts(
        self,
        n: usize,
    ) -> Box<dyn ExactSizeIterator<Item = String>> {
        if n <= 1 || self.functions.len() <= 1 {
            return Box::new(std::iter::once(self.to_ir()));
        }
        let parts = self.into_codegen_unit_parts_with(
            n,
            crate::workers::unit_workers(),
            |function, _, _| function,
        );
        Box::new(parts.into_iter().map(OwnedCodegenUnitPart::into_text))
    }

    /// Render this module as `n` independent codegen-unit `.ll` texts (#5391).
    ///
    /// Each unit is independently compilable by `clang -c`, so peak compiler
    /// memory is bounded to ~1/n of the whole module — the structural fix for
    /// the single giant translation unit that makes clang OOM on large bundles.
    ///
    /// The functions are split into `n` contiguous buckets. Every unit carries:
    ///   * the string constants + globals it references, with local-linkage
    ///     and bare external DEFINITIONS promoted to `linkonce_odr` when more
    ///     than one unit defines them (the linker keeps one copy) and left in
    ///     their original linkage otherwise (#9610). Globals are a tiny
    ///     fraction of a large module's IR, so the duplication is cheap;
    ///     `external` *declarations* are replicated as-is;
    ///   * the module's external `declare`s plus a synthesized `declare` for
    ///     every locally-defined function the unit does NOT itself define, so
    ///     cross-unit calls resolve at link time (deduped by name, local
    ///     definitions supply the authoritative signature);
    ///   * each function rendered with external linkage forced (the lone
    ///     `internal` init/wrapper is promoted so cross-unit calls bind);
    ///   * the shared attribute groups + metadata (so `#N`/`!N` refs resolve).
    ///
    /// `n <= 1` (or a single-function module) returns a single part whose
    /// `funcs` are all functions (callers use the whole-module path). The
    /// text caller compiles each rendered part and combines them (`ld -r`)
    /// into one object, keeping `compile_module`'s single-object API.
    pub(crate) fn codegen_unit_parts(&self, n: usize) -> Vec<CodegenUnitPart<'_>> {
        let funcs = self.deduped_function_refs();
        if n <= 1 || funcs.len() <= 1 {
            let gc_leaf_callees =
                Arc::new(if crate::codegen::helpers::native_stack_roots_enabled() {
                    crate::gc_call_effects::transitive_leaf_functions(&self.gc_effects(), &funcs)
                } else {
                    HashSet::new()
                });
            return vec![CodegenUnitPart {
                pre: String::new(),
                post: String::new(),
                funcs,
                copies: Vec::new(),
                gc_leaf_callees,
            }];
        }
        self.layout_codegen_units(
            funcs,
            n,
            crate::workers::unit_workers(),
            |f, _text, _bytes| f,
            |part| part,
        )
    }

    /// Consuming twin of [`Self::codegen_unit_parts`] for the native LLVM API
    /// path, for `n > 1` and more than one function. The layout is the same;
    /// each function moves out of the module and is handed to `freeze`, in
    /// unit order, together with its final text and estimated IR size, the
    /// moment the layout's reference scan has rendered it. That one rendering
    /// is all the native path needs from a function: `freeze` turns it into
    /// the worker payload and the function's lowering-owned graph is released
    /// right there, so the module is rendered once rather than once for the
    /// scan and again per unit, and the payload replaces the graph instead of
    /// accumulating beside it.
    pub(crate) fn into_codegen_unit_parts_with<T>(
        mut self,
        n: usize,
        workers: usize,
        freeze: impl FnMut(LlFunction, &str, usize) -> T,
    ) -> Vec<OwnedCodegenUnitPart<T>> {
        let mut seen: HashSet<String> = HashSet::with_capacity(self.functions.len());
        let funcs: Vec<LlFunction> = std::mem::take(&mut self.functions)
            .into_iter()
            .filter(|function| seen.insert(function.name.clone()))
            .collect();
        self.layout_codegen_units(funcs, n, workers, freeze, |part| part)
    }

    /// The unit layout both unit backends share (`codegen_unit_parts`,
    /// `into_codegen_unit_parts_with`): bucket the deduplicated `funcs`, scan
    /// each function's final text for the globals, declarations and metadata
    /// its unit needs, and assemble each unit's `pre`/`post`. `visit` receives
    /// every function once, in unit order, with the text the scan read.
    /// `workers` bounds the threads that finish the rendered texts.
    ///
    /// The scan reads `to_ir_with_gc_leaf_callees` — the exact text a unit
    /// compiles. It names the same symbols and metadata as the forced-external
    /// rendering: forcing external linkage only drops a `define` linkage word,
    /// and the leaf annotation only appends a `"gc-leaf-function"` attribute.
    fn layout_codegen_units<F, T, U>(
        &self,
        funcs: Vec<F>,
        n: usize,
        workers: usize,
        mut visit: impl FnMut(F, &str, usize) -> T,
        mut pack: impl FnMut(OwnedCodegenUnitPart<T>) -> U,
    ) -> Vec<U>
    where
        F: std::borrow::Borrow<LlFunction>,
    {
        let gc_leaf_callees = {
            let refs: Vec<&LlFunction> = funcs.iter().map(|f| f.borrow()).collect();
            Arc::new(if crate::codegen::helpers::native_stack_roots_enabled() {
                crate::gc_call_effects::transitive_leaf_functions(&self.gc_effects(), &refs)
            } else {
                HashSet::new()
            })
        };
        let n = n.min(funcs.len());
        // Which unit each function compiles in: `module/unit_locality.rs`.
        let sizes: Vec<usize> = funcs
            .iter()
            .map(|f| f.borrow().estimated_ir_bytes())
            .collect();
        let buckets = {
            let refs: Vec<&LlFunction> = funcs.iter().map(|f| f.borrow()).collect();
            unit_graph::assign_units(&self.symbol_prefix, &refs, &sizes, n)
        };
        let bucket_names: Vec<Vec<String>> = buckets
            .iter()
            .map(|bucket| {
                bucket
                    .iter()
                    .map(|&i| funcs[i].borrow().name.clone())
                    .collect()
            })
            .collect();

        // Definitions are carried in their ORIGINAL linkage here; the
        // duplicate-safe promotion below is applied per unit, and only to the
        // globals that more than one unit actually defines (#9610).
        let shared_strings: Vec<String> = self.string_constants.clone();
        let shared_globals: Vec<String> = self.globals.clone();

        // name -> declare line. Start with module declarations (runtime, FFI,
        // cross-module), then replace any entry that is also defined locally
        // with a declaration synthesized from that definition. Import metadata
        // can contain an earlier, less precise signature; the definition is what
        // the whole-module renderer and LLVM see, so split units must agree with
        // it too. Deduped by name so no unit emits a duplicate declaration.
        // BTreeMap keeps unit output deterministic. The runtime's own table is
        // consulted after this map, so an entry here replaces its line.
        let mut decl_by_name: BTreeMap<String, String> = BTreeMap::new();
        for (name, decl) in &self.declarations {
            decl_by_name.insert(name.clone(), decl.clone());
        }
        for f in &funcs {
            let f = f.borrow();
            decl_by_name.insert(f.name.clone(), declare_line_for(f));
        }
        // #10399: the comment above promises this for anything "defined
        // locally", but only functions got it. A GLOBAL this module defines
        // can also sit in `self.declarations` as an `external` line (import
        // metadata declares a class-keys / ShapeId / module-value slot before
        // the defining pass runs). The stale entry then wins in every unit
        // that does not define the global.
        //
        // That was harmless while every global was non-TLS. It is not
        // harmless now: when the definition is `thread_local` and the stale
        // declaration is not, `ld -r` rejects the module with
        //   "TLS definition in <unit>.o section .tbss mismatches
        //    non-TLS reference in <other unit>.o"
        // which is how three prettier plugins stopped compiling. Synthesize
        // the declaration from the definition, exactly as the function arm
        // does, so the two always agree.
        for def in shared_strings.iter().chain(&shared_globals) {
            if is_external_global(def) {
                continue;
            }
            let Some(sym) = global_symbol_name(def) else {
                continue;
            };
            let name = sym.trim_start_matches('@');
            let Some(decl) = external_decl_for_global(def) else {
                continue;
            };
            if let Some(slot) = decl_by_name.get_mut(name) {
                *slot = decl;
            } else if self.runtime_declarations.position(name).is_some() {
                decl_by_name.insert(name.to_string(), decl);
            }
        }

        // #7174 (real-app scaling): scan each bucket's functions first, then
        // give every global/string exactly ONE defining unit and hand the rest
        // an `external` declaration. Replicating all definitions into every
        // unit made per-unit IR grow with unit COUNT — on the 13 MB Claude Code
        // bundle that meant ~400 MB units and `clang: translation unit is too
        // large ... ran out of source locations`, no matter how finely it was
        // split. Definitions are already `linkonce_odr` (visible), so an
        // external declaration resolves to the same symbol at link time.
        // Scan one function at a time and discard its text immediately. The
        // native API path needs only these reference sets, not a retained
        // module-scale `.ll` duplicate beside the lowering-owned IR graph.
        let mut bucket_refs: Vec<HashSet<String>> =
            (0..buckets.len()).map(|_| HashSet::new()).collect();
        let mut bucket_metadata_refs: Vec<HashSet<u32>> =
            (0..buckets.len()).map(|_| HashSet::new()).collect();
        //
        // Each unit's functions are rendered on this thread (the function
        // graph is not shareable), their whole-function text passes run on
        // the unit workers (`TextFinish` is a function of the text alone),
        // and the finished texts are scanned and handed to `visit` in unit
        // order — so the result does not depend on the worker count.
        // Direct calls into another unit: the callee's text also goes to the
        // caller's unit as an `available_externally` body (`inline_copies.rs`).
        let copy_units = {
            let refs: Vec<&LlFunction> = funcs.iter().map(|f| f.borrow()).collect();
            inline_copies::inline_copy_units(
                &refs,
                &buckets,
                &gc_leaf_callees,
                crate::codegen::helpers::native_stack_roots_enabled(),
            )
        };
        let mut unit_copies: Vec<Vec<UnitCopy>> = (0..buckets.len()).map(|_| Vec::new()).collect();
        let mut slots: Vec<Option<F>> = funcs.into_iter().map(Some).collect();
        let mut bucket_items: Vec<Vec<T>> = Vec::with_capacity(buckets.len());
        for (bi, bucket) in buckets.iter().enumerate() {
            let mut owned: Vec<F> = Vec::with_capacity(bucket.len());
            let mut pending: Vec<(String, crate::function::TextFinish)> =
                Vec::with_capacity(bucket.len());
            for &i in bucket {
                let func = slots[i].take().expect("each function belongs to one unit");
                let function = func.borrow();
                pending.push((
                    function.render_unfinished(),
                    function.text_finish(&gc_leaf_callees),
                ));
                owned.push(func);
            }
            let texts = finish_texts(pending, &gc_leaf_callees, workers);
            let mut items = Vec::with_capacity(bucket.len());
            for ((func, text), &i) in owned.into_iter().zip(texts).zip(bucket) {
                collect_symbol_refs(&text, &mut bucket_refs[bi]);
                collect_metadata_refs(&text, &mut bucket_metadata_refs[bi]);
                if !copy_units[i].is_empty() {
                    let function = func.borrow();
                    if let Some(copy) = inline_copies::available_externally_text(function, &text) {
                        for &u in &copy_units[i] {
                            collect_symbol_refs(&copy, &mut bucket_refs[u]);
                            collect_metadata_refs(&copy, &mut bucket_metadata_refs[u]);
                            unit_copies[u].push(UnitCopy {
                                name: function.name.clone(),
                                declaration: declare_line_for(function),
                                text: copy.clone(),
                            });
                        }
                    }
                }
                items.push(visit(func, &text, sizes[i]));
            }
            bucket_items.push(items);
        }

        // A global is emitted into every unit that REFERENCES it — normally
        // exactly one, and `linkonce_odr` lets the linker fold the rare
        // multi-unit case (only that case: see `defining_unit_count` below).
        // Definition-in-one-unit + `external` elsewhere was tried first and is
        // subtly wrong under `-dead_strip`: the sole definition can be
        // discarded with its unit's atoms while a live reference survives in
        // another object.
        let all_globals: Vec<&String> =
            shared_strings.iter().chain(shared_globals.iter()).collect();
        // Globals reference OTHER globals in their initializers (a string
        // header pointing at its `.bytes` payload, a closure record naming its
        // thunk). Function-text references alone therefore under-approximate
        // what a unit needs — the first cut emitted `@....str.N.bytes` nowhere
        // and clang rejected the unit with "use of undefined value". Close the
        // reference set transitively per unit before deciding what to emit.
        let global_index: std::collections::HashMap<&str, usize> = all_globals
            .iter()
            .enumerate()
            .filter_map(|(i, def)| global_symbol_name(def).map(|nm| (nm, i)))
            .collect();
        let global_refs: Vec<HashSet<String>> = all_globals
            .iter()
            .map(|def| {
                let mut refs = HashSet::new();
                collect_symbol_refs(def, &mut refs);
                refs
            })
            .collect();
        let needs = |refs: &HashSet<String>, expands: &dyn Fn(usize) -> bool| {
            let mut need: HashSet<usize> = refs
                .iter()
                .filter_map(|nm| global_index.get(nm.as_str()).copied())
                .collect();
            let mut work: Vec<usize> = need.iter().copied().collect();
            while let Some(gi) = work.pop() {
                if !expands(gi) {
                    continue;
                }
                for nm in &global_refs[gi] {
                    if let Some(&next) = global_index.get(nm.as_str())
                        && need.insert(next)
                    {
                        work.push(next);
                    }
                }
            }
            need
        };
        let mut bucket_needs: Vec<HashSet<usize>> = bucket_refs
            .iter()
            .map(|refs| needs(refs, &|_| true))
            .collect();
        // COFF cannot safely fold every generated COMDAT here: globals whose
        // initializers name unit-local functions can acquire conflicting weak
        // associative targets (LNK1227). Give each global one owner and use
        // external declarations in other consumers. Mach-O retains the
        // replicated policy required by `-dead_strip`.
        let mut global_owners: Vec<usize> = (0..all_globals.len())
            .map(|gi| {
                bucket_needs
                    .iter()
                    .position(|need| need.contains(&gi))
                    .unwrap_or(0)
            })
            .collect();
        let replicate_globals = self.target_triple.contains("apple");
        // An alias must name a definition in its own object, so its owner
        // follows the aliasee. This applies to Mach-O too: LLVM emits hidden
        // offset aliases as strong symbols even with linkonce_odr linkage;
        // replicating them makes ld -r reject duplicate .fnname symbols.
        // Other units declare the alias; the aliasee may still be replicated
        // under Mach-O's dead-strip policy.
        let mut is_alias = vec![false; all_globals.len()];
        for gi in 0..all_globals.len() {
            if let Some(aliasee) = alias_target(all_globals[gi]) {
                is_alias[gi] = true;
                if let Some(&ai) = global_index.get(aliasee) {
                    global_owners[gi] = global_owners[ai];
                }
            }
        }
        // A unit that only declares an alias does not need what the alias
        // stands for: of the module's retained source text, such a unit holds
        // the symbols it names and neither the text nor a declaration of it.
        if is_alias.contains(&true) {
            for (bi, refs) in bucket_refs.iter().enumerate() {
                if bucket_needs[bi]
                    .iter()
                    .any(|&gi| is_alias[gi] && global_owners[gi] != bi)
                {
                    bucket_needs[bi] = needs(refs, &|gi| !is_alias[gi] || global_owners[gi] == bi);
                }
            }
        }
        // A global in another global's COMDAT
        // (`LlModule::add_coalesced_global_in`) is one group with it: both
        // must be in one object, or each object would hold a different group
        // of the same name and the linker would keep only one of them.
        for gi in 0..all_globals.len() {
            if let Some(leader) = comdat_leader(all_globals[gi])
                && let Some(&li) = global_index.get(leader.as_str())
            {
                global_owners[gi] = global_owners[li];
            }
        }
        // A function record (`crate::fn_record`) is tied to its body's own
        // section, which exists only in the body's object: it is owned by the
        // body's unit, and what it names (the body's info) is needed there.
        let body_unit: HashMap<&str, usize> = bucket_names
            .iter()
            .enumerate()
            .flat_map(|(bi, names)| names.iter().map(move |n| (n.as_str(), bi)))
            .collect();
        for gi in 0..all_globals.len() {
            let Some(&bi) =
                crate::fn_record::record_body(all_globals[gi]).and_then(|body| body_unit.get(body))
            else {
                continue;
            };
            global_owners[gi] = bi;
            let mut work = vec![gi];
            bucket_needs[bi].insert(gi);
            while let Some(gj) = work.pop() {
                for nm in &global_refs[gj] {
                    if let Some(&next) = global_index.get(nm.as_str())
                        && bucket_needs[bi].insert(next)
                    {
                        work.push(next);
                    }
                }
            }
        }
        // #10152: otherwise-unreferenced globals are retained in unit 0, but
        // their initializers were absent from the function-rooted closure
        // above. An orphaned string dispatch descriptor can still name bytes
        // owned by another unit. Close those retained roots too, AFTER choosing
        // owners so ELF/COFF keep existing definitions and only add declares;
        // Mach-O's replication counts below include the added dependencies.
        let mut work: Vec<usize> = global_owners
            .iter()
            .enumerate()
            .filter_map(|(gi, &owner)| (owner == 0 && bucket_needs[0].insert(gi)).then_some(gi))
            .collect();
        while let Some(gi) = work.pop() {
            for nm in &global_refs[gi] {
                if let Some(&next) = global_index.get(nm.as_str())
                    && bucket_needs[0].insert(next)
                {
                    work.push(next);
                }
            }
        }
        // #9610: how many units end up DEFINING each global. Under the
        // replicated (Mach-O) policy that is one unit per referencing bucket;
        // the owner fallback keeps unreferenced globals at one. Only the
        // globals a link would see twice need `linkonce_odr` to fold, and
        // linkage is not free: LLVM's Mach-O section picker sends every
        // weak-for-linker global to the coalesced *data* section, so a
        // `zeroinitializer` global promoted for no reason leaves
        // `__DATA,__bss` (zerofill, no file bytes) for file-backed
        // `__DATA,__data`. Per-site inline caches are `[12 x i64]
        // zeroinitializer` referenced by exactly one function each — 25.16 MB
        // of literal zeros in the Claude Code binary's `__data`, 8.2% of the
        // file, purely from the promotion. Only LOCAL-linkage definitions skip
        // it (`has_local_linkage`) — that covers every generated cache and
        // table. An EXTERNAL definition keeps its cross-module coalescing, as
        // `weak_odr` rather than `linkonce_odr`: both fold same-named copies,
        // but `linkonce_odr` is discardable, and LLVM drops a sole definition
        // that nothing in its own unit uses even when another object of the
        // link names it (a ConstFn body's `$info`, referenced only by the
        // static shape-seed object, vanished from the binary that way).
        let mut defining_unit_count: Vec<usize> = vec![0; all_globals.len()];
        if replicate_globals {
            for need in &bucket_needs {
                for &gi in need {
                    if !is_alias[gi] {
                        defining_unit_count[gi] += 1;
                    }
                }
            }
        }
        for count in &mut defining_unit_count {
            *count = (*count).max(1);
        }

        let unit_posts: Vec<String> = bucket_metadata_refs
            .into_iter()
            .map(|metadata_refs| {
                let mut post = String::new();
                self.push_referenced_metadata_ids(&mut post, metadata_refs);
                post
            })
            .collect();

        let mut parts = Vec::with_capacity(buckets.len());
        for ((bi, items), copies) in bucket_items.into_iter().enumerate().zip(unit_copies) {
            let mut defined: HashSet<&str> = bucket_names[bi].iter().map(String::as_str).collect();
            defined.extend(copies.iter().map(|c| c.name.as_str()));
            let mut pre = String::new();
            pre.push_str("; Generated by perry-codegen (codegen unit)\n");
            pre.push_str(&format!("source_filename = \"{MODULE_SOURCE_NAME}\"\n"));
            pre.push_str(&format!("target triple = \"{}\"\n\n", self.target_triple));
            if crate::codegen::helpers::native_stack_roots_enabled()
                && self.target_triple.contains("apple")
            {
                pre.push_str("module asm \".no_dead_strip __LLVM_StackMaps\"\n\n");
            }
            if bi == 0 {
                self.push_module_asm(&mut pre);
            }

            let mut unit_records: Vec<&str> = Vec::new();
            for (gi, def) in all_globals.iter().enumerate() {
                let referenced = bucket_needs[bi].contains(&gi);
                // Unreferenced globals (anchors, `llvm.*`, appending lists)
                // keep a home in unit 0 so nothing is lost.
                let owns = global_owners[gi] == bi;
                let replicated = replicate_globals && !is_alias[gi];
                if crate::fn_record::record_body(def).is_some() {
                    // Exactly as written, in its body's unit only: nothing
                    // else names a record.
                    if owns {
                        self.push_global_definition(&mut pre, def);
                        pre.push('\n');
                        unit_records.push(def);
                    }
                    continue;
                }
                if (replicated && referenced) || owns {
                    if replicated {
                        if !has_local_linkage(def) {
                            // External: another object may name it, so it must
                            // coalesce without ever being discarded.
                            self.push_global_definition(
                                &mut pre,
                                &promote_external_global_for_units(def),
                            );
                        } else if defining_unit_count[gi] > 1 {
                            self.push_global_definition(&mut pre, &promote_global_for_units(def));
                        } else {
                            self.push_global_definition(&mut pre, def);
                        }
                    } else {
                        self.push_global_definition(&mut pre, &make_unique_owner_global(def));
                    }
                    pre.push('\n');
                } else if referenced && crate::verify_facts::is_diagnostic_literal(def) {
                    // A check-mode diagnostic literal is read by
                    // `inprocess/verify_facts_copies.rs` after LLVM inlined:
                    // it must be a definition in every unit whose code names
                    // it (an `available_externally` copy of a body from
                    // another unit does), not an external declaration.
                    self.push_global_definition(&mut pre, def);
                    pre.push('\n');
                } else if referenced {
                    let decl = external_decl_for_global(def).unwrap_or_else(|| {
                        panic!("cannot form external declaration for generated global: {def}")
                    });
                    pre.push_str(&decl);
                    pre.push('\n');
                }
            }
            crate::fn_record::push_compiler_used(&mut pre, unit_records.into_iter());
            // Section iteration retains each global in its owning object.
            Self::push_used(
                &mut pre,
                self.used_globals
                    .iter()
                    .filter(|name| global_owners[global_index[name.as_str()]] == bi),
            );
            pre.push('\n');

            // Declares for everything this unit REFERENCES but does not
            // define. Emitting the whole module's declaration list into every
            // unit left a per-unit floor that splitting cannot reduce: a
            // 24-function benchmark carried 2,972 declares (149 KB) per unit,
            // and the 13 MB Claude Code bundle carried ~16,700 — which is how
            // units stayed above a gigabyte and hit clang's 2^31 source-location
            // ceiling ("translation unit is too large ... ran out of source
            // locations") regardless of unit count. Referenced names include
            // those reached through the initializers of the globals this unit
            // emits, so the closure computed above feeds this filter too.
            // `collect_symbol_refs` yields `@name`; `decl_by_name` is keyed on
            // the bare name, so strip the sigil or nothing ever matches.
            // Sorted: the declarations print by name.
            let mut needed: BTreeSet<&str> = bucket_refs[bi]
                .iter()
                .map(|nm| nm.trim_start_matches('@'))
                .collect();
            for (gi, refs) in global_refs.iter().enumerate() {
                let referenced = bucket_needs[bi].contains(&gi);
                let owns = global_owners[gi] == bi;
                // Include references from every global whose initializer is
                // actually emitted in this unit. Unit 0 owns otherwise-dead
                // anchor globals, including static ClosureHeaders that name
                // an `__perry_wrap_extern_*` function. Those globals are not
                // in `bucket_needs` (no function references them), but their
                // initializer still requires a cross-unit function declare.
                // Merely external declarations in non-owning COFF units have
                // no initializer, so they contribute no symbol references.
                let emits_definition = (replicate_globals && referenced && !is_alias[gi]) || owns;
                if !emits_definition {
                    continue;
                }
                for nm in refs {
                    needed.insert(nm.trim_start_matches('@'));
                }
            }
            for name in needed {
                let Some(decl) = decl_by_name
                    .get(name)
                    .map(String::as_str)
                    .or_else(|| self.runtime_declarations.line(name))
                else {
                    continue;
                };
                if defined.contains(name) || global_index.contains_key(format!("@{name}").as_str())
                {
                    continue;
                }
                pre.push_str(decl);
                pre.push('\n');
            }
            if crate::codegen::helpers::native_stack_roots_enabled() {
                push_statepoint_declarations(&mut pre);
            }
            pre.push('\n');

            parts.push(pack(OwnedCodegenUnitPart {
                pre,
                post: unit_posts[bi].clone(),
                funcs: items,
                copies,
                gc_leaf_callees: Arc::clone(&gc_leaf_callees),
            }));
        }
        parts
    }

    /// Render this module as `n` independent codegen-unit `.ll` texts (#5391).
    /// Thin text renderer over [`codegen_unit_parts`]; the native construction
    /// path consumes the parts directly.
    pub fn render_codegen_units(&self, n: usize) -> Vec<String> {
        let parts = self.codegen_unit_parts(n);
        if parts.len() == 1 {
            return vec![self.to_ir()];
        }
        parts
            .into_iter()
            .map(OwnedCodegenUnitPart::into_text)
            .collect()
    }
}

/// Apply each function's [`crate::function::TextFinish`] to its rendered text
/// on up to `workers` threads. The result is in input order whatever the
/// worker count, and identical to finishing each text on the calling thread.
fn finish_texts(
    pending: Vec<(String, crate::function::TextFinish)>,
    gc_leaf_callees: &HashSet<String>,
    workers: usize,
) -> Vec<String> {
    let workers = workers.min(pending.len());
    if workers <= 1 {
        return pending
            .into_iter()
            .map(|(text, finish)| finish.apply(text, gc_leaf_callees))
            .collect();
    }
    let total = pending.len();
    let queue: Vec<std::sync::Mutex<Option<(String, crate::function::TextFinish)>>> = pending
        .into_iter()
        .map(|item| std::sync::Mutex::new(Some(item)))
        .collect();
    let done: Vec<std::sync::Mutex<Option<String>>> =
        (0..total).map(|_| std::sync::Mutex::new(None)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    crate::workers::scope(|threads| {
        for worker in 0..workers {
            let (queue, done, next) = (&queue, &done, &next);
            // The precise-root lowering walks a whole function; a bundle's
            // largest bodies are millions of instructions. Same deep stack as
            // the LLVM unit workers.
            let thread = std::thread::Builder::new()
                .name(format!("perry-text-finish-{worker}"))
                .stack_size(64 * 1024 * 1024);
            threads
                .spawn(thread, move || {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= total {
                            break;
                        }
                        let (text, finish) = queue[i]
                            .lock()
                            .expect("text finish queue poisoned")
                            .take()
                            .expect("each text is finished once");
                        let finished = finish.apply(text, gc_leaf_callees);
                        *done[i].lock().expect("text finish results poisoned") = Some(finished);
                    }
                })
                .expect("spawn text finish worker");
        }
    });
    done.into_iter()
        .map(|slot| {
            slot.into_inner()
                .expect("text finish results poisoned")
                .expect("every text is finished")
        })
        .collect()
}

/// One codegen unit, pre-render: the textual skeleton around the functions
/// (`pre` = header/strings/globals/cross-unit declares; `post` = shared
/// attribute groups + metadata) plus the functions themselves, un-rendered so
/// the native backend can construct them directly.
pub(crate) type CodegenUnitPart<'m> = OwnedCodegenUnitPart<&'m LlFunction>;

/// One codegen unit as the layout produced it, with whatever the caller kept
/// of each of its functions (a borrow, or the native worker payload).
pub(crate) struct OwnedCodegenUnitPart<T> {
    pub pre: String,
    pub post: String,
    pub funcs: Vec<T>,
    /// Bodies of other units' functions this unit calls directly, as
    /// `available_externally` definitions (`module/inline_copies.rs`). Their
    /// names are not declared in `pre`; `declaration` stands in for that.
    pub copies: Vec<UnitCopy>,
    pub gc_leaf_callees: Arc<HashSet<String>>,
}

impl<F: std::borrow::Borrow<LlFunction>> OwnedCodegenUnitPart<F> {
    /// The unit's complete `.ll` text: skeleton, its own functions, the
    /// `available_externally` copies, metadata. Every text transport renders a
    /// unit through this one function. The layout leaves a copied callee out
    /// of `pre`'s declarations, so a unit rendered without its copies names
    /// a symbol it neither defines nor declares.
    fn into_text(self) -> String {
        let mut ir = self.pre;
        for function in &self.funcs {
            ir.push_str(&render_fn_external_with_gc_leaf_callees(
                function.borrow(),
                &self.gc_leaf_callees,
            ));
            ir.push('\n');
        }
        for copy in &self.copies {
            ir.push_str(&copy.text);
            ir.push('\n');
        }
        ir.push_str(&self.post);
        ir
    }
}

/// One `available_externally` body in a caller's unit.
pub(crate) struct UnitCopy {
    pub name: String,
    pub declaration: String,
    pub text: String,
}

#[cfg(test)]
mod tests;

/// Whether `f` is a JS body (`double body(i64 %this_closure, i64 %js_this, ...)`,
/// `perry_abi::JS_BODY_*`).
/// Every direct call in `f` names `callee`, and there is at least one.
fn calls_only(f: &LlFunction, callee: &str) -> bool {
    let mut seen = false;
    for inst in f.blocks().iter().flat_map(|b| b.insts()) {
        match inst {
            crate::inst::LlInst::Call { callee: c, .. } if c == callee => seen = true,
            crate::inst::LlInst::Call { .. } | crate::inst::LlInst::CallIndirect { .. } => {
                return false;
            }
            _ => {}
        }
    }
    seen
}

fn is_js_body(f: &LlFunction) -> bool {
    f.params.len() >= 2
        && f.params[0].1 == crate::expr::body_call::JS_BODY_CALLEE
        && f.params[1].1 == crate::expr::body_call::JS_BODY_THIS
}

#[cfg(test)]
mod text_stream_tests;

/// Function-info ownership proves this is a callable operation. Check its
/// ABI types rather than parameter spelling: class method function objects
/// use `callee`/`this`, ordinary closures use `this_closure`/`js_this`. A
/// specialized entry takes its parameters in registers of its own:
/// two `i64` ahead of doubles are an array and an integer there.
fn has_js_call_abi(function: &LlFunction) -> bool {
    !crate::codegen::is_spec_entry(&function.name)
        && function.return_type == crate::types::DOUBLE
        && function.params.len() >= 2
        && function.params[..2]
            .iter()
            .all(|(ty, _)| *ty == crate::types::I64)
        && function.params[2..]
            .iter()
            .all(|(ty, _)| *ty == crate::types::DOUBLE)
}

/// An LLVM metadata string body: printable ASCII except `"` and `\\` as-is,
/// every other byte as `\\XX`.
fn llvm_metadata_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if (0x20..0x7f).contains(&byte) && byte != b'"' && byte != b'\\' {
            out.push(byte as char);
        } else {
            out.push_str(&format!("\\{byte:02X}"));
        }
    }
    out
}

mod callable;
pub(crate) use callable::{CallableModuleInput, CallableModuleOutput};
