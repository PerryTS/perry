//! STORESIS: `stores(src -> dst, interface: I)`, the WebIDL conversion of
//! an interface-typed argument (a platform object implementing `I`, else a
//! TypeError). The test provider gets a pool `kept`, `Node.prototype.keep`
//! that stores its argument there and `Node.prototype.kept` that returns
//! what the pool holds; `makeElement` returns an object born of
//! `Element.prototype` itself.

use super::*;

/// `T_DOM` with `keep` / `kept` / `makeElement` on `Node.prototype`;
/// `keep` stores filtered to `interface` (none: unfiltered).
fn manifest(interface: Option<&str>) -> String {
    let filter = interface.map_or(String::new(), |i| format!(r#","interface":"{i}""#));
    let members = format!(
        r#"{{"key":"keep","kind":"method","attributes":7,"length":1,"entry":{{"operation":"kOp_keep"}},"args":[{{"name":"node","idl":"Element"}}],"effects":[{{"stores":{{"src":{{"root":{{"arg":0}}}},"dst":{{"root":{{"pool":"kept"}}}}{filter}}}}},{{"returns":{{"prim":["undefined"]}}}}],"throws":["perry-realm:TypeError"]}},{{"key":"kept","kind":"method","attributes":7,"length":0,"entry":{{"operation":"kOp_kept"}},"effects":[{{"returns":{{"slot":{{"root":{{"pool":"kept"}}}}}}}}],"throws":[]}},{{"key":"makeElement","kind":"method","attributes":7,"length":0,"entry":{{"operation":"kOp_makeElement"}},"effects":[{{"returns":{{"fresh":{{"proto":"Element.prototype"}}}}}}],"throws":[]}},{{"key":"removeChild","#
    );
    let text = T_DOM
        .replace(
            r#"{"name":"timers"}]"#,
            r#"{"name":"timers"},{"name":"kept"}]"#,
        )
        .replacen(r#"{"key":"removeChild","#, &members, 1);
    assert_ne!(text, T_DOM);
    text
}

fn facts(manifest: &str, src: &str) -> ProgramFacts {
    let host =
        crate::host::load(&[("t-dom.json", manifest)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// One argument holding an `Element.prototype` birth, a paragraph
/// (`HTMLParagraphElement`, an Element), the document (a Node, no
/// Element), a program object literal and a number; then what the pool
/// hands back.
const PROGRAM: &str = r#"
const doc = globalThis.document;
const host = doc.createElement('div');
const lit = { tag: 7 };
const pick = Math.random();
const arg: any = pick < 0.2 ? (host as any).makeElement()
    : pick < 0.4 ? doc.createElement('p')
    : pick < 0.6 ? doc
    : pick < 0.8 ? lit
    : 42;
(host as any).keep(arg);
const back = (host as any).kept();
console.log(back.probe);
"#;

/// The receivers and primitive kinds of `back.probe`.
fn probe(pf: &ProgramFacts) -> (Vec<String>, u16) {
    let s = pf
        .sites
        .iter()
        .find(|s| s.key == "probe")
        .expect("the .probe read");
    (s.receivers.clone(), s.receiver_prims)
}

fn has(rs: &[String], what: &str) -> bool {
    rs.iter().any(|r| r.contains(what))
}

#[test]
fn an_interface_typed_store_keeps_the_platform_objects_of_that_interface() {
    let text = manifest(Some("Element"));
    let pf = facts(&text, PROGRAM);
    let (rs, prims) = probe(&pf);
    // (i) an object born of `Element.prototype` and one of a sub-interface.
    assert!(has(&rs, "Element.prototype"), "{rs:?}\n{}", pf.dump_text());
    assert!(has(&rs, "HTMLParagraphElement"), "{rs:?}");
    // (ii) the program object, the number and a platform object of another
    // interface (the document) are the conversion's TypeError: not kept.
    assert!(!has(&rs, "__AnonShape_"), "{rs:?}");
    assert!(!has(&rs, "Document"), "{rs:?}");
    assert_eq!(prims & crate::model::prim::NUM, 0, "{prims:#x}");
}

#[test]
fn a_store_without_interface_keeps_every_value() {
    let text = manifest(None);
    let pf = facts(&text, PROGRAM);
    let (rs, prims) = probe(&pf);
    // (iii) today's behaviour: every value of the argument is kept.
    assert!(has(&rs, "HTMLParagraphElement"), "{rs:?}");
    assert!(has(&rs, "__AnonShape_"), "{rs:?}");
    assert!(has(&rs, "Document"), "{rs:?}");
    assert_ne!(prims & crate::model::prim::NUM, 0, "{prims:#x}");
}

#[test]
fn a_computed_store_operand_is_evaluated_before_interface_conversion() {
    for interface in [None, Some("Element")] {
        let text = manifest(interface);
        let source = r#""src":{"root":{"arg":0}},"dst":{"root":{"pool":"kept"}}"#;
        let computed = r#""src":{"union":[{"fresh":{"proto":"Element.prototype"}},{"prim":["num"]}]},"dst":{"root":{"pool":"kept"}}"#;
        assert_eq!(text.matches(source).count(), 1);
        let pf = facts(&text.replace(source, computed), PROGRAM);
        let (receivers, prims) = probe(&pf);
        assert!(has(&receivers, "Element.prototype"), "{receivers:?}");
        assert_eq!(prims & crate::model::prim::NUM != 0, interface.is_none());
    }
}

#[test]
fn an_unknown_interface_is_refused() {
    let text = manifest(Some("Nope"));
    let e = crate::host::load(&[("t-dom.json", &text)], "macos").unwrap_err();
    assert!(
        e.iter()
            .any(|e| e.contains("names nothing the host-surface manifest declares")),
        "{e:#?}"
    );
}
