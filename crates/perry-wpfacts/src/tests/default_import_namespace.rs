//! `import x from` a module without a `default` export binds the module's
//! namespace object, as the compiler binds it: what `require` of an ES module
//! returns to CommonJS code (the CommonJS wrap makes such an import of every
//! `require`). Its `default` export node holds nothing, so a call through the
//! result had no callee and its body was claimed never to run.

use super::*;

/// Whether function `name` of module `at` may run.
fn runs(mods: &[(&str, &str)], at: &str, name: &str, sabotage: Option<&str>) -> bool {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(n, src)| {
            let path = format!("{n}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, n, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect();
    let mut cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    for (path, hir) in &hirs {
        for e in &hir.exports {
            let (perry_hir::Export::ReExport { source, .. }
            | perry_hir::Export::ExportAll { source }
            | perry_hir::Export::NamespaceReExport { source, .. }) = e
            else {
                continue;
            };
            if let Some(n) = source.strip_prefix("./") {
                cfg.export_sources
                    .entry(path.clone())
                    .or_default()
                    .insert(source.clone(), format!("{n}.ts"));
            }
        }
    }
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let pf = crate::compute(&list, &cfg);
    assert!(pf.body_reach.complete, "activated");
    let path = format!("{at}.ts");
    let hir = &hirs.iter().find(|(p, _)| *p == path).expect("module").1;
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect(name)
        .id;
    pf.body_reach
        .bodies
        .iter()
        .any(|(m, i, _)| *m == path && *i == id)
}

const USER: &str = "export function after(o: any) { return o.k; }";
const MAIN: &str = "import user from './user'; console.log((user as any).after({ k: 1 }));";

#[test]
fn a_module_without_default_is_its_namespace() {
    let mods = [("user", USER), ("main", MAIN)];
    assert!(runs(&mods, "user", "after", None));
    assert!(!runs(&mods, "user", "after", Some("defaultns")), "sabotage");
}

#[test]
fn a_star_forwards_names_but_no_default() {
    let user =
        "export function after(o: any) { return o.k; }\nexport default function d() { return 1; }";
    let mods = [
        ("inner", user),
        ("user", "export * from './inner';"),
        ("main", MAIN),
    ];
    assert!(runs(&mods, "inner", "after", None));
    assert!(
        !runs(&mods, "inner", "after", Some("defaultns")),
        "sabotage"
    );
}

#[test]
fn every_way_to_declare_default_binds_it() {
    let main = "import user from './user'; console.log((user as any)({ k: 1 }));";
    for user in [
        "function hit(o: any) { return o.k; } export { hit as default };",
        "export default function hit(o: any) { return o.k; }",
        "function hit(o: any) { return o.k; } export default hit;",
    ] {
        assert!(
            runs(&[("user", user), ("main", main)], "user", "hit", None),
            "{user}"
        );
    }
    let inner = "export function hit(o: any) { return o.k; }";
    for user in [
        "export { hit as default } from './inner';",
        "import { hit } from './inner'; export default hit;",
    ] {
        let mods = [("inner", inner), ("user", user), ("main", main)];
        assert!(runs(&mods, "inner", "hit", None), "{user}");
    }
    let main = "import user from './user'; console.log((user as any).hit({ k: 1 }));";
    let mods = [
        ("inner", inner),
        ("user", "export * as default from './inner';"),
        ("main", main),
    ];
    assert!(runs(&mods, "inner", "hit", None));
}

#[test]
fn a_default_export_hides_the_other_names() {
    // The binary hands out `default` (no namespace): `after` is not called.
    let user = "export function after(o: any) { return o.k; }\nexport default { x: 1 };";
    assert!(!runs(
        &[("user", user), ("main", MAIN)],
        "user",
        "after",
        None
    ));
}
