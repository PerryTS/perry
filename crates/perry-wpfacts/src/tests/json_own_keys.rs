//! JSONOWN: `JSON.stringify` reads what ECMA-262 25.5.2 reads.
//! SerializeJSONProperty (25.5.2.2) looks `toJSON` up with a [[Get]] (the
//! chain); SerializeJSONObject (25.5.2.5) reads the values of
//! EnumerableOwnProperties (7.3.23) only, so an inherited getter never
//! runs; SerializeJSONArray (25.5.2.6) reads Get(value, index), which
//! reaches an inherited index getter. A platform object (WebIDL §3.8) owns
//! only its [LegacyUnforgeable] members (the manifest's `I.instance`) and
//! what the program stored on it: an open getter on its prototype is never
//! run by the serializer.
use super::*;

fn whole(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// Some object of the program got a `hitmark` field: the getter or
/// method that stores it on `this` ran.
fn hit(pf: &ProgramFacts) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .any(|t| t.fields.iter().any(|f| f.key == "hitmark"))
}

/// (a) A getter on the prototype is not an own property: the serializer
/// never runs it.
#[test]
fn an_inherited_getter_is_not_run() {
    let pf = whole(
        "class P { get g(): any { (this as any).hitmark = 1; return 1; } }
         const o: any = new P(); o.k = 2;
         console.log(JSON.stringify(o));",
    );
    assert!(!hit(&pf), "{}", pf.dump_text());
}

/// (b) An own enumerable getter runs (EnumerableOwnProperties' Get).
#[test]
fn an_own_getter_is_run() {
    let pf = whole(
        "const o: any = { get g(): any { (this as any).hitmark = 1; return 1; }, k: 2 };
         console.log(JSON.stringify(o));",
    );
    assert!(hit(&pf), "{}", pf.dump_text());
}

/// (c) `toJSON` is a [[Get]]: an inherited one is called with the value.
#[test]
fn an_inherited_to_json_is_called() {
    let pf = whole(
        "class P { toJSON(): any { (this as any).hitmark = 1; return 1; } }
         console.log(JSON.stringify(new P()));",
    );
    assert!(hit(&pf), "{}", pf.dump_text());
}

/// (d) SerializeJSONArray reads Get(value, index): an index getter on
/// an Array's chain runs for a hole, and what it returns is serialized
/// (its `toJSON` called). An ordinary object's inherited index getter
/// does not run (SerializeJSONObject: own keys only).
#[test]
fn an_array_reads_an_inherited_index_getter() {
    let gk = "const gk: any = { toJSON(): any { (this as any).hitmark = 1; return 1; } };";
    let pf = whole(&format!(
        "{gk} const a: any[] = []; a[1] = 2;
         Object.setPrototypeOf(a, {{ get 0(): any {{ return gk; }} }});
         console.log(JSON.stringify(a));"
    ));
    assert!(hit(&pf), "{}", pf.dump_text());
    let pf = whole(&format!(
        "{gk} const p: any = {{ get 0(): any {{ return gk; }} }};
         const o: any = Object.create(p); o.k = 1;
         console.log(JSON.stringify(o));"
    ));
    assert!(!hit(&pf), "{}", pf.dump_text());
}

const T_DOM: &str = include_str!("host_surface/t-dom.json");

/// The stop's blocks of `src` under the test provider `manifest`.
fn host_blocks(manifest: &'static str, src: &str) -> Vec<String> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let host = crate::host::load(&[("t-dom.json", manifest)], "macos").unwrap();
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// (e) A platform object owns no `nodeValue`: the open getter on
/// Node.prototype is not run by `JSON.stringify` (round 53's first ⊤:
/// File.prototype.lastModifiedDate.<get> from `JSON.stringify(listeners)`).
#[test]
fn a_platform_objects_inherited_open_getter_is_not_run() {
    let blocks = host_blocks(
        T_DOM,
        "const e: any = globalThis.document.getElementById('x');\n\
         const s: any = JSON.stringify(e);\n\
         globalThis.document.getElementById(s);\n",
    );
    assert!(
        !blocks
            .iter()
            .any(|b| b.contains("Node.prototype.nodeValue.<get>")),
        "{blocks:#?}"
    );
}

/// (f) A [LegacyUnforgeable] member (the manifest's `I.instance`) is own:
/// its open getter is run by `JSON.stringify`, and the stop names it.
#[test]
fn a_platform_objects_unforgeable_open_getter_is_run() {
    let unforgeable = r#"{"name":"Document.instance","interface":"Document","parent":"Document.prototype","complete":true,"members":[{"key":"probeUnforgeable","kind":"accessor","attributes":6,"get":{"entry":{"operation":"kGet_probeUnforgeable"},"effects":["open"],"throws":[]}}]},{"name":"Window.instance""#;
    let manifest: &'static str = Box::leak(
        T_DOM
            .replacen(r#"{"name":"Window.instance""#, unforgeable, 1)
            .into_boxed_str(),
    );
    assert_ne!(manifest, T_DOM);
    let blocks = host_blocks(
        manifest,
        "const s: any = JSON.stringify(globalThis.document);\n",
    );
    assert!(
        blocks
            .iter()
            .any(|b| b.contains("Document.instance.probeUnforgeable.<get>")),
        "{blocks:#?}"
    );
}
