//! Facts-closed method targets and the early inliner.
//!
//! A virtual call whose receiver the whole-program facts prove to be one of a
//! small set of classes is a direct call of the bodies those classes resolve
//! to (the T0set read shape in `lower_call/property_get/dynamic_dispatch.rs`).
//! Such a body is the closed callee of that site: the facts name it, so the
//! call boundary is not a dispatch the optimizer has to guess at, and a body
//! that fits the guarded-specialization budget joins the pre-statepoint
//! inliner exactly as a proven-receiver clone does. Nothing is admitted by name or
//! by clone pattern: the site lowering records the targets its proof closed
//! (`note_closed_call`) on the calling function, `compile_method` records
//! which bodies fit the budget (`LlFunction::closed_target_preinline`), and
//! `apply` joins the two once the module is lowered. Every site the facts
//! close over one body reports through `note_closed_call`, wherever and on
//! whichever thread it is lowered (a callable worker included): the record
//! is part of the calling function and never reaches the binary.

use crate::function::LlFunction;
use crate::module::LlModule;
use std::collections::BTreeSet;

/// A site closed over more targets than this is a dispatch table, not a
/// devirtualized call; each target would be copied into the one site.
pub(crate) const MAX_CLOSED_SITE_TARGETS: usize = 2;

/// A facts-proven site of `caller`, closed over `distinct` bodies, calls
/// `target` directly.
pub(crate) fn note_closed_call(caller: &mut LlFunction, target: &str, distinct: usize) {
    if distinct == 0 || distinct > MAX_CLOSED_SITE_TARGETS {
        return;
    }
    if !caller.closed_callees.iter().any(|t| t == target) {
        caller.closed_callees.push(target.to_string());
    }
}

/// The IR bound of a small function's forced inline (`function.rs`).
const SMALL_FUNCTION_MAX_IR_BYTES: usize = 8 * 1024;

/// R-INLINE-FRAMES: whether a call inlined before the statepoint rewrite can
/// carry its inline chain (`inprocess/inline_frames.rs`): the in-process
/// pipeline with native statepoint roots and the compact map on an ELF or
/// Mach-O 64-bit target. Everywhere else (wasm, ILP32, Windows, the
/// native-frontend host, no in-process LLVM) a body that can record frames is
/// never inlined. `PERRY_INLINE_FRAMES=0` turns it off (measurement arm).
pub(crate) fn inline_frames_supported(target: &str) -> bool {
    inline_frames_target(target) && super::helpers::scan_roots() && !super::helpers::ilp32_target()
}

/// [`inline_frames_supported`] from the target alone. The recorded root
/// decisions are per module and per thread, and not made before codegen.
fn inline_frames_target(target: &str) -> bool {
    let arch64 = target.starts_with("x86_64")
        || ((target.starts_with("aarch64") || target.starts_with("arm64"))
            && !target.starts_with("arm64_32")
            && !target.contains("ilp32"));
    let os = target.contains("linux")
        || target.contains("apple")
        || target.contains("darwin")
        || target.contains("macos")
        || target.contains("ios");
    cfg!(feature = "llvm-inprocess")
        && !cfg!(feature = "native-frontend-host")
        && arch64
        && os
        && !target.contains("wasm")
        && !target.contains("windows")
        // No inline-frame section there (`inline_frames::section_applies`).
        && !matches!(
            super::helpers::target_os_of(target),
            Some("android" | "ohos")
        )
        && super::helpers::scan_target(target)
        && !crate::target_layout::target_is_ilp32(target)
        && std::env::var("PERRY_INLINE_FRAMES").as_deref() != Ok("0")
}

/// Whether a program for `--target target` (`None`: the host) can name the
/// frame of statements the HIR inliner copied (`perry_hir::CopiedFrame`).
pub fn copied_frames_named(target: Option<&str>) -> bool {
    let triple = target
        .and_then(super::helpers::resolve_target_triple)
        .unwrap_or_else(super::helpers::default_target_triple);
    inline_frames_target(&triple)
}

/// Admit the closed targets whose lowered body fits the budget.
pub(crate) fn apply(llmod: &mut LlModule) {
    if crate::linker::builds_for_speed() {
        admit(llmod);
    } else {
        keep_calls(llmod);
    }
}

/// A build that is not for speed copies no body into its callers, so whether a
/// body is frame-silent is not asked: each keeps its physical frame.
fn keep_calls(llmod: &mut LlModule) {
    for i in 0..llmod.function_count() {
        let Some(f) = llmod.function_mut(i) else {
            continue;
        };
        f.closed_callees = Vec::new();
        if f.frame_gated_preinline || f.guarded_preinline {
            f.pre_statepoint_inline = false;
            f.guarded_preinline = false;
        }
        if f.frame_gated_inline {
            f.force_inline = false;
            f.inline_hint = false;
            f.no_inline = true;
        }
    }
}

fn admit(llmod: &mut LlModule) {
    let mut closed: BTreeSet<String> = BTreeSet::new();
    for i in 0..llmod.function_count() {
        if let Some(f) = llmod.function_mut(i) {
            closed.extend(std::mem::take(&mut f.closed_callees));
        }
    }
    // An inlined body loses its physical frame, so an error thrown in it or
    // below it would no longer list that frame
    // (`gc_call_effects::frame_silent_functions`). A closed body is inlined
    // only when no call in it can record the frame chain, and a size-admitted
    // specialized clone (`frame_gated_preinline`) keeps its admission on the
    // same condition. A body that may throw stays a call.
    //
    // R-INLINE-FRAMES: where an inlined call that can record frames names its
    // inline chain (`inline_frames_supported`), inlining loses no frame, so
    // the gate is open for every body.
    let chains = inline_frames_supported(&llmod.target_triple);
    let gated = llmod
        .diagnostic_functions()
        .any(|f| (f.frame_gated_preinline && f.pre_statepoint_inline) || f.frame_gated_inline);
    // The frame-silent bodies: without chains the gate itself; with them,
    // what tells a body only chains admit (R-INLINE-PAYS) from one admitted
    // anyway.
    let silent: std::collections::HashSet<String> = if closed.is_empty() && !gated {
        Default::default()
    } else {
        let funcs: Vec<&crate::function::LlFunction> = llmod.diagnostic_functions().collect();
        crate::gc_call_effects::frame_silent_functions(&llmod.gc_effects(), &funcs)
    };
    let small_functions = chains
        && !llmod.callable_worker
        && std::env::var("PERRY_INLINE_FRAMES").as_deref() != Ok("closures");
    for i in 0..llmod.function_count() {
        let Some(f) = llmod.function_mut(i) else {
            continue;
        };
        let silent_without_chains = |name: &String| silent.contains(name);
        let silent = |name: &String| chains || silent.contains(name);
        // A small function (`apply_public_inline_attrs`: at most 8 statements,
        // 8 KiB of IR) is `alwaysinline` without native roots. Under them its
        // calls are statepoints, which no later inliner touches, so only the
        // early inliner can take it, and it may once its frames are named.
        if small_functions
            && f.force_inline
            && !f.no_inline
            && !f.pre_statepoint_inline
            && !f.is_preserve_none()
            && f.estimated_ir_bytes() <= SMALL_FUNCTION_MAX_IR_BYTES
        {
            f.pre_statepoint_inline = true;
            f.inline_pays = true;
        }
        if f.frame_gated_preinline && f.pre_statepoint_inline && !silent(&f.name) {
            f.pre_statepoint_inline = false;
            f.guarded_preinline = false;
        } else if f.frame_gated_preinline
            && f.pre_statepoint_inline
            && !silent_without_chains(&f.name)
        {
            f.inline_pays = true;
        }
        if f.frame_gated_inline && !silent(&f.name) {
            f.force_inline = false;
            f.inline_hint = false;
            f.no_inline = true;
        } else if f.frame_gated_inline && !silent_without_chains(&f.name) {
            f.inline_pays = true;
        }
        if f.closed_target_preinline && !f.no_inline && closed.contains(&f.name) && silent(&f.name)
        {
            f.pre_statepoint_inline = true;
            f.guarded_preinline = true;
            if !silent_without_chains(&f.name) {
                f.inline_pays = true;
            }
        }
    }
    // Admission is per body; bound copying after every direct caller and
    // guarded clone is visible, including expansion through other candidates.
    super::helpers::preinline_growth::apply(llmod);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DOUBLE;

    fn module_with(names: &[(&str, bool)]) -> LlModule {
        let mut m = LlModule::new("x86_64-unknown-linux-gnu");
        for (n, fits) in names {
            let f = m.define_function(*n, DOUBLE, vec![(DOUBLE, "%this_arg".into())]);
            f.closed_target_preinline = *fits;
            f.create_block("entry").ret(DOUBLE, "%this_arg");
        }
        m
    }

    fn caller(m: &mut LlModule) -> &mut LlFunction {
        if m.function_named("caller").is_none() {
            let f = m.define_function("caller", DOUBLE, vec![(DOUBLE, "%this_arg".into())]);
            f.create_block("entry").ret(DOUBLE, "%this_arg");
        }
        m.function_named_mut("caller").unwrap()
    }

    fn inlined(m: &LlModule, name: &str) -> bool {
        m.function_named(name).unwrap().pre_statepoint_inline
    }

    fn gated(m: &mut LlModule, name: &str, callee: Option<&str>) {
        let f = m.define_function(name, DOUBLE, vec![(DOUBLE, "%x".into())]);
        f.pre_statepoint_inline = true;
        f.frame_gated_preinline = true;
        let b = f.create_block("entry");
        let v = match callee {
            Some(c) => b.call(DOUBLE, c, &[(DOUBLE, "%x")]),
            None => "%x".to_string(),
        };
        b.ret(DOUBLE, &v);
    }

    #[test]
    fn a_size_admitted_clone_keeps_its_frame_unless_it_is_frame_silent() {
        let mut m = LlModule::new("x86_64-unknown-linux-gnu");
        gated(&mut m, "silent_clone", None);
        gated(
            &mut m,
            "reentering_clone",
            Some("user_function_not_in_any_archive"),
        );
        apply(&mut m);
        assert!(inlined(&m, "silent_clone"));
        assert!(!inlined(&m, "reentering_clone"), "its frame is observable");
    }

    #[test]
    fn a_build_that_is_not_for_speed_keeps_every_body_a_call() {
        let mut m = module_with(&[("fits", true)]);
        note_closed_call(caller(&mut m), "fits", 1);
        gated(&mut m, "silent_clone", None);
        let f = m.define_function("counted", DOUBLE, vec![(DOUBLE, "%x".into())]);
        f.frame_gated_inline = true;
        f.inline_hint = true;
        f.create_block("entry").ret(DOUBLE, "%x");
        // An operation helper has no body of the program's to keep.
        let f = m.define_function("operation", DOUBLE, vec![(DOUBLE, "%x".into())]);
        f.pre_statepoint_inline = true;
        f.create_block("entry").ret(DOUBLE, "%x");
        keep_calls(&mut m);
        assert!(!inlined(&m, "fits"));
        assert!(!inlined(&m, "silent_clone"));
        assert!(m.function_named("counted").unwrap().no_inline);
        assert!(inlined(&m, "operation"));
    }

    #[test]
    fn a_counting_body_is_inlinable_only_when_it_is_frame_silent() {
        let mut m = LlModule::new("x86_64-unknown-linux-gnu");
        for (name, callee) in [
            ("silent_counted", None),
            ("throwing_counted", Some("user_function_not_in_any_archive")),
        ] {
            let f = m.define_function(name, DOUBLE, vec![(DOUBLE, "%x".into())]);
            f.frame_gated_inline = true;
            f.inline_hint = true;
            let b = f.create_block("entry");
            let v = match callee {
                Some(c) => b.call(DOUBLE, c, &[(DOUBLE, "%x")]),
                None => "%x".to_string(),
            };
            b.ret(DOUBLE, &v);
        }
        apply(&mut m);
        let silent = m.function_named("silent_counted").unwrap();
        assert!(!silent.no_inline && silent.inline_hint, "no frame to lose");
        let throwing = m.function_named("throwing_counted").unwrap();
        assert!(
            throwing.no_inline && !throwing.inline_hint,
            "keeps its frame"
        );
    }

    #[test]
    fn only_a_noted_target_that_fits_is_admitted() {
        let mut m = module_with(&[
            ("noted_fits", true),
            ("noted_big", false),
            ("unnoted", true),
        ]);
        note_closed_call(caller(&mut m), "noted_fits", 2);
        note_closed_call(caller(&mut m), "noted_big", 2);
        apply(&mut m);
        assert!(inlined(&m, "noted_fits"));
        assert!(!inlined(&m, "noted_big"), "over budget stays out of line");
        assert!(!inlined(&m, "unnoted"), "no proof, no admission");
    }

    /// The HIR inliner asks before any module is compiled, on a thread that
    /// has recorded no root decision.
    #[test]
    fn copied_frames_are_named_before_a_module_is_compiled() {
        let native = cfg!(feature = "llvm-inprocess") && !cfg!(feature = "native-frontend-host");
        std::thread::spawn(move || {
            for t in ["macos", "linux", "linux-aarch64", "ios"] {
                assert_eq!(copied_frames_named(Some(t)), native, "{t}");
            }
            for t in ["android", "harmonyos", "windows-x86_64"] {
                assert!(!copied_frames_named(Some(t)), "{t}");
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_dispatch_table_is_not_a_closed_call() {
        let mut m = module_with(&[("a", true), ("b", true), ("c", true)]);
        for t in ["a", "b", "c"] {
            note_closed_call(caller(&mut m), t, 3);
        }
        apply(&mut m);
        assert!(!inlined(&m, "a") && !inlined(&m, "b") && !inlined(&m, "c"));
    }

    #[test]
    fn the_record_does_not_cross_modules() {
        let mut other = module_with(&[]);
        note_closed_call(caller(&mut other), "a", 1);
        let mut m = module_with(&[("a", true)]);
        apply(&mut m);
        assert!(!inlined(&m, "a"));
    }

    #[test]
    fn the_record_crosses_the_worker_boundary_with_its_caller() {
        // A body lowered on a callable worker travels as an OwnedFunction;
        // its closed sites must arrive with it.
        let mut f = LlFunction::new("worker_caller", DOUBLE, vec![]);
        note_closed_call(&mut f, "a", 1);
        note_closed_call(&mut f, "a", 1);
        let f = f.into_owned().into_builder();
        assert_eq!(f.closed_callees, vec!["a".to_string()]);
    }
}
