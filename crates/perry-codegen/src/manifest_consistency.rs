//! In-crate coverage for the #463/#512 manifest-drift check.
//!
//! `every_dispatch_entry_has_manifest_counterpart` compares two tables:
//! `NATIVE_MODULE_TABLE` (this crate's dispatch table, walked through
//! [`crate::iter_native_method_signatures`]) against
//! `perry_api_manifest::API_MANIFEST`, so an edit to EITHER table can trip it.
//!
//! It is a unit test so that `cargo-test` runs it whenever this crate is tested. An
//! integration suite runs on a PR only when the diff names it or touches a source path
//! mapped to it (`scripts/ci/ci_e2e_scope.py`). `tests/manifest_consistency.rs` therefore
//! carries no copy of this check; its other checks (the parameter counts, the reverse
//! module/binding direction) stay there.

use perry_api_manifest::{API_MANIFEST, ApiKind};

#[test]
fn every_dispatch_entry_has_manifest_counterpart() {
    let mut missing: Vec<String> = Vec::new();

    for sig in crate::iter_native_method_signatures() {
        // Look for a manifest entry on the same (module, name) where
        // the kind is Method with matching has_receiver. class_filter
        // mismatches across rows of the same (module, method) pair are
        // expected — the dispatch table specializes by class, the
        // manifest does not.
        let hit = API_MANIFEST.iter().any(|e| {
            e.module == sig.module
                && e.name == sig.method
                && matches!(
                    e.kind,
                    ApiKind::Method { has_receiver, .. } if has_receiver == sig.has_receiver
                )
        });
        if !hit {
            let cls = sig.class_filter.unwrap_or("-");
            missing.push(format!(
                "{}::{} (has_receiver={}, class_filter={})",
                sig.module, sig.method, sig.has_receiver, cls
            ));
        }
    }

    assert!(
        missing.is_empty(),
        "API_MANIFEST is missing {} entry/entries that exist in NATIVE_MODULE_TABLE:\n  {}\n\n\
         Add the missing rows to crates/perry-api-manifest/src/entries.rs — \
         drift here would make the unimplemented-API check (#463) error on real implementations.",
        missing.len(),
        missing.join("\n  ")
    );
}
