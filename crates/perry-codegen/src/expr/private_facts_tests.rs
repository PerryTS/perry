//! `expr::private_facts`: which private accesses the facts prove. The facts
//! are written by hand, so each refusal is a refusal of this module and not of
//! the analysis.

use std::sync::Arc;

use perry_hir::private_names::private_value_key;

use crate::codegen::{ElisionFacts, FactsField, FactsRecv, FactsRep, ProgramFactsView};
use crate::{CompileOptions, compile_module};

fn number_field(key: &str, slot: u32) -> FactsField {
    FactsField {
        key: key.into(),
        slot,
        readonly: false,
        kind_mask: super::K_NUM,
        ta_stable: false,
        ta_kind: None,
        declared: false,
        reserved: false,
        adds_past_hole: false,
        cedes_slot: false,
        fns: vec![],
        classes: vec![],
        nullable: false,
        rep: FactsRep::Boxed,
        rest: false,
    }
}

/// The IR of `method` of class `Box` in `source`, when the facts say that its
/// `this` is an instance of one of `receivers`, and that private field `name`
/// is at its place in `Box`.
fn method_ir(source: &str, method: &str, name: &str, receivers: &[&str]) -> String {
    let ast = perry_parser::parse_typescript(source, "pfacts.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "pfacts", "pfacts.ts").unwrap();
    let class = |name: &str| m.classes.iter().find(|c| c.name == name).unwrap();
    let owner = class("Box");
    let key = private_value_key(owner.id, name);
    let place = owner.fields.iter().position(|f| f.name == name).unwrap() as u32;
    let class_ids: Vec<u32> = receivers.iter().map(|r| class(r).id).collect();
    let mut elision = ElisionFacts::default();
    for &cid in &class_ids {
        elision
            .private_fields
            .insert((cid, key.clone()), number_field(&key, place));
        let of_owner =
            |c: &&perry_hir::Class| c.id == cid && c.extends_name.as_deref() == Some("Box");
        if m.classes.iter().any(|c| of_owner(&c)) {
            elision.class_ancestors.insert(cid, vec![owner.id]);
        }
    }
    let id = owner.methods.iter().find(|f| f.name == method).unwrap().id;
    elision.this_of.insert(
        id,
        FactsRecv {
            class_ids,
            nullable: false,
            checked: false,
        },
    );
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).unwrap()).unwrap();
    let symbol = format!("Box__{method}(");
    let body = ir
        .lines()
        .skip_while(|l| !(l.starts_with("define ") && l.contains(&symbol)))
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!body.is_empty(), "no body of {method}:\n{ir}");
    body
}

/// Does `body` still ask the shape of its receiver? (A proven store of a
/// Number keeps the miss of a value that is no finite double.)
fn checked(body: &str) -> bool {
    body.contains("pfield.hit.")
}

const BOX: &str = r#"
class Box {
  #first = 1;
  #v = 2;
  get() { return this.#v; }
  set(x: number) { this.#v = x; }
}
class Sub extends Box { other = 3; }
class Foreign { #v = 4; read() { return this.#v; } }
const b = new Box();
b.set(2);
console.log(b.get(), new Sub().get(), new Foreign().read());
"#;

#[test]
fn a_receiver_of_the_declaring_class_needs_no_check() {
    for method in ["get", "set"] {
        let body = method_ir(BOX, method, "#v", &["Box"]);
        assert!(!checked(&body), "{method}:\n{body}");
    }
}

#[test]
fn a_subclass_with_the_same_place_needs_no_check() {
    let body = method_ir(BOX, "get", "#v", &["Box", "Sub"]);
    assert!(!checked(&body), "{body}");
}

#[test]
fn a_receiver_that_can_be_another_class_keeps_the_check() {
    // `Foreign` has a field of the same name, and even a row under this key.
    let body = method_ir(BOX, "get", "#v", &["Box", "Foreign"]);
    assert!(checked(&body), "{body}");
}

#[test]
fn an_initializer_that_hands_out_this_keeps_the_check() {
    for (init, kept) in [
        ("peek(this)", true),
        ("this.get()", true),
        ("() => this", false),
        ("[1, 2].length", false),
    ] {
        let source = BOX.replace("#first = 1", &format!("#first: any = {init}"));
        let source = format!("function peek(b: any) {{ return b.get(); }}\n{source}");
        let body = method_ir(&source, "get", "#v", &["Box"]);
        assert_eq!(checked(&body), kept, "{init}:\n{body}");
    }
}

#[test]
fn a_declaring_class_with_a_superclass_keeps_the_check() {
    // `super()` can return any object, and can read before the field exists.
    let source = format!(
        "class Root {{}}\n{}",
        BOX.replace("class Box {", "class Box extends Root {")
    );
    let body = method_ir(&source, "get", "#v", &["Box"]);
    assert!(checked(&body), "{body}");
}
