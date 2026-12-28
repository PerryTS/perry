//! Every form of an assignment target is the target it wraps.

use super::*;

fn module(src: &str) -> ast::Module {
    let mut cache = perry_diagnostics::SourceCache::new();
    perry_parser::parse_typescript_with_cache(src, "test.ts", &mut cache)
        .unwrap_or_else(|e| panic!("{src}: {e:?}"))
        .module
}

fn scan(src: &str) -> PatchedBuiltins {
    let mut out = PatchedBuiltins::new();
    scan_module(&module(src), &mut out);
    out
}

/// The wrapped spellings of the target `t`.
fn wrapped(t: &str) -> Vec<String> {
    vec![
        t.to_string(),
        format!("({t})"),
        format!("{t}!"),
        format!("({t} as any)"),
        format!("({t} satisfies any)"),
        format!("(<any>{t})"),
        format!("(({t}! as any)!)"),
    ]
}

/// The statements that store into the target `t`.
fn stores(t: &str) -> Vec<String> {
    let mut all: Vec<String> = [
        "=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=",
        "||=", "??=",
    ]
    .iter()
    .map(|op| format!("{t} {op} v;"))
    .collect();
    all.extend([
        format!("{t}++;"),
        format!("--{t};"),
        format!("[{t}] = v;"),
        format!("[{t} = 1] = v;"),
        format!("[, ...{t}] = v;"),
        format!("[[{t}]] = v;"),
        format!("({{ a: {t} }} = v);"),
        format!("({{ a: {t} = 1 }} = v);"),
        format!("({{ a: [{t}] }} = v);"),
        format!("({{ ...{t} }} = v);"),
        format!("for ({t} of v) ;"),
        format!("for ({t} in v) ;"),
        format!("for ([{t}] of v) ;"),
    ]);
    all
}

fn each(target: &str, check: impl Fn(&str)) {
    for t in wrapped(target) {
        for store in stores(&t) {
            check(&store);
        }
    }
}

#[test]
fn a_helper_stores_through_every_target() {
    let entry = ("node:fs".to_string(), "existsSync".to_string());
    let helper = |store: &str| {
        format!(
            "import fs from \"node:fs\"; function swap(o: any, v: any) {{ {store} }} swap(fs, 1);"
        )
    };
    each("o.existsSync", |store| {
        assert!(scan(&helper(store)).contains(&entry), "{store}");
    });
    for t in wrapped("o.existsSync") {
        let store = format!("delete {t};");
        assert!(scan(&helper(&store)).contains(&entry), "{store}");
    }
    for t in wrapped("o") {
        let store = format!("{t}.existsSync = v;");
        assert!(scan(&helper(&store)).contains(&entry), "{store}");
    }
    assert!(!scan(&helper("o.other! = v; v = o.existsSync!;")).contains(&entry));
}

#[test]
fn a_function_stored_through_a_wrapped_target_has_its_name() {
    let entry = ("node:fs".to_string(), "existsSync".to_string());
    for t in ["x.swap!", "(x.swap as any)", "(swap as any)", "swap!"] {
        let src = format!(
            "import fs from \"node:fs\"; let swap: any; const x: any = {{}}; {t} = function (o: any) {{ o.existsSync = 1; }}; x.swap(fs);"
        );
        assert!(scan(&src).contains(&entry), "{src}");
    }
}

#[test]
fn a_member_is_written_through_every_target() {
    let entry = (static_key("Buffer"), "byteLength".to_string());
    each("Buffer.byteLength", |store| {
        let set = scan(&format!("declare const v: any; {store}"));
        assert!(set.contains(&entry), "{store}");
    });
    let read = scan("const v = Buffer.byteLength!; (Buffer.byteLength as any)(v);");
    assert!(!read.contains(&entry));
}

#[test]
fn a_super_member_is_written_through_every_target() {
    each("super.byteLength", |store| {
        let set = scan(&format!("class A extends B {{ m(v: any) {{ {store} }} }}"));
        assert!(set.static_unresolved.contains("byteLength"), "{store}");
    });
}

#[test]
fn the_prototype_census_reads_every_target() {
    each("o.run", |store| {
        let mut census = proto_census::ProtoCensus::default();
        let src = format!("declare const o: any, v: any; {store}");
        proto_census::scan_module(&module(&src), &mut census);
        assert!(census.written.contains("run"), "{store}");
    });
}

/// `body` in a method of a class with the private names `#x` and `#y`.
fn in_class(body: &str) -> String {
    format!("class C {{ #x: any; #y: any; m(f: any, k: any, o: any) {{ {body} }} }}")
}

/// A private name is no property key: a store to one writes no property.
#[test]
fn a_store_to_a_private_name_writes_no_property() {
    let nothing = scan(&in_class(""));
    for body in [
        "this.#x = 1;",
        "this.#x += 1;",
        "this.#x ??= 1;",
        "this.#x++;",
        "--this.#x;",
        "(this.#x as any) = 1;",
        "this.#x! = 1;",
        "o.#x = 1;",
        "this.#x.#y = 1;",
        "[this.#x] = [1];",
        "[...this.#x] = [1];",
        "[this.#x = 2] = [1];",
        "({ a: this.#x } = { a: 1 });",
        "({ a: this.#x = 2 } = { a: 1 });",
        "({ ...this.#x } = { a: 1 });",
        "({ a: [this.#x] } = { a: [1] });",
        "for (this.#x of [1]);",
        "for (this.#x in { a: 1 });",
    ] {
        let set = scan(&in_class(body));
        assert_eq!(set, nothing, "{body}");
    }
    // A private name read off a namespace is no key only known at run time.
    assert_eq!(scan(&in_class("Math.#x;")), scan(&in_class("Math.abs;")));
}

/// What such a store evaluates is read, and a property behind it is one.
#[test]
fn a_store_through_a_private_name_is_read() {
    let writes = |body: &str| {
        let set = scan(&in_class(body));
        static_written_in(&set, "Buffer", "byteLength")
    };
    for body in [
        "this.#x = Buffer.byteLength = f;",
        "this.#x += (Buffer.byteLength = f);",
        "(Buffer.byteLength = f).#x = 1;",
        "(Buffer.byteLength = f).#x++;",
        "[this.#x] = [Buffer.byteLength = f];",
        "[this.#x = Buffer.byteLength = f] = [];",
        "({ a: (Buffer.byteLength = f).#x } = o);",
        "for ((Buffer.byteLength = f).#x of o);",
        "[this.#x, Buffer.byteLength] = [1, f];",
    ] {
        assert!(writes(body), "{body}");
    }
    let unresolved = |body: &str| scan(&in_class(body)).static_unresolved.clone();
    assert!(unresolved("this.#x.byteLength = f;").contains("byteLength"));
    assert!(unresolved("[this.#x.byteLength] = [f];").contains("byteLength"));
    // A key the scan cannot read, on an object it does not know.
    for body in ["this.#x[k] = f;", "this.#x[k]++;", "[this.#x[k]] = [f];"] {
        assert_eq!(
            scan(&in_class(body)),
            scan(&in_class(&body.replace("#x", "x"))),
            "{body}"
        );
        assert_ne!(scan(&in_class(body)), scan(&in_class("")), "{body}");
    }
}
