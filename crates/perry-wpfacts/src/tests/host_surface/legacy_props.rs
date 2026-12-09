//! HOSTINDEX: legacy platform objects (WebIDL §3.9) on the test provider.
//! `HTMLCollection` declares indexed and named properties (both an Element
//! of the node pool, the names unenumerable), `DOMTokenList` an indexed
//! getter of Strings without a setter, `Storage` named properties of
//! Strings with a setter and a deleter that keep what they get in pool
//! `kept`; `Document.prototype` makes one of each and hands `kept` back.

use super::*;

const OBJECTS: &str = r#"{"name":"HTMLCollection.prototype","interface":"HTMLCollection","parent":"perry-realm:Object.prototype","complete":true,"members":[{"key":"length","kind":"accessor","attributes":6,"get":{"entry":{"operation":"kGet_hcLength"},"effects":[{"returns":{"prim":["num"]}}]}},{"key":"item","kind":"method","attributes":7,"length":1,"entry":{"operation":"kOp_hcItem"},"effects":[{"returns":{"union":[{"prim":["null"]},{"is":{"slot":{"root":{"pool":"nodes"}},"interface":"Element"}}]}}]}]},
{"name":"HTMLCollection.instance","interface":"HTMLCollection","parent":"HTMLCollection.prototype","complete":true,"members":[],"indexed":{"get":{"is":{"slot":{"root":{"pool":"nodes"}},"interface":"Element"}}},"named":{"get":{"is":{"slot":{"root":{"pool":"nodes"}},"interface":"Element"}},"legacy_unenumerable_named_properties":true}},
{"name":"DOMTokenList.prototype","interface":"DOMTokenList","parent":"perry-realm:Object.prototype","complete":true,"members":[]},
{"name":"DOMTokenList.instance","interface":"DOMTokenList","parent":"DOMTokenList.prototype","complete":true,"members":[],"indexed":{"get":{"prim":["str"]}}},
{"name":"Storage.prototype","interface":"Storage","parent":"perry-realm:Object.prototype","complete":true,"members":[{"key":"getItem","kind":"method","attributes":7,"length":1,"entry":{"operation":"kOp_getItem"},"effects":[{"returns":{"prim":["null","str"]}}]}]},
{"name":"Storage.instance","interface":"Storage","parent":"Storage.prototype","complete":true,"members":[],"named":{"get":{"prim":["str"]},"set":{"effects":[{"stores":{"src":{"root":{"arg":0}},"dst":{"root":{"pool":"kept"}}}}]},"delete":{"effects":[{"stores":{"src":{"root":"this"},"dst":{"root":{"pool":"kept"}}}}]}}},"#;

const METHODS: &str = r#"{"key":"getElementsByClassName","kind":"method","attributes":7,"length":1,"entry":{"operation":"kOp_gebcn"},"effects":[{"returns":{"fresh":{"proto":"HTMLCollection.prototype"}}}]},{"key":"storage","kind":"method","attributes":7,"length":0,"entry":{"operation":"kOp_storage"},"effects":[{"returns":{"fresh":{"proto":"Storage.prototype"}}}]},{"key":"tokens","kind":"method","attributes":7,"length":0,"entry":{"operation":"kOp_tokens"},"effects":[{"returns":{"fresh":{"proto":"DOMTokenList.prototype"}}}]},{"key":"kept","kind":"method","attributes":7,"length":0,"entry":{"operation":"kOp_kept"},"effects":[{"returns":{"slot":{"root":{"pool":"kept"}}}}]},{"key":"getElementById","#;

fn manifest() -> String {
    let text = T_DOM
        .replacen(r#""objects":[{"#, &format!(r#""objects":[{OBJECTS}{{"#), 1)
        .replacen(r#"{"key":"getElementById","#, METHODS, 1)
        .replace(
            r#"{"name":"timers"}]"#,
            r#"{"name":"timers"},{"name":"kept"}]"#,
        );
    assert_eq!(text.matches("kOp_gebcn").count(), 1);
    assert!(text.contains(r#"{"name":"kept"}"#));
    text
}

fn facts(src: &str) -> ProgramFacts {
    let text = manifest();
    let host =
        crate::host::load(&[("t-dom.json", &text)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The site of the read of `key`: its verdict, receivers and primitives.
fn site<'a>(pf: &'a ProgramFacts, key: &str) -> &'a crate::SiteFacts {
    pf.sites
        .iter()
        .find(|s| s.key == key && !s.is_call)
        .unwrap_or_else(|| panic!("no read of {key}\n{}", pf.dump_text()))
}

fn has(rs: &[String], what: &str) -> bool {
    rs.iter().any(|r| r.contains(what))
}

const DOC: &str = "const doc: any = globalThis.document;\n";

/// `coll[0]` is an Element of the pool: its `.textContent` read is a host
/// read, neither dead nor a throw (check 1, feather's
/// `getElementsByClassName('monaco-workbench')[0].className`).
#[test]
fn an_index_of_a_collection_reads_its_element() {
    let pf = facts(&format!(
        "{DOC}const found: any = doc.getElementsByClassName('x')[0];\nconsole.log(found.textContent);\n"
    ));
    let s = site(&pf, "textContent");
    assert!(
        !matches!(s.verdict, Verdict::Dead | Verdict::Throws),
        "{:?} {:?}\n{}",
        s.verdict,
        s.receivers,
        pf.dump_text()
    );
    assert!(has(&s.receivers, "Element"), "{:?}", s.receivers);
}

/// An index past the end is absent: the read goes on to the prototype
/// chain, which holds what the program stored on `Object.prototype`.
#[test]
fn an_absent_index_reads_the_prototype_chain() {
    let pf = facts(&format!(
        "{DOC}(Object.prototype as any)[99] = {{ mark: 1 }};\nconst c: any = doc.getElementsByClassName('x');\nconsole.log(c[99].probe);\n"
    ));
    let s = site(&pf, "probe");
    assert!(has(&s.receivers, "Element"), "{:?}", s.receivers);
    assert!(
        has(&s.receivers, "__AnonShape_"),
        "{:?}\n{}",
        s.receivers,
        pf.dump_text()
    );
}

/// [[OwnPropertyKeys]] lists the indices: `Object.values`, a for-in's
/// reads and `JSON.stringify`'s replacer see the elements.
#[test]
fn own_values_of_a_collection_are_its_elements() {
    let pf = facts(&format!(
        "{DOC}const c: any = doc.getElementsByClassName('x');\n\
         const vs: any = Object.values(c);\nconsole.log(vs[0].probe);\n\
         for (const k in c) {{ console.log(c[k].probe2); }}\n\
         JSON.stringify(c, (k: any, v: any) => {{ console.log(v.probe3); return v; }});\n"
    ));
    for key in ["probe", "probe2", "probe3"] {
        let s = site(&pf, key);
        assert!(
            has(&s.receivers, "Element"),
            "{key}: {:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
}

/// A named read of a Storage is its String; a name the prototype defines
/// (`getItem`) is the method (the named property is hidden, §3.9.1), and
/// its call stays a host call.
#[test]
fn a_named_read_of_storage_is_a_string() {
    let pf = facts(&format!(
        "{DOC}const s: any = doc.storage();\nconst v: any = s.anything;\nconsole.log(v.length);\nconsole.log(s.getItem('k'));\n"
    ));
    let v = site(&pf, "length");
    assert_ne!(
        v.receiver_prims & crate::model::prim::STR,
        0,
        "{:?}",
        v.receivers
    );
    let call = pf
        .sites
        .iter()
        .find(|s| s.key == "getItem" && s.is_call)
        .expect("the getItem call");
    assert!(
        matches!(call.verdict, Verdict::HostMember { .. }),
        "{:?}\n{}",
        call.verdict,
        pf.dump_text()
    );
}

/// A named store runs the setter (what it keeps reaches `kept`) and makes
/// no own property; a delete runs the deleter.
#[test]
fn a_named_store_and_delete_run_the_setter_and_deleter() {
    let pf = facts(&format!(
        "{DOC}const s: any = doc.storage();\ns.k = {{ mark: 1 }};\ndelete s.gone;\n\
         const back: any = doc.kept();\nconsole.log(back.probe);\nconsole.log(s.k.probe2);\n"
    ));
    let kept = site(&pf, "probe");
    assert!(
        has(&kept.receivers, "__AnonShape_"),
        "{:?}\n{}",
        kept.receivers,
        pf.dump_text()
    );
    assert!(has(&kept.receivers, "Storage"), "{:?}", kept.receivers);
    let own = site(&pf, "probe2");
    assert!(!has(&own.receivers, "__AnonShape_"), "{:?}", own.receivers);
}

/// An index store without an indexed setter writes nothing (§3.9.2).
#[test]
fn an_index_store_without_a_setter_writes_nothing() {
    let pf = facts(&format!(
        "{DOC}const t: any = doc.tokens();\nt[0] = {{ mark: 1 }};\nconsole.log(t[0].probe);\n"
    ));
    let s = site(&pf, "probe");
    assert!(
        !has(&s.receivers, "__AnonShape_"),
        "{:?}\n{}",
        s.receivers,
        pf.dump_text()
    );
    assert_ne!(
        s.receiver_prims & crate::model::prim::STR,
        0,
        "{:?}",
        s.receivers
    );
}
