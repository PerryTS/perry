use super::*;

fn names(source: &str) -> (Module, ModuleNames) {
    let ast = perry_parser::parse_typescript(source, "m.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "m", "m.ts").unwrap();
    let names = ModuleNames::of(&hir);
    names.check().unwrap();
    assert_eq!(
        names.closures.len(),
        perry_hir::emitted_closures(&hir).len(),
        "every emitted closure has a name"
    );
    (hir, names)
}

fn symbols(source: &str) -> std::collections::BTreeSet<String> {
    names(source).1.closures.into_values().collect()
}

/// Reads a path back into its tokens, by the table in the module docs.
fn tokens(path: &str) -> Vec<(char, String)> {
    let bytes = path.as_bytes();
    let mut out: Vec<(char, String)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        assert_eq!(bytes[at], b'.', "{path} at {at}");
        let kind = char::from(bytes[at + 1]);
        at += if ".aohx".contains(kind) { 2 } else { 3 };
        let mut text = Vec::new();
        while at < bytes.len() && (bytes[at] != b'.' || bytes[at + 1] == b'u') {
            if bytes[at] == b'.' {
                text.push(u8::from_str_radix(&path[at + 2..at + 4], 16).unwrap());
                at += 4;
            } else {
                text.push(bytes[at]);
                at += 1;
            }
        }
        out.push((kind, String::from_utf8(text).unwrap()));
    }
    out
}

#[test]
fn a_closure_is_named_by_the_source_around_it() {
    let symbols = symbols(
        "export function f(x: any) { const g = () => { const h = () => x; return h; }; \
         return [g, () => x, () => 1 + x]; }\n\
         const top = (y: any) => y; console.log(top, f);",
    );
    for path in [".f.f..g", ".f.f..g..h", ".f.f.a0", ".f.f.a1", "..top"] {
        assert!(
            symbols.contains(&format!("perry_closure_m__{path}")),
            "{path}: {symbols:?}"
        );
    }
}

#[test]
fn a_new_closure_moves_only_the_unnamed_ones_after_it() {
    let source = |edit: &str| {
        format!(
            "export function f(x: any) {{ {edit} const g = () => x; return [g, () => x]; }}\n\
             export function k(x: any) {{ const g = () => x; return [g, () => x]; }}"
        )
    };
    let before = symbols(&source(""));
    let named = symbols(&source("const added = () => x; added();"));
    assert!(named.is_superset(&before), "{before:?} {named:?}");
    assert_eq!(named.len(), before.len() + 1);
    let unnamed = symbols(&source("x(() => x);"));
    assert!(unnamed.is_superset(&before), "{before:?} {unnamed:?}");
    assert_eq!(unnamed.len(), before.len() + 1);
}

/// The names are joined, so a joint inside a name must not look like one
/// between two.
#[test]
fn names_built_to_collide_stay_apart() {
    let mut seen = HashMap::new();
    let parts = [
        "a",
        "b",
        "c",
        "a_b",
        "a_c",
        "_",
        "__",
        "",
        "$",
        "a$b",
        "u24",
        ".u24",
        ".",
        "..",
        "a..b",
        ".a0",
        "a0",
        "0",
        "o1",
        "a.o1",
        ".o1",
        ".c.a",
        "#p",
        "#private",
        "\u{e9}",
        "\u{1F600}",
        "a b",
        "a.b",
        "a.m.b",
    ];
    for owner in parts {
        for name in parts {
            let owner_path = encode_identifier(owner);
            for (kind, path) in [
                (
                    "closure",
                    format!(".f.{owner_path}..{}", encode_identifier(name)),
                ),
                (
                    "method",
                    format!(".c.{owner_path}.m.{}", encode_identifier(name)),
                ),
                (
                    "getter",
                    format!(".c.{owner_path}.g.{}", encode_identifier(name)),
                ),
                (
                    "piece",
                    format!(".r.{owner_path}..{}", encode_identifier(name)),
                ),
            ] {
                assert!(!path.contains('$'));
                let texts: Vec<String> = tokens(&path).into_iter().map(|(_, text)| text).collect();
                assert_eq!(texts, [owner, name], "{path}");
                if let Some(other) = seen.insert(path.clone(), (kind, owner, name)) {
                    panic!("{path}: {other:?} and {:?}", (kind, owner, name));
                }
            }
        }
    }
    assert_eq!(
        tokens(".f.a.u24b..c.o1.a3"),
        [
            ('f', "a$b".into()),
            ('.', "c".into()),
            ('o', "1".into()),
            ('a', "3".into())
        ]
    );
}

#[test]
fn source_names_built_to_collide_stay_apart() {
    // `names` checks that no two share a symbol.
    let symbols = symbols(
        "function c(x: any) { const a_b = () => x; return a_b; }\n\
         function a_c(x: any) { const b = () => x; const $ = () => x; const \u{e9} = () => x; \
           return [b, $, \u{e9}, { '..b': () => x, '.a0': () => x, 'a b': () => x, '0': () => x, \
             b: () => x, '': () => x }, () => x]; }\n\
         function a(x: any) { const c__b = () => x; { const b = () => x; c__b(b); } \
           { const b = () => x; c__b(b); } return c__b; }\n\
         class a_b { #p = () => 1; p = () => this.#p(); m(x: any) { return () => x; } \
           get m2() { return () => this; } static m(x: any) { return () => x; } }\n\
         console.log(c, a_c, a, a_b);",
    );
    for path in [
        ".f.c..a_b",
        ".f.a_c..b",
        ".f.a_c...u24",
        ".f.a..b",
        ".f.a..b.o1",
        ".c.a_b.m.m.a0",
    ] {
        assert!(
            symbols.contains(&format!("perry_closure_m__{path}")),
            "{path}: {symbols:?}"
        );
    }
}

/// A module's prefix and a path are joined as well.
#[test]
fn closures_of_two_modules_stay_apart() {
    let of = |module: &str, function: &str| {
        let source = format!("export function {function}(x: any) {{ return () => x; }}");
        let ast = perry_parser::parse_typescript(&source, "m.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, module, "m.ts").unwrap();
        let mut symbols: Vec<String> = ModuleNames::of(&hir).closures.into_values().collect();
        assert_eq!(symbols.len(), 1);
        symbols.pop().unwrap()
    };
    assert_ne!(of("m", "x__f"), of("m__x", "f"));
}

#[test]
fn a_long_path_is_hashed_and_stays_unique() {
    let long = "n".repeat(400);
    let symbols = symbols(&format!(
        "export function f(x: any) {{ const {long}a = () => () => x; \
         const {long}b = () => () => x; return [{long}a, {long}b]; }}"
    ));
    assert_eq!(symbols.len(), 4);
    let limit = "perry_closure_m__".len() + MAX_PATH;
    assert!(symbols.iter().all(|s| s.len() <= limit), "{symbols:?}");
    assert!(symbols.iter().all(|s| !s.contains("nnn")), "{symbols:?}");
}

#[test]
fn two_closures_under_one_symbol_fail_the_build() {
    let mut names = ModuleNames::of_prefix("m".into());
    names.closures.insert(1, "perry_closure_m__f..g".into());
    names.check().unwrap();
    names.closures.insert(2, "perry_closure_m__f..g".into());
    let error = names.check().unwrap_err().to_string();
    assert!(error.contains("got the same symbol"), "{error}");
}

/// `NamespacePatched(Math) ? globalThis.Math.cos(<closure>) : Math.cos(1)`, the
/// closure called `name`. An inlined call can leave the arms like this.
fn uneven_pair(func_id: u32, name: &str, hir: &mut Module) -> Stmt {
    let get = |object, property: &str| Expr::PropertyGet {
        object: Box::new(object),
        property: property.into(),
        byte_offset: 10,
        byte_end: 0,
    };
    hir.closure_display_names.insert(func_id, name.into());
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params: Vec::new(),
        return_type: perry_hir::types::Type::Any,
        body: vec![Stmt::Return(Some(Expr::Number(7.0)), 0)],
        captures: Vec::new(),
        mutable_captures: Vec::new(),
        captures_this: false,
        captures_new_target: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
        construct_only: false,
    };
    Stmt::Expr(Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(Expr::NamespacePatched("Math".into())),
        then_expr: Box::new(Expr::Call {
            callee: Box::new(get(get(Expr::GlobalThisExpr, "Math"), "cos")),
            args: vec![closure],
            type_args: Vec::new(),
            byte_offset: 10,
            byte_end: 0,
            callee_text: None,
        }),
        else_expr: Box::new(Expr::MathCos(Box::new(Expr::Number(1.0)))),
    })
}

/// The arm a namespace pair keeps decides the place of the closures after it,
/// so an importer's symbol is right only where it was made from the module the
/// exporter is compiled from: after the pick.
#[test]
fn an_exported_method_is_named_after_the_pairs_are_picked() {
    let (mut hir, _) = names(
        "export const table = { base: 1, run(n: number) { return this.base + n; } };\n\
         console.log(table.run(1));",
    );
    let next = perry_hir::emitted_closures(&hir)
        .iter()
        .map(|closure| closure.0)
        .chain(hir.functions.iter().map(|f| f.id))
        .max()
        .unwrap()
        + 1;
    let pair = uneven_pair(next, "table", &mut hir);
    hir.init.insert(0, pair);
    let run = |hir: &Module| {
        let (literals, _) = crate::exported_object_literal_method_facts(hir);
        let run = &literals["table"].methods[0];
        assert_eq!(run.name, "run");
        run.target.clone()
    };
    let unpicked = run(&hir);
    let none = Default::default();
    let pick = |proven: &[u32]| {
        let mut picked = hir.clone();
        let proven = proven.iter().copied().collect();
        perry_hir::namespace_pairs::pick_namespace_pair_arms(
            &mut picked,
            &proven,
            &none,
            &Default::default(),
            false,
        );
        let defined = ModuleNames::of(&picked);
        defined.check().unwrap();
        let target = run(&picked);
        assert!(
            defined.closures.values().any(|symbol| *symbol == target),
            "{target}: {defined:?}"
        );
        target
    };
    let (generic, intrinsic) = (pick(&[]), pick(&[10]));
    assert_eq!(generic, "perry_closure_m__..table.o1..run");
    assert_eq!(intrinsic, "perry_closure_m__..table..run");
    assert_eq!(
        unpicked, generic,
        "the arms differ, so the pick moves the name"
    );
}

#[test]
fn an_undefined_closure_keeps_its_id() {
    let names = ModuleNames::of_prefix("m".into());
    assert_eq!(names.closure(7), "perry_closure_m__.x7");
}
