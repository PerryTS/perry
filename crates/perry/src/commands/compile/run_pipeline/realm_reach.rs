//! The realm names the program reaches, closed under the birth relation.

use super::*;

pub(super) fn close(
    ctx: &CompilationContext,
) -> Result<std::sync::Arc<perry_hir::realm_reach::RealmReach>> {
    let mut realm_reach = ctx.realm_reach.clone();
    for module in ctx.native_modules.values() {
        perry_hir::realm_reach::scan_lowered(
            module,
            perry_codegen::realm_manifest::REALM,
            &mut realm_reach,
        );
    }
    realm_reach.program_signals(&ctx.patched_builtins);
    // The AST scan follows a loader within one file. One used as a value may
    // load any builtin from anywhere.
    if ctx.loads_builtins_by_value {
        realm_reach
            .top
            .insert(perry_hir::realm_reach::RealmTop::DynamicModule);
    }
    // Test-only input of the realm-diff gate (DESIGN §3.2, "The R-restricted
    // realm-diff gate"; scripts/realm_diff_gate.py): R becomes exactly the
    // file's names with top dropped, so the dumper, which reflects over
    // globalThis, is built with a partial image; the close below applies the
    // birth relation. A top program's own names are not kept (a top scan is
    // already closed to the whole catalog). Inert when unset; the line it
    // prints lets the gate assert the input took effect, and the gate checks
    // that the closed R equals the file. The cache keys hash the path
    // (compile_env), not the file, so the gate compiles with PERRY_NO_CACHE.
    if let Some(path) = std::env::var_os("PERRY_REALM_REACH_NAMES") {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("PERRY_REALM_REACH_NAMES {path:?}: {e}"))?;
        let names: Vec<String> = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| serde_json::from_value(v.get("names")?.clone()).ok())
            .ok_or_else(|| {
                anyhow::anyhow!("PERRY_REALM_REACH_NAMES {path:?}: expected {{\"names\": [...]}}")
            })?;
        eprintln!(
            "[realm-reach-names] {} {}",
            path.to_string_lossy(),
            names.len()
        );
        realm_reach.restrict_to(names);
    }
    realm_reach.close(perry_codegen::realm_manifest::REALM);
    if std::env::var("PERRY_REALM_REACH").is_ok_and(|v| v == "1") {
        let reasons: Vec<_> = realm_reach.top.iter().map(|r| r.reason()).collect();
        eprintln!(
            "[realm-reach] {}/{} top={:?}",
            realm_reach.names.len(),
            perry_codegen::realm_manifest::REALM.len(),
            reasons
        );
        eprintln!(
            "[realm-reach-json] {}",
            serde_json::json!({
                "names": realm_reach.names, "top": reasons,
                "full": perry_codegen::realm_manifest::REALM.len()
            })
        );
    }
    // R drives the entry module's realm emission (WRT3p-A1: the runtime
    // layouts' descriptors and key lists).
    let realm_reach = std::sync::Arc::new(realm_reach);
    Ok(realm_reach)
}
