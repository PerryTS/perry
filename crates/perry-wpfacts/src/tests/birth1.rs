// BIRTH1 (2026-11-18): RED fixtures for the two store/read reasons of the
// chess web3d rungs, small JS:
// A (rule GS): a named store of a program-owned global onto the global
//    object (`g["window"] = globalThis`, `g` = globalThis);
// (B): a read of a key a class instance never holds, on a class that
//    declares getters of OTHER keys and whose layout is not fixed (a
//    conditional store in a method).
// KEEP: a getter of the key itself still decides the read; a defined
//    global key and an Object.prototype key still refuse rule GS.
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    facts_cfg(src, None)
}

fn facts_cfg(src: &str, dynamic_code: Option<String>) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let h = [(path, hir)];
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    crate::compute(
        &list,
        &FactsConfig {
            dynamic_code,
            ..Default::default()
        },
    )
}

fn verdicts(pf: &crate::ProgramFacts, key: &str, store: bool) -> Vec<crate::Verdict> {
    let mi = pf
        .module_paths
        .iter()
        .position(|p| p == "a.ts")
        .expect("a.ts") as u32;
    pf.sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && s.access.is_store() == store)
        .map(|s| s.verdict.clone())
        .collect()
}

fn no(v: &crate::Verdict) -> bool {
    matches!(v, crate::Verdict::No(_))
}

#[test]
fn birth1_a_global_user_store() {
    let pf = facts(
        "const g = globalThis as Record<string, unknown>;\n\
         g[\"myWindow\"] = globalThis;\n\
         g[\"myAudio\"] = 3;\n\
         export function f(): unknown { return g[\"myAudio\"]; }\n",
    );
    for k in ["myWindow", "myAudio"] {
        let v = verdicts(&pf, k, true);
        eprintln!("BIRTH1 A .{k} {v:?}");
        assert!(!v.is_empty() && v.iter().all(|v| !no(v)), "{k}: {v:?}");
    }
}

#[test]
fn birth1_a_keep_frozen_global() {
    let pf = facts(
        "const g = globalThis as Record<string, unknown>;\n\
         Object.freeze(globalThis);\n\
         g[\"myWindow\"] = 1;\n",
    );
    let v = verdicts(&pf, "myWindow", true);
    eprintln!("BIRTH1 A-keep {v:?}");
    assert!(v.iter().all(no), "{v:?}");
}

// The interpreter must be linked for the dynamic call to hold the realm.
#[test]
fn birth1_a_keep_interpreted_code() {
    let pf = facts_cfg(
        "const g = globalThis as Record<string, unknown>;\n\
         new Function(process.argv[2])();\n\
         g[\"myWindow\"] = 1;\n",
        Some("BIRTH1 interpreted code".into()),
    );
    let v = verdicts(&pf, "myWindow", true);
    eprintln!("BIRTH1 A-keep-interp {v:?}");
    assert!(!v.is_empty() && v.iter().all(no), "{v:?}");
}

#[test]
fn birth1_a_imported_freeze_blocks_a_global_store() {
    let source =
        r#"import "./lock"; const g = globalThis as Record<string, unknown>; g["myWindow"] = 1;"#;
    let ast = perry_parser::parse_typescript(source, "a.ts").unwrap();
    let mut main = perry_hir::lower_module(&ast, "a", "a.ts").unwrap();
    main.imports[0].resolved_path = Some("lock.ts".into());
    for (init, frozen) in [
        ("export {};", false),
        ("Object.freeze(globalThis); export {};", true),
    ] {
        let ast = perry_parser::parse_typescript(init, "lock.ts").unwrap();
        let lock = perry_hir::lower_module(&ast, "lock", "lock.ts").unwrap();
        let pf = crate::compute(
            &[("a.ts".into(), &main), ("lock.ts".into(), &lock)],
            &FactsConfig::default(),
        );
        let v = verdicts(&pf, "myWindow", true);
        assert!(
            !v.is_empty() && v.iter().all(|x| no(x) == frozen),
            "{init}: {v:?}"
        );
    }
}

// KEEP (rule B): a getter of the key on a class the receiver's class
// extends decides the read (the chain holds the key).
// KEEP (rule B): a computed member on the class may be the key.
