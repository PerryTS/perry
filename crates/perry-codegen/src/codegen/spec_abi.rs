//! Representation-selection Phase 2 (RFC `docs/representation-selection-rfc.md`
//! §5.4): the specialized calling convention — bounded monomorphization.
//!
//! Generalizes the existing three-symbol typed_abi scheme in three directions:
//!
//! 1. **Full-body specialized entries.** The specialized clone is compiled by
//!    the REAL `compile_function` parameterized on a representation tuple
//!    (`SpecParamRep` per param) — loops, branches, calls, the unrolled
//!    bcryptjs `_encipher` all lower through the ordinary statement lowerer.
//!    The public boxed entry always exists and stays the permanent ABI.
//! 2. **`TaPtr` params.** A proven typed-array param binds at entry as a
//!    proven `BufferViewSlot` (data pointer + length hoisted ONCE from the
//!    header). That hoist is sound because the typed-array HEADER itself never
//!    moves — `typed_array_alloc` places header + inline payload in the OLD
//!    arena (`GC_FLAG_TENURED`), which the nursery copying minor never
//!    relocates and old-page defrag skips (`gc_type_is_movable` is `false`
//!    for `GC_TYPE_TYPED_ARRAY`) — and because every call site passes a
//!    SEALED binding whose param is sealed in the callee too: no use can reach
//!    the array's `.buffer`, so nothing can rebind its storage to an external
//!    backing or detach it (`spec_abi_sites::buffer_exposed_bindings`). A
//!    fresh non-view typed array CAN be detached once its `.buffer` is
//!    observed (`ta.buffer.transfer()`). The older phrasing here ("typed-array storage
//!    never moves") named the wrong object: what is passed and hoisted THROUGH
//!    is the header, which is an object; only its old-arena residency makes
//!    the address stable (#6981). Do not carry this shortcut to any other
//!    representation without re-arguing it. So element accesses lower
//!    through the strong bare-load machinery with bounds checks against the
//!    entry-hoisted length — NEVER through the per-site guarded fast paths
//!    (measured to LOSE on unrolled bodies: 834 → 2732 ms).
//! 3. **Call-site-driven tuples + static dispatch.** The rep tuple comes from
//!    the `collectors::spec_abi_sites` pre-pass (call sites, not declarations),
//!    and statically-proven sites call the specialized symbol DIRECTLY — no
//!    guard, no diamond, no phi. Declaration-only proofs keep the existing
//!    guarded-diamond shape (`SpecDispatch::Guarded`).
//!
//! Specialized symbols are `internal` and reachable ONLY from same-module
//! direct `FuncRef` call sites — closures, wrappers, exports, and every
//! indirect path resolve to the public boxed symbol (asserted by
//! `spec_abi_symbol_reachability` in the tests module).

pub(crate) use super::param_guard::SpecParamGuard;
pub(crate) use crate::collectors::SpecParamRep;
use crate::types::{LlvmType, DOUBLE, I32, I64};

// A `TaPtr` parameter and what its entry reads through it.
const _: () = assert!(!crate::runtime_abi::BYTE_CELLS_MOVE);

/// `PERRY_SPECIALIZED_ABI` gate. Default on; `0`/`off`/`false` disables the
/// whole phase (no specialized entries, no static dispatch). Keyed into the
/// object cache (`object_cache.rs`) so A/B arms never share objects. A build
/// that is not for speed has no such entries.
pub(crate) fn spec_abi_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        crate::linker::builds_for_speed()
            && !matches!(
                std::env::var("PERRY_SPECIALIZED_ABI").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            )
    })
}

/// `PERRY_SPEC_PRESERVE_NONE` gate (#8175). Default on; `0`/`off`/`false`
/// keeps specialized entries on the default C convention.
///
/// This is a BISECTION knob, not a mode: it exists so both arms of an A/B
/// come from ONE compiler binary (flip the guard, not the artifact — the
/// #8175 corpus table's control arm is exactly `=0`), and it is keyed into
/// both the build cache and the object cache so arms never share objects.
/// Kill-policy accounting: the OFF state is not an untested branch — it is
/// the registry-empty configuration that
/// `a_non_recursive_clone_keeps_the_default_convention` and
/// `unsupported_targets_keep_the_default_convention` compile end-to-end in
/// CI, and the parse itself is pinned by `preserve_none_env_parse` below.
pub(crate) fn spec_preserve_none_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        preserve_none_env_allows(std::env::var("PERRY_SPEC_PRESERVE_NONE").ok().as_deref())
    })
}

/// Pure parse seam for [`spec_preserve_none_enabled`] — the `OnceLock` above
/// caches per process, so the OFF spelling can only be unit-tested here.
fn preserve_none_env_allows(value: Option<&str>) -> bool {
    !matches!(value, Some("0") | Some("off") | Some("false"))
}

/// Whether `preserve_nonecc` is usable on this target (#8175).
///
/// Same predicate family as `helpers::set_native_roots_for_target` (the
/// RS4GC target-awareness): aarch64/arm64 and x86-64 have the convention
/// implemented in LLVM's backends; watchOS `arm64_32` (ILP32) and ARM64
/// Windows are excluded — the exact pair whose frame model the rest of the
/// GC stack also refuses. Keep the two predicates' shapes in agreement.
pub(crate) fn preserve_none_target_ok(triple: &str) -> bool {
    let arch_ok = (triple.starts_with("aarch64")
        || triple.starts_with("arm64")
        || triple.starts_with("x86_64"))
        && !triple.starts_with("arm64_32");
    let windows_ok =
        (!triple.contains("windows") && !triple.contains("mingw")) || triple.starts_with("x86_64");
    arch_ok && windows_ok
}

/// `PERRY_SPECIALIZED_ABI_MAX`: module-wide cap on emitted specialized
/// entries (anti-bloat budget). Default 64. Also object-cache-keyed.
pub(crate) fn spec_abi_max() -> usize {
    use std::sync::OnceLock;
    static CACHED: OnceLock<usize> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("PERRY_SPECIALIZED_ABI_MAX")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(64)
    })
}

/// Upper bound on a specialized clone's body, in HIR nodes (statements and
/// expressions, nested closures excluded: `collectors::count_body_nodes`).
/// A body above it is not cloned: the clone would be a second giant for
/// facts bound once at entry. Measured on the bigfn fixtures, a node lowers
/// to 10-80 IR instructions (idiomatic_1k `big`: 7.6k nodes, 73k IR;
/// big_switch `step`: 9.9k nodes, 280k IR; straight_line `run`: 18k nodes,
/// 1.41M IR), so the bound sits at the 100k-IR regime where one function's
/// LLVM time turns superlinear.
pub(crate) const SPEC_MAX_BODY_NODES: usize = 8_000;

/// Whether `body` is too large to get a specialized copy.
pub(crate) fn spec_body_too_large(body: &[perry_hir::Stmt]) -> bool {
    crate::collectors::count_body_nodes(body) > SPEC_MAX_BODY_NODES
}

/// How proven call sites reach the specialized entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpecDispatch {
    /// Tier A: raw slots are proven BY CONSTRUCTION at the direct call site.
    /// Boxed container facts may additionally be validated in one call-site
    /// descriptor diamond when the raw `TaPtr` ABI prevents a public wrapper.
    Static,
    /// Tier B: reps proven only by declared types — the call site keeps the
    /// runtime-guarded diamond (guard → spec entry / boxed fallback → phi).
    Guarded,
}

/// The per-function specialization plan threaded through `CrossModuleCtx`.
#[derive(Debug, Clone)]
pub(crate) struct SpecFnPlan {
    pub reps: Vec<SpecParamRep>,
    pub dispatch: SpecDispatch,
    /// Declared-type candidates validated at the direct call boundary. A
    /// successful descriptor guard is what licenses the matching HIR proof in
    /// the clone; `None` keeps that parameter fully generic.
    pub guards: Vec<Option<SpecParamGuard>>,
    /// P2: the function is typed. Its entry is `{public}$sig`,
    /// whose parameter registers and return take the signature's
    /// representations; `reps` then only says how the body binds them. The
    /// public symbol is the boxed entry (`emit_boxed_entry`).
    pub signature: Option<super::FactsSignature>,
    /// P2 (§4.1): per parameter, the literal default the caller (or the
    /// boxed entry) applies outside `$sig`. Only non-Boxed parameters carry
    /// one; `$sig` is compiled without their default prologue.
    pub sig_defaults: Vec<Option<f64>>,
    /// P2 (CWN 11-09): the public symbol main emitted for this function; a
    /// typed function's boxed entry takes that symbol's inline attributes.
    pub sig_public: MainPublic,
    /// VR-3b: a slot of the function is a value record
    /// (`record_sig`); `signature`, `reps`, `guards` and `sig_defaults` are
    /// then per lane.
    pub record: Option<super::record_sig::RecordPlan>,
}

/// The public symbol main emits for a function (`compile_function`). `F$sig`
/// takes the admission of the body main's direct sites entered: a spec
/// clone's (`GuardedSpec`, `SpecBody`) or the public body's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MainPublic {
    /// The ordinary body (`function::apply_public_inline_attrs`).
    #[default]
    Body,
    /// The ordinary body, beside a Tier A static spec clone (`$spec_…`).
    SpecBody,
    /// The Tier B guarded trampoline (`emit_public_spec_function_trampoline`).
    GuardedSpec,
    /// The typed_abi `typed_f64`/`typed_i32` trampoline.
    TypedTrampoline,
}

/// The entry symbol `plan` names: `{public}$sig` for a typed function (P2),
/// `{public}$spec_<labels>` otherwise.
pub(crate) fn spec_entry_name(public_name: &str, plan: &SpecFnPlan) -> String {
    if plan.signature.is_some() {
        format!("{public_name}$sig")
    } else {
        spec_function_name(public_name, &plan.reps)
    }
}

/// LLVM parameter type for a rep slot.
pub(crate) fn spec_rep_llvm_ty(rep: SpecParamRep) -> LlvmType {
    match rep {
        SpecParamRep::Boxed | SpecParamRep::NumberArray | SpecParamRep::F64 => DOUBLE,
        SpecParamRep::I32 => I32,
        SpecParamRep::TaPtr { .. } | SpecParamRep::IntOrUndefined { .. } => I64,
    }
}

/// Specialized-entry symbol: `{public}$spec_<label>_<label>...`. Labels are
/// `[a-z0-9]`-only (`b`, `i32`, `f64`, `iu`, `ta<kind>[x<len>]`); the `$` separator
/// puts the name in the reserved generated-clone namespace (issue #6927 —
/// the identifier encoder never emits a raw `$`, so no
/// user-derived public symbol can ever equal a specialized entry). Composed
/// symbols never round-trip through `sanitize`.
pub(crate) fn spec_function_name(public_name: &str, reps: &[SpecParamRep]) -> String {
    let mangle: Vec<String> = reps.iter().map(|r| r.label()).collect();
    format!("{}$spec_{}", public_name, mangle.join("_"))
}

/// Whether `name` is a symbol [`spec_function_name`] made.
pub(crate) fn is_spec_entry(name: &str) -> bool {
    name.contains("$spec_")
}

/// Element-kind → class name, for stamping `local_types` inside the
/// specialized body so every type predicate sees the proof.
pub(crate) fn spec_ta_kind_class_name(kind: u8) -> Option<&'static str> {
    use perry_hir::*;
    Some(match kind {
        TYPED_ARRAY_KIND_INT8 => "Int8Array",
        TYPED_ARRAY_KIND_UINT8 => "Uint8Array",
        TYPED_ARRAY_KIND_UINT8_CLAMPED => "Uint8ClampedArray",
        TYPED_ARRAY_KIND_INT16 => "Int16Array",
        TYPED_ARRAY_KIND_UINT16 => "Uint16Array",
        TYPED_ARRAY_KIND_INT32 => "Int32Array",
        TYPED_ARRAY_KIND_UINT32 => "Uint32Array",
        TYPED_ARRAY_KIND_FLOAT32 => "Float32Array",
        TYPED_ARRAY_KIND_FLOAT64 => "Float64Array",
        _ => return None,
    })
}

/// Element kind → (`BufferElem`, width in bytes) for the entry-bound view
/// slot. Mirrors `stmt/let_stmt.rs`'s private table.
pub(crate) fn spec_ta_kind_elem_width(kind: u8) -> Option<(crate::native_value::BufferElem, u32)> {
    use crate::native_value::BufferElem;
    use perry_hir::*;
    Some(match kind {
        TYPED_ARRAY_KIND_INT8 => (BufferElem::I8, 1),
        TYPED_ARRAY_KIND_UINT8 => (BufferElem::U8, 1),
        TYPED_ARRAY_KIND_UINT8_CLAMPED => (BufferElem::U8Clamped, 1),
        TYPED_ARRAY_KIND_INT16 => (BufferElem::I16, 2),
        TYPED_ARRAY_KIND_UINT16 => (BufferElem::U16, 2),
        TYPED_ARRAY_KIND_INT32 => (BufferElem::I32, 4),
        TYPED_ARRAY_KIND_UINT32 => (BufferElem::U32, 4),
        TYPED_ARRAY_KIND_FLOAT32 => (BufferElem::F32, 4),
        TYPED_ARRAY_KIND_FLOAT64 => (BufferElem::F64, 8),
        _ => return None,
    })
}

/// Whether a tuple justifies emitting an entry at all: at least one slot whose
/// specialized form actually removes work (`I32` canonical binding or `TaPtr`
/// proven view). An all-`Boxed`/`F64` tuple is byte-identical to the public
/// entry — pure bloat.
pub(crate) fn spec_tuple_is_viable(reps: &[SpecParamRep]) -> bool {
    reps.iter()
        .any(|r| matches!(r, SpecParamRep::I32 | SpecParamRep::TaPtr { .. }))
}

/// Whether a site judged `site` can call an entry built for `tuple`: every
/// slot is either `Boxed` in the entry (which takes any value in the boxed
/// ABI) or exactly the site's own judgment. Mirrors the call-site check in
/// `lower_call/func_ref.rs::try_emit_spec_static_call`, which re-proves every
/// raw slot at lowering time; this is only the selector's prediction of it.
fn tuple_accepts_site(tuple: &[SpecParamRep], site: &[SpecParamRep]) -> bool {
    tuple
        .iter()
        .zip(site.iter())
        .all(|(t, s)| matches!(t, SpecParamRep::Boxed) || t == s)
}

/// The slots of `tuple` that remove work (`spec_tuple_is_viable`'s set).
fn specialized_slot_count(tuple: &[SpecParamRep]) -> usize {
    tuple
        .iter()
        .filter(|r| matches!(r, SpecParamRep::I32 | SpecParamRep::TaPtr { .. }))
        .count()
}

/// Slot-wise meet of two tuples: a slot the two agree on keeps its
/// representation, a slot they disagree on falls back to `Boxed`.
fn meet_tuples(a: &[SpecParamRep], b: &[SpecParamRep]) -> Vec<SpecParamRep> {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| if x == y { *x } else { SpecParamRep::Boxed })
        .collect()
}

/// Select the tuple for `fid`'s one specialized entry from the pre-pass
/// judgments, after demoting slots the CALLEE cannot accept in raw form
/// (reassigned or closure-referenced params must keep the boxed protocol).
/// Returns the tuple and how many sites can call it.
///
/// A site whose judgment the entry cannot accept calls the public boxed entry
/// and runs the whole generic body, so the choice is not "the most frequent
/// exact tuple". Spectral-norm's `Atu(n, w, v)` / `Atu(n, w, u)` judged
/// `(i32, ta, ta)` and `(i32, ta, b)` once each; picking the first sent the
/// second site — half of all calls — to the boxed body (24% of the program
/// plus 12% in `js_number_coerce`), although `(i32, ta, b)` serves both and
/// keeps the hot `u[j]` read on the proven view.
///
/// Candidates are every distinct site tuple, the slot-wise meet of every pair
/// of them, and the meet of all of them. Each is scored by the raw slots it
/// delivers: (sites it accepts) x (its `I32`/`TaPtr` slots). The highest score
/// wins; ties keep the earliest candidate, and the distinct site tuples come
/// first in the deterministic walk order, so a function whose sites all agree
/// selects exactly what the frequency rule selected, and the object-cache
/// input stays stable.
pub(crate) fn select_dominant_tuple(
    sites: &[Vec<SpecParamRep>],
    param_count: usize,
    demoted_params: &[bool],
) -> Option<(Vec<SpecParamRep>, usize)> {
    let mut judged: Vec<Vec<SpecParamRep>> = Vec::new();
    let mut distinct: Vec<Vec<SpecParamRep>> = Vec::new();
    for site in sites {
        if site.len() != param_count {
            continue;
        }
        let tuple: Vec<SpecParamRep> = site
            .iter()
            .zip(demoted_params.iter())
            .map(|(rep, demoted)| if *demoted { SpecParamRep::Boxed } else { *rep })
            .collect();
        // A site with no raw slot can only call an entry with none, which is
        // never emitted, so it cannot change the choice.
        if !spec_tuple_is_viable(&tuple) {
            continue;
        }
        if !distinct.contains(&tuple) {
            distinct.push(tuple.clone());
        }
        judged.push(tuple);
    }
    let mut candidates = distinct.clone();
    let mut push_candidate = |tuple: Vec<SpecParamRep>| {
        if spec_tuple_is_viable(&tuple) && !candidates.contains(&tuple) {
            candidates.push(tuple);
        }
    };
    for (i, a) in distinct.iter().enumerate() {
        for b in &distinct[i + 1..] {
            push_candidate(meet_tuples(a, b));
        }
    }
    if let Some((first, rest)) = distinct.split_first() {
        push_candidate(
            rest.iter()
                .fold(first.clone(), |acc, t| meet_tuples(&acc, t)),
        );
    }
    let mut best: Option<(Vec<SpecParamRep>, usize, usize)> = None;
    for tuple in candidates {
        let covered = judged
            .iter()
            .filter(|site| tuple_accepts_site(&tuple, site))
            .count();
        let score = covered * specialized_slot_count(&tuple);
        if best
            .as_ref()
            .is_none_or(|(_, _, best_score)| score > *best_score)
        {
            best = Some((tuple, covered, score));
        }
    }
    best.map(|(tuple, covered, _)| (tuple, covered))
}

/// Declaration-derived tuple for the guarded (Tier B) dispatch: `Int32`-typed
/// params become raw `I32`, everything else stays `Boxed`. `F64`-only tuples
/// are non-viable by construction (`spec_tuple_is_viable`), so this only
/// fires for functions with at least one declared-`Int32` param.
pub(crate) fn declaration_tuple(
    params: &[perry_hir::Param],
    demoted_params: &[bool],
) -> Vec<SpecParamRep> {
    params
        .iter()
        .zip(demoted_params.iter())
        .map(|(p, demoted)| {
            if *demoted {
                return SpecParamRep::Boxed;
            }
            match &p.ty {
                perry_hir::types::Type::Int32 => SpecParamRep::I32,
                _ => SpecParamRep::Boxed,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mangle_is_unforgeable() {
        let reps = [
            SpecParamRep::TaPtr {
                kind: 4,
                const_len: Some(2),
            },
            SpecParamRep::I32,
            SpecParamRep::TaPtr {
                kind: 4,
                const_len: None,
            },
            SpecParamRep::Boxed,
            SpecParamRep::F64,
        ];
        let name = spec_function_name("perry_fn_m___encipher", &reps);
        assert_eq!(name, "perry_fn_m___encipher$spec_ta4x2_i32_ta4_b_f64");
        // The `$` separator is the unforgeability guarantee (issue #6927):
        // the identifier encoder never emits a raw `$`, so no
        // user function — even one literally named `_encipher$spec_...` or
        // `_encipher__spec_...` — can compose a public symbol equal to a
        // specialized entry.
        assert!(name.contains('$'));
        let forged = crate::symbol_names::encode_identifier("_encipher$spec_ta4x2_i32_ta4_b_f64");
        assert!(
            !forged.contains('$'),
            "encode_identifier must escape `$` out of user names: {forged}"
        );
    }

    #[test]
    fn preserve_none_env_parse() {
        use super::preserve_none_env_allows as allows;
        // Default ON: unset or any unrecognized spelling.
        assert!(allows(None));
        assert!(allows(Some("1")));
        assert!(allows(Some("on")));
        assert!(allows(Some("")));
        // The three OFF spellings, same family as PERRY_SPECIALIZED_ABI.
        assert!(!allows(Some("0")));
        assert!(!allows(Some("off")));
        assert!(!allows(Some("false")));
    }

    #[test]
    fn dominant_tuple_selection_demotes_and_counts() {
        let ta = SpecParamRep::TaPtr {
            kind: 4,
            const_len: Some(8),
        };
        let sites = vec![
            vec![ta, SpecParamRep::I32],
            vec![ta, SpecParamRep::I32],
            vec![SpecParamRep::Boxed, SpecParamRep::I32],
        ];
        let (tuple, n) = select_dominant_tuple(&sites, 2, &[false, false]).unwrap();
        assert_eq!(tuple, vec![ta, SpecParamRep::I32]);
        assert_eq!(n, 2);

        // Demoting param 0 collapses all sites to (Boxed, I32) — still viable
        // through the I32 slot.
        let (tuple, n) = select_dominant_tuple(&sites, 2, &[true, false]).unwrap();
        assert_eq!(tuple, vec![SpecParamRep::Boxed, SpecParamRep::I32]);
        assert_eq!(n, 3);

        // Arity-mismatched sites never count.
        assert!(select_dominant_tuple(&sites, 3, &[false, false, false]).is_none());
    }

    /// Spectral-norm's `Atu`: two sites agree on the hot typed-array slot and
    /// differ on a cold one. The meet serves both sites; the first-seen exact
    /// tuple served one and sent the other through the boxed body.
    #[test]
    fn dominant_tuple_selection_prefers_the_meet_that_serves_every_site() {
        let ta = SpecParamRep::TaPtr {
            kind: 7,
            const_len: Some(3000),
        };
        let sites = vec![
            vec![SpecParamRep::I32, ta, ta],
            vec![SpecParamRep::I32, ta, SpecParamRep::Boxed],
        ];
        let (tuple, n) = select_dominant_tuple(&sites, 3, &[false; 3]).unwrap();
        assert_eq!(tuple, vec![SpecParamRep::I32, ta, SpecParamRep::Boxed]);
        assert_eq!(n, 2);

        // The same shape when neither site is already the meet.
        let other = SpecParamRep::TaPtr {
            kind: 7,
            const_len: Some(10),
        };
        let sites = vec![
            vec![SpecParamRep::I32, ta, ta],
            vec![SpecParamRep::I32, ta, other],
        ];
        let (tuple, n) = select_dominant_tuple(&sites, 3, &[false; 3]).unwrap();
        assert_eq!(tuple, vec![SpecParamRep::I32, ta, SpecParamRep::Boxed]);
        assert_eq!(n, 2);

        // A meet that gives up more raw slots than it gains sites loses:
        // ten sites keep both typed-array slots, one site is left boxed.
        let mut sites = vec![vec![ta, ta]; 10];
        sites.push(vec![ta, SpecParamRep::Boxed]);
        let (tuple, n) = select_dominant_tuple(&sites, 2, &[false; 2]).unwrap();
        assert_eq!(tuple, vec![ta, ta]);
        assert_eq!(n, 10);
    }

    /// The reachability ratchet: specialized symbols must NEVER be constructed
    /// outside the allowlisted modules (naming + emission + direct-call
    /// dispatch). A `$spec_` string appearing in a closure/wrapper emission
    /// path would mean an indirect route to a raw-ABI entry — unsound by
    /// construction. Scans this crate's sources at test time.
    #[test]
    fn spec_abi_symbol_reachability() {
        let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let allowed: [&str; 12] = [
            "codegen/spec_abi.rs",                   // naming + this test
            "codegen/function.rs",                   // entry emission
            "codegen/mod.rs",                        // eligibility/budget loop
            "codegen/artifact_display_names.rs",     // names the clones' suffix only; emits no call
            "codegen/ordinary_param_guard_tests.rs", // structural assertion only
            "codegen/spec_preserve_none_tests.rs",   // structural assertion only (#8175)
            "codegen/spec_self_recursion_tests.rs",  // structural assertion only
            "codegen/spec_uint8_ta_ptr_tests.rs",    // structural assertion only
            "expr/hit_path_tests.rs",                // structural assertion only
            "inprocess/inline_frames_tests.rs",      // inline-chain IR fixtures only
            "lower_call/func_ref.rs",                // direct-call dispatch
            "lower_conditional_truthy_tests.rs",     // structural assertion only
        ];
        let mut offenders: Vec<String> = Vec::new();
        fn visit(
            dir: &std::path::Path,
            root: &std::path::Path,
            allowed: &[&str],
            out: &mut Vec<String>,
        ) {
            for entry in std::fs::read_dir(dir).expect("read src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    visit(&path, root, allowed, out);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if allowed.contains(&rel.as_str()) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("read source file");
                // This gate checks symbol use in code; a documentation example
                // cannot expose a raw ABI entry through a wrapper.
                if text
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("//"))
                    .any(|line| line.contains("$spec_"))
                {
                    out.push(rel);
                }
            }
        }
        visit(&src_root, &src_root, &allowed, &mut offenders);
        assert!(
            offenders.is_empty(),
            "specialized-ABI symbol fragments found outside the allowlist \
             (closure/wrapper paths must only ever call the public boxed \
             symbol): {offenders:?}"
        );
    }
}
