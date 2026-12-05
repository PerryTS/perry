//! FETCHBODY (skelpo src/adapters/storage.ts:157): the body of `fetch(url,
//! init)` and of `new Request(url, init)` is converted the way the runtime's
//! `js_response_body_init_ptr` converts it: a byte view, Blob or stream runs
//! no program code, an async iterable is iterated (`@@asyncIterator`, then
//! `next()`), any other object is ToString'd (`@@toPrimitive`, `valueOf`,
//! `toString`). Nothing escapes: no ⊤ is made, and the program methods the
//! conversion runs get the body itself as `this`.
use super::*;

/// (facts, the module's HIR, the ⊤ blocks `PERRY_FACTS_STOP_ON_TOP` captured).
fn run(src: &str) -> (ProgramFacts, perry_hir::Module, Vec<String>) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let tops = crate::topstop::take_captured();
    (pf, hir, tops)
}

fn reached(pf: &ProgramFacts, hir: &perry_hir::Module, name: &str) -> bool {
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("fn")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// The verdict of the first `.key` read after `marker`.
fn site(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> String {
    let at = src.find(marker).expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("no {key} site after {marker:?}"));
    format!("{:?}", s.verdict)
}

/// `mark(x)` reads `x.s`: proven only when every `x` is an object with `s`.
const MARK: &str = "function mark(x: any): void { /*A*/ x.s; }\n";
/// ToString'd: `toString` runs with the body as `this`.
const STR: &str = "class S { s = \"a\"; toString(): string { mark(this); return \"S\"; } }\n";
/// Async-iterated: `@@asyncIterator` runs on the body, `next()` on what it returns.
const ITER: &str = "class It { s = \"i\"; next(): Promise<any> { mark(this); return Promise.resolve({ done: true, value: undefined }); } }\n\
class Body { s = \"b\"; [Symbol.asyncIterator](): It { mark(this); return new It(); } }\n";

/// The program body reaches the conversion: `mark` runs, `x.s` is proven,
/// and no ⊤ was made.
fn assert_exact(src: &str) {
    let (pf, hir, tops) = run(src);
    assert!(tops.is_empty(), "⊤ made: {tops:?}\n{src}");
    assert!(
        reached(&pf, &hir, "mark"),
        "the body's protocol method never ran\n{src}"
    );
    let v = site(&pf, src, "/*A*/", "s");
    eprintln!("FETCHBODY {v}");
    assert!(
        !v.starts_with("No("),
        "x.s unproven ({v}): the method ran on ⊤ or a wrong value\n{src}"
    );
}

#[test]
fn fetchbody_uint8array_body_in_a_spread_init_makes_no_top() {
    let src = "async function put(url: string, method: string, body: ArrayBuffer): Promise<any> {\n\
  return fetch(url, { method, headers: { a: \"b\" }, ...(method === \"PUT\" ? { body: new Uint8Array(body) } : {}) });\n\
}\n\
put(\"http://x/\", Math.random() < 2 ? \"PUT\" : \"GET\", new ArrayBuffer(4));\n";
    let (_, _, tops) = run(src);
    assert!(tops.is_empty(), "⊤ made: {tops:?}");
}

#[test]
fn fetchbody_string_body_makes_no_top() {
    let (_, _, tops) = run("fetch(\"http://x/\", { method: \"POST\", body: \"abc\" });\n");
    assert!(tops.is_empty(), "⊤ made: {tops:?}");
}

#[test]
fn fetchbody_object_body_is_tostring_d() {
    assert_exact(&format!(
        "{MARK}{STR}fetch(\"http://x/\", {{ method: \"POST\", body: new S() as any }});\n"
    ));
}

/// The design check: `field(arg(1), body)` on a spread-built init reads the
/// spread-in body (not the init object, not only `undefined`).
#[test]
fn fetchbody_spread_init_body_is_the_spread_value() {
    assert_exact(&format!(
        "{MARK}{STR}function put(method: string): Promise<any> {{\n\
  return fetch(\"http://x/\", {{ method, ...(method === \"PUT\" ? {{ body: new S() as any }} : {{}}) }});\n\
}}\n\
put(Math.random() < 2 ? \"PUT\" : \"GET\");\n"
    ));
}

#[test]
fn fetchbody_async_iterable_body_is_iterated() {
    assert_exact(&format!(
        "{MARK}{ITER}fetch(\"http://x/\", {{ method: \"POST\", body: new Body() as any, duplex: \"half\" }} as any);\n"
    ));
}

#[test]
fn fetchbody_request_body_is_converted_the_same_way() {
    assert_exact(&format!(
        "{MARK}{STR}new Request(\"http://x/\", {{ method: \"POST\", body: new S() as any }});\n"
    ));
    assert_exact(&format!(
        "{MARK}{ITER}new Request(\"http://x/\", {{ method: \"POST\", body: new Body() as any, duplex: \"half\" }} as any);\n"
    ));
}
