//! R-GLOBAL-ACCESSOR-READ: a read of a global name off the global object
//! whose own property the realm declares as an ACCESSOR with a declared
//! getter (`performance`, `localStorage`; `%Global%`, as in node). While no
//! [[DefineOwnProperty]] or [[Delete]] the solve sees replaced it, 10.1.8.1
//! OrdinaryGet calls the realm's getter (codegen's guarded accessor arm,
//! `layout_read::begin_global_accessor`). A [[Set]] runs the setter
//! (10.1.9.2 steps 3-7) and keeps the accessor. The arm decides its
//! receiver; the site stays generic (PerKind).
use super::*;
use crate::Access;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// Verdicts of the reads (not calls or stores) of `key`, in source order.
fn at(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s
        .iter()
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("LAZY3G {key}: {v:?}");
    v
}

fn proven(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| v.starts_with("PerKind"))
}

fn refused(v: &[String]) -> bool {
    !v.is_empty() && v.iter().all(|v| !v.starts_with("PerKind"))
}

#[test]
fn lazy3g_accessor_global_read_proven() {
    for (k, src) in [
        (
            "performance",
            "const t: number = performance.now();\nconsole.log(t);\n",
        ),
        (
            "performance",
            "const p: any = (globalThis as any).performance;\nconsole.log(typeof p);\n",
        ),
        (
            "localStorage",
            "const s: any = localStorage;\nconsole.log(typeof s);\n",
        ),
    ] {
        let v = at(&one(src), k);
        assert!(proven(&v), "{src}: {v:?}");
    }
}

#[test]
fn lazy3g_setter_store_keeps_accessor() {
    for w in [
        "(globalThis as any).performance = { now: () => 1 };\n",
        "performance = { now: () => 1 } as any;\n",
    ] {
        let pf = one(&format!(
            "{w}const p: any = (globalThis as any).performance;\nconsole.log(typeof p);\n"
        ));
        let v = at(&pf, "performance");
        assert!(proven(&v), "{w}: {v:?}");
    }
}

#[test]
fn lazy3g_redefined_or_deleted_refused() {
    for w in [
        "Object.defineProperty(globalThis, \"performance\", { value: 1 });\n",
        "Object.defineProperty(globalThis, \"performance\", { get: () => 1 });\n",
        "Reflect.defineProperty(globalThis, \"performance\", { value: 1 });\n",
        "delete (globalThis as any).performance;\n",
        "Reflect.deleteProperty(globalThis, \"performance\");\n",
        "const k: string = String(process.argv[2]);\nObject.defineProperty(globalThis, k, { value: 1 });\n",
        "const k: string = String(process.argv[2]);\ndelete (globalThis as any)[k];\n",
        "Object.defineProperty(globalThis, \"perf\" + \"ormance\", { value: 1 });\n",
    ] {
        let pf = one(&format!(
            "{w}const p: any = (globalThis as any).performance;\nconsole.log(typeof p);\n"
        ));
        let v = at(&pf, "performance");
        assert!(refused(&v), "{w}: {v:?}");
    }
}

/// Every global the rule decides is one codegen lowers through the guarded
/// getter arm (`perry_abi::realm_accessor_global`), so the proof and the
/// emitted read are about the same site.
#[test]
fn lazy3g_rule_keys_have_codegen_arm() {
    for k in [
        "performance",
        "navigator",
        "crypto",
        "localStorage",
        "sessionStorage",
    ] {
        let pf = one(&format!(
            "const v: any = (globalThis as any).{k};\nconsole.log(typeof v);\n"
        ));
        let v = at(&pf, k);
        if proven(&v) {
            assert!(perry_abi::realm_accessor_global(k).is_some(), "{k}: {v:?}");
        }
    }
    assert!(perry_abi::realm_accessor_global("performance").is_some());
}
