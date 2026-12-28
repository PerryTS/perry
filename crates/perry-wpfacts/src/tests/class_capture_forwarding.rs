//! Instance captures retain their forwarded constructor argument. Controls:
//! environment-backed captures and the direct/composed CJS capture bindings in
//! `unit_cjs::capture_parameters_bound_directly_or_composed_hold_the_class_environment`.
use super::*;

#[test]
fn a_nested_instance_capture_admits_the_forwarded_shared_cell() {
    let src = r#"
        function f() {
            var n = 1;
            class K {
                #nested() { return new (class { r() { return n; } })().r(); }
                read() { return this.#nested(); }
            }
            n = 2;
            return new K().read();
        }
        // A repeatedly evaluated declaration with a private name stores captures on instances.
        console.log(f(), f());
    "#;
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let captures: Vec<_> = hir
        .classes
        .iter()
        .flat_map(|c| {
            c.fields
                .iter()
                .filter(|f| f.origin == perry_hir::ClassFieldOrigin::Capture)
                .map(move |f| (c.name.clone(), f.name.clone()))
        })
        .collect();
    assert!(
        !captures.is_empty(),
        "fixture must have an instance capture"
    );
    let pf = compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    for (class, key) in captures {
        let capture = field(tmpl(&pf, &class), &key);
        assert_ne!(
            capture.kind.mask() & (1 << 7),
            0,
            "forwarded shared cell is an object, not bottom: {}",
            pf.dump_text()
        );
    }
}

#[test]
fn environment_backed_capture_preserves_its_object_receiver_fact() {
    let pf = facts(
        r#"
        class Payload { value = 3; }
        function make() {
            const p = new Payload();
            class K { read() { return p.value; } }
            return new K().read();
        }
        console.log(make());
    "#,
    );
    assert_eq!(field(tmpl(&pf, "Payload"), "value").kind.mask(), 1);
    let read = site(&pf, "value");
    assert_eq!(read.verdict, Verdict::T0Mono, "{}", pf.dump_text());
    assert!(read.receivers.iter().any(|r| r.ends_with(":Payload")));
}

/// `new (class { .. })()` registers no captures: the constructor's hidden
/// arguments are all its environment gets.
#[test]
fn a_class_constructed_where_it_is_written_holds_its_captures() {
    let pf = facts(
        r#"
        class Payload { value = 3; }
        function make() {
            const p = new Payload();
            return new (class { held = p; read() { return p.value; } })().read();
        }
        console.log(make());
    "#,
    );
    let read = site(&pf, "value");
    assert_eq!(read.verdict, Verdict::T0Mono, "{}", pf.dump_text());
    assert!(read.receivers.iter().any(|r| r.ends_with(":Payload")));
    let class = pf
        .templates
        .iter()
        .find(|t| t.display.contains("anon_class"))
        .expect("the class expression");
    assert_ne!(field(class, "held").kind.mask(), 0, "{}", pf.dump_text());
}

/// A default derived constructor is `constructor(...args)`: its hidden
/// parameters follow the rest parameter.
#[test]
fn a_derived_class_constructed_where_it_is_written_holds_its_captures() {
    let pf = facts(
        r#"
        class Payload { value = 3; }
        class Base {}
        const make = () => {
            const p = new Payload();
            return new (class extends Base { read() { return p.value; } })().read();
        };
        console.log(make());
    "#,
    );
    let read = site(&pf, "value");
    assert_eq!(read.verdict, Verdict::T0Mono, "{}", pf.dump_text());
    assert!(read.receivers.iter().any(|r| r.ends_with(":Payload")));
}
