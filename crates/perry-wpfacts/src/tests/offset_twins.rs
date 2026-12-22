//! Facts codegen reads by a source offset alone: one call at the offset that
//! does not carry the claim removes it, and an offset of another module is
//! never one of the calling module's.

use crate::FactsConfig;

fn lower(src: &str, name: &str) -> perry_hir::Module {
    let path = format!("{name}.ts");
    let ast = perry_parser::parse_typescript(src, &path).expect("parses");
    let mut hir = perry_hir::lower_module(&ast, name, &path).expect("lowers");
    for imp in &mut hir.imports {
        if let Some(n) = imp.source.strip_prefix("./") {
            imp.resolved_path = Some(format!("{n}.ts"));
        }
    }
    hir
}

fn solve(hirs: &[&perry_hir::Module]) -> crate::ProgramFacts {
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let list: Vec<_> = hirs
        .iter()
        .map(|h| (format!("{}.ts", h.name), *h))
        .collect();
    crate::compute(&list, &cfg)
}

/// The offset of the last member token of `text` (SWC offsets are 1-based).
fn member_at(src: &str, text: &str) -> u32 {
    assert_eq!(src.matches(text).count(), 1, "`{text}` names one site");
    (src.find(text).unwrap() + text.rfind('.').expect("a member call") + 2) as u32
}

/// Move the one top-level call statement whose member stands at `from` to `to`.
fn move_call(hir: &mut perry_hir::Module, from: u32, to: u32) {
    let mut moved = 0;
    for stmt in &mut hir.init {
        let perry_hir::Stmt::Expr(perry_hir::Expr::Call { callee, .. }) = stmt else {
            continue;
        };
        if let perry_hir::Expr::PropertyGet { byte_offset, .. } = callee.as_mut() {
            if *byte_offset == from {
                *byte_offset = to;
                moved += 1;
            }
        }
    }
    assert_eq!(moved, 1, "the fixture's call is an ordinary member call");
}

/// A read by the offset alone took the object's own `getInt8` for the
/// DataView's.
#[test]
fn an_unproven_call_at_the_same_offset_is_no_native_call() {
    let src = r#"
const m: any = new Map(); const v: any = new DataView(new ArrayBuffer(8));
const own: any = { getInt8(i: number) { return "own" + i; } };
m.has(1); own.getInt8(0); v.getUint8(2);
"#;
    let mut hir = lower(src, "t");
    let (has, get) = (member_at(src, "m.has(1)"), member_at(src, "own.getInt8(0)"));
    let apart = crate::native_member_calls_of(&solve(&[&hir]), 0, true);
    assert!(apart.contains(&has) && !apart.contains(&get), "{apart:?}");
    move_call(&mut hir, get, has);
    let joined = crate::native_member_calls_of(&solve(&[&hir]), 0, true);
    assert!(!joined.contains(&has), "{joined:?}");
    assert!(
        joined.contains(&member_at(src, "v.getUint8(2)")),
        "{joined:?}"
    );
}

/// The call beside it was lowered as an element read of its receiver.
#[test]
fn an_unproven_call_at_the_same_offset_is_no_field_read() {
    let src = r#"
class G { d: number[] = [1, 2, 3, 4]; get(i: number) { return this.d[i]; } }
const g: any = new G();
const own: any = { d: [7, 8], foo(i: number) { return "own" + i; } };
g.get(1); own.foo(1);
"#;
    let mut hir = lower(src, "t");
    let (get, foo) = (member_at(src, "g.get(1)"), member_at(src, "own.foo(1)"));
    let reads = |hir: &perry_hir::Module| -> Vec<u32> {
        let pf = solve(&[hir]);
        let mb = pf.bindings_for("t.ts").expect("module bindings");
        mb.field_read_calls.iter().map(|(o, _)| *o).collect()
    };
    assert_eq!(reads(&hir), vec![get]);
    move_call(&mut hir, foo, get);
    assert_eq!(reads(&hir), Vec::<u32>::new());
}

/// The read of a method of another module stands at no element site of the
/// calling module: that module's facts at the method's offset are about an
/// unrelated element.
#[test]
fn a_field_read_of_another_module_names_no_site_of_the_caller() {
    let class =
        "export class G { d: number[] = [1, 2, 3, 4]; get(i: number) { return this.d[i]; } }";
    let call = "const g: any = new G();\nconsole.log(g.get(1));\n";
    let found = |hirs: &[&perry_hir::Module], caller: &str| -> crate::FieldReadCall {
        let pf = solve(hirs);
        let mb = pf.bindings_for(caller).expect("module bindings");
        assert_eq!(mb.field_read_calls.len(), 1, "{:?}", mb.field_read_calls);
        mb.field_read_calls[0].1.clone()
    };
    let a = lower(class, "a");
    let m = lower(&format!("import {{ G }} from \"./a\";\n{call}"), "m");
    let foreign = found(&[&a, &m], "m.ts");
    assert_eq!(
        (foreign.element_offset, foreign.field_offset),
        (crate::field_read_calls::FOREIGN_READ, 0)
    );
    let one = format!("{}\n{call}", class.replace("export ", ""));
    let own = found(&[&lower(&one, "t")], "t.ts");
    assert_eq!(
        own.element_offset as usize,
        one.find("this.d[i]").unwrap() + 1
    );
}
