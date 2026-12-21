//! Programs through the real lowering, run under Node.

fn run(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "case.ts").expect("parse");
    let module = perry_hir::lower_module(&ast, "case", "case.ts").expect("lower");
    let (js, _) = crate::compile_module_to_js(&module, false);
    let result = std::process::Command::new("node")
        .arg("-e")
        .arg(&js)
        .output()
        .expect("Node is required for JS backend semantics tests");
    assert!(
        result.status.success(),
        "{}\n{js}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).expect("utf-8")
}

#[test]
fn computed_key_rest_converts_the_key() {
    let out = run(r#"
const k = () => "a";
const o = { a: 1, b: 2 };
const { [k()]: a, ...r } = o;
console.log(a, JSON.stringify(r));
"#);
    assert_eq!(out, "1 {\"b\":2}\n");
}

#[test]
fn object_literal_accessor_spread_and_proto_run() {
    let out = run(r#"
const base = { a: 1 };
const g = { ...base, get x() { return 5; }, set x(v) { console.log("set", v); }, __proto__: { p: 7 } };
const d = Object.getOwnPropertyDescriptor(g, "x");
d.set(3);
console.log(g.a, g.x, g.p, Object.keys(g).join(), typeof d.get);
"#);
    assert_eq!(out, "set 3\n1 5 7 a,x function\n");
}

#[test]
fn destructuring_checks_its_source() {
    let out = run(r#"
const src: any = null;
try { const { a } = src; console.log(a); } catch (e) { console.log(e instanceof TypeError); }
const { b } = { b: 2 };
console.log(b);
"#);
    assert_eq!(out, "true\n2\n");
}

#[test]
fn process_exit_code_assignment_yields_its_value() {
    let out = run("console.log(process.exitCode = 0);");
    assert_eq!(out, "0\n");
}

#[test]
fn object_rest_bindings_do_not_capture_user_names() {
    let out = run(r#"
const __excluded0 = { a: 1, b: 2 };
const __rest = { "\u00001": 1, c: 3 };
const { a, ...r } = __excluded0;
const { "\u00001": z, ...s } = __rest;
console.log(a, JSON.stringify(r), z, JSON.stringify(s));
"#);
    assert_eq!(out, "1 {\"b\":2} 1 {\"c\":3}\n");
}
