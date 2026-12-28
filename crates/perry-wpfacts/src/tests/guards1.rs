// GUARDS1 (2026-11-26): the program-wide facts that let codegen drop the
// typed-view metadata word (`typed_metadata_written`) and the summary byte's
// prototype-modified bit (`array_methods_written`). A program that makes the
// write keeps the guard (`Some`); one that does not loses it (`None`).
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let h: Vec<(String, Module)> = vec![(path, hir)];
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

const PLAIN: &str = "const ta = new Float32Array(4); ta[0] = 1; const a = [1, 2]; a.push(ta.length + ta.byteLength); console.log(a.length, ta.byteOffset);";

#[test]
fn guards1_plain_program_writes_neither() {
    let pf = facts(PLAIN);
    assert_eq!(pf.typed_metadata_written, None);
    assert_eq!(pf.array_methods_written, None);
}

#[test]
fn guards1_typed_proto_length_getter() {
    let pf = facts(&format!(
        "{PLAIN} Object.defineProperty(Object.getPrototypeOf(Float32Array.prototype), \"length\", {{ get() {{ return 1; }} }});"
    ));
    assert!(pf.typed_metadata_written.is_some());
}

#[test]
fn guards1_typed_kind_proto_byte_length() {
    let pf = facts(&format!(
        "{PLAIN} Object.defineProperty(Float32Array.prototype, \"byteLength\", {{ value: 3 }});"
    ));
    assert!(pf.typed_metadata_written.is_some());
}

#[test]
fn guards1_typed_kind_proto_relinked() {
    let pf = facts(&format!(
        "{PLAIN} Object.setPrototypeOf(Float32Array.prototype, {{}});"
    ));
    assert!(pf.typed_metadata_written.is_some());
}

#[test]
fn guards1_typed_kind_proto_computed_store() {
    let pf = facts(&format!(
        "{PLAIN} (Float32Array.prototype as any)[process.argv[2] ?? \"q\"] = 1;"
    ));
    assert!(pf.typed_metadata_written.is_some());
}

#[test]
fn guards1_array_proto_named_add() {
    let pf = facts(&format!(
        "{PLAIN} (Array.prototype as any).sum = function () {{ return 0; }};"
    ));
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn guards1_object_proto_store() {
    let pf = facts(&format!("{PLAIN} (Object.prototype as any).x = 1;"));
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn guards1_other_builtin_write_keeps_both_facts() {
    // A write onto an unrelated builtin prototype withdraws neither fact.
    let pf = facts(&format!("{PLAIN} (Map.prototype as any).extra = 1;"));
    assert_eq!(pf.typed_metadata_written, None);
    assert_eq!(pf.array_methods_written, None);
}

#[test]
fn guards1_other_builtin_define_keeps_both_facts() {
    let pf = facts(&format!(
        "{PLAIN} Object.defineProperty(Map.prototype, \"extra\", {{ value: 1 }}); delete (Set.prototype as any).add;"
    ));
    assert_eq!(pf.typed_metadata_written, None);
    assert_eq!(pf.array_methods_written, None);
}

#[test]
fn guards1_store_reaching_object_proto_by_chain_withdraws() {
    // Object.getPrototypeOf(Map.prototype) is %Object.prototype%.
    let pf = facts(&format!(
        "{PLAIN} const op: any = Object.getPrototypeOf(Map.prototype); op.length = 1;"
    ));
    assert!(pf.typed_metadata_written.is_some());
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn guards1_store_on_maybe_object_proto_withdraws() {
    let pf = facts(&format!(
        "{PLAIN} const r: any = process.argv.length > 5 ? Map.prototype : Object.prototype; r.length = 1;"
    ));
    assert!(pf.typed_metadata_written.is_some());
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn guards1_array_proto_delete_withdraws() {
    let pf = facts(&format!("{PLAIN} delete (Array.prototype as any).push;"));
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn guards1_typed_kind_proto_store_length() {
    let pf = facts(&format!(
        "{PLAIN} (Uint8Array.prototype as any).byteOffset = 5;"
    ));
    assert!(pf.typed_metadata_written.is_some());
}

/// `facts` with the interpreter linked (DEC 150); an import of an absent
/// module is code outside the program (`foreign_code`).
fn interp_facts(src: &str) -> crate::ProgramFacts {
    let path = fixture_source_path("a.ts");
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "a", &path).expect("lowers"));
    let cfg = FactsConfig {
        unit_io: true,
        ..interp_cfg()
    };
    crate::compute(&[(path.clone(), &hir)], &cfg)
}

/// Interpreted code is never a reason to weaken a fact (owner rule
/// 2026-11-29): what it returns is ⊤, and the program's store onto that ⊤
/// writes no builtin prototype. Were it `%Array.prototype%`, the program
/// writing it would be the program's design flaw.
#[test]
fn guards1_store_on_top_from_interpreted_code_keeps_array_methods() {
    for store in [
        "",
        "u.sum = function () { return 0; };",
        "u[process.argv[3] ?? \"q\"] = 1;",
    ] {
        let pf = interp_facts(&format!(
            "{PLAIN} const u: any = new Function(process.argv[2] ?? \"return 1\")(); {store}"
        ));
        assert!(pf.interp.is_some(), "{store}");
        assert_eq!(pf.array_methods_written, None, "{store}");
    }
}

/// Control: a ⊤ from code outside the program (an unseen module) may be
/// `%Array.prototype%`, interpreter linked or not: the store onto it keeps
/// the guard.
#[test]
fn guards1_store_on_top_from_unseen_code_withdraws() {
    let pf = interp_facts(&format!(
        "import \"unseen-host\";\n{PLAIN} new Function(process.argv[2] ?? \"return 1\")(); const u: any = (globalThis as any).unseenValue; u.sum = function () {{ return 0; }};"
    ));
    assert!(pf.interp.is_some());
    assert!(pf.array_methods_written.is_some());
}

#[test]
fn typed_store_quiet_keys_keep_disjoint_names_and_numbers() {
    let src = r#"
        const a = new Uint8Array(8);
        const b = new Uint16Array(8);
        Object.defineProperty(Uint8Array.prototype, "undefined", { set(v: number) { console.log(v); } });
        const keys = [1];
        const k: any = keys[4];
        const name: any = "other";
        a[k] = 2;
        b[name] = 3;
        a[1] = 4;
        a[name] = 5;
    "#;
    let pf = facts(src);
    let keys = &pf.bindings_for("a.ts").unwrap().quiet_ta_store_keys;
    let numeric = &pf.bindings_for("a.ts").unwrap().numeric_ta_store_keys;
    assert!(numeric.contains(&(src.find("a[1]").unwrap() as u32 + 1)));
    assert!(!numeric.contains(&(src.find("a[name]").unwrap() as u32 + 1)));
    let quiet = |site: &str| keys.contains(&(src.find(site).unwrap() as u32 + 1));
    assert!(!quiet("a[k]"), "{keys:?}");
    for site in ["b[name]", "a[1]", "a[name]"] {
        assert!(quiet(site), "{site}: {keys:?}");
    }
}

#[test]
fn typed_store_noncanonical_digit_name_prevents_an_indexed_owner_proof() {
    let pf = facts(
        r#"const a = new Uint16Array(8);
        (a as any)["01"] = 1; console.log(a[0]);"#,
    );
    let mb = pf.bindings_for("a.ts").unwrap();
    assert!(mb.locals.iter().all(|(_, b)| b.indexed_owner.is_none()));
    let clean = facts(
        r#"const a = new Uint16Array(8);
        (a as any)["1"] = 1; console.log(a[0]);"#,
    );
    assert!(
        clean
            .bindings_for("a.ts")
            .unwrap()
            .locals
            .iter()
            .any(|(_, b)| b.indexed_owner.is_some())
    );
}

#[test]
fn typed_store_relinked_view_keeps_numeric_keys_only() {
    let src = r#"
        const a = new Uint8Array(8);
        Object.setPrototypeOf(a, new Proxy({}, { set() { return true; } }));
        const name: any = "other";
        a[name] = 5;
        a[1] = 4;
    "#;
    let pf = facts(src);
    let keys = &pf.bindings_for("a.ts").unwrap().quiet_ta_store_keys;
    assert!(!keys.contains(&(src.find("a[name]").unwrap() as u32 + 1)));
    assert!(keys.contains(&(src.find("a[1]").unwrap() as u32 + 1)));
}
