//! #495 / #497 supply-chain bookkeeping helpers.
//!
//! Two small concerns lifted out of the `compile.rs` orchestrator:
//!
//! - `write_audit_manifest` / `write_audit_manifest_logging_failures` — emit
//!   `<cache_dir>/audit.json` (#495 behavioral SBOM).
//! - `allowlist_matches` — the host-allowlist pattern matcher for
//!   `perry.nativeLibrary` / `perry.compilePackages` (#497).

use std::fs;

use crate::OutputFormat;

use super::CompilationContext;

/// #495: serialize the per-module behavioral SBOM to
/// `<cache_dir>/audit.json` (default
/// `<project>/node_modules/.cache/perry/audit.json`). Walks
/// every collected native HIR module (skips JS-runtime modules — they
/// don't have HIR), groups records by stable canonical-path order
/// so the JSON is byte-deterministic across builds.
fn write_audit_manifest(ctx: &CompilationContext) -> std::io::Result<()> {
    let mut manifest = perry_hir::AuditManifest::new();
    // BTreeMap iteration is sorted by key; native_modules is keyed by
    // PathBuf so the resulting Vec is in stable filesystem order.
    for (path, hir_module) in &ctx.native_modules {
        let source = path.to_string_lossy().into_owned();
        let record = perry_hir::audit_module(hir_module, &source);
        manifest.modules.push(record);
    }
    let dir = &ctx.cache_dir;
    super::cache_files::create_dir_all(dir)?;
    let path = dir.join("audit.json");
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| std::io::Error::other(e))?;
    super::cache_files::write_atomic(&path, json)?;
    Ok(())
}

/// #497: does `name` match any entry in the host allowlist?
///
/// Pattern syntax:
/// - exact match (`"lodash"`, `"@perryts/perry-prisma"`)
/// - scope wildcard (`"@scope/*"` matches any package under `@scope/`)
/// - universal `"*"` escape hatch (matches every name)
///
/// Empty allowlists never match anything — the supply-chain default
/// is "nothing allowed" per the issue's "Default behavior on
/// greenfield projects" acceptance bullet.
pub(crate) fn allowlist_matches(name: &str, patterns: &[String]) -> bool {
    for pat in patterns {
        if pat == "*" {
            return true;
        }
        if pat == name {
            return true;
        }
        // Scope wildcard `@scope/*` — matches anything under `@scope/`.
        if let Some(prefix) = pat.strip_suffix("/*") {
            // Both `prefix/anything` and the bare prefix (an unscoped
            // package author publishing `@scope` itself, rare but
            // representable) match.
            if let Some(rest) = name.strip_prefix(prefix) {
                if rest.starts_with('/') || rest.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

/// #495 wrapper: emit the behavioral SBOM at `<cache_dir>/audit.json`,
/// best-effort. The SBOM is observational metadata, not a correctness
/// gate, so an I/O failure becomes a warning and the build continues.
pub(super) fn write_audit_manifest_logging_failures(
    ctx: &CompilationContext,
    format: OutputFormat,
) {
    if let Err(e) = write_audit_manifest(ctx) {
        match format {
            OutputFormat::Text => {
                eprintln!("warning: failed to write audit.json: {}", e);
            }
            OutputFormat::Json => {}
        }
    }
}

#[cfg(test)]
mod allowlist_tests {
    //! #497 — coverage for the host-allowlist matcher used to gate
    //! `perry.nativeLibrary` and `perry.compilePackages`.
    use super::allowlist_matches;

    fn pats(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_allowlist_blocks_everything() {
        // Acceptance bullet: "Default behavior on greenfield
        // projects: nothing allowed." The empty list never matches.
        assert!(!allowlist_matches("lodash", &[]));
        assert!(!allowlist_matches("@scope/pkg", &[]));
        assert!(!allowlist_matches("", &[]));
    }

    #[test]
    fn exact_match() {
        let allow = pats(&["lodash", "@scope/pkg"]);
        assert!(allowlist_matches("lodash", &allow));
        assert!(allowlist_matches("@scope/pkg", &allow));
        assert!(!allowlist_matches("not-listed", &allow));
        assert!(!allowlist_matches("lodash-suffix", &allow));
    }

    #[test]
    fn universal_wildcard() {
        // Emergency escape hatch. Matches every name including the
        // empty string (defensive).
        let allow = pats(&["*"]);
        assert!(allowlist_matches("anything", &allow));
        assert!(allowlist_matches("@scope/whatever", &allow));
        assert!(allowlist_matches("", &allow));
    }

    #[test]
    fn scope_wildcard() {
        // `@scope/*` matches any package under the scope, but NOT
        // arbitrary other scopes or unrelated names.
        let allow = pats(&["@perryts/*"]);
        assert!(allowlist_matches("@perryts/perry-prisma", &allow));
        assert!(allowlist_matches("@perryts/redis", &allow));
        // Subpath-style names within the scope: `@perryts/foo/bar` is
        // *not* a valid npm package name, but if someone slips one
        // through the patterns still match the leading scope.
        assert!(allowlist_matches("@perryts/foo/bar", &allow));
        // Different scope must not match.
        assert!(!allowlist_matches("@other/pkg", &allow));
        // Unscoped names must not match a scoped pattern.
        assert!(!allowlist_matches("perryts-redis", &allow));
        // Bare scope must not match `@perryts-foo` (different scope).
        assert!(!allowlist_matches("@perryts-foo/pkg", &allow));
    }

    #[test]
    fn non_scoped_wildcards_dont_match() {
        // Only the slash-anchored `prefix/*` shape is supported. A
        // freeform `lodash-*` pattern matches nothing — kept simple
        // on purpose so reviewers can read the rule at a glance:
        // exact, universal, or scope-wildcard.
        let allow = pats(&["lodash-*", "*-tests"]);
        assert!(!allowlist_matches("lodash-es", &allow));
        assert!(!allowlist_matches("foo-tests", &allow));
    }

    #[test]
    fn multiple_patterns_or_together() {
        let allow = pats(&["lodash", "@scope/*"]);
        assert!(allowlist_matches("lodash", &allow));
        assert!(allowlist_matches("@scope/anything", &allow));
        assert!(!allowlist_matches("other-pkg", &allow));
    }
}
