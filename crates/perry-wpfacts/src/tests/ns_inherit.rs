//! A builtin constructor whose [[Prototype]] is another builtin constructor
//! (`TypeError` -> `Error`, `Uint8Array` -> `%TypedArray%`) reads a key it
//! does not own through that parent (ECMA-262 10.1.8.1 OrdinaryGet step 2):
//! `Error.apply = f` is what `TypeError.apply` reads, and so is the `apply`
//! of an object the program made `Error`'s prototype. Before
//! `builtins::namespace_inherits` the lookup ended at the child: a member
//! its declared shape or its chain's end names (`apply`, `call`, `bind`,
//! `toString`, `hasOwnProperty`, `captureStackTrace`) counted as its own
//! property, the parent was never asked, and the body of `f` was called
//! inactive (a false fact, verify-facts exit 86).
//! `PERRY_FACTS_SABOTAGE=nsinherit`: off.
use super::*;

const PRE: &str = "function mark(): any { return 0; }\n\
     function f(this: any, a?: any, b?: any): any { mark(); return 1; }\n\
     const E: any = Error;\n\
     const TA: any = Object.getPrototypeOf(Uint8Array);\n";

const KEYS: [&str; 6] = [
    "apply",
    "call",
    "bind",
    "toString",
    "hasOwnProperty",
    "captureStackTrace",
];

const ERRORS: [&str; 7] = [
    "EvalError",
    "RangeError",
    "ReferenceError",
    "SyntaxError",
    "TypeError",
    "URIError",
    "AggregateError",
];

fn id_of(src: &str, name: &str) -> u32 {
    let m = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    hir.functions
        .iter()
        .find(|f| f.name == name)
        .expect(name)
        .id
}

fn runs(pf: &ProgramFacts, src: &str, name: &str) -> bool {
    assert!(pf.body_reach.complete, "solve completes");
    !pf.body_reach
        .inactive(&("t.ts".to_string(), id_of(src, name), String::new()))
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("nsinherit".into()),
        ..Default::default()
    }
}

fn marked(body: &str) -> bool {
    let src = format!("{PRE}{body}");
    let pf = facts(&src);
    runs(&pf, &src, "mark")
}

/// A store on `Error` under a key the child does not own is what the child
/// reads: every key, every NativeError and `AggregateError`.
#[test]
fn child_call_runs_what_the_parent_stores() {
    for key in KEYS {
        for c in ERRORS {
            let body = format!("E.{key} = f;\n({c} as any).{key}(null, []);\n");
            assert!(marked(&body), "{c}.{key}");
        }
    }
}

/// The read itself (no call at the site) holds the stored function.
#[test]
fn child_read_holds_what_the_parent_stores() {
    for key in KEYS {
        let body = format!("E.{key} = f;\nconst r = (TypeError as any).{key};\nr();\n");
        assert!(marked(&body), "{key}");
    }
}

/// `%TypedArray%` is the parent of every concrete typed-array constructor.
#[test]
fn typed_array_child_reads_the_parent() {
    for key in [
        "apply",
        "call",
        "bind",
        "toString",
        "hasOwnProperty",
        "from",
        "of",
    ] {
        for c in ["Uint8Array", "Float64Array", "BigInt64Array"] {
            let body = format!("TA.{key} = f;\n({c} as any).{key}(null, []);\n");
            assert!(marked(&body), "{c}.{key}");
        }
    }
}

/// The store is solved after the read too: the read is replayed.
#[test]
fn a_store_after_the_read_reaches_it() {
    for key in KEYS {
        let body = format!(
            "function rd(): any {{ return (RangeError as any).{key}; }}\n\
             rd();\nE.{key} = f;\nrd()(null, []);\n"
        );
        assert!(marked(&body), "{key}");
    }
}

/// A computed-key store, a definition, `Object.assign` and `Reflect.set`
/// on the parent.
#[test]
fn other_writes_on_the_parent_reach_the_child() {
    for write in [
        "const k: string = [\"apply\", \"zz\"][Date.now() % 2]; E[k] = f;",
        "Object.defineProperty(E, \"apply\", { value: f, configurable: true });",
        "Object.defineProperties(E, { apply: { value: f, configurable: true } });",
        "Object.assign(E, { apply: f });",
        "Reflect.set(E, \"apply\", f);",
        "Object.defineProperty(E, \"apply\", { get() { return f; }, configurable: true });",
    ] {
        let body = format!("{write}\n(TypeError as any).apply(null, []);\n");
        assert!(marked(&body), "{write}");
    }
}

/// `Object.setPrototypeOf(Error, P)`: the child's lookup passes `Error`
/// and then `P`.
#[test]
fn a_prototype_given_to_the_parent_is_on_the_child_chain() {
    for key in KEYS {
        let body = format!(
            "Object.setPrototypeOf(E, {{ {key}() {{ mark(); return 2; }} }});\n\
             (TypeError as any).{key}(null, []);\n"
        );
        assert!(marked(&body), "{key}");
    }
}

/// A program class that extends the child reads the same chain.
#[test]
fn a_class_extending_the_child_reads_the_parent() {
    let body = "class X extends TypeError {}\nE.apply = f;\n(X as any).apply(null, []);\n";
    assert!(marked(body));
}

/// Keep: a store on `Error` is no member of an unrelated constructor's
/// chain.
#[test]
fn keep_an_unrelated_constructor_does_not_read_the_store() {
    for c in ["Promise", "Map", "Uint8Array", "Object", "Array"] {
        let body = format!("E.apply = f;\n({c} as any).apply(null, []);\n");
        assert!(!marked(&body), "{c}.apply does not read Error's");
    }
}

/// Negative control: with the parent skipped the stored function is
/// called inactive (the false fact).
#[test]
fn sabotage_leaves_the_parent_store_unread() {
    let src = format!("{PRE}E.apply = f;\n(TypeError as any).apply(null, []);\n");
    let pf = facts_with(&src, sabotage());
    assert!(!runs(&pf, &src, "mark"), "{}", pf.dump_text());
    let src =
        format!("{PRE}E.captureStackTrace = f;\n(TypeError as any).captureStackTrace({{}});\n");
    let pf = facts_with(&src, sabotage());
    assert!(!runs(&pf, &src, "mark"), "{}", pf.dump_text());
}
