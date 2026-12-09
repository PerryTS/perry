//! HOSTCTOR: an interface object's [[Construct]] (`construct` in the
//! manifest, WebIDL §3.7.1 / HTML [HTMLConstructor]). `new I(..)` makes a
//! platform object of `I.prototype`; `super()` in `class X extends I` makes
//! the instance under construction (prototype X.prototype) one, so it
//! passes `is(_, I)` and a `stores(.., interface: I)` filter. The test
//! provider gets a pool `kept`, `Node.prototype.keep` storing its argument
//! there filtered to HTMLElement, `kept` returning the pool, and `isNode` /
//! `isElement` / `isHTML` / `isText` returning `is(arg(0), I)`.

use super::*;

const CTOR_TEXT: &str = r#"{"entry":{"operation":"kNew_Text"},"args":[{"name":"data","idl":"optional DOMString"},{"name":"done","idl":"Function"}],"effects":[{"coerce":{"slot":{"root":{"arg":0}},"protocol":"to_primitive"}},{"calls":{"callee":{"root":{"arg":1}},"this":{"slot":{"root":"this"}},"args":[]}}],"throws":["perry-realm:TypeError"]}"#;
const CTOR_HTML: &str =
    r#"{"entry":{"operation":"kNew_HTMLElement"},"throws":["perry-realm:TypeError"]}"#;
const ILLEGAL: &str = r#"{"throws":["perry-realm:TypeError"]}"#;

/// `T_DOM` with the test members and the given `(interface, construct)`
/// declarations.
fn manifest(constructs: &[(&str, &str)]) -> String {
    let is = |k: &str, i: &str| {
        format!(
            r#"{{"key":"{k}","kind":"method","attributes":7,"length":1,"entry":{{"operation":"kOp_{k}"}},"effects":[{{"returns":{{"is":{{"slot":{{"root":{{"arg":0}}}},"interface":"{i}"}}}}}}],"throws":[]}},"#
        )
    };
    let members = format!(
        r#"{{"key":"keep","kind":"method","attributes":7,"length":1,"entry":{{"operation":"kOp_keep"}},"args":[{{"name":"node","idl":"HTMLElement"}}],"effects":[{{"stores":{{"src":{{"root":{{"arg":0}}}},"dst":{{"root":{{"pool":"kept"}}}},"interface":"HTMLElement"}}}},{{"returns":{{"prim":["undefined"]}}}}],"throws":["perry-realm:TypeError"]}},{{"key":"kept","kind":"method","attributes":7,"length":0,"entry":{{"operation":"kOp_kept"}},"effects":[{{"returns":{{"slot":{{"root":{{"pool":"kept"}}}}}}}}],"throws":[]}},{}{}{}{}{{"key":"removeChild","#,
        is("isNode", "Node"),
        is("isElement", "Element"),
        is("isHTML", "HTMLElement"),
        is("isText", "Text"),
    );
    let mut text = T_DOM
        .replace(
            r#"{"name":"timers"}]"#,
            r#"{"name":"timers"},{"name":"kept"}]"#,
        )
        .replacen(r#"{"key":"removeChild","#, &members, 1);
    for (i, c) in constructs {
        let at = text
            .find(&format!(r#"{{"name":"{i}","interface":"#))
            .expect("the interface object");
        let end = at + text[at..].find("]}").expect("its members end") + 1;
        text.insert_str(end, &format!(r#","construct":{c}"#));
    }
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

/// The receivers of the (one) read of `.key`.
fn recv(pf: &ProgramFacts, key: &str) -> Vec<String> {
    pf.sites
        .iter()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("a .{key} site"))
        .receivers
        .clone()
}

fn has(rs: &[String], what: &str) -> bool {
    rs.iter().any(|r| r.contains(what))
}

/// (i) `new Text(data, done)`: the declared coerce and call run (the call
/// with `this` the object made), and the result is a platform object of
/// Text: it passes `is(_, Text)` and `is(_, Node)`, not `is(_, Element)`.
const NEW_TEXT: &str = r#"
const doc = globalThis.document;
const host: any = doc.createElement('div');
const data = { valueOf() { return (this as any).vprobe; } };
const done = function (this: any) { console.log(this.cbprobe); };
const t: any = new Text(data as any, done as any);
console.log(t.tprobe);
console.log(host.isText(t).p_text);
console.log(host.isNode(t).p_node);
console.log(host.isElement(t).p_elem);
const T: any = Text;
const u: any = new T('x', done);
console.log(u.uprobe);
"#;

#[test]
fn new_of_a_constructible_interface_makes_its_platform_object() {
    let pf = facts(&manifest(&[("Text", CTOR_TEXT)]), NEW_TEXT);
    let dump = || pf.dump_text();
    assert!(
        has(&recv(&pf, "tprobe"), "Text.prototype"),
        "{:?}\n{}",
        recv(&pf, "tprobe"),
        dump()
    );
    assert!(
        has(&recv(&pf, "uprobe"), "Text.prototype"),
        "{:?}",
        recv(&pf, "uprobe")
    );
    // The declared effects: the call's `this` is the object made, the
    // coerce runs the argument's valueOf.
    assert!(
        has(&recv(&pf, "cbprobe"), "Text.prototype"),
        "{:?}",
        recv(&pf, "cbprobe")
    );
    assert!(
        has(&recv(&pf, "vprobe"), "__AnonShape_"),
        "{:?}",
        recv(&pf, "vprobe")
    );
    assert!(
        has(&recv(&pf, "p_text"), "Text.prototype"),
        "{:?}",
        recv(&pf, "p_text")
    );
    assert!(
        has(&recv(&pf, "p_node"), "Text.prototype"),
        "{:?}",
        recv(&pf, "p_node")
    );
    assert!(
        !has(&recv(&pf, "p_elem"), "Text.prototype"),
        "{:?}",
        recv(&pf, "p_elem")
    );
}

/// (ii) + (iii) + (vi): a program subclass of HTMLElement (and one of
/// that), born by `super()`; a plain object and a class that extends no
/// interface beside them.
const SUBCLASS: &str = r#"
const doc = globalThis.document;
const host: any = doc.createElement('div');
class Widget extends HTMLElement {
    y: number;
    constructor() { super(); this.y = 1; }
    m() { return (this as any).mprobe; }
}
class Gadget extends Widget {
    constructor() { super(); }
}
class Plain { z = 2; }
const w: any = new Widget();
const g: any = new Gadget();
const lit = { tag: 7 };
const pl = new Plain();
w.m();
console.log(w.y_read, w.y);
const pick = Math.random();
const arg: any = pick < 0.25 ? w : pick < 0.5 ? g : pick < 0.75 ? lit : pl;
console.log(host.isHTML(arg).p_html);
console.log(host.isElement(arg).p_elem);
console.log(host.isNode(arg).p_node);
console.log(host.isText(arg).p_text);
host.keep(arg);
const back = host.kept();
console.log(back.probe);
"#;

#[test]
fn super_into_a_constructible_interface_makes_a_platform_object() {
    let pf = facts(&manifest(&[("HTMLElement", CTOR_HTML)]), SUBCLASS);
    let dump = || pf.dump_text();
    // (ii) the instance's prototype is Widget.prototype: its own method runs
    // on it, and `this.y` is its own field.
    assert!(
        has(&recv(&pf, "mprobe"), "Widget"),
        "{:?}\n{}",
        recv(&pf, "mprobe"),
        dump()
    );
    let y = pf.sites.iter().find(|s| s.key == "y").expect("the .y read");
    assert!(has(&y.receivers, "Widget"), "{:?}", y.receivers);
    // It is a platform object of HTMLElement and of every interface
    // HTMLElement inherits from, and of no other.
    for k in ["p_html", "p_elem", "p_node"] {
        let rs = recv(&pf, k);
        assert!(has(&rs, "Widget"), "{k}: {rs:?}\n{}", dump());
        assert!(has(&rs, "Gadget"), "{k}: {rs:?}");
        // (vi) a plain object and an instance of a class extending no
        // interface still fail the brand check.
        assert!(!has(&rs, "__AnonShape_"), "{k}: {rs:?}");
        assert!(!has(&rs, "Plain"), "{k}: {rs:?}");
    }
    let rs = recv(&pf, "p_text");
    assert!(!has(&rs, "Widget") && !has(&rs, "Gadget"), "{rs:?}");
    // (iii) the HTMLElement-filtered pool keeps both subclass instances.
    let rs = recv(&pf, "probe");
    assert!(has(&rs, "Widget") && has(&rs, "Gadget"), "{rs:?}");
    assert!(!has(&rs, "__AnonShape_") && !has(&rs, "Plain"), "{rs:?}");
}

/// (iv) the illegal constructor: `new I()` (by name and by value) makes
/// nothing, and `super()` into it makes no platform object.
const ILLEGAL_PROGRAM: &str = r#"
const doc = globalThis.document;
const host: any = doc.createElement('div');
const t: any = new Text();
console.log(t.tprobe);
const T: any = Text;
const u: any = new T();
console.log(u.uprobe);
class Widget extends HTMLElement {
    constructor() { super(); }
}
const w: any = new Widget();
console.log(host.isHTML(w).p_html);
"#;

#[test]
fn the_illegal_constructor_makes_nothing() {
    let pf = facts(
        &manifest(&[("Text", ILLEGAL), ("HTMLElement", ILLEGAL)]),
        ILLEGAL_PROGRAM,
    );
    for k in ["tprobe", "uprobe"] {
        let s = pf.sites.iter().find(|s| s.key == k).expect("the read");
        assert!(
            s.receivers.is_empty() && !s.top,
            "{k}: {:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
    assert!(
        !has(&recv(&pf, "p_html"), "Widget"),
        "{:?}",
        recv(&pf, "p_html")
    );
}

/// (v) without `construct` nothing changes (`HOSTCTOR_DUMP=<file>` writes
/// the dump, to compare with the base).
#[test]
fn without_construct_the_model_is_unchanged() {
    let pf = facts(&manifest(&[]), SUBCLASS);
    let rs = recv(&pf, "p_html");
    assert!(!has(&rs, "Widget"), "{rs:?}");
    let pf2 = facts(&manifest(&[]), NEW_TEXT);
    if let Ok(f) = std::env::var("HOSTCTOR_DUMP") {
        std::fs::write(f, format!("{}\n=====\n{}", pf.dump_text(), pf2.dump_text()))
            .expect("writes the dump");
    }
}

#[test]
fn a_construct_is_validated() {
    let err = |c: &str, on: &str| {
        let text = manifest(&[(on, c)]);
        crate::host::load(&[("t-dom.json", &text)], "macos").unwrap_err()
    };
    let has_err = |es: &[String], what: &str| es.iter().any(|e| e.contains(what));
    let e = err(r#"{"throws":["perry-realm:RangeError"]}"#, "Text");
    assert!(has_err(&e, "is the illegal constructor"), "{e:#?}");
    let e = err(
        r#"{"entry":{"operation":"k"},"effects":[{"returns":{"prim":["undefined"]}}]}"#,
        "Text",
    );
    assert!(has_err(&e, "a construct returns nothing"), "{e:#?}");
    let e = err(ILLEGAL, "Text.prototype");
    assert!(has_err(&e, "only an interface object"), "{e:#?}");
}

/// An `open` construct (`new Blob(parts)`): unknown code makes the object.
/// `new I(..)` (by name and by value) is the unknown constructor (its
/// result is unknown), and `super(..)` into it is a super call of an
/// unknown parent (the instance escapes); the declaration is never
/// interpreted (it panicked before: "interpretable() refused open").
const OPEN: &str =
    r#"{"entry":{"operation":"kNew_Text"},"effects":["open"],"throws":["perry-realm:TypeError"]}"#;
const OPEN_PROGRAM: &str = r#"
const parts = ["x"];
const t: any = new Text(parts as any);
console.log(t.tprobe);
const T: any = Text;
const u: any = new T(parts);
console.log(u.uprobe);
class Widget extends Text {
    constructor() { super(parts as any); }
    m() { return (this as any).mprobe; }
}
const w: any = new Widget();
w.m();
"#;

#[test]
fn an_open_construct_is_the_unknown_constructor() {
    let pf = facts(&manifest(&[("Text", OPEN)]), OPEN_PROGRAM);
    for k in ["tprobe", "uprobe"] {
        let s = pf.sites.iter().find(|s| s.key == k).expect("the read");
        assert!(s.top, "{k}: {:?}\n{}", s.receivers, pf.dump_text());
        assert!(
            !has(&s.receivers, "Text.prototype"),
            "{k}: {:?}",
            s.receivers
        );
    }
    // `super(..)`: the instance under construction is handed to unknown
    // code, as with an unknown parent class.
    let s = pf
        .sites
        .iter()
        .find(|s| s.key == "mprobe")
        .expect("the read");
    assert!(s.top, "{:?}\n{}", s.receivers, pf.dump_text());
}
