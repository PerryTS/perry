//! NATRET1 (2026-12-16): a native-library package's entry exports its
//! functions as body-less `export declare function f(..)`. perry-hir lists
//! such a function in `Module::extern_funcs` and in no export, and perry
//! routes an import's call to the manifest symbol. An import of it binds
//! foreign code: the call's result is an unknown value, what the call is
//! handed escapes (a callback runs with unknown arguments), unless the
//! import names an all-primitive manifest symbol (`FactsConfig::native_externs`),
//! whose result is the descriptor's kind. Before, the import bound an export
//! node nothing fed: the call had no callee, returned nothing and ran no
//! callback (a number read through it folded to the loop's start value).
use crate::model::{prim, TokKind};
use crate::NativeResult;

struct Param {
    toks: Vec<String>,
    prim: u16,
}

struct Solved {
    params: Vec<(String, Param)>,
    native_extern_sites: usize,
}

impl Solved {
    fn param(&self, f: &str) -> &Param {
        &self
            .params
            .iter()
            .find(|(n, _)| n == f)
            .unwrap_or_else(|| panic!("function {f}"))
            .1
    }
}

const LIB: &str = "export declare function bytes(n: number): Uint8Array;\n\
    export declare function call(f: (x: number) => number, v: number): number;\n\
    export declare function js_lib_num(): number;\n\
    export declare function js_lib_obj(o: object): number;\n";

const MAIN: &str = "import { bytes, call, js_lib_num, js_lib_obj } from \"./lib\";\n\
    export function ret(x: any): void { console.log(x); }\n\
    export function cb(y: number): number { console.log(y); return y; }\n\
    export function prm(z: any): void { console.log(z); }\n\
    export function obj(w: any): void { console.log(w); }\n\
    ret(bytes(8));\n\
    call(cb, 3);\n\
    prm(js_lib_num());\n\
    obj(js_lib_obj({ k: 1 }));\n";

fn solve(externs: &[(&str, NativeResult)]) -> Solved {
    solve_imports(externs, MAIN)
}

fn solve_imports(externs: &[(&str, NativeResult)], main: &str) -> Solved {
    solve_imports_as(externs, main, false)
}

/// `handed`: the library declares the premise (`NativeSignature::handed`).
fn solve_imports_as(externs: &[(&str, NativeResult)], main: &str, handed: bool) -> Solved {
    let mut hirs = Vec::new();
    for (name, src) in [("lib", LIB), ("main", main)] {
        let path = format!("{name}.ts");
        let ast = Box::leak(Box::new(
            perry_parser::parse_typescript(src, &path).unwrap(),
        ));
        let mut hir = perry_hir::lower_module(ast, name, &path).unwrap();
        for imp in &mut hir.imports {
            if let Some(n) = imp.source.strip_prefix("./") {
                imp.resolved_path = Some(format!("{n}.ts"));
                imp.module_kind = perry_hir::ModuleKind::NativeCompiled;
            }
        }
        hirs.push((
            Box::leak(path.into_boxed_str()) as &str,
            &*Box::leak(Box::new(hir)),
        ));
    }
    let mut g = crate::r#gen::Gen::new(hirs, false, true);
    g.m.max_work = 50_000_000;
    g.m.native_externs = externs
        .iter()
        .map(|(n, r)| {
            let symbol = n.to_string();
            let key = if let Some(alias) = symbol.strip_prefix("js_lib_alias_") {
                ("./lib".to_owned(), alias.to_owned())
            } else {
                (String::new(), symbol.clone())
            };
            (
                key,
                crate::NativeSignature {
                    symbol,
                    params: vec![crate::NativeParam::Checked],
                    result: *r,
                    handed,
                },
            )
        })
        .collect();
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let params = ["ret", "cb", "prm", "obj"]
        .iter()
        .map(|name| {
            let f = m
                .funcs
                .iter()
                .find(|f| f.name == *name || f.name.ends_with(&format!(":{name}")))
                .unwrap_or_else(|| panic!("function {name}"));
            let n = &m.nodes[f.params[0] as usize];
            let toks = n
                .pts
                .to_sorted()
                .into_iter()
                .map(|t| match m.toks[t as usize] {
                    TokKind::Top => "TOP".to_string(),
                    _ => m.tok_name(t),
                })
                .collect();
            (name.to_string(), Param { toks, prim: n.prim })
        })
        .collect();
    Solved {
        params,
        native_extern_sites: m.native_extern_fired.len(),
    }
}

#[test]
fn natret1_imported_native_result_is_unknown() {
    let s = solve(&[]);
    let p = s.param("ret");
    assert!(
        p.toks.iter().any(|t| t == "TOP"),
        "the result of an imported body-less extern is an unknown value: {:?}",
        p.toks
    );
    assert_eq!(p.prim & prim::NUM, prim::NUM, "it may be a number");
}

#[test]
fn natret1_callback_handed_to_native_runs_with_unknown_arguments() {
    let s = solve(&[]);
    let p = s.param("cb");
    assert!(
        p.toks.iter().any(|t| t == "TOP") || p.prim & prim::NUM != 0,
        "a function handed to an imported extern runs with unknown arguments: {:?} {:#x}",
        p.toks,
        p.prim
    );
}

#[test]
fn natret1_unlisted_symbol_import_is_unknown() {
    // No manifest entry lists js_lib_num: an exact-symbol import is foreign
    // code like a camelCase one.
    let s = solve(&[]);
    assert!(s.param("prm").toks.iter().any(|t| t == "TOP"));
    assert_eq!(s.native_extern_sites, 0);
}

#[test]
fn natret1_all_primitive_symbol_import_keeps_its_kind() {
    // An all-primitive manifest entry imported by its symbol: the call
    // returns the descriptor's kind and reaches no program object; an entry
    // that takes an object stays foreign code.
    let s = solve(&[("js_lib_num", NativeResult::Number)]);
    let p = s.param("prm");
    assert!(p.toks.is_empty(), "a number only: {:?}", p.toks);
    assert_eq!(p.prim, prim::NUM, "the descriptor's kind: {:#x}", p.prim);
    assert_eq!(s.native_extern_sites, 1);
    assert!(s.param("obj").toks.iter().any(|t| t == "TOP"));
    // The camelCase import is not resolved to a symbol: still unknown.
    assert!(s.param("ret").toks.iter().any(|t| t == "TOP"));
}

#[test]
fn nativeabi_alias_is_precise_only_at_a_direct_call() {
    let main = MAIN
        .replace("bytes,", "bytes as send,")
        .replace("ret(bytes(", "ret(send(");
    let list = [("js_lib_alias_bytes", NativeResult::String)];
    let s = solve_imports(&list, &main);
    assert_eq!(s.native_extern_sites, 1);
    assert_eq!(s.param("ret").prim, prim::STR);
    assert!(s.param("ret").toks.is_empty());
    let s = solve_imports(
        &list,
        &main.replace("ret(send(8))", "const f = send; ret(f(8))"),
    );
    assert!(s.param("ret").toks.iter().any(|t| t == "TOP"));
    // A library that declares the premise: `f` is the extern's function
    // value, the call is a foreign call, and its result is native-born
    // (R-EXT-CALLEE), not the unknown value.
    let s = solve_imports_as(
        &list,
        &main.replace("ret(send(8))", "const f = send; ret(f(8))"),
        true,
    );
    let toks = &s.param("ret").toks;
    assert!(toks.iter().any(|t| t.contains("native value")), "{toks:?}");
    assert!(toks.iter().all(|t| t != "TOP"), "{toks:?}");
}
