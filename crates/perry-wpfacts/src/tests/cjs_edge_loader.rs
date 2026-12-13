//! A CommonJS static edge's cold reload (its target evaluated, then deleted
//! from `require.cache`) calls the program's one loader itself with its own
//! literal specifier (`cjs_wrap` `__perry_cjs_loader()(path)`), not a shared
//! `reload(path, parent)` body: the shared body's parameter joins every
//! edge's specifier, so each module's reload returns every other module's
//! target too, and the activation pass carries what any of them loads
//! (POOL3: full Supabase Storage's precise solve finished for the first
//! time with the per-edge call).
//!
//! The fixture: two modules that load different builtins through the
//! loader, `a` the `os` module and `b` `timers`. `a` calls `setTimeout` on
//! what it loaded with a callback; only `timers` has one. Per edge, `a`'s
//! value is `os` alone and its callback never runs in the activation pass.
//! Control: a module that loads `timers` itself runs it. (A small program
//! keeps a shared body's literal calls apart too, in per-literal runs; the
//! join shows at the scale of a whole graph, which the edge form removes by
//! construction.)

use super::*;
use perry_hir::Module;

fn hirs(mods: &[(&str, &str)]) -> Vec<(String, Module)> {
    mods.iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect()
}

// The support module's shape (`perry:cjs`): one loader, created on first
// use.
const SUPPORT: &str = r#"
    import { createRequire as cr } from "node:module";
    let reloader: any;
    export function loader(): any { if (reloader === undefined) reloader = cr("/app/main.js"); return reloader; }
"#;

/// Whether `a`'s callback `hit` is in the activation set, `a` loading `sa`
/// and `b` loading `sb`, each by its own call of the loader.
fn hit_active(sa: &str, sb: &str) -> bool {
    let a = format!(
        "import {{ loader }} from \"./support\";\n\
         function hit() {{ console.log(\"a\"); }}\n\
         const m: any = loader()(\"{sa}\");\n\
         m.setTimeout(hit, 1);\n"
    );
    let b = format!(
        "import {{ loader }} from \"./support\";\n\
         const t: any = loader()(\"{sb}\");\n\
         t.setTimeout(() => {{ console.log(\"b\"); }}, 1);\n"
    );
    let h = hirs(&[("support", SUPPORT), ("a", &a), ("b", &b)]);
    let refs: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&refs, &cfg);
    assert!(pf.body_reach.complete, "activated\n{}", pf.dump_text());
    let id = h[1]
        .1
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach
        .bodies
        .iter()
        .any(|(m, i, _)| m == "a.ts" && *i == id)
}

#[test]
fn an_edge_calling_the_loader_sees_only_its_own_module() {
    assert!(!hit_active("os", "timers"));
}

#[test]
fn a_module_loading_timers_itself_runs_the_callback() {
    assert!(hit_active("timers", "os"));
}
