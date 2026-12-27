// A store whose receiver set holds a builtin constructor beside another
// object (`const r = cond ? o : Number; r.parseFloat = f`) writes the key on
// every receiver the flow names: [[Set]] runs OrdinarySetWithOwnDescriptor
// (10.1.9.2) on the one object the reference holds at run time, and that may
// be the constructor. A later `Number.parseFloat` then reads the stored value
// (10.1.8.1), so its site is no realm member. The same holds for a
// definition (10.1.6.3), `Object.assign` (20.1.2.1), `Reflect.set`
// (28.1.12), a key that is one of several constants, a parameter called with
// both values and an element of an array of both.
use super::*;
use perry_hir::Module;

fn facts(src: &str) -> crate::ProgramFacts {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    let list: Vec<(String, &Module)> = vec![(path, &hir)];
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

/// Is the call whose callee text is `callee` proven to read the realm's member?
fn realm_call(src: &str, callee: &str) -> bool {
    let pf = facts(src);
    let dot = src.rfind(callee).expect("callee") + callee.rfind('.').expect("member");
    // SWC offsets count from 1; a member call's is its property token's.
    let at = dot as u32 + 2;
    assert!(
        pf.sites.iter().any(|s| s.byte_offset == at && s.is_call),
        "no call site at {callee}"
    );
    crate::native_member_calls_of(&pf, 0, true).contains(&at)
}

const PRE: &str = "function add(a: any, b: any) { return \"replaced\"; }\nconst c: any = JSON.parse(\"{}\");\nconst N: any = Number;\nconst A: any = Array;\nconst O: any = Object;\nconst P: any = Promise;\nconst M: any = Math;\nconst T: any = TypeError;\n";

/// Node prints `replaced` for each: the store reached the constructor.
#[test]
fn a_store_through_a_mixed_receiver_reaches_the_constructor() {
    let table = [
        (
            "const r: any = c.a ? c : Number; r.parseFloat = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; Object.defineProperty(r, \"parseFloat\", { value: add });",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; Object.assign(r, { parseFloat: add });",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; Reflect.set(r, \"parseFloat\", add);",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; const k = c.a ? \"zz\" : \"parseFloat\"; r[k] = add;",
            "N.parseFloat",
        ),
        (
            "function put(r: any) { r.parseFloat = add; } put(c); put(Number);",
            "N.parseFloat",
        ),
        (
            "const both: any[] = [c, Number]; for (const r of both) r.parseFloat = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; r.parseFloat = 5;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Array; r.isArray = add;",
            "A.isArray",
        ),
        ("const r: any = c.a ? c : Object; r.keys = add;", "O.keys"),
        (
            "const r: any = c.a ? c : Promise; r.resolve = add;",
            "P.resolve",
        ),
        ("const r: any = c.a ? c : Math; r.floor = add;", "M.floor"),
        (
            "const r: any = c.a ? c : Error; r.captureStackTrace = add;",
            "T.captureStackTrace",
        ),
    ];
    for (store, callee) in table {
        let src = format!("{PRE}{store}\nconsole.log({callee}(\"1.5\", null));\n");
        assert!(!realm_call(&src, callee), "{store} {callee}");
    }
}

/// KEEP: a mixed store names its key and its receivers only. Another key,
/// another constructor or no constructor in the set leaves the member the
/// realm's.
#[test]
fn a_mixed_store_of_another_key_or_receiver_keeps_the_member() {
    let table = [
        ("", "N.parseFloat"),
        (
            "const r: any = c.a ? c : Number; r.other = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; r.parseInt = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Math; r.floor = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Array; r.parseFloat = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : { z: 1 }; r.parseFloat = add;",
            "N.parseFloat",
        ),
        (
            "const r: any = c.a ? c : Number; r.parseFloat = add;",
            "A.isArray",
        ),
        ("const r: any = c.a ? c : Math; r.floor = add;", "M.ceil"),
    ];
    for (store, callee) in table {
        let src = format!("{PRE}{store}\nconsole.log({callee}(\"1.5\", null));\n");
        assert!(realm_call(&src, callee), "{store} {callee}");
    }
}

/// The value read sees the store as well: `typeof Number.parseFloat` after
/// `r.parseFloat = 5` is `number` in Node, so the read is no realm member.
#[test]
fn a_value_read_after_a_mixed_store_is_not_the_realms() {
    let src = format!(
        "{PRE}const r: any = c.a ? c : Number; r.parseFloat = 5;\nconst v = N.parseFloat;\nconsole.log(typeof v);\n"
    );
    let pf = facts(&src);
    let v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == "parseFloat" && !s.access.is_store())
        .map(|s| format!("{:?}", s.verdict))
        .collect();
    assert!(
        !v.is_empty() && !v.iter().any(|x| x.starts_with("NativeMember")),
        "{v:?}"
    );
}
