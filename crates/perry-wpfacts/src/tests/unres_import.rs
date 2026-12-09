//! UNRES-IMPORT (NXCONV2, 2026-11-29): an import whose specifier resolves to
//! no file, no builtin and no native module is no module at all. The compiled
//! program binds its names to the unresolved-import sentinel (codegen lowers
//! the `ExternFuncRef` of no module to `TAG_TRUE`) and no loader looks the
//! specifier up at run time, so it runs no code: it writes no global and the
//! realm is not handed to unknown code. Next.js: get-supported-browsers.js
//! eagerly requires `next/dist/compiled/browserslist`, absent from the
//! standalone tree; on base every `globalThis` read was then ⊤.
use crate::model::{prim, TokKind};

struct Solved {
    /// Per parameter of `f` and `h`: the token names and the primitive bits.
    f: Vec<(Vec<String>, u16)>,
    h: Vec<(Vec<String>, u16)>,
    unseen: bool,
    tops: Vec<String>,
}

fn solve(mods: &[(&str, &str)]) -> Solved {
    let mut hirs = Vec::new();
    for (name, src) in mods {
        let path = format!("{name}.ts");
        let ast = Box::leak(Box::new(
            perry_parser::parse_typescript(src, &path).unwrap(),
        ));
        let mut hir = perry_hir::lower_module(ast, name, &path).unwrap();
        for imp in &mut hir.imports {
            if let Some(n) = imp.source.strip_prefix("./") {
                imp.resolved_path = Some(n.to_string());
            }
        }
        hirs.push((
            Box::leak(path.into_boxed_str()) as &str,
            &*Box::leak(Box::new(hir)),
        ));
    }
    let mut g = crate::r#gen::Gen::new(hirs, false, true);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let params = |name: &str| -> Vec<(Vec<String>, u16)> {
        let f = m
            .funcs
            .iter()
            .find(|f| f.name == name || f.name.ends_with(&format!(":{name}")))
            .unwrap_or_else(|| panic!("function {name}"));
        f.params
            .iter()
            .map(|&p| {
                let n = &m.nodes[p as usize];
                let toks = n
                    .pts
                    .to_sorted()
                    .into_iter()
                    .map(|t| match m.toks[t as usize] {
                        TokKind::Top => "TOP".to_string(),
                        _ => m.tok_name(t),
                    })
                    .collect();
                (toks, n.prim)
            })
            .collect()
    };
    Solved {
        f: params("f"),
        h: params("h"),
        unseen: m.unseen_module_runs,
        tops: m.top_vals.keys().cloned().collect(),
    }
}

const A: &str = "import \"missing-pkg\";\n\
    import { a } from \"missing-pkg\";\n\
    import d from \"missing-dflt\";\n\
    export function f(x: any, y: any): void { console.log(x, y); }\n\
    f(a, d);\n";
const B: &str = "import \"./a.ts\";\n\
    export function h(g: any): void { console.log(g); }\n\
    h(globalThis);\n";

// RED on base: module A's unresolved imports ran "unseen code", so the
// `globalThis` read in module B held ⊤ and the bindings were ⊤.
#[test]
fn unresolved_import_runs_no_code_and_binds_true() {
    let s = solve(&[("a", A), ("b", B)]);
    assert!(!s.unseen, "no unseen module runs: {:?}", s.tops);
    assert_eq!(s.h.len(), 1);
    let (g, gp) = &s.h[0];
    assert!(
        !g.iter().any(|t| t == "TOP"),
        "globalThis is not unknown: {g:?} (tops {:?})",
        s.tops
    );
    assert_eq!(g.len(), 1, "globalThis is the global object only: {g:?}");
    assert!(g[0].contains("GlobalThis"), "the global object: {g:?}");
    assert_eq!(*gp, 0, "no primitive: {gp}");
    assert_eq!(s.f.len(), 2);
    for (i, (toks, p)) in s.f.iter().enumerate() {
        assert!(toks.is_empty(), "import {i} binds no object: {toks:?}");
        assert_eq!(
            *p,
            prim::TRUE,
            "import {i} binds exactly `true`: {}",
            prim::name(*p)
        );
    }
    assert!(
        !s.tops.iter().any(|t| t.contains("missing")),
        "no unknown value from a missing module: {:?}",
        s.tops
    );
}

// Control: a relative import still binds the module export (no unresolved
// import, no unseen run).
#[test]
fn resolved_import_still_binds_its_export() {
    let a = "export const v = { k: 1 };\n";
    let b = "import { v } from \"./a.ts\";\n\
        export function f(x: any): void { console.log(x); }\n\
        export function h(g: any): void { console.log(g); }\n\
        f(v); h(globalThis);\n";
    let s = solve(&[("a", a), ("b", b)]);
    assert!(!s.unseen);
    assert_eq!(s.f[0].0.len(), 1, "the literal: {:?}", s.f[0]);
    assert!(!s.f[0].0.iter().any(|t| t == "TOP"));
}
