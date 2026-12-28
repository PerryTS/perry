//! Small standalone helpers used by `compile_module`, the per-function
//! lowering helpers, and other modules in the crate.
//!
//! Split out of `codegen.rs` (now `codegen/mod.rs`). Names, behavior, and
//! visibility are unchanged — every function is re-exported from
//! `crate::codegen` as needed so external callers don't notice.

use std::collections::HashMap;

use crate::module::LlModule;
use crate::types::{DOUBLE, I8, I32, I64, PTR};

use super::opts::{NamespaceEntry, NamespaceEntryKind};

// Relocated to `static_fields.rs` (file-size cap); re-exported so the
// existing `helpers::init_static_fields_*` paths keep resolving.
pub(super) use super::static_fields::init_static_fields_early;

// The generator body predicates are the function prototype-kind
// predicate's (`perry_hir::fn_proto`), which the whole-program solver reads
// too: one definition.
pub(crate) use perry_hir::fn_proto::{
    function_body_returns_generator_object, is_record_generator_birth,
};

/// A generator wrapper whose body returns a record birth, which links the
/// instance to the function's prototype itself.
pub(crate) fn function_body_is_fixed_state_generator(body: &[perry_hir::Stmt]) -> bool {
    body.iter().any(
        |stmt| matches!(stmt, perry_hir::Stmt::Return(Some(e), _) if is_record_generator_birth(e)),
    )
}

/// Precise-root analysis always runs. Only target capabilities select its lowering.
pub(crate) fn precise_root_analysis_enabled() -> bool {
    true
}

/// Statepoints are mandatory wherever the runtime can consume native maps.
pub(crate) fn rs4gc_enabled() -> bool {
    #[cfg(any(test, feature = "testing"))]
    if let Some(pinned) = NATIVE_ROOTS_OVERRIDE.with(|c| c.get()) {
        return pinned;
    }
    NATIVE_ROOTS_TARGET_OK.with(|c| c.get())
}

thread_local! {
    static NATIVE_ROOTS_TARGET_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The pin's backing cell. Separate from `NATIVE_ROOTS_TARGET_OK` on purpose:
// `compile_module` calls `set_native_roots_for_target` per module, so a pin
// that wrote the target cell would be overwritten the moment the test invoked
// codegen. This is consulted FIRST and the per-module decision cannot clear it.
#[cfg(any(test, feature = "testing"))]
thread_local! {
    static NATIVE_ROOTS_OVERRIDE: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

/// Test-support RAII pin for the root lowering under test.
///
/// Native roots are the default, so a test that asserts on shadow-stack IR has to SAY so.
///
/// Thread-local and restoring, so one test pinning a lowering cannot change
/// another's — the same discipline `arena::quarantine`'s `ProtectionModeGuard`
/// already uses for the from-space instrument. Safe under `cargo test`'s
/// default parallelism.
///
/// Reachable from `tests/*.rs` as `perry_codegen::testing::NativeRootsPin`; see
/// [`crate::testing`] for why that is behind a cargo feature rather than an
/// unconditional `pub`.
#[cfg(any(test, feature = "testing"))]
pub struct NativeRootsPin(Option<bool>);

#[cfg(any(test, feature = "testing"))]
impl NativeRootsPin {
    /// Pin this thread to the **shadow-stack** lowering for the guard's
    /// lifetime — Perry's heap-backed shadow frame, `js_shadow_frame_enter` +
    /// per-slot binds.
    pub fn shadow() -> Self {
        NativeRootsPin(NATIVE_ROOTS_OVERRIDE.with(|c| c.replace(Some(false))))
    }

    /// Pin this thread to the **native-roots** (RS4GC statepoint) lowering:
    /// `ptr addrspace(1)` root allocas, `gc "statepoint-example"`, relocations
    /// inserted by LLVM.
    ///
    /// Test-only override for assertions that share platform-rooting fixtures.
    pub fn native() -> Self {
        NativeRootsPin(NATIVE_ROOTS_OVERRIDE.with(|c| c.replace(Some(true))))
    }
}

#[cfg(any(test, feature = "testing"))]
impl Drop for NativeRootsPin {
    fn drop(&mut self) {
        NATIVE_ROOTS_OVERRIDE.with(|c| c.set(self.0));
    }
}

/// Decide, once per module, whether native roots are the right lowering for
/// this target. Same set-per-module discipline as `set_jscvt_for_target`.
///
/// This is what makes "statepoints by default" safe to say. Support is
/// per-target, not global: `gc_map` REFUSES to emit a map for a target whose
/// frame bases the runtime cannot resolve, because a map nothing reads loses
/// roots silently. A blanket default would therefore turn every watchOS
/// `arm64_32` and ARM64-Windows compile into a hard error.
///
/// So the default is *native roots where the runtime can walk, shadow stack
/// where it cannot*. Both are correct rooting mechanisms — #7340 split the
/// root-set analysis from its lowering precisely so the choice could be made
/// per-target instead of per-build. Falling back here is not "no roots"; it is
/// the other lowering of the same analysis.
///
/// **Keep this predicate in agreement with `gc_map`'s refusals.** If this says
/// yes where the emitter says no, the compile fails outright; the emitter is
/// the authority and this must not be looser than it.
pub(crate) fn set_native_roots_for_target(triple: &str) {
    NATIVE_ROOTS_TARGET_OK.with(|c| c.set(native_roots_for_target(triple)));
}

/// The decision [`set_native_roots_for_target`] records, for a reader that
/// runs before any module of the program is compiled.
pub(crate) fn native_roots_for_target(triple: &str) -> bool {
    // aarch64/arm64 and x86_64 only, mirroring gc_map's `arch_supported`.
    let arch_ok = (triple.starts_with("aarch64")
        || triple.starts_with("arm64")
        || triple.starts_with("x86_64"))
        // watchOS ILP32: 32-bit pointers, and the runtime's map loader is
        // gated to 64-bit Apple, so a map here would be read by nothing.
        && !triple.starts_with("arm64_32");
    // Windows has a walker only on x86-64 (#7354): ARM64 Windows passes the
    // arch check and is COFF, but its CONTEXT layout and register model differ,
    // so no frame would ever be visited.
    let windows_ok = target_os_of(triple) != Some("windows") || triple.starts_with("x86_64");
    // Match the runtime section locator and walker, not merely the ELF format.
    // Android and OpenHarmony have distinct target_os values and no native
    // map reader.
    let reader_ok = matches!(
        target_os_of(triple),
        Some("macos" | "ios" | "tvos" | "watchos" | "visionos" | "windows" | "linux")
    );
    arch_ok && windows_ok && reader_ok
}

thread_local! {
    static ERROR_FRAMES_TARGET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// CALLLOC1: record, per module, whether the runtime's `Error` capture walks
/// native return addresses on this target (`error_stack_frames.rs`: the
/// frame-pointer walk on Apple and the unwind walk on Linux, arm64/x86-64
/// only). There a `--debug-symbols` build reads an error's source line from
/// its innermost frame's return address through the DWARF line table, so
/// codegen stores nothing per call; elsewhere (Windows, Android, 32-bit) the
/// capture records no frames and the call site is still stored before the
/// dispatch (`js_set_call_location`).
pub(crate) fn set_error_frames_for_target(triple: &str) {
    let arch_ok = (triple.starts_with("aarch64")
        || triple.starts_with("arm64")
        || triple.starts_with("x86_64"))
        && !triple.starts_with("arm64_32");
    let os_ok = matches!(
        target_os_of(triple),
        Some("macos" | "ios" | "tvos" | "watchos" | "visionos" | "linux")
    );
    ERROR_FRAMES_TARGET.with(|c| c.set(arch_ok && os_ok));
}

/// See [`set_error_frames_for_target`].
pub(crate) fn error_frames_walked() -> bool {
    ERROR_FRAMES_TARGET.with(|c| c.get())
}

thread_local! {
    static DEBUG_FRAMES_KEPT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// CALLLOC1: record, per module, whether every generated function keeps its
/// frame until its callees return (`"disable-tail-calls"`): a `--debug-symbols`
/// build on a target whose `Error` capture walks native frames
/// ([`set_error_frames_for_target`]), where the innermost JS frame's return
/// address is how `.stack` finds the throwing call's line.
pub(crate) fn set_debug_frames_kept(on: bool) {
    DEBUG_FRAMES_KEPT.with(|c| c.set(on));
}

/// See [`set_debug_frames_kept`].
pub(crate) fn debug_frames_kept() -> bool {
    DEBUG_FRAMES_KEPT.with(|c| c.get())
}

thread_local! {
    static ILP32_TARGET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Record, per module, whether this compile targets 32-bit pointers. Only the
/// wasm32 WASI lowering can get here with `true` (`compile_module` refuses
/// every other ILP32 triple), so on every other target the inline paths that
/// consult [`ilp32_target`] emit exactly what they always did.
pub(crate) fn set_ilp32_for_target(triple: &str) {
    ILP32_TARGET.with(|c| c.set(crate::target_layout::target_is_ilp32(triple)));
}

/// Native browser allocations must pass through the host-owned allocator ABI.
/// Standalone Eden state and its generated bump-pointer protocol do not belong
/// to that heap. Keep precise roots and ordinary runtime allocation calls.
pub(crate) fn inline_arena_enabled() -> bool {
    !cfg!(feature = "native-frontend-host") && !ilp32_target()
}

/// See [`set_ilp32_for_target`].
pub(crate) fn ilp32_target() -> bool {
    ILP32_TARGET.with(|c| c.get())
}

/// Whether precise roots should use a native-stack metadata backend rather
/// than Perry's heap-backed shadow frame.
pub(crate) fn native_stack_roots_enabled() -> bool {
    rs4gc_enabled()
}

/// `PERRY_GC_SAFEPOINT_ONLY=1` — the explicit-safepoint collection contract
/// (research, `exp/stackmap-viability`). The runtime enforces that a
/// precise-root collection only begins at a declared safepoint; under that
/// guarantee, audited allocate-but-never-reenter helpers
/// (`GcCallEffect::AllocNoReentry`) need no statepoint. Participates in both
/// build and object cache keys.
pub(crate) fn gc_safepoint_only_contract_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        matches!(
            std::env::var("PERRY_GC_SAFEPOINT_ONLY").as_deref(),
            Ok("1") | Ok("on") | Ok("true") | Ok("strict")
        )
    })
}

/// Inline shadow slots exist only on targets without native stack maps.
pub(crate) fn inline_shadow_slot_enabled() -> bool {
    !native_stack_roots_enabled()
}

/// Inline-hot-small gate. Default ON. When enabled, small functions
/// (`INLINE_HOT_SMALL_MIN ..= SIZE_CAP` statements) that have ≥1 call site
/// inside a loop get LLVM's `inlinehint` — a *bounded* nudge that raises the
/// inline threshold for that callee while LLVM's `-O3` growth budget stays the
/// backstop (unlike `alwaysinline`, which is unconditional). Disable with
/// `PERRY_INLINE_HOT_SMALL=0`/`off`/`false` for bisection / binary-size A/B.
pub(crate) fn inline_hot_small_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_INLINE_HOT_SMALL"))
}

/// LLVM `-inlinehint-threshold` used for `inlinehint`-marked callees when the
/// feature is on. The default hint threshold (325) is too low for Perry's
/// NaN-boxed kernels — a ~10-statement bit-mixer costs ~800 in LLVM's inline
/// model once GC shadow-frame calls + typed-array reads + double↔i32 marshaling
/// are counted — so we raise it. Critically this only affects functions Perry
/// stamped `inlinehint` (the small + in-loop-callsite gate); every other
/// function keeps the base `-O3` threshold, so cold code is untouched.
/// Overridable via `PERRY_INLINE_HOT_SMALL_THRESHOLD` for the binary-size A/B.
pub(crate) fn inline_hot_small_hint_threshold() -> u32 {
    use std::sync::OnceLock;
    static CACHED: OnceLock<u32> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("PERRY_INLINE_HOT_SMALL_THRESHOLD")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(850)
    })
}

/// Smallest body-statement count eligible for `inlinehint`. Functions of `<= 8`
/// statements already get unconditional `alwaysinline`, so the hint window
/// starts one above that.
pub(super) const INLINE_HOT_SMALL_MIN: usize = 9;

/// Largest body-statement count eligible for `inlinehint`. Chosen
/// conservatively and validated against the binary-size regression gate (a
/// larger cap duplicates more code at each hinted site). Overridable via
/// `PERRY_INLINE_HOT_SMALL_CAP` for tuning experiments.
pub(super) fn inline_hot_small_size_cap() -> usize {
    use std::sync::OnceLock;
    static CACHED: OnceLock<usize> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("PERRY_INLINE_HOT_SMALL_CAP")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(20)
    })
}

/// Give the representation-specialized method body the ordinary small-body
/// inline bias. This lets producer-local chains such as `Registry.add ->
/// Group.pushEntity` optimize through the second method boundary while the
/// externally linked clone remains callable by importers.
pub(super) fn apply_pshape_inline_policy(
    lf: &mut crate::function::LlFunction,
    method: &perry_hir::Function,
    is_pshape_clone: bool,
) {
    if !is_pshape_clone || method.is_async || method.is_generator || method.was_plain_async {
        return;
    }
    if method.body.len() <= 8 {
        lf.force_inline = true;
    } else if inline_hot_small_enabled() && method.body.len() <= inline_hot_small_size_cap() {
        lf.inline_hint = true;
    }
}

/// Maximum pre-optimization LLVM IR body size admitted to the native-roots
/// pre-statepoint inliner for a guarded specialization.
///
/// HIR statement count is deliberately not used here: one source statement
/// can lower to a large property/index dispatch lattice.  Sixteen KiB admits
/// compact exact-receiver and nonnegative-index leaves while rejecting bodies
/// such as mutation-heavy ECS transitions by nearly an order of magnitude.
pub(super) const GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES: usize = 16 * 1024;

/// Raised ceiling for a body that is **small at the source level**.
///
/// The constant above deliberately judges lowered IR rather than statement
/// count, because one source statement can lower to a large property/index
/// dispatch lattice. That is the right *admission* test and the wrong *bound*:
/// it also rejects the leaf methods that consist of a single such statement,
/// which are exactly the ones worth flattening into their callers. wolf-ecs is
/// the case in point — `SparseSet.add`, `ECS._hasComponent` and
/// `ECS._archChange` are one statement each and lower to tens of KiB of guard
/// lattice, so every call from `addComponent` stayed a native call boundary.
///
/// Statement count is a sound bound on how much *source* a caller can absorb,
/// and it is what keeps this away from #8583's failure mode: the giant bundled
/// IIFEs whose `rewrite-statepoints-for-gc` fan-out made `-Os` never finish are
/// thousands of statements, so they can never reach this arm however their IR
/// measures. Overridable via `PERRY_GUARDED_PREINLINE_MAX_IR_BYTES` (the raised
/// ceiling) for A/B without a rebuild.
pub(super) fn guarded_specialization_source_small_max_ir_bytes() -> usize {
    use std::sync::OnceLock;
    static CACHED: OnceLock<usize> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("PERRY_GUARDED_PREINLINE_MAX_IR_BYTES")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(64 * 1024)
    })
}

/// Statement ceiling for the raised budget. Shares
/// [`inline_hot_small_size_cap`]'s value: the same "this is a leaf, not a
/// subsystem" judgement, measured the same way.
#[inline]
pub(super) fn guarded_specialization_source_small(statements: usize) -> bool {
    statements <= inline_hot_small_size_cap()
}

/// In a build that is not for speed no body fits: it stays a call.
#[inline]
pub(super) fn guarded_specialization_fits_preinline_budget(ir_bytes: usize) -> bool {
    crate::linker::builds_for_speed() && ir_bytes <= GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES
}

/// [`guarded_specialization_fits_preinline_budget`] plus the source-small arm.
#[inline]
pub(crate) fn guarded_specialization_admits_preinline(ir_bytes: usize, statements: usize) -> bool {
    guarded_specialization_fits_preinline_budget(ir_bytes)
        || (crate::linker::builds_for_speed()
            && guarded_specialization_source_small(statements)
            && ir_bytes <= guarded_specialization_source_small_max_ir_bytes())
}

#[cfg(test)]
#[path = "guarded_preinline_admission_tests.rs"]
mod guarded_preinline_admission_tests;

#[path = "preinline_growth.rs"]
pub(super) mod preinline_growth;

/// Maximum total (module-wide) direct call sites a function may have and still
/// be hinted. This is the anti-bloat backstop: the raised `-inlinehint-threshold`
/// lifts LLVM's ceiling for a hinted callee at *every* one of its call sites, so
/// without this cap a small hot kernel that is also called from many cold sites
/// would be duplicated at all of them. Capping call sites bounds the added code
/// (≤ this many inlined copies). A tight bit-mixer kernel has 1–2 sites and
/// still qualifies; a broadly-shared helper does not. Overridable via
/// `PERRY_INLINE_HOT_SMALL_MAX_SITES`.
pub(crate) fn inline_hot_small_max_call_sites() -> u32 {
    use std::sync::OnceLock;
    static CACHED: OnceLock<u32> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("PERRY_INLINE_HOT_SMALL_MAX_SITES")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(4)
    })
}

/// #10663: a function body with at least this many property stores outside
/// any loop outlines those stores' inline caches.
///
/// Each inline store cache is ~20 basic blocks and 4 non-leaf calls, which
/// earns its keep only on a site that runs repeatedly. A site outside every
/// loop runs once per call, so a body that is mostly such sites — a generated
/// constant table, `mysql2/lib/constants/errors.js`'s 3,942 `exports.X = N`
/// lines in one CommonJS factory — is dominated by cache code it never
/// benefits from: that factory emitted ~886k IR lines and spent 217 s in one
/// LLVM unit (26 s total for the whole build once outlined). Hand-written
/// functions sit far below this count; a hot one that somehow exceeds it
/// still keeps its in-loop sites inline, and its outlined sites still hit the
/// runtime's per-site cache through the miss entry.
pub(crate) const STRAIGHT_LINE_STORE_OUTLINE_MIN_SITES: usize = 512;

/// Decide whether `func` outlines its straight-line store caches (#10663).
/// Called with the HIR body before any statement is lowered.
pub(crate) fn decide_straight_line_store_outline(
    func: &mut crate::function::LlFunction,
    body: &[perry_hir::Stmt],
) {
    if crate::collectors::count_straight_line_store_sites(body)
        >= STRAIGHT_LINE_STORE_OUTLINE_MIN_SITES
    {
        func.request_straight_line_store_outline();
    }
}

/// 5L (step5 DESIGN §3.4, §4.4): a Number local never holds a pointer, so it
/// owns no root slot. Every write to a member of the function's Number-local
/// set (`local_is_number`'s outermost scope) is Number-producing, and every
/// leaf of that rule yields a canonical double: a boxed Number is outside the
/// tag band by definition, and each raw lane (typed-array and DataView floats,
/// F64 field slots, POD fields) is canonicalised where it is read. The value
/// is therefore never a NaN-box pointer pattern, so it needs no shadow-slot
/// bind, no lexical-death clear and no incremental root shading.
///
/// Called once per body kind (function, method, static method, closure,
/// module init) after the fact graph is built and after any slot index that
/// is derived from the unpruned map's size is taken, since the frame keeps
/// the unpruned size and the retained indices keep their positions.
pub(crate) fn drop_number_local_root_slots(
    shadow_slot_map: &mut HashMap<u32, u32>,
    number_locals: &std::collections::HashSet<u32>,
) {
    shadow_slot_map.retain(|id, _| !number_locals.contains(id));
}

pub(super) fn enable_module_init_shadow_frame(
    memo: &crate::collectors::ClosureWrites,
    func: &mut crate::function::LlFunction,
    stmts: &[perry_hir::Stmt],
    flat_const_ids: &std::collections::HashSet<u32>,
    scope_map: &crate::scope_env::ScopeMap,
    native_receiver: bool,
) -> (HashMap<u32, u32>, HashMap<usize, Vec<u32>>) {
    if !precise_root_analysis_enabled() {
        return (HashMap::new(), HashMap::new());
    }

    let shadow_slot_map = memo.pointer_locals(&[], stmts, flat_const_ids);
    // #8583: the module-entry body is the minified-bundle IIFE — the function
    // that fans out catastrophically under RS4GC. Decide its root lowering
    // before the frame is built.
    if native_receiver {
        func.enable_shadow_frame(shadow_slot_map.len() as u32 + 1);
    } else {
        func.enable_post_init_shadow_frame(shadow_slot_map.len() as u32);
    }
    let shadow_slot_clears_after_stmt =
        crate::collectors::collect_shadow_slot_clear_points(stmts, &shadow_slot_map, scope_map);
    (shadow_slot_map, shadow_slot_clears_after_stmt)
}

/// Every worker entry compiled into the program, as `(absolute path, module
/// prefix)`. The entry module's `main` registers each with the runtime's
/// worker entry table, which any Worker construction the compiler could not
/// resolve at its call site consults. Set by the driver before module codegen.
static WORKER_ENTRIES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Record the program's worker entries. See [`worker_entries`].
pub fn set_worker_entries(entries: Vec<(String, String)>) {
    *WORKER_ENTRIES.lock().unwrap() = entries;
}

/// See [`set_worker_entries`].
pub fn worker_entries() -> Vec<(String, String)> {
    WORKER_ENTRIES.lock().unwrap().clone()
}

/// The contract-check build: `PERRY_CHECK_CONTRACTS=1` while compiling. The
/// same knob builds the runtime with its contract assertions
/// (`perry-runtime` `entry_contracts`); codegen then emits the run-time
/// witness of each inline proof it admits (`js_typed_element_contract`).
pub(crate) fn check_contracts() -> bool {
    std::env::var("PERRY_CHECK_CONTRACTS").as_deref() == Ok("1")
}

/// Gen-GC write-barrier emission gate. Default ON: emit a
/// `js_write_barrier_slot(parent_bits, slot_addr, child_bits)` call, or
/// the compatibility wrapper, after every heap-store site. Set
/// `PERRY_WRITE_BARRIERS=0`/`off`/`false` to disable emission for
/// benchmark/debug bisection. `=1`/`on`/`true` remain accepted and
/// equivalent to the default.
pub(crate) fn write_barriers_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_WRITE_BARRIERS"))
}

thread_local! {
    static JS_TEXT_SECTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The output section every compiled JS function is placed in on x86_64
/// Linux. There the runtime unwinds by DWARF and meets every runtime frame;
/// an `Error` capture keeps the JS frames only, and a frame is JS when its
/// pc lies between the linker's `__start_`/`__stop_` symbols of this section:
/// a range test on the code's own placement, no table (the runtime side is
/// `error_stack_frames.rs`). Elsewhere the frame-pointer chain skips the
/// runtime's frames by itself, so no section is named.
pub(crate) const JS_TEXT_SECTION_NAME: &str = "perry_js_text";

/// Whether the CURRENT module places its functions in
/// [`JS_TEXT_SECTION_NAME`] (`set_js_text_section_for_target`).
pub(crate) fn js_text_section() -> Option<&'static str> {
    JS_TEXT_SECTION
        .with(|c| c.get())
        .then_some(JS_TEXT_SECTION_NAME)
}

pub(crate) fn set_js_text_section_for_target(triple: &str) {
    let on = triple.starts_with("x86_64")
        && target_os_of(triple) == Some("linux")
        && !triple.contains("android");
    JS_TEXT_SECTION.with(|c| c.set(on));
}

thread_local! {
    static FULL_OUTLINE_IC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static JSCVT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// FEAT_JSCVT (`fjcvtzs`) availability for the CURRENT module's target: the
/// single-instruction, spec-exact ECMAScript `ToInt32` on ARMv8.3+. Only
/// arm64 macOS triples opt in — every Apple Silicon Mac (M1+) is ≥ ARMv8.4,
/// while iOS/tvOS device targets can still cover A7–A11 chips (ARMv8.0–8.2,
/// no JSCVT — `fjcvtzs` would be an illegal instruction) and generic aarch64
/// (Graviton2/Neoverse-N1) lacks it too. `PERRY_JSCVT=0/off/false` reverts
/// `toint32_wrap` to the portable guarded `fptosi` + shift/select tower (A/B
/// bisection; keyed into the object cache). Same thread-local per-module
/// discipline as `FULL_OUTLINE_IC` above.
pub(crate) fn jscvt_enabled() -> bool {
    JSCVT.with(|c| c.get())
}

pub(crate) fn set_jscvt_for_target(triple: &str) {
    let env_off = !perry_hir::fact_flags::switch_on("PERRY_JSCVT");
    let target_has_jscvt = (triple.starts_with("arm64") || triple.starts_with("aarch64"))
        && target_os_of(triple) == Some("macos");
    JSCVT.with(|c| c.set(target_has_jscvt && !env_off));
}

/// Lever B (#5334) full-outline gate for class-field IC diamonds. Set ONCE per
/// module at the top of `compile_module` (see [`decide_full_outline_ic`]), read
/// at each class-field-set lowering. Thread-local — NOT a process-global
/// `OnceLock` — because codegen runs one module per `compile_module` call and a
/// process-global would wrongly pin the first module's decision for the rest of
/// a multi-module build (and across tests). Codegen within a module is
/// sequential, so a thread-local is safe and avoids threading a flag through all
/// six `FnCtx` construction sites.
pub(crate) fn full_outline_ic_enabled() -> bool {
    FULL_OUTLINE_IC.with(|c| c.get())
}

pub(crate) fn set_full_outline_ic(enabled: bool) {
    FULL_OUTLINE_IC.with(|c| c.set(enabled));
}

/// Total number of LLVM functions a module will emit — top-level functions
/// plus every class callable (constructor, instance/static methods, computed
/// members, accessor get/set bodies). Used as the lever-B size proxy: class
/// methods and closures
/// do NOT live in `hir.functions`, so a class-heavy minified bundle (the exact
/// pathology lever B targets) can have a small `functions.len()` yet emit tens
/// of thousands of LLVM functions. Counting class callables keeps the gate from
/// silently under-counting and never firing on those modules.
pub(crate) fn module_callable_count(hir: &perry_hir::Module) -> usize {
    let class_callables: usize = hir
        .classes
        .iter()
        .map(|c| {
            usize::from(c.constructor.is_some())
                + c.methods.len()
                + c.static_methods.len()
                + c.computed_members.len()
                + c.getters.len()
                + c.setters.len()
        })
        .sum();
    hir.functions.len() + class_callables
}

/// Decide whether a module is large enough to warrant full-outlining its
/// property IC diamonds (#5334 lever B). Collapsing each inline diamond's
/// per-site expansion to one outlined call keeps large functions tractable
/// for LLVM's `-O3` pipeline. Gated on the module's
/// total callable count (see
/// [`module_callable_count`]) — the defining trait of the pathological
/// minified-bundle case (tens of thousands of callables in one module);
/// ordinary per-file modules stay on the inline diamond and keep the hot fast
/// store.
///
/// `PERRY_FULL_OUTLINE_IC=1`/`on`/`true` forces ON, `=0`/`off`/`false` forces
/// OFF; otherwise auto: `callable_count >= PERRY_FULL_OUTLINE_IC_MIN_FUNCS`
/// (default 4000).
pub(crate) fn decide_full_outline_ic(callable_count: usize) -> bool {
    match std::env::var("PERRY_FULL_OUTLINE_IC").as_deref() {
        Ok("1") | Ok("on") | Ok("true") => return true,
        Ok("0") | Ok("off") | Ok("false") => return false,
        _ => {}
    }
    let threshold = std::env::var("PERRY_FULL_OUTLINE_IC_MIN_FUNCS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(4000);
    callable_count >= threshold
}

/// Decide how many codegen units to split a module's object compilation into
/// (#5391). A single huge translation unit makes `clang -c` OOM (~15GB on the
/// 13MB bundle); splitting bounds peak compiler memory to roughly whole/N.
/// Splitting is also the only LLVM parallelism a one-module program has (one
/// unit is one worker), so the gate is set by compile time as well as by
/// memory (see `MIN_IR_BYTES_TO_SPLIT`).
///
/// `PERRY_CODEGEN_UNITS=N` forces exactly N units (1 disables splitting).
/// Otherwise auto: choose the larger of the callable-count estimate and the
/// post-lowering generated-IR estimate. The latter matters for generated and
/// minified bundles: one HIR callable can expand into many large helper/wrapper
/// bodies, so callable count alone left 100+ MiB LLVM modules unsplit.
///
/// `PERRY_CODEGEN_UNIT_SIZE` overrides callables/unit;
/// `PERRY_CODEGEN_UNIT_BYTES` overrides generated IR bytes/unit.
///
/// In a debug build (`-O0`) the unit is also what an edit recompiles, so its
/// size is the goal for every module and there is no size below which a
/// module stays whole.
pub(crate) fn decide_codegen_units(
    callable_count: usize,
    estimated_ir_bytes: usize,
    debug: bool,
) -> usize {
    if let Ok(v) = std::env::var("PERRY_CODEGEN_UNITS") {
        if let Ok(n) = v.parse::<usize>() {
            return n.max(1);
        }
    }
    const MIN_CALLABLES_TO_SPLIT: usize = 8_000;
    // Real-app calibration (OpenCode's split CLI): the estimator reports only
    // function bodies, while LLVM also receives globals, declarations,
    // attributes, and metadata. Modules estimated just below the old 48 MiB
    // gate therefore reached LLVM as 44--46 MiB single units. Late in a large
    // build, with the collected program HIR and cached-object bookkeeping
    // resident, two such units expanded the process/pagefile until C: had less
    // than 1 GiB free. Start splitting at 16 MiB of estimated function IR and
    // require at least two units once the gate is crossed; the 20 MiB target
    // remains the balancing goal for larger modules.
    //
    // A memory gate alone leaves a one-module program serial in LLVM: the
    // AWFY bundle at ~14 MiB estimated IR spent 31-62 s in one unit (opt +
    // emit, ~2.5 s per MiB) beside idle cores, while at 22.6 MiB it had split
    // into two ~9.5 MiB units compiled side by side. A split costs no run
    // time (direct callees LLVM may inline are copied into the caller's unit,
    // `module/inline_copies.rs`), only a per-unit declaration table, so the
    // gate is where one unit's LLVM time first dominates a compile: 8 MiB,
    // two units of at least 4 MiB (~10 s of LLVM each). The count depends on
    // the module alone, never on the worker count, so the object is the same
    // on every machine.
    const MIN_IR_BYTES_TO_SPLIT: usize = 8 * 1024 * 1024;
    const DEFAULT_IR_BYTES_PER_UNIT: usize = 20 * 1024 * 1024;
    // After an edit a debug build compiles the units whose text changed again,
    // so small units keep that short. Each unit has a cost of its own, its
    // declarations and one more object to write and to link: 15 to 25% of what
    // 1 MiB of IR costs to compile at -O0 (TypeScript compiler sources), so the
    // size is 2 MiB: as short after an edit there, half that cost up front.
    const DEBUG_IR_BYTES_PER_UNIT: usize = 2 * 1024 * 1024;
    const MAX_UNITS: usize = 128;
    let target_callables = std::env::var("PERRY_CODEGEN_UNIT_SIZE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(6000);
    let target_ir_bytes = std::env::var("PERRY_CODEGEN_UNIT_BYTES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(if debug {
            DEBUG_IR_BYTES_PER_UNIT
        } else {
            DEFAULT_IR_BYTES_PER_UNIT
        });
    let by_callables = if callable_count >= MIN_CALLABLES_TO_SPLIT {
        callable_count.div_ceil(target_callables)
    } else {
        1
    };
    let by_ir = if debug {
        estimated_ir_bytes.div_ceil(target_ir_bytes)
    } else if estimated_ir_bytes >= MIN_IR_BYTES_TO_SPLIT {
        estimated_ir_bytes.div_ceil(target_ir_bytes).max(2)
    } else {
        1
    };
    by_callables.max(by_ir).clamp(1, MAX_UNITS)
}

#[cfg(test)]
mod codegen_unit_tests {
    use super::decide_codegen_units;

    #[test]
    fn splits_medium_generated_modules_before_the_llvm_memory_cliff() {
        assert_eq!(decide_codegen_units(800, 16 * 1024 * 1024, false), 2);
        assert_eq!(decide_codegen_units(800, 45 * 1024 * 1024, false), 3);
    }

    /// A one-module program below the memory gate still gets two LLVM
    /// workers: the AWFY bundle (~14 MiB estimated IR, one module) compiled
    /// in one serial unit once its proven facts shrank the IR.
    #[test]
    fn splits_a_single_large_module_for_parallel_llvm() {
        assert_eq!(decide_codegen_units(414, 7 * 1024 * 1024, false), 1);
        assert_eq!(decide_codegen_units(414, 8 * 1024 * 1024, false), 2);
        assert_eq!(decide_codegen_units(414, 14 * 1024 * 1024, false), 2);
        assert_eq!(decide_codegen_units(414, 22 * 1024 * 1024, false), 2);
    }

    #[test]
    fn a_debug_build_splits_every_module_by_size() {
        const MIB: usize = 1024 * 1024;
        assert_eq!(decide_codegen_units(10, 0, true), 1);
        assert_eq!(decide_codegen_units(10, 2 * MIB, true), 1);
        assert_eq!(decide_codegen_units(10, 2 * MIB + 1, true), 2);
        assert_eq!(decide_codegen_units(414, 14 * MIB, true), 7);
        assert_eq!(decide_codegen_units(414, 500 * MIB, true), 128);
    }
}

pub(crate) use crate::symbol_names::{
    function as scoped_fn_name, method as scoped_method_name, module_prefix as sanitize,
    static_method as scoped_static_method_name,
};

/// Stable, module-scoped sentinel used when a [`perry_hir::Expr::FuncRef`]
/// cannot be resolved in the module's function registry.
///
/// The fallback wrapper is emitted once per source module. Keeping the module
/// prefix in the sentinel name is required when codegen-unit splitting
/// promotes that wrapper from internal to external linkage for cross-unit
/// calls: independently compiled modules must not publish the same symbol.
pub(crate) fn unknown_func_name(module_prefix: &str) -> String {
    format!("perry_unknown_func_{module_prefix}")
}

pub(crate) fn unknown_func_wrapper_name(module_prefix: &str) -> String {
    format!("__perry_wrap_{}", unknown_func_name(module_prefix))
}

/// The node:stream base `class` inherits, walked by parent name. A parent
/// resolved to a program class (`Class::extends`) is that class, whatever its
/// name.
pub(super) fn node_stream_parent_kind(
    classes: &HashMap<String, &perry_hir::Class>,
    class: &perry_hir::Class,
) -> Option<&'static str> {
    let mut cur = class;
    for _ in 0..=32 {
        let name = cur.extends_name.as_deref()?;
        if cur.extends.is_none() {
            match name {
                "Readable" => return Some("readable"),
                "Duplex" => return Some("duplex"),
                "Transform" => return Some("transform"),
                "PassThrough" => return Some("passthrough"),
                _ => {}
            }
        }
        cur = classes.get(name).copied()?;
    }
    None
}

/// Walk a function body looking for `Return(Some(expr))` shapes that
/// identify the function as a factory returning a class. Sets
/// `*produced` to the resolved class name when the first qualifying
/// return is seen; sets `*disqualified` when a return points at
/// something we can't classify as a class. Used by
/// `func_returns_class_map` fixed-point in `compile_module` to recognise
/// Effect's `Literal` / `makeLiteralClass` / `make` factories. Refs
/// #915 (gap 3 / #321 follow-up).
///
/// Recognised return shapes:
///   - `Return(Some(ClassRef(name)))` — direct class literal return.
///   - `Return(Some(Call { callee: FuncRef(other_fid), .. }))` — call
///     to another already-tagged factory (transitive).
///   - `Return(Some(Conditional { then, else, .. }))` — both branches
///     must independently resolve to the same class. Effect's
///     `Literal(...)` has this shape — the body is
///     `array_.isNonEmptyReadonlyArray(literals) ? makeLiteralClass(literals) : Never`.
///   - `Return(Some(Sequence([..., ClassRef(name)])))` — the HIR's
///     inliner sometimes collapses a factory call to
///     `Sequence([RegisterClassParentDynamic, ClassRef(name)])`. Treat
///     the trailing class as the produced value.
///
/// Anything else inside a `Return(Some(_))` disqualifies the function:
/// we'd rather miss a factory than mis-classify a non-factory.
/// Returns inside nested closures are SKIPPED — those belong to the
/// inner function (the walker doesn't recurse into Expr).
pub(super) fn collect_return_class(
    stmts: &[perry_hir::Stmt],
    produced: &mut Option<String>,
    disqualified: &mut bool,
    func_returns_class: &std::collections::HashMap<u32, String>,
) {
    use perry_hir::{Expr, Stmt};

    fn resolve_class(
        expr: &perry_hir::Expr,
        func_returns_class: &std::collections::HashMap<u32, String>,
    ) -> Option<String> {
        match expr {
            Expr::ClassRef(name) => Some(name.clone()),
            Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => match callee.as_ref() {
                Expr::FuncRef(fid) => func_returns_class.get(fid).cloned(),
                _ => None,
            },
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                let lhs = resolve_class(then_expr, func_returns_class)?;
                let rhs = resolve_class(else_expr, func_returns_class)?;
                if lhs == rhs { Some(lhs) } else { None }
            }
            Expr::Sequence(exprs) => exprs
                .last()
                .and_then(|e| resolve_class(e, func_returns_class)),
            _ => None,
        }
    }

    for stmt in stmts {
        if *disqualified {
            return;
        }
        match stmt {
            Stmt::Return(Some(expr), _) => {
                let resolved = resolve_class(expr, func_returns_class);
                match resolved {
                    Some(name) => match produced {
                        None => *produced = Some(name),
                        Some(existing) if *existing == name => {}
                        Some(_) => {
                            // Mixed return shapes — bail.
                            *disqualified = true;
                        }
                    },
                    None => {
                        *disqualified = true;
                    }
                }
            }
            Stmt::Return(None, _) => {
                // Returning undefined — disqualify (caller can't
                // depend on the receiver being a class).
                *disqualified = true;
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_return_class(then_branch, produced, disqualified, func_returns_class);
                if let Some(eb) = else_branch {
                    collect_return_class(eb, produced, disqualified, func_returns_class);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_return_class(body, produced, disqualified, func_returns_class);
                if let Some(cc) = catch {
                    collect_return_class(&cc.body, produced, disqualified, func_returns_class);
                }
                if let Some(blk) = finally {
                    collect_return_class(blk, produced, disqualified, func_returns_class);
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    collect_return_class(&case.body, produced, disqualified, func_returns_class);
                }
            }
            Stmt::Labeled { body, .. } => {
                let slice = std::slice::from_ref(body.as_ref());
                collect_return_class(slice, produced, disqualified, func_returns_class);
            }
            _ => {}
        }
    }
}

/// Reserve the keys-global symbol for one source class. Keep this single
/// implementation shared by capability harvesting and module emission: both
/// passes must assign collision suffixes in the same source order or a
/// harvested ShapeId external can name a global the producer never defines.
pub(crate) fn unique_class_keys_global(
    module_prefix: &str,
    class_name: &str,
    used: &mut std::collections::HashSet<String>,
) -> String {
    let base = crate::symbol_names::class_keys(module_prefix, class_name);
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 1u32;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Host default triple.
/// Host-default LLVM target triple. Used when `CompileOptions.target`
/// is `None`. Also re-exposed via `pub(crate)` so `linker.rs` can pin
/// clang's `-target` even on host builds — without that pin a clang
/// whose own default triple is GNU/MinGW silently overrides the IR's
/// stated msvc triple and emits a `__main` libgcc reference that
/// lld-link/link.exe can't resolve. (The bug used to surface as
/// `LNK2019: unresolved external symbol __main referenced in
/// function main` even though the .ll says `target triple =
/// "x86_64-pc-windows-msvc"`.)
pub(crate) fn default_target_triple() -> String {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "arm64-apple-macosx15.0.0".to_string()
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "x86_64-apple-macosx15.0.0".to_string()
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu".to_string()
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu".to_string()
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "aarch64-pc-windows-msvc".to_string()
    } else if cfg!(target_os = "windows") {
        "x86_64-pc-windows-msvc".to_string()
    } else {
        "arm64-apple-macosx15.0.0".to_string()
    }
}

/// Map a Perry `--target <name>` string to the LLVM triple used by
/// `clang -target <triple>` / `llc -mtriple=<triple>`. The short
/// names are the public `--target` surface exposed by the CLI;
/// returning `None` leaves the triple to the host default.
///
/// Supported:
///  * `ios`, `ios-simulator`           → arm64-apple-ios17.0{,-simulator}
///  * `visionos`, `visionos-simulator` → arm64-apple-xros1.0{,-simulator}
///  * `watchos`                        → arm64-apple-watchos26.0 (S9+)
///  * `watchos-simulator`              → arm64-apple-watchos10.0-simulator
///  * `tvos`, `tvos-simulator`         → arm64-apple-tvos17.0{,-simulator}
///  * `android`                        → aarch64-unknown-linux-android
///  * `linux` / `linux-x86_64`         → x86_64-unknown-linux-gnu
///  * `linux-aarch64` / `linux-arm64`  → aarch64-unknown-linux-gnu
///  * `linux-musl` (x86_64 alias)      → x86_64-unknown-linux-musl (fully static)
///  * `linux-aarch64-musl`             → aarch64-unknown-linux-musl (fully static)
///  * `macos` (aarch64 alias)          → arm64-apple-macosx15.0.0
///  * `macos-x86_64`                   → x86_64-apple-macosx15.0.0
///  * `windows`                        → x86_64-pc-windows-msvc
///  * anything else                    → None (use host default)
pub fn resolve_target_triple(name: &str) -> Option<String> {
    match name {
        // An Apple triple carries the deployment target the link uses: without
        // a version LLVM writes no platform into the object, and `ld` warns
        // that it has to assume one.
        "ios" => Some("arm64-apple-ios17.0".to_string()),
        "ios-simulator" => Some("arm64-apple-ios17.0-simulator".to_string()),
        "visionos" => Some("arm64-apple-xros1.0".to_string()),
        "visionos-simulator" => Some("arm64-apple-xros1.0-simulator".to_string()),
        // arm64_32 (Series 4-8 / SE) when opted in via PERRY_WATCHOS_ARM64_32;
        // otherwise arm64 (S9+). Sets the arch of the emitted TS object files,
        // which must match the runtime/native-lib/link triples.
        "watchos" if std::env::var("PERRY_WATCHOS_ARM64_32").is_ok() => {
            let min = std::env::var("PERRY_WATCHOS_MIN").unwrap_or_else(|_| "11.0".to_string());
            Some(format!("arm64_32-apple-watchos{min}"))
        }
        "watchos" => Some("arm64-apple-watchos26.0".to_string()),
        "watchos-simulator" => Some("arm64-apple-watchos10.0-simulator".to_string()),
        // Standalone WASI (#11375): only a compiler built with `target-wasi`
        // knows the name; a default build keeps resolving it to None.
        "wasi" if cfg!(feature = "target-wasi") => Some("wasm32-unknown-wasip2".to_string()),
        // The WASI preview1 flavour: a core module for hosts without the
        // component model. The runtime and the link use `wasm32-wasip1`.
        "wasip1" if cfg!(feature = "target-wasi") => Some("wasm32-unknown-wasip1".to_string()),
        "tvos" => Some("arm64-apple-tvos17.0".to_string()),
        "tvos-simulator" => Some("arm64-apple-tvos17.0-simulator".to_string()),
        "harmonyos" => Some("aarch64-unknown-linux-ohos".to_string()),
        "harmonyos-simulator" => Some("x86_64-unknown-linux-ohos".to_string()),
        "android" => {
            Some(concat!("aarch64-unknown-linux-android", crate::android_api_level!()).to_string())
        }
        // #5742: Android x86_64 (emulator / x86_64 devices). Without this arm
        // `resolve_target_triple` returned None for `--target android-x86_64`,
        // so codegen fell back to the host triple (e.g. x86_64-pc-windows-msvc)
        // and emitted COFF objects, which the Android linker rejects with
        // `unknown file type`. Mirrors the `-unknown-` LLVM-triple form of the
        // arm64 `android` arm above (cf. harmonyos / harmonyos-simulator).
        "android-x86_64" => {
            Some(concat!("x86_64-unknown-linux-android", crate::android_api_level!()).to_string())
        }
        // Wear OS is Android-on-a-watch: same arm64 Android object format.
        "wearos" => {
            Some(concat!("aarch64-unknown-linux-android", crate::android_api_level!()).to_string())
        }
        "linux" | "linux-x86_64" => Some("x86_64-unknown-linux-gnu".to_string()),
        "linux-aarch64" | "linux-arm64" => Some("aarch64-unknown-linux-gnu".to_string()),
        // musl targets — fully static binaries that run on Lambda
        // provided.al2023, scratch/distroless containers, Cloud Run, etc.
        // (no glibc loader dependency). See link/platform_cmd.rs for the
        // `-static` musl link path and #4826.
        "linux-musl" | "linux-x86_64-musl" => Some("x86_64-unknown-linux-musl".to_string()),
        "linux-aarch64-musl" => Some("aarch64-unknown-linux-musl".to_string()),
        "macos" => Some("arm64-apple-macosx15.0.0".to_string()),
        "macos-x86_64" => Some("x86_64-apple-macosx15.0.0".to_string()),
        "windows" | "windows-winui" if cfg!(target_os = "windows") => Some(default_target_triple()),
        "windows" | "windows-winui" | "windows-x86_64" => {
            Some("x86_64-pc-windows-msvc".to_string())
        }
        "windows-aarch64" | "windows-arm64" => Some("aarch64-pc-windows-msvc".to_string()),
        _ => None,
    }
}

/// Public `--target` aliases accepted by [`resolve_target_triple`]. Includes
/// feature-gated targets, which the resolver may reject when disabled. Keep
/// this beside the resolver so target coverage cannot drift.
pub const TARGET_NAMES: &[&str] = &[
    "ios",
    "ios-simulator",
    "visionos",
    "visionos-simulator",
    "watchos",
    "watchos-simulator",
    "wasi",
    "wasip1",
    "tvos",
    "tvos-simulator",
    "harmonyos",
    "harmonyos-simulator",
    "android",
    "android-x86_64",
    "wearos",
    "linux",
    "linux-x86_64",
    "linux-aarch64",
    "linux-arm64",
    "linux-musl",
    "linux-x86_64-musl",
    "linux-aarch64-musl",
    "macos",
    "macos-x86_64",
    "windows",
    "windows-winui",
    "windows-x86_64",
    "windows-aarch64",
    "windows-arm64",
];

/// Return rustc's `target_os` value for a rustc or LLVM triple, or an accepted
/// Perry target name. LLVM spells several Apple OSes differently (`darwin`,
/// `macosx`, `xros`), and Android/HarmonyOS triples include a `linux` ABI token.
/// Unrecognized OS components stay `None` so target consumers take their
/// conservative fallback.
pub fn target_os_of(triple: &str) -> Option<&'static str> {
    let triple = triple.to_ascii_lowercase();
    let components: Vec<&str> = triple.split('-').collect();

    // These must precede `linux`: their triples commonly include that token.
    if components.contains(&"ohos") || components.contains(&"harmonyos") {
        return Some("ohos");
    }
    if components
        .iter()
        .any(|c| *c == "android" || has_numeric_version_suffix(c, "android"))
        || components.contains(&"androideabi")
        || components.contains(&"wearos")
    {
        return Some("android");
    }

    for component in components {
        let os = if component == "darwin"
            || has_numeric_version_suffix(component, "darwin")
            || component == "macos"
            || component == "macosx"
            || has_numeric_version_suffix(component, "macosx")
        {
            Some("macos")
        } else if component == "visionos"
            || component == "xros"
            || has_numeric_version_suffix(component, "xros")
        {
            Some("visionos")
        } else if component == "ios" || has_numeric_version_suffix(component, "ios") {
            Some("ios")
        } else if component == "tvos" || has_numeric_version_suffix(component, "tvos") {
            Some("tvos")
        } else if component == "watchos" || has_numeric_version_suffix(component, "watchos") {
            Some("watchos")
        } else if component == "windows" {
            Some("windows")
        } else if component == "linux" {
            Some("linux")
        } else if component == "wasi"
            || component.strip_prefix("wasip").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit())
            })
        {
            Some("wasi")
        } else {
            match component {
                "freebsd" => Some("freebsd"),
                "netbsd" => Some("netbsd"),
                "openbsd" => Some("openbsd"),
                "dragonfly" => Some("dragonfly"),
                _ => None,
            }
        };
        if os.is_some() {
            return os;
        }
    }
    None
}

fn has_numeric_version_suffix(component: &str, prefix: &str) -> bool {
    component.strip_prefix(prefix).is_some_and(|suffix| {
        suffix
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_digit())
    })
}

#[cfg(test)]
mod target_os_tests {
    use super::{TARGET_NAMES, default_target_triple, resolve_target_triple, target_os_of};

    #[test]
    fn target_aliases_resolve_and_classify_to_the_rust_target_os() {
        for name in TARGET_NAMES {
            let expected = match *name {
                "ios" | "ios-simulator" => "ios",
                "visionos" | "visionos-simulator" => "visionos",
                "watchos" | "watchos-simulator" => "watchos",
                "wasi" | "wasip1" => "wasi",
                "tvos" | "tvos-simulator" => "tvos",
                "harmonyos" | "harmonyos-simulator" => "ohos",
                "android" | "android-x86_64" | "wearos" => "android",
                "linux" | "linux-x86_64" | "linux-aarch64" | "linux-arm64" | "linux-musl"
                | "linux-x86_64-musl" | "linux-aarch64-musl" => "linux",
                "macos" | "macos-x86_64" => "macos",
                "windows" | "windows-winui" | "windows-x86_64" | "windows-aarch64"
                | "windows-arm64" => "windows",
                _ => panic!("unclassified target alias {name}"),
            };
            assert_eq!(target_os_of(name), Some(expected), "alias {name}");
            let Some(triple) = resolve_target_triple(name) else {
                // WASI is deliberately available only in target-wasi builds.
                assert!(matches!(*name, "wasi" | "wasip1"));
                assert_eq!(target_os_of(name), Some(expected));
                continue;
            };
            assert_eq!(target_os_of(&triple), Some(expected), "{name}: {triple}");
        }
    }

    /// Without an OS version LLVM writes no platform load command, and `ld`
    /// warns on every object that it has to assume one.
    #[test]
    fn apple_triples_carry_a_deployment_target() {
        let apple = TARGET_NAMES
            .iter()
            .filter_map(|name| resolve_target_triple(name))
            .filter_map(|triple| triple.split_once("-apple-").map(|(_, os)| os.to_string()));
        let mut seen = 0;
        for os in apple {
            seen += 1;
            assert!(os.contains(|c: char| c.is_ascii_digit()), "{os}");
        }
        assert_eq!(seen, 10);
    }

    #[test]
    fn linux_architecture_aliases_resolve_to_matching_triples() {
        assert_eq!(
            resolve_target_triple("linux-x86_64").as_deref(),
            Some("x86_64-unknown-linux-gnu")
        );
        assert_eq!(
            resolve_target_triple("linux-arm64").as_deref(),
            Some("aarch64-unknown-linux-gnu")
        );
    }

    #[test]
    fn target_os_classifier_handles_rustc_and_llvm_spellings() {
        let cases = [
            ("aarch64-apple-darwin", "macos"),
            ("x86_64-apple-darwin23.0.0", "macos"),
            ("arm64-apple-macosx15.0.0", "macos"),
            ("aarch64-pc-windows-msvc", "windows"),
            ("x86_64-unknown-linux-musl", "linux"),
            ("wasm32-unknown-wasip2", "wasi"),
            ("wasm32-unknown-wasip1", "wasi"),
            ("aarch64-apple-ios", "ios"),
            ("arm64-apple-tvos17.0-simulator", "tvos"),
            ("arm64-apple-watchos10.0-simulator", "watchos"),
            ("arm64-apple-xros1.0-simulator", "visionos"),
            ("aarch64-apple-visionos", "visionos"),
            ("aarch64-unknown-linux-android", "android"),
            ("aarch64-unknown-linux-android29", "android"),
            ("armv7-linux-androideabi", "android"),
            ("aarch64-unknown-linux-ohos", "ohos"),
            ("macos", "macos"),
            ("visionos", "visionos"),
        ];
        for (triple, expected) in cases {
            assert_eq!(target_os_of(triple), Some(expected), "{triple}");
        }
        for non_triple in [
            "x86_64-unknown-notlinux",
            "x86_64-apple-darwinish",
            "x86_64-pc-windowsish-msvc",
        ] {
            assert_eq!(target_os_of(non_triple), None, "{non_triple}");
        }
    }

    #[test]
    fn default_target_os_matches_this_compilers_cfg() {
        let expected = if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "windows") {
            "windows"
        } else {
            std::env::consts::OS
        };
        assert_eq!(target_os_of(&default_target_triple()), Some(expected));
    }
}

/// True for macOS triples only (`*-apple-macosx*` LLVM-style, or
/// `*-apple-darwin*` rustc-style when a raw triple is passed through).
/// Deliberately false for every other Apple platform (`apple-ios`,
/// `apple-tvos`, `apple-xros`, `apple-watchos`): the `.app` CWD fix in
/// `perry_macos_bundle_chdir` is macOS-only, and emitting the call on
/// non-macOS targets makes their links depend on the runtime archive
/// carrying a macOS-only symbol (#4856).
pub(super) fn is_macos_triple(triple: &str) -> bool {
    target_os_of(triple) == Some("macos")
}

/// Define every buffer alias scope the module's functions committed: one
/// shared domain, then per scope `S` its node, its single-scope list `S+1`
/// and its noalias list `S+2` (every other scope). All ids come from the
/// module's one metadata id counter (`LlModule::buffer_alias_scope_allocator`),
/// so no count of scopes can make two definitions share an id.
pub(crate) fn emit_buffer_alias_metadata(llmod: &mut LlModule) {
    let scopes = llmod.buffer_alias_scopes().to_vec();
    if scopes.is_empty() {
        return;
    }
    let domain = llmod.allocate_metadata_id();
    llmod.add_metadata_line(format!("!{domain} = distinct !{{!{domain}}}"));
    for &scope in &scopes {
        llmod.add_metadata_line(format!("!{scope} = distinct !{{!{scope}, !{domain}}}"));
        llmod.add_metadata_line(format!("!{} = !{{!{scope}}}", scope + 1));
        let others: Vec<String> = scopes
            .iter()
            .filter(|other| **other != scope)
            .map(|other| format!("!{other}"))
            .collect();
        // A single buffer still gets its (empty) noalias set so the
        // `!noalias !{S+2}` reference resolves.
        llmod.add_metadata_line(format!("!{} = !{{{}}}", scope + 2, others.join(", ")));
    }
}

/// Issue #100: emit the IR that populates this module's
/// `@__perry_ns_<module_prefix>` global from the resolved namespace
/// entry list. Called at the end of `__perry_init_<prefix>` (or `main`
/// for the entry module) AFTER the module's top-level statements have
/// finished — at that point every local export's binding is set, and
/// every dependency's `__init` has already run (topo-sort guarantees
/// `ExportAll` / `ReExport` sources are initialised first), so
/// cross-module getters are safe to call.
///
/// The IR sequence per call:
///
///   1. Alloca four parallel stack arrays sized `[N x ?]` — keys (ptr),
///      key_lens (i32), values (double), live-binding flags (i8).
///   2. For each entry i in `namespace_entries`:
///      - Store `getelementptr inbounds [L x i8], ptr @.strK, i64 0, i64 0`
///        into `keys[i]` and `L` into `key_lens[i]`.
///      - Compute the value JSValue per `NamespaceEntryKind` and store
///        into `values[i]`.
///   3. Call `js_create_namespace(N, ptr keys, ptr key_lens, ptr values,
///      ptr live_flags)`.
///   4. Store the result into `@__perry_ns_<module_prefix>`.
///
/// Always emits the `js_create_namespace` call + store, even when
/// `entries` is empty. This is required for Issue #842 (side-effect-only
/// dynamic-import targets — no exports, but the consumer still needs a
/// non-NaN `@__perry_ns_<prefix>` to load). The runtime tolerates
/// `n == 0` and returns an empty NaN-boxed object. The caller is
/// responsible for ensuring `key_globals.len() == entries.len()`.
pub(super) fn namespace_live_getter_wrapper_symbol(
    module_prefix: &str,
    entry_index: usize,
) -> String {
    format!("__perry_ns_get_{module_prefix}__{entry_index}")
}

pub(super) fn emit_namespace_populator(
    ctx: &mut crate::expr::FnCtx<'_>,
    entries: &[NamespaceEntry],
    key_globals: &[(String, usize)],
    module_prefix: &str,
    permanent_image: bool,
    adopt_cjs_exports: bool,
) {
    let reach_before = super::reach_report::namespace_begin(ctx.func);
    debug_assert_eq!(entries.len(), key_globals.len());
    // Issue #842: side-effect-only dynamic-import targets land here
    // with `entries.is_empty()`. The runtime `js_create_namespace`
    // tolerates `n == 0` and returns a fresh empty object — exactly
    // what an export-less module's namespace should look like. We
    // still alloca minimum-size buffers (`[1 x ?]`) and pass the
    // pointers + n=0 so the runtime never dereferences them; the
    // per-entry loop simply doesn't execute.
    let n = entries.len();
    let buf_len = n.max(1);
    // The namespace's compiler-owned layout, when it has one: the object is
    // born in its final shape and only the values are passed.
    let layout_keys = crate::layout_desc::namespace_layout(
        entries,
        permanent_image,
        ctx.target_triple,
        adopt_cjs_exports,
    );
    let layout = layout_keys.is_some();

    // Alloca the four parallel buffers — in the entry block, like every
    // alloca (#10463).
    let keys_buf = ctx.func.alloca_entry_array(PTR, buf_len);
    let lens_buf = ctx.func.alloca_entry_array(I32, buf_len);
    // A layout's last slot is `@@toStringTag`'s value.
    let vals_buf = ctx
        .func
        .alloca_entry_array(DOUBLE, buf_len + usize::from(layout));
    let live_buf = ctx.func.alloca_entry_array(I8, buf_len);

    // #7210 (2): `vals_buf` is a plain stack alloca, not a shadow slot the
    // collector scans. Each entry's value is a NaN-boxed JSValue that can be
    // a real GC pointer (a closure singleton, a nested namespace object, a
    // re-exported var read through an arbitrary getter), and materialising
    // entry i+1 (`js_closure_alloc_singleton`, or calling an exported
    // getter) can allocate -- so storing entry i into `vals_buf` and then
    // moving on left it an unrooted stack copy while later entries were
    // computed. Root every value as it is produced, in one `RootedGroup` for
    // the whole populator, and defer every `vals_buf` store to a second pass
    // that runs back-to-back with the `js_create_namespace` call below —
    // nothing in that second pass can collect, so the buffer is guaranteed
    // fresh at the moment the runtime reads it.
    let mut handles = Vec::with_capacity(n);
    crate::rooting::with_rooted_group(ctx, buf_len, |ctx, group| {
        // Per-entry: store key ptr + len, and root the value.
        for (i, entry) in entries.iter().enumerate() {
            let (key_global, key_len) = &key_globals[i];
            let idx_str = format!("{}", i);
            let blk = ctx.block();

            // The generic construction takes each key's name and length; a
            // layout names them itself.
            if !layout {
                // keys[i] = @<key_global> as ptr
                let key_slot = blk.gep(PTR, &keys_buf, &[(I64, &idx_str)]);
                blk.store(PTR, &format!("@{}", key_global), &key_slot);

                // key_lens[i] = byte_len
                let len_slot = blk.gep(I32, &lens_buf, &[(I64, &idx_str)]);
                blk.store(I32, &format!("{}", key_len), &len_slot);
            }

            if !layout {
                let is_live_binding = crate::layout_desc::namespace_entry_is_live(entry);
                let live_slot = blk.gep(I8, &live_buf, &[(I64, &idx_str)]);
                blk.store(I8, if is_live_binding { "1" } else { "0" }, &live_slot);
            }

            // Materialise the value per kind. We drop the `blk` borrow so
            // each sub-emission can re-borrow ctx mutably for runtime calls
            // / declares; then root it in this scope's group.
            let val_str = match &entry.kind {
                NamespaceEntryKind::LocalVar { .. } | NamespaceEntryKind::ForeignVar { .. } => {
                    let wrapper = namespace_live_getter_wrapper_symbol(module_prefix, i);
                    let blk = ctx.block();
                    let info = blk.fn_info_ref(&wrapper);
                    let handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
                    crate::expr::nanbox_pointer_inline(blk, &handle)
                }
                NamespaceEntryKind::LocalFunction { wrap_symbol } => {
                    let blk = ctx.block();
                    let info = blk.fn_info_ref(wrap_symbol);
                    let handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
                    crate::expr::nanbox_pointer_inline(blk, &handle)
                }
                NamespaceEntryKind::LocalClass { class_id } => {
                    // The class's function object, as `Expr::ClassRef` lowers.
                    crate::expr::emit_class_value_cached(ctx, *class_id)
                }
                NamespaceEntryKind::ForeignFunction {
                    source_prefix,
                    source_local,
                    param_count,
                } => {
                    // Function-shaped re-exports must materialize a function
                    // value, not call the function while building the namespace.
                    // Source modules emit `__perry_wrap_perry_fn_<src>__<name>`
                    // for every user function; hand that wrapper to the same
                    // singleton allocator used by local function exports.
                    let wrapper_name =
                        crate::symbol_names::function_wrapper(&source_prefix, &source_local);
                    let arity = *param_count;
                    let wrapper_params = crate::expr::body_call::js_body_param_types(arity);
                    ctx.pending_declares
                        .push((wrapper_name.clone(), DOUBLE, wrapper_params));
                    let blk = ctx.block();
                    let info = blk.fn_info_ref(&wrapper_name);
                    let handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
                    crate::expr::nanbox_pointer_inline(blk, &handle)
                }
                // `export * as X`: a live accessor whose getter wrapper
                // (artifacts.rs) reads X's namespace at read time. Loading it
                // here would freeze `undefined` into the entry when X's
                // namespace is not built yet: this module's own (#10160), or
                // another module's while an import cycle builds this one
                // first (#11826).
                NamespaceEntryKind::NestedNamespace { .. } => {
                    let wrapper = namespace_live_getter_wrapper_symbol(module_prefix, i);
                    let blk = ctx.block();
                    let info = blk.fn_info_ref(&wrapper);
                    let handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
                    crate::expr::nanbox_pointer_inline(blk, &handle)
                }
                NamespaceEntryKind::DeferredNamespace { source_prefix } => {
                    ctx.block()
                        .call(DOUBLE, &format!("{source_prefix}__deferred_namespace"), &[])
                }
                NamespaceEntryKind::NativeNamespace { specifier } => {
                    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
                    let name_idx = ctx.strings.intern(name);
                    let name_global = format!("@{}", ctx.strings.entry(name_idx).bytes_global);
                    let name_len = name.len().to_string();
                    let blk = ctx.block();
                    if let Some(install) = crate::nm_install::nm_install_symbol(name) {
                        blk.call_void(install, &[]);
                    }
                    blk.call(
                        DOUBLE,
                        "js_create_native_module_namespace",
                        &[(PTR, &name_global), (I64, &name_len)],
                    )
                }
            };

            handles.push(group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &val_str, true));
        }

        // Flush pass: re-read each value from its root -- picking up any
        // relocation the loop above caused -- and store it into `vals_buf`.
        // No call runs between these stores and the `js_create_namespace`
        // call that follows, so every slot the runtime reads is live.
        for (i, handle) in handles.iter().enumerate() {
            let idx_str = format!("{}", i);
            let fresh = group.reread_emitted(ctx, *handle);
            let blk = ctx.block();
            let val_slot = blk.gep(DOUBLE, &vals_buf, &[(I64, &idx_str)]);
            blk.store(DOUBLE, &fresh, &val_slot);
        }
        anyhow::Ok(())
    })
    .expect("emit_namespace_populator's rooted group body is infallible");

    // Call `js_create_namespace(n, keys, key_lens, values, live_flags)` and store
    // the result into the namespace global. The result is a NaN-boxed
    // POINTER_TAG ObjectHeader; the global is already GC-rooted by
    // `ModuleRoots` is NOT — namespace globals
    // aren't in `module_globals`. Register the address as a root here
    // so the object survives subsequent GC cycles.
    let n_str = format!("{}", n);
    let tag = if layout {
        let idx = ctx.strings.intern(crate::layout_desc::NAMESPACE_TAG);
        Some(format!("@{}", ctx.strings.entry(idx).handle_global))
    } else {
        None
    };
    let blk = ctx.block();
    // A CommonJS namespace that adopts run-time `module.exports` keys has no
    // fixed key set, so it is never born on a layout (`namespace_layout`).
    let create = if adopt_cjs_exports {
        "js_create_cjs_namespace"
    } else {
        "js_create_namespace"
    };
    let result = if let Some(tag) = tag {
        // The interned tag string: no call runs between this load and the
        // birth that reads it.
        let tag_value = blk.load(DOUBLE, &tag);
        let tag_slot = blk.gep(DOUBLE, &vals_buf, &[(I64, &n_str)]);
        blk.store(DOUBLE, &tag_value, &tag_slot);
        let desc = format!(
            "@{}",
            crate::layout_desc::namespace_desc_symbol(
                layout_keys.as_deref().expect("a namespace layout has keys")
            )
        );
        blk.call(
            DOUBLE,
            "js_create_namespace_layout",
            &[(PTR, &desc), (PTR, &vals_buf)],
        )
    } else {
        blk.call(
            DOUBLE,
            create,
            &[
                (I32, &n_str),
                (PTR, &keys_buf),
                (PTR, &lens_buf),
                (PTR, &vals_buf),
                (PTR, &live_buf),
            ],
        )
    };
    let ns_name = format!("__perry_ns_{}", module_prefix);
    crate::expr::emit_root_nanbox_store_on_block(blk, &result, &format!("@{}", ns_name));
    let addr_i64 = blk.ptrtoint(&format!("@{}", ns_name), I64);
    blk.call_void("js_gc_register_global_root", &[(I64, &addr_i64)]);
    if let Some(before) = reach_before {
        super::reach_report::namespace_end(ctx.func, module_prefix, before);
    }
}

#[cfg(test)]
mod sanitize_tests {
    use super::{sanitize, scoped_fn_name, scoped_method_name};
    use crate::symbol_names::encode_identifier;

    /// Issue #6927: the generated-clone namespace (`{public}$<suffix>`) is
    /// unforgeable because user-name encodings never emit `$`. If either
    /// ever lets a `$` through, a user member could compose a public symbol
    /// equal to a generated clone symbol and silently usurp it
    /// (`deduped_function_refs` keeps the first definition).
    #[test]
    fn sanitize_never_emits_the_reserved_generated_suffix_separator() {
        for hostile in [
            "foo$generic",
            "$dup1",
            "a$b$c",
            "foo__generic", // old forgeable spelling — plain, passes through, harmless now
            "#$",
            "℘$typed_f64",
        ] {
            assert!(
                !sanitize(hostile).contains('$'),
                "sanitize({hostile:?}) leaked a `$`: {:?}",
                sanitize(hostile)
            );
            assert!(
                !encode_identifier(hostile).contains('$'),
                "encode_identifier({hostile:?}) leaked a `$`: {:?}",
                encode_identifier(hostile)
            );
        }
        // And therefore no composed public symbol contains one either.
        assert!(!scoped_fn_name("m", "add$typed_f64").contains('$'));
        assert!(!scoped_method_name("m", "C$x", "foo$generic").contains('$'));
    }
}

#[cfg(test)]
mod guarded_specialization_preinline_tests {
    use super::{
        GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES, guarded_specialization_fits_preinline_budget,
    };

    #[test]
    fn generated_ir_budget_is_inclusive_and_bounded() {
        assert!(guarded_specialization_fits_preinline_budget(
            GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES
        ));
        assert!(!guarded_specialization_fits_preinline_budget(
            GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES + 1
        ));
    }
}

#[cfg(test)]
mod resolve_target_triple_tests {
    use super::resolve_target_triple;

    #[test]
    fn android_targets_resolve_to_android_elf_triples() {
        // #5742: `android-x86_64` must resolve, not fall back to the host triple. Both Android
        // arms use the `-unknown-linux-android`
        // LLVM form so the emitted objects are ELF for the right arch.
        assert_eq!(
            resolve_target_triple("android").as_deref(),
            Some("aarch64-unknown-linux-android29")
        );
        assert_eq!(
            resolve_target_triple("android-x86_64").as_deref(),
            Some("x86_64-unknown-linux-android29")
        );
        // Unknown targets still fall through to None.
        assert_eq!(resolve_target_triple("android-mips"), None);
    }

    #[test]
    fn explicit_windows_targets_resolve_to_coff_triples() {
        assert_eq!(
            resolve_target_triple("windows-x86_64").as_deref(),
            Some("x86_64-pc-windows-msvc")
        );
        for target in ["windows-aarch64", "windows-arm64"] {
            assert_eq!(
                resolve_target_triple(target).as_deref(),
                Some("aarch64-pc-windows-msvc")
            );
        }
    }
}

#[cfg(test)]
mod native_roots_target_tests {
    use super::*;

    /// The default is "native roots where the runtime can walk, shadow stack
    /// where it cannot". If this predicate is LOOSER than `gc_map`'s refusals,
    /// the compile fails outright for those targets instead of falling back —
    /// so these two lists must stay in agreement, and this test is the pin.
    #[test]
    fn native_roots_default_matches_the_targets_gc_map_will_emit_for() {
        for triple in [
            "arm64-apple-macosx",
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "aarch64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl",
            "x86_64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
        ] {
            set_native_roots_for_target(triple);
            assert!(
                rs4gc_enabled(),
                "{triple} has a working walker — native roots should be the default"
            );
        }

        for triple in [
            // ILP32: 32-bit pointers, and the runtime's map loader is gated to
            // 64-bit Apple, so a map here would be read by nothing.
            "arm64_32-apple-watchos",
            // COFF + ARM64: no Windows walker for that register model, so no
            // frame would ever be visited.
            "aarch64-pc-windows-msvc",
            // Although the LLVM triple contains `linux`, rustc exposes OHOS as
            // `target_os = ohos`, and Perry has no native-map reader for it.
            "aarch64-unknown-linux-ohos",
            // Architectures with no walker at all.
            "riscv64gc-unknown-linux-gnu",
            "wasm32-unknown-unknown",
        ] {
            set_native_roots_for_target(triple);
            assert!(
                !rs4gc_enabled(),
                "{triple} has no walker — must fall back to the shadow stack, \
                 not hard-fail in gc_map"
            );
        }
    }
}

/// `PERRY_CALLEE_BINDING_RESOLUTION` gate (default on): resolve loop-called
/// immutable callee bindings once at body entry. `=0`/`off`/`false` restores
/// per-call `js_closure_callN` dispatch for A/B bisection.
pub(super) fn callee_binding_resolution_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_CALLEE_BINDING_RESOLUTION"))
}

/// Populate `resolved_plain_callback_targets` for loop-called immutable callee
/// bindings — the generalization of `codegen/method.rs`'s callback-parameter
/// resolution to plain function and closure bodies, and to captured bindings
/// and module globals.
///
/// Every read here is RAW and cannot throw: a parameter or plain local is a
/// slot load; a captured binding is a capture-slot load (plus a
/// `js_box_get_bits` cell read for a boxed capture — the untrusted entry,
/// which returns the TDZ sentinel rather than throwing); a module global is a
/// global load. A sentinel or non-closure value simply resolves to null and
/// every call keeps its full-dispatcher fallback, so a body that runs before a
/// captured binding initializes behaves exactly as before. The binding being
/// unassigned module-wide (the collector's admission) is what makes the
/// entry-resolved identity stand for every later call, up to a declaration of
/// the binding in this body: each resume of a generator or async state machine
/// runs its captured locals' declarations again ([`forget_entry_callees`]).
///
/// The `Function` type-hint check mirrors the guarded direct-dispatch arm in
/// `lower_call/early_branches.rs` — the ONLY consumer of the map — so a
/// resolution is never emitted for a binding whose call sites cannot use it.
pub(super) fn emit_callee_binding_resolutions(
    ctx: &mut crate::expr::FnCtx<'_>,
    body: &[perry_hir::Stmt],
    param_ids: &std::collections::HashSet<u32>,
    // `None` = the caller has no module-wide reassignment oracle; only
    // parameters (whose writes are all in this body) are admitted then.
    module_rebinds: Option<&crate::collectors::spec_abi_sites::ModuleRebinds>,
    this_closure_available: bool,
) -> anyhow::Result<()> {
    use crate::types::{DOUBLE, I32, I64, PTR};
    if !callee_binding_resolution_enabled() {
        return Ok(());
    }
    // Captures and module globals are admitted only with a module-wide
    // reassignment oracle. The maps are passed as they are: collecting the
    // module's global ids into a fresh set here, once per function, made this
    // quadratic in a bundle's size.
    let empty = std::collections::HashSet::new();
    let no_captures = std::collections::HashMap::new();
    let no_globals = std::collections::HashMap::new();
    let (capture_ids, module_global_ids) = if module_rebinds.is_some() {
        (&ctx.closure_captures, ctx.module_globals)
    } else {
        (&no_captures, &no_globals)
    };
    let candidates = crate::collectors::collect_loop_called_callee_bindings(
        body,
        param_ids,
        capture_ids,
        module_global_ids,
        module_rebinds.map_or(&empty, |rebinds| &rebinds.writes),
    );
    if candidates.is_empty() {
        return Ok(());
    }
    let declared_here = crate::collectors::rebound_locals(body);
    for (id, arity) in candidates {
        if ctx
            .resolved_plain_callback_targets
            .contains_key(&(id, arity))
        {
            continue;
        }
        // A statically-known callee takes the known-func_id guarded direct
        // path — a static, inlinable call — which beats the entry-resolved
        // indirect call this map would install.
        if ctx.local_closure_func_ids.contains_key(&id)
            || (!ctx.wpfacts_off
                && !ctx.target_triple.contains("wasm")
                && ctx.wpfacts.local_bodies.contains_key(&id))
        {
            continue;
        }
        // A `Function`-hinted binding is consumed by the guarded
        // direct-dispatch arm. An UNTYPED (or `Any`) PARAMETER is consumed by
        // the closure-call fallthrough's map check instead — that is the
        // esbuild `__commonJS`/`__esm` shape, where every module factory's
        // callback parameter erases to `Any` and paid the full dispatcher per
        // call. A binding hinted as something else stays out: the resolution
        // could only ever return null for it.
        let hint = ctx.local_type_hint(&id);
        let function_hinted = matches!(
            hint,
            Some(perry_hir::types::Type::Function(function))
                if !function.is_async && !function.is_generator
        );
        let any_param =
            param_ids.contains(&id) && matches!(hint, None | Some(perry_hir::types::Type::Any));
        if !function_hinted && !any_param {
            continue;
        }
        let value_box = if let Some(&capture_idx) = ctx.closure_captures.get(&id) {
            if !this_closure_available {
                continue;
            }
            if ctx.boxed_vars.contains(&id) {
                // This body can step the generator that declares the `var`.
                if module_rebinds.is_some_and(|rebinds| rebinds.resumed_vars.contains(&id)) {
                    continue;
                }
                let cell_bits =
                    if let Some((slot, base)) = crate::scope_env::access::load_base(ctx, id)? {
                        crate::scope_env::access::read_bits(ctx, id, slot, &base)
                    } else if let Some(cell) = crate::expr::load_boxed_local_pointer(ctx, id)? {
                        ctx.block().call(I64, "js_box_get_bits", &[(I64, &cell)])
                    } else {
                        continue;
                    };
                ctx.block().bitcast_i64_to_double(&cell_bits)
            } else {
                let index = crate::expr::private_resume_frame::slot_index(ctx, capture_idx);
                let offset = crate::expr::private_resume_frame::slot_offset(ctx, &index);
                let blk = ctx.block();
                let slot_addr = blk.add(I64, "%this_closure", &offset);
                let slot_ptr = blk.inttoptr(I64, &slot_addr);
                let bits = blk.load(I64, &slot_ptr);
                ctx.block().bitcast_i64_to_double(&bits)
            }
        } else if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
            crate::codegen::global_transfer::load_module_global(ctx, id, &global_name)
        } else if let Some(slot) = ctx.locals.get(&id).cloned() {
            if ctx.boxed_vars.contains(&id) {
                continue;
            }
            ctx.block().load(DOUBLE, &slot)
        } else {
            continue;
        };
        let handle = crate::expr::unbox_to_i64(ctx.block(), &value_box);
        let fn_ptr = ctx.block().call(
            PTR,
            "js_closure_resolve_plain_direct_call",
            &[(I64, &handle), (I32, &arity.to_string())],
        );
        if declared_here.contains(&id) {
            let slot = ctx.func.alloca_entry(PTR);
            ctx.block().store(PTR, &fn_ptr, &slot);
            ctx.entry_callee_slots.insert((id, arity), slot);
        }
        ctx.resolved_plain_callback_targets
            .insert((id, arity), fn_ptr);
    }
    Ok(())
}

/// `stmt` gives the bindings it declares a new value or a new cell: their
/// entry-resolved targets are another value's code from here on.
pub(crate) fn forget_entry_callees(ctx: &mut crate::expr::FnCtx<'_>, stmt: &perry_hir::Stmt) {
    use perry_hir::Stmt;
    if ctx.entry_callee_slots.is_empty() {
        return;
    }
    let declared = match stmt {
        Stmt::Let { id, .. } => std::slice::from_ref(id),
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => ids.as_slice(),
        _ => return,
    };
    let mut slots: Vec<String> = ctx
        .entry_callee_slots
        .iter()
        .filter(|((id, _), _)| declared.contains(id))
        .map(|(_, slot)| slot.clone())
        .collect();
    slots.sort_unstable();
    for slot in slots {
        ctx.block().store(crate::types::PTR, "null", &slot);
    }
}

/// Class callable entries forward their exact owner to this private factory.
pub(crate) fn generator_method_owner_name(body: &str) -> String {
    format!("{body}$generator_owner")
}
pub fn body_has_fixed_generator_state(body: &[perry_hir::Stmt]) -> bool {
    function_body_is_fixed_state_generator(body)
}

/// Whether the body needs the selected method's lexical function object. A
/// resumable body assigns its home to a local declared before it.
pub(crate) fn body_needs_method_owner(body: &[perry_hir::Stmt]) -> bool {
    body_has_fixed_generator_state(body)
        || body.iter().any(|s| {
            matches!(
                s,
                perry_hir::Stmt::Let {
                    init: Some(perry_hir::Expr::ClassMethodHome { .. }),
                    ..
                }
            ) || matches!(
                s,
                perry_hir::Stmt::Expr(perry_hir::Expr::LocalSet(_, value))
                    if matches!(**value, perry_hir::Expr::ClassMethodHome { .. })
            )
        })
}

/// A once-evaluated class has one lexical home: its direct body and callable
/// entry can share that body. Only generators (which retain the callable in
/// their resume state) and per-evaluation homes need an explicit owner ABI.
pub(crate) fn body_needs_explicit_method_owner(body: &[perry_hir::Stmt], fresh: bool) -> bool {
    body_has_fixed_generator_state(body) || (fresh && body_needs_method_owner(body))
}

#[derive(Clone, Copy)]
pub(crate) struct CallableTargetState {
    native: bool,
    ilp32: bool,
    outline: bool,
    jscvt: bool,
    error_frames: bool,
    debug_frames_kept: bool,
    #[cfg(any(test, feature = "testing"))]
    pinned: Option<bool>,
}
pub(crate) fn callable_target_state() -> CallableTargetState {
    CallableTargetState {
        native: NATIVE_ROOTS_TARGET_OK.with(|s| s.get()),
        ilp32: ILP32_TARGET.with(|s| s.get()),
        outline: FULL_OUTLINE_IC.with(|s| s.get()),
        jscvt: JSCVT.with(|s| s.get()),
        error_frames: ERROR_FRAMES_TARGET.with(|s| s.get()),
        debug_frames_kept: DEBUG_FRAMES_KEPT.with(|s| s.get()),
        #[cfg(any(test, feature = "testing"))]
        pinned: NATIVE_ROOTS_OVERRIDE.with(|s| s.get()),
    }
}
impl CallableTargetState {
    pub(crate) fn install(self) {
        NATIVE_ROOTS_TARGET_OK.with(|s| s.set(self.native));
        ILP32_TARGET.with(|s| s.set(self.ilp32));
        FULL_OUTLINE_IC.with(|s| s.set(self.outline));
        JSCVT.with(|s| s.set(self.jscvt));
        ERROR_FRAMES_TARGET.with(|s| s.set(self.error_frames));
        DEBUG_FRAMES_KEPT.with(|s| s.set(self.debug_frames_kept));
        #[cfg(any(test, feature = "testing"))]
        NATIVE_ROOTS_OVERRIDE.with(|s| s.set(self.pinned));
    }
}
