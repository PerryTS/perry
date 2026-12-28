//! The types of the bindings of a loop over a typed `Map` or `Set`.
use crate::ir::Stmt;
use crate::statement_lists::each_list;
use crate::types::Type;
use perry_diagnostics::SourceCache;

const DECL: &str = "class Shelf { size = 1; books: string[] = []; }\n\
    const shelves: Map<number, Shelf> = new Map<number, Shelf>();\n\
    const rows: Set<number[]> = new Set<number[]>();\n\
    const dates: Map<string, Date> = new Map<string, Date>();\n\
    const names: Set<string> = new Set<string>();\n\
    const list: string[] = ['a'];\n";

/// The type of the declaration of `name` in `src`, which follows [`DECL`], and
/// whether the module holds a Date node.
fn declared(src: &str, name: &str) -> (Type, bool) {
    let source = format!("{DECL}{src}");
    let mut cache = SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(&source, "items.ts", &mut cache)
        .expect("parse should succeed");
    let mut module =
        crate::lower_module(&parsed.module, "test", "items.ts").expect("lower should succeed");
    crate::collection_items::untrust_items(&mut module);
    let date_node = format!("{module:?}").contains("DateGetTime");
    let mut found = Vec::new();
    each_list(&mut module, &mut |list| {
        for s in list.iter() {
            if let Stmt::Let { name: of, ty, .. } = s {
                if of == name {
                    found.push(ty.clone());
                }
            }
        }
    });
    assert_eq!(found.len(), 1, "{src}\n{module:?}");
    (found.remove(0), date_node)
}

#[test]
fn a_binding_has_the_type_of_the_annotation() {
    let shelf = Type::Named("Shelf".to_string());
    for (src, name, expected) in [
        (
            "for (const [k, v] of shelves) { v.size = k; }",
            "k",
            Type::Number,
        ),
        (
            "for (const [k, v] of shelves) { v.size = k; }",
            "v",
            shelf.clone(),
        ),
        (
            "for (const [, v] of shelves) { v.size = 2; }",
            "v",
            shelf.clone(),
        ),
        (
            "for (const v of shelves.values()) { v.size = 2; }",
            "v",
            shelf.clone(),
        ),
        (
            "for (const k of shelves.keys()) { console.log(k + 1); }",
            "k",
            Type::Number,
        ),
        (
            "for (const [k, v] of shelves.entries()) { v.size = k; }",
            "v",
            shelf.clone(),
        ),
        (
            "for (const s of names) { console.log(s.length); }",
            "s",
            Type::String,
        ),
        (
            "for (const s of names.values()) { console.log(s.length); }",
            "s",
            Type::String,
        ),
        (
            "for (const [i, s] of list.entries()) { console.log(s.length, i); }",
            "i",
            Type::Number,
        ),
        (
            "function f(of: Map<number, Shelf> | undefined) {\n\
             if (!of) return;\n\
             for (const [k, v] of of) { v.size = k; }\n\
             }\nf(shelves);",
            "v",
            shelf.clone(),
        ),
        (
            "class Stock { of: Map<number, Shelf> = shelves;\n\
             fill() { for (const [k, v] of this.of) { v.size = k; } } }\nnew Stock().fill();",
            "v",
            shelf.clone(),
        ),
    ] {
        assert_eq!(declared(src, name).0, expected, "{src}");
    }
}

/// The loop also runs over a value whose iterator brings anything, so nothing
/// that comes from an item has a type that codegen does not ask about.
#[test]
fn a_binding_has_no_trusted_type() {
    for (src, name, expected) in [
        ("for (const x of rows) { x[0] = 7; }", "x", Type::Any),
        (
            "for (const x of rows) { const y = x; y[0] = 7; }",
            "y",
            Type::Any,
        ),
        (
            "for (const x of rows) { const y = x ?? [1]; y[0] = 7; }",
            "y",
            Type::Any,
        ),
        (
            "for (const [, v] of shelves) { const y = v.books; y[0] = 'b'; }",
            "y",
            Type::Any,
        ),
        (
            "for (const e of shelves) { console.log(e[0]); }",
            "e",
            Type::Any,
        ),
        (
            "for (const [k, x] of dates) { console.log(k, x.getTime()); }",
            "x",
            Type::Any,
        ),
    ] {
        let (ty, date_node) = declared(src, name);
        assert_eq!(ty, expected, "{src}");
        assert!(!date_node, "{src}");
    }
    let own = "for (const x of rows) { const y = [1, 2]; y[0] = x[0]; }";
    let (ty, _) = declared(own, "y");
    assert!(matches!(ty, Type::Array(_)), "{own}: {ty:?}");
}

/// How many reads `mark_reads` marks in a loop over a typed `Map`.
fn marked(body: &str) -> usize {
    let source = format!("{DECL}for (const e of shelves) {{ {body} }}");
    let mut cache = SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(&source, "items.ts", &mut cache)
        .expect("parse should succeed");
    let mut module =
        crate::lower_module(&parsed.module, "test", "items.ts").expect("lower should succeed");
    crate::collection_items::mark_reads(&mut module);
    format!("{module:?}")
        .matches(crate::collection_items::READ)
        .count()
}

#[test]
fn an_item_is_marked_when_every_use_is_a_plain_read() {
    for (body, reads) in [
        ("console.log(e[0]);", 1),
        ("while (e.length > 2) { console.log(e[0], e[1].size); }", 3),
        ("console.log(e[0]); console.log(e);", 0),
        ("console.log(e[2]);", 0),
        ("(e as any)[0]();", 0),
        ("delete (e as any)[0];", 0),
        ("(e as any)[0] = 1; console.log(e[0]);", 0),
        ("console.log(() => e[0]);", 0),
    ] {
        assert_eq!(marked(body), reads, "{body}");
    }
}
