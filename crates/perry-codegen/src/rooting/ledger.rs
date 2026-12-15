//! The per-module Layer 1 migration ledger and its tests, split out of
//! `rooting/mod.rs` to stay under the 2000-line cap.
//!
//! Pure move: the `include_str!` targets below are unchanged because this file
//! is a sibling of `mod.rs`, so every relative path resolves identically.

// ---------------------------------------------------------------------------
// The per-module migration ledger (RFC step 3).
//
// "Migrate one family at a time [...] `#[deny]` the escape hatch per-module as
// each module finishes, so migrated code cannot regress." Rust has no attribute
// that denies calling a `pub(crate)` function from one module, so the deny is
// spelled as a test over the module's own source, inlined at COMPILE time by
// `include_str!` -- no path, no working directory, no stale checkout.
//
// `expr::temp_root` IS the escape hatch. It is the raw, order-sensitive API
// (push / get / set / truncate, guards the caller must remember to release),
// and every bug in the #7341 family was an ordering mistake against it. A
// migrated module names `crate::rooting` and nothing else.
// ---------------------------------------------------------------------------

/// Modules that have completed the Layer 1 migration, with their source
/// inlined at compile time.
///
/// Adding a line here is how a migration slice finishes. Removing one is a
/// regression, not a cleanup.
/// A module is listed here only when it is migrated **end to end**. When a module
/// genuinely cannot land in one PR, the boundary goes in this comment with the slice
/// that will finish it: an unlisted module is indistinguishable from an unstarted one.
///
/// No boundary is outstanding today.
///
/// **Listing a module that never used the escape hatch passes vacuously.** Such a module
/// names no `temp_root` symbol, so `migrated_modules_do_not_reach_past_the_rooting_api`
/// goes green the instant the line is added. The listing only means something if the
/// slice ALSO runs the sabotage arm: inject a real, compiling `temp_root_push_*` /
/// `temp_root_truncate` pair into the migrated module, confirm the ledger test goes red
/// and names the lines, then revert. The assert stops at the first offender, so the arm
/// runs once per module.
///
/// A module split out of a listed one is listed too, even when vacuous
/// (`array_push.rs`, `lower_call/new_alloc.rs`): an unlisted sibling is the obvious
/// place to put a raw push and escape the check. A module that makes no rooting
/// decision at all is deliberately NOT listed, because its line would look substantive
/// and assert nothing.
///
/// **A listed module is not an audited module.** Two properties differ:
///
///   1. every rooting decision the module makes goes through `crate::rooting`,
///      which is what this ledger checks and what the listing means;
///   2. every window in the module HAS a rooting decision.
///
/// A ledger line says the module cannot make an ORDERING mistake against the raw API,
/// because it does not name it. A window with no decision at all is invisible to this
/// check, and the only instrument for it is reading the module.
///
/// The raw API is `crate::rooting::temp_root`, declared with a private `mod temp_root;`
/// with every accessor also carrying `pub(in crate::rooting)`. `pub(in path)` requires
/// `path` to be an ANCESTOR module of the item (E0742), so the file cannot stay under
/// `crate::expr`. Either restriction alone would hide it; both are kept because the
/// module declaration is one keyword away from re-widening every item at once.
#[cfg(test)]
const MIGRATED_MODULES: &[(&str, &str)] = &[
    (
        "crates/perry-codegen/src/expr/url_main.rs",
        include_str!("../expr/url_main.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_array_method.rs",
        include_str!("../lower_array_method.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/arrays_finds.rs",
        include_str!("../expr/arrays_finds.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/array_methods.rs",
        include_str!("../expr/array_methods.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/instance_misc1.rs",
        include_str!("../expr/instance_misc1.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/logical_collections.rs",
        include_str!("../expr/logical_collections.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/bigint_set.rs",
        include_str!("../expr/bigint_set.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/property_get/map_set.rs",
        include_str!("../lower_call/property_get/map_set.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/objects_arrays_lit.rs",
        include_str!("../expr/objects_arrays_lit.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/array_literal.rs",
        include_str!("../expr/array_literal.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/object_literal.rs",
        include_str!("../expr/object_literal.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/array_push.rs",
        include_str!("../expr/array_push.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_get.rs",
        include_str!("../expr/index_get.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_get/guarded_array.rs",
        include_str!("../expr/index_get/guarded_array.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_get/inline_dyn_typed_array.rs",
        include_str!("../expr/index_get/inline_dyn_typed_array.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_get/runtime_key.rs",
        include_str!("../expr/index_get/runtime_key.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_set.rs",
        include_str!("../expr/index_set.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/index_set_typed_array.rs",
        include_str!("../expr/index_set_typed_array.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/property_get.rs",
        include_str!("../expr/property_get.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/property_get/globalget.rs",
        include_str!("../expr/property_get/globalget.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/property_get/helpers.rs",
        include_str!("../expr/property_get/helpers.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/property_set.rs",
        include_str!("../expr/property_set.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/extern_timers.rs",
        include_str!("../lower_call/extern_timers.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/namespace_call.rs",
        include_str!("../lower_call/namespace_call.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/mod.rs",
        include_str!("../lower_call/mod.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/func_ref.rs",
        include_str!("../lower_call/func_ref.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/console_promise.rs",
        include_str!("../lower_call/console_promise.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/child_proc.rs",
        include_str!("../expr/child_proc.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/proxy_reflect.rs",
        include_str!("../expr/proxy_reflect.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/fs_await.rs",
        include_str!("../expr/fs_await.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/binary.rs",
        include_str!("../expr/binary.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/math_simple.rs",
        include_str!("../expr/math_simple.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/static_field_meta.rs",
        include_str!("../expr/static_field_meta.rs"),
    ),
    (
        "crates/perry-codegen/src/expr/dyn_extern_i18n.rs",
        include_str!("../expr/dyn_extern_i18n.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_string_method.rs",
        include_str!("../lower_string_method.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_string_concat.rs",
        include_str!("../lower_string_concat.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/new.rs",
        include_str!("../lower_call/new.rs"),
    ),
    (
        "crates/perry-codegen/src/lower_call/new_alloc.rs",
        include_str!("../lower_call/new_alloc.rs"),
    ),
    (
        "crates/perry-codegen/src/builtin_proto.rs",
        include_str!("../builtin_proto.rs"),
    ),
];

/// `rooting/temp_root.rs`, inlined at compile time for the terminal-condition
/// test below.
#[cfg(test)]
const RAW_ROOTING_API_SRC: &str = include_str!("temp_root.rs");

/// The two items in `temp_root.rs` that are allowed to stay `pub(crate)`.
///
/// Neither is an accessor. Adding to this list is how the campaign's terminal
/// condition would be given back, so it is spelled out rather than derived.
#[cfg(test)]
const RAW_API_PUBLIC_EXCEPTIONS: &[&str] = &["struct TempRootPool", "fn expr_is_inert_primitive"];

/// Lines in `src` that reach past [`crate::rooting`] into the raw rooting API.
#[cfg(test)]
fn escape_hatch_uses(src: &str) -> Vec<(usize, String)> {
    src.lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split("//").next().unwrap_or(line);
            code.contains("temp_root") || code.contains("rooted_handle")
        })
        .map(|(i, line)| (i + 1, line.trim().to_string()))
        .collect()
}

#[cfg(test)]
mod migration_ledger {
    use super::{
        escape_hatch_uses, MIGRATED_MODULES, RAW_API_PUBLIC_EXCEPTIONS, RAW_ROOTING_API_SRC,
    };

    /// Every `pub`-ish item declared in `temp_root.rs`, as
    /// `("pub(crate)" | "pub(in crate::rooting)" | "pub", "fn name")`.
    fn declared_items(src: &str) -> Vec<(String, String)> {
        src.lines()
            .filter_map(|line| {
                let code = line.split("//").next().unwrap_or(line).trim_start();
                for vis in ["pub(in crate::rooting) ", "pub(crate) ", "pub "] {
                    if let Some(rest) = code.strip_prefix(vis) {
                        let mut it = rest.split_whitespace();
                        let kind = it.next()?;
                        if !matches!(kind, "fn" | "struct" | "enum" | "mod" | "const" | "type") {
                            return None;
                        }
                        let name = it.next()?.split(['(', '<', '{', ':']).next()?.to_string();
                        return Some((vis.trim().to_string(), format!("{kind} {name}")));
                    }
                }
                None
            })
            .collect()
    }

    /// **The campaign's terminal condition** (#7615): the raw rooting API is
    /// unreachable outside `crate::rooting`, not merely unnamed.
    ///
    /// The ledger above can only report what a module NAMES, which is why this
    /// is a separate assertion rather than a stronger phrasing of that one.
    /// Both halves are checked, because either alone can be undone by one
    /// keyword: the module declaration must stay private, and every accessor
    /// must carry `pub(in crate::rooting)` so re-opening the module does not
    /// silently widen twenty-five items at once.
    #[test]
    fn the_raw_rooting_api_is_unreachable_outside_this_module() {
        let items = declared_items(RAW_ROOTING_API_SRC);
        assert!(
            items.len() > 15,
            "expected temp_root.rs to declare the raw API; found {} items — the \
             include_str! target moved and this check is measuring nothing",
            items.len()
        );
        let widened: Vec<&(String, String)> = items
            .iter()
            .filter(|(vis, item)| {
                vis != "pub(in crate::rooting)" && !RAW_API_PUBLIC_EXCEPTIONS.contains(&&**item)
            })
            .collect();
        assert!(
            widened.is_empty(),
            "the Layer 1 campaign's terminal condition is that every accessor in \
             rooting/temp_root.rs is pub(in crate::rooting). These are not, and \
             are not on the two-item exception list:\n{}",
            widened
                .iter()
                .map(|(vis, item)| format!("  {vis} {item}"))
                .collect::<Vec<_>>()
                .join("\n")
        );

        let decl = include_str!("mod.rs");
        assert!(
            decl.lines().any(|line| line == "mod temp_root;"),
            "rooting/temp_root.rs must be declared with a PRIVATE `mod temp_root;` — \
             a pub(crate) module would make every item in it reachable crate-wide \
             regardless of its own visibility"
        );
    }

    /// Sabotage duty for the terminal-condition check: a widened accessor must
    /// be reported, and the two allowed exceptions must not be.
    #[test]
    fn the_terminal_condition_check_reports_a_widened_accessor() {
        let planted = "\
pub(crate) fn temp_root_push_i64(ctx: &mut FnCtx<'_>, v: &str) -> String {}
pub(in crate::rooting) fn temp_root_truncate(ctx: &mut FnCtx<'_>, idx: &str) {}
pub(crate) struct TempRootPool {}
pub(crate) fn expr_is_inert_primitive(ctx: &FnCtx<'_>, e: &Expr) -> bool {}
";
        let items = declared_items(planted);
        assert_eq!(items.len(), 4, "parsed {items:?}");
        let widened: Vec<&(String, String)> = items
            .iter()
            .filter(|(vis, item)| {
                vis != "pub(in crate::rooting)" && !RAW_API_PUBLIC_EXCEPTIONS.contains(&&**item)
            })
            .collect();
        assert_eq!(
            widened.len(),
            1,
            "exactly the widened accessor must be reported, got {widened:?}"
        );
        assert_eq!(widened[0].1, "fn temp_root_push_i64");
    }

    /// An empty ledger passes vacuously, which is hazard 4 in CLAUDE.md applied
    /// to this test. Assert the subject exists before asserting it is clean.
    #[test]
    fn the_ledger_is_not_empty() {
        assert!(
            !MIGRATED_MODULES.is_empty(),
            "the Layer 1 ledger is empty; a clean verdict over nothing is not a check"
        );
    }

    #[test]
    fn migrated_modules_do_not_reach_past_the_rooting_api() {
        for (path, src) in MIGRATED_MODULES {
            let hits = escape_hatch_uses(src);
            assert!(
                hits.is_empty(),
                "{path} has completed the Layer 1 migration, so it must root only \
                 through crate::rooting. Reaching back into expr::temp_root \
                 restores the ordering hazard the migration removed:\n{}",
                hits.iter()
                    .map(|(n, l)| format!("  {path}:{n}: {l}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
    }

    /// Sabotage duty: a ledger that cannot report a violation is documentation.
    /// Plant each escape-hatch spelling and require the checker to name it.
    #[test]
    fn the_ledger_check_still_reports_a_planted_violation() {
        let planted = "\
fn lower(ctx: &mut FnCtx<'_>) {
    let p = ctx.block().call(I64, \"js_url_coerce_string\", &[]);
    let slot = super::temp_root::temp_root_push_i64(ctx, &p);
    let h = super::temp_root::rooted_handle_begin(ctx, &p, true);
}
";
        let hits = escape_hatch_uses(planted);
        assert_eq!(
            hits.len(),
            2,
            "planted escape-hatch uses must be reported, got {hits:?}"
        );
        assert!(hits[0].1.contains("temp_root_push_i64"));
        assert!(hits[1].1.contains("rooted_handle_begin"));
    }

    /// ...and must NOT report the migrated form, or the check would make the
    /// migration impossible to finish.
    #[test]
    fn the_ledger_check_clears_the_migrated_form() {
        let clean = "\
fn lower(ctx: &mut FnCtx<'_>) {
    let slot = crate::rooting::call_rooted(ctx, I64, \"js_url_coerce_string\", &[]);
    let obj = crate::rooting::call_with_roots(ctx, I64, \"js_url_new\", &[Arg::Root(&slot)]);
    slot.release(ctx);
}
";
        assert!(escape_hatch_uses(clean).is_empty());
    }
}
