use super::*;

fn receives(pf: &ProgramFacts, key: &str) -> String {
    let at = pf.sites.iter().find(|s| s.key == key).unwrap();
    format!("{:?} {:?}", at.verdict, at.receivers)
}

#[test]
fn replacing_the_path_can_expose_the_array_constructor_only_under_its_name() {
    let pf = facts(
        r#"
        const d: any = {extensions: {extensions: [], constructor: 1}};
        for (const k in d.extensions) d[k] = d.extensions[k];
        console.log(d.constructor.first, d.then.second);
    "#,
    );
    let ctor = receives(&pf, "first");
    let other = receives(&pf, "second");
    assert!(ctor.contains("Array"), "{ctor}");
    assert!(
        !other.contains("Array") && !other.contains("ObjectProtoMethod"),
        "{other}"
    );
}

#[test]
fn a_getter_supplies_the_copied_value() {
    let pf = facts(
        r#"
        class Payload { tag = 1 }
        const src: any = {data: {get x() { return new Payload(); }}};
        const out: any = {};
        for (const k in src.data) out[k] = src.data[k];
        console.log(out.x.tag);
    "#,
    );
    let r = receives(&pf, "tag");
    assert!(r.contains("Payload"), "{r}");
}

#[test]
fn a_proxy_still_runs_get() {
    let pf = facts(
        r#"
        class Payload { tag = 2 }
        const src: any = {data: new Proxy({x:1}, {get() { return new Payload(); }})};
        const out: any = {};
        for (const k in src.data) out[k] = src.data[k];
        console.log(out.x.tag);
    "#,
    );
    let r = receives(&pf, "tag");
    assert!(r.contains("Payload") || r.contains("TOP"), "{r}");
}

#[test]
fn a_deleted_key_can_read_the_inherited_value() {
    let pf = facts(
        r#"
        const src: any = {data: {constructor: 1}};
        const out: any = {};
        for (const k in src.data) { delete src.data.constructor; out[k] = src.data[k]; }
        console.log(out.constructor.tag);
    "#,
    );
    let r = receives(&pf, "tag");
    assert!(r.contains("Object"), "{r}");
}

#[test]
fn an_enumerable_prototype_property_is_copied() {
    let pf = facts(
        r#"
        class Payload { tag = 3 }
        Object.prototype.extra = new Payload();
        const src: any = {data: {}};
        const out: any = Object.create(null);
        for (const k in src.data) out[k] = src.data[k];
        console.log(out.extra.tag);
    "#,
    );
    let r = receives(&pf, "tag");
    assert!(r.contains("Payload"), "{r}");
}

#[test]
fn a_json_own_constructor_is_data() {
    let pf = facts(
        r#"
        class Payload { tag = 4 }
        const src: any = { data: JSON.parse('{"__proto__":1,"constructor":2}') };
        src.data.constructor = new Payload();
        const out: any = {};
        for (const k in src.data) out[k] = src.data[k];
        console.log(out.constructor.tag);
    "#,
    );
    let r = receives(&pf, "tag");
    assert!(r.contains("Payload"), "{r}");
}
