//! ECMA-262 15.7.14 steps 5-8: the [[Prototype]] of a class object is the
//! constructor its heritage evaluates to, so a static the program does not
//! declare is the one that constructor holds.
use super::*;

/// Whether a `V` reaches `h.v` in `body` (`w` is one).
fn reaches(imports: &str, body: &str) -> (bool, String) {
    let pf = facts(&format!(
        r#"
        {imports}
        class V {{ z: number = 3; }}
        class H {{ v: any = 0; }}
        const h = new H();
        const w = new V();
        {body}
        console.log(h.v);
    "#
    ));
    let v = field(tmpl(&pf, "H"), "v");
    let has = v.kind.objs.iter().any(|o| o.ends_with(":V"));
    (
        v.kind.top || has,
        format!("{:?}\n{}", v.kind, pf.dump_text()),
    )
}

#[test]
fn a_stream_subclass_inherits_the_statics_of_its_parent() {
    let node =
        "import { Readable, Writable, Duplex, Transform, PassThrough } from \"node:stream\";";
    for (parent, key) in [
        ("Readable", "from"),
        ("Writable", "fromWeb"),
        ("Duplex", "from"),
        ("Transform", "from"),
        ("PassThrough", "from"),
    ] {
        let body = format!(
            "class A extends {parent} {{}} class B extends A {{}} if ((B as any).{key}) h.v = w;"
        );
        let (reached, why) = reaches(node, &body);
        assert!(reached, "{parent}: {why}");
    }
}

#[test]
fn a_web_stream_subclass_inherits_the_statics_of_its_parent() {
    let (reached, why) = reaches(
        "",
        "class A extends ReadableStream<any> {} if ((A as any).from) h.v = w;",
    );
    assert!(reached, "{why}");
}

#[test]
fn a_static_the_program_adds_to_the_parent_is_inherited() {
    let (reached, why) = reaches(
        "import { Readable } from \"node:stream\";",
        "(Readable as any).mine = (v: any) => { h.v = v; }; class A extends Readable {} (A as any).mine(w);",
    );
    assert!(reached, "{why}");
}
