//! Admission must be live for evaluated heritage, while the family and
//! original CommonJS syntax remain separate necessary proofs.
use super::*;
use crate::layout_families::{ProgramLayouts, compute};
use perry_hir::Module;
use std::collections::BTreeMap;

fn module(path: &str, source: &str, offset: u32) -> Module {
    let ast = perry_parser::parse_typescript(source, path).unwrap();
    // The text of a class is cut from the source that is set here.
    perry_hir::set_current_module_source(source.to_string());
    let mut hir = perry_hir::lower_module(&ast, path, path).unwrap();
    perry_hir::clear_current_module_source();
    for c in &mut hir.classes {
        c.id += offset;
    }
    hir.class_source_text = hir
        .class_source_text
        .drain()
        .map(|(id, text)| (id + offset, text))
        .collect();
    for import in &mut hir.imports {
        import.resolved_path = Some(import.source.clone());
    }
    hir
}
fn fixture() -> (Module, ProgramLayouts, u32) {
    let base = module(
        "/base",
        "export class Base { constructor() { this.base = 1; } }",
        100,
    );
    let leaf = module(
        "/leaf",
        "import {Base} from '/base'; class Leaf extends Base { constructor() { super(); this.leaf = 2; } own() { return this.leaf; } }",
        200,
    );
    let layouts = compute(
        [("/base", &base), ("/leaf", &leaf)].into_iter(),
        true,
        &BTreeMap::new(),
    );
    (leaf, layouts, base.classes[0].id)
}
fn births(hir: &Module, layouts: &ProgramLayouts) -> Vec<ModuleBirth> {
    let ids = hir.classes.iter().map(|c| (c.name.clone(), c.id)).collect();
    collect(hir, "leaf", &ids, layouts)
}
#[test]
fn evaluated_parent_is_a_candidate_only_with_its_admitted_family() {
    let (leaf, layouts, parent) = fixture();
    assert!(
        leaf.classes[0].extends_expr.is_some(),
        "fixture must exercise evaluated heritage"
    );
    let result = births(&leaf, &layouts);
    assert_eq!(result.len(), 1);
    assert_eq!(
        result[0].shape.proto,
        BirthProto::Prototype(leaf.classes[0].id, parent)
    );
    assert_eq!(
        result[0].shape.constfn.len(),
        1,
        "the own body must carry a ConstFn lane"
    );
    assert!(births(&leaf, &ProgramLayouts::default()).is_empty());
}
#[test]
fn nested_evaluation_needs_the_structural_run_once_program_proof() {
    let (mut leaf, mut layouts, _) = fixture();
    leaf.classes[0].is_nested = true;
    assert!(births(&leaf, &layouts).is_empty());
    // This fact is computed from original-source structure and the program
    // capability census, independently of runtime observations.
    layouts.run_once_evaluated.insert(leaf.classes[0].id);
    assert_eq!(births(&leaf, &layouts).len(), 1);
    layouts.run_once_evaluated.clear();
    assert!(births(&leaf, &layouts).is_empty());
}
#[test]
fn run_once_program_proof_is_revoked_by_loader_escape_or_repeated_structure() {
    // Deferred dynamic-code capability state belongs to a whole compilation
    // and is shared with parallel lowering. Run this whole-program proof in
    // a fresh process so unrelated compilation fixtures cannot change it.
    // The child is started the way libtest's runner starts a per-test process
    // under the workspace's `panic-abort-tests` (`__RUST_TEST_INVOKE=<libtest
    // name>`, no arguments; exit 50, libtest's `TR_OK`, is a pass). The marker
    // variable is what makes it the child: libtest runs every test in a
    // re-executed process, so arguments or the test name are the same in every
    // generation and cannot tell the child from its parent.
    const CHILD: &str = "PERRY_TEST_RUN_ONCE_PROOF_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!()
            .split_once("::")
            .map_or("", |(_crate, module)| module);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(
                "__RUST_TEST_INVOKE",
                format!(
                    "{module}::run_once_program_proof_is_revoked_by_loader_escape_or_repeated_structure"
                ),
            )
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(50),
            "run-once program proof child failed ({}): {}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    assert!(!perry_hir::has_deferred_dynamic_code_sites());
    let mut base = module(
        "/base",
        "export class Base { constructor() { this.base = 1; } }",
        100,
    );
    let mut leaf = module(
        "/leaf",
        "import {Base} from '/base'; class Leaf extends Base { constructor() { super(); this.leaf = 2; } own() { return this.leaf; } }",
        200,
    );
    base.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax::default());
    leaf.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax {
        run_once_classes: ["Leaf".into()].into(),
        ..Default::default()
    });
    let proof = |base: &Module, leaf: &Module| {
        compute([("/base", base), ("/leaf", leaf)], true, &BTreeMap::new())
    };
    let cid = leaf.classes[0].id;
    assert!(proof(&base, &leaf).run_once_evaluated.contains(&cid));
    base.class_family_syntax
        .as_mut()
        .unwrap()
        .module_capability_uses = 1;
    assert!(!proof(&base, &leaf).run_once_evaluated.contains(&cid));
    base.class_family_syntax
        .as_mut()
        .unwrap()
        .module_capability_uses = 0;
    leaf.class_family_syntax
        .as_mut()
        .unwrap()
        .run_once_classes
        .clear();
    assert!(!proof(&base, &leaf).run_once_evaluated.contains(&cid));
    // Two classes under one name: one is evaluated once, the other at each
    // call. The name means the first, also when the second is registered
    // under it.
    for outside in ["", "typeof Leaf;"] {
        let source = format!(
            "import {{Base}} from '/base'; let hold; {outside} \
             (function () {{ class Leaf extends Base {{ first() {{}} }} hold = Leaf; }})(); \
             function make() {{ const Leaf = class extends Base {{ later() {{}} }}; return Leaf; }} \
             make(); make();"
        );
        let mut two = module("/leaf", &source, 200);
        let ast = perry_parser::parse_typescript(&source, "/leaf").unwrap();
        two.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax {
            run_once_classes: perry_hir::lower::run_once_class_names(&ast),
            ..Default::default()
        });
        let once = proof(&base, &two).run_once_evaluated;
        let found: Vec<&str> = two
            .classes
            .iter()
            .filter(|c| once.contains(&c.id))
            .map(|c| c.methods[0].name.as_str())
            .collect();
        assert_eq!(found, ["first"], "{outside}");
    }
}

#[test]
fn local_evaluated_heritage_keeps_its_ordinary_birth_path() {
    let mut hir = module(
        "/same",
        "class Base { constructor() { this.base = 1; } } class Leaf extends Base { constructor() { super(); this.leaf = 2; } own() { return this.leaf; } }",
        300,
    );
    let leaf = hir.classes.iter_mut().find(|c| c.name == "Leaf").unwrap();
    let cid = leaf.id;
    leaf.extends_expr = Some(Box::new(perry_hir::Expr::ClassRef("Base".into())));
    hir.class_family_syntax = Some(perry_hir::ir::ClassFamilySyntax {
        run_once_classes: ["Leaf".to_string()].into(),
        ..Default::default()
    });
    let layouts = compute([("/same", &hir)], true, &BTreeMap::new());
    assert!(layouts.families.contains_key(&cid));
    assert!(!layouts.run_once_evaluated.contains(&cid));
    assert!(
        !births(&hir, &layouts)
            .iter()
            .any(|b| matches!(b.shape.proto, BirthProto::Prototype(id, _) if id == cid))
    );
}
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn known_symbol_members_are_birth_keys_after_the_strings() {
    // A getter-only `[Symbol.toStringTag]` is an ordinary member too (it was
    // lifted to a class hook and never reached the prototype).
    let hir = module(
        "/sym",
        "class C { a() { return 1; } *[Symbol.iterator]() { yield 1; } get [Symbol.toStringTag]() { return 'C'; } [Symbol.for('t')]() { return 2; } b() { return 3; } }",
        300,
    );
    let ids = hir.classes.iter().map(|c| (c.name.clone(), c.id)).collect();
    let result = collect(&hir, "sym", &ids, &ProgramLayouts::default());
    assert_eq!(
        result.len(),
        1,
        "a known-symbol member must not refuse the class"
    );
    let shape = &result[0].shape;
    let keys: Vec<&[u8]> = shape
        .keys
        .split(|b| *b == 0)
        .filter(|k| !k.is_empty())
        .collect();
    let wk = |name: &str| {
        let i = crate::runtime_abi::WELL_KNOWN_SYMBOLS
            .iter()
            .position(|w| *w == name)
            .unwrap();
        format!("\u{1}@@wk:{i}")
    };
    let expected = [
        "constructor".to_string(),
        "a".to_string(),
        "b".to_string(),
        wk("iterator"),
        wk("toStringTag"),
        "\u{1}@@for:t".to_string(),
    ];
    assert_eq!(
        keys,
        expected.iter().map(|k| k.as_bytes()).collect::<Vec<_>>(),
        "strings by definition, then symbols by definition"
    );
    assert_eq!(shape.key_count, 6);
    // Method slots carry a ConstFn lane; the accessor slot (4) does not.
    let mut lanes: Vec<u32> = shape.constfn.iter().map(|c| c.slot).collect();
    lanes.sort();
    assert_eq!(lanes, vec![1, 2, 3, 5]);
}
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn known_symbol_member_past_slot_31_gets_a_constfn_birth() {
    let methods: String = (0..40)
        .map(|i| format!("m{i}() {{ return {i}; }} "))
        .collect();
    let hir = module(
        "/sym40",
        &format!("class C {{ {methods} *[Symbol.iterator]() {{ yield 1; }} }}"),
        310,
    );
    let ids = hir.classes.iter().map(|c| (c.name.clone(), c.id)).collect();
    let result = collect(&hir, "sym40", &ids, &ProgramLayouts::default());
    assert_eq!(result.len(), 1);
    let shape = &result[0].shape;
    // Slot 0 `constructor`, 1..=40 the string methods, 41 `[Symbol.iterator]`.
    let slots: Vec<u32> = shape.constfn.iter().map(|e| e.slot).collect();
    assert_eq!(slots, (1..=41).collect::<Vec<u32>>());
    let special: u64 = (1..32).fold(0, |rep, slot| rep | (3u64 << (2 * slot)));
    assert_eq!(shape.rep, special);
}
#[test]
fn methods_past_slot_31_get_constfn_births() {
    let methods: String = (0..100)
        .map(|i| format!("m{i}() {{ return {i}; }} "))
        .collect();
    let base = module(
        "/base",
        "export class Base { constructor() { this.base = 1; } }",
        100,
    );
    let leaf = module(
        "/leaf",
        &format!(
            "import {{Base}} from '/base'; class Leaf extends Base {{ constructor() {{ super(); this.leaf = 2; }} {methods} }}"
        ),
        200,
    );
    let layouts = compute(
        [("/base", &base), ("/leaf", &leaf)].into_iter(),
        true,
        &BTreeMap::new(),
    );
    let result = births(&leaf, &layouts);
    assert_eq!(result.len(), 1);
    let shape = &result[0].shape;
    // Slot 0 is `constructor`, slots 1..=100 the methods: every one has a body.
    let slots: Vec<u32> = shape.constfn.iter().map(|e| e.slot).collect();
    assert_eq!(slots, (1..=100).collect::<Vec<u32>>());
    // Word 0 carries the lanes 1..32 and nothing past it.
    let special: u64 = (1..32).fold(0, |rep, slot| rep | (3u64 << (2 * slot)));
    assert_eq!(shape.rep, special);
}

/// R-CLASS-PROTO-IMAGE: a declared class whose prototype content the driver
/// gave an identity names, in its declaration, the content's key records
/// (`constructor`, then the members, each with its attribute entry) and their
/// image key list cell. Without an identity, or outside a permanent image,
/// the module emits neither and the declaration names null.
///
/// The link keeps the list with its records: on ELF the list's section is
/// ordered after them (`!associated`), because the realm section itself is
/// retained. Mach-O strips per symbol, and the declaration names both.
#[test]
fn a_static_prototype_declaration_names_its_image_key_list() {
    for target in crate::testing::NATIVE_TARGETS {
        the_declaration_names_the_image_key_list(target);
    }
}

fn the_declaration_names_the_image_key_list(target: &str) {
    let hir = module(
        "/img",
        "export class Img { next() { return 1; } get size() { return 2; } }",
        0,
    );
    // Static prototype contents are collected for an executable only
    // (`static_constfn::enabled`); the default options name no output type.
    let content = crate::module_birth_shapes(
        &hir,
        crate::CompileOptions {
            target: Some(target.to_string()),
            emit_ir_only: true,
            output_type: "executable".to_string(),
            ..Default::default()
        },
    )
    .unwrap()
    .into_iter()
    .map(|b| b.shape)
    .find(|s| matches!(s.proto, BirthProto::Prototype(..)))
    .expect("a static prototype content");
    assert_eq!(content.keys, b"constructor\0next\0size\0".to_vec());
    let BirthProto::Prototype(cid, _) = content.proto else {
        unreachable!()
    };
    let ir = |ids: Vec<(BirthShape, u32)>, unloadable_image: bool| {
        String::from_utf8(
            crate::compile_module(
                &hir,
                crate::CompileOptions {
                    target: Some(target.to_string()),
                    emit_ir_only: true,
                    output_type: "executable".to_string(),
                    static_shape_ids: ids,
                    unloadable_image,
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .unwrap()
    };
    let line = |ir: &str, head: &str| -> Option<String> {
        ir.lines().find(|l| l.starts_with(head)).map(str::to_owned)
    };
    let records = format!("@perry_proto_keys_{cid} = internal constant [3 x ");
    let decl = format!("@__perry_class_decl_{cid} = ");

    let image = ir(vec![(content.clone(), perry_abi::SHAPE_ID_BASE + 9)], false);
    let rec = line(&image, &records).unwrap_or_else(|| panic!("no key records\n{image}"));
    for (i, (atom, attrs)) in [
        ("perry_atom_636f6e7374727563746f72", 2),
        ("perry_atom_6e657874", 2),
        // A getter: non-enumerable accessor with a get half (2 | 8 | 16).
        ("perry_atom_73697a65", 26),
    ]
    .iter()
    .enumerate()
    {
        assert!(
            rec.contains(&format!("ptr @{atom}, i32 {i}, i8 {attrs}, i8 0, ")),
            "key {i}: {rec}"
        );
    }
    let cell = format!("@perry_proto_keys_{cid}_image_keys = internal global ");
    let list = line(&image, &cell).unwrap_or_else(|| panic!("no list cell\n{image}"));
    assert_eq!(
        list.contains(&format!("!associated !{{ptr @perry_proto_keys_{cid}}}")),
        !target.contains("apple"),
        "the list lives and dies with its records: {list}"
    );
    assert!(
        !target.contains("apple") || !list.contains("no_dead_strip"),
        "an unnamed list is stripped: {list}"
    );
    assert!(
        line(
            &image,
            &format!("@perry_proto_keys_{cid}_image_keys_attrs = ")
        )
        .is_some(),
        "non-enumerable keys carry an attribute cell"
    );
    let d = line(&image, &decl).expect("declaration");
    assert!(
        d.contains(&format!(
            "ptr @perry_proto_keys_{cid}, ptr getelementptr (i8, ptr @perry_proto_keys_{cid}_image_keys, i64 8), "
        )),
        "{d}"
    );

    // R-CLASS-KEY-CELL B1: the class has no fields, so with the seed image
    // its instance key list is the image's empty list cell on the root node;
    // without a permanent image there is no image list.
    let empty_cell = format!(
        ", ptr getelementptr (i8, ptr @{0}, i64 8), i64 0, ptr @{0}_node }}",
        crate::stubs::EMPTY_KEY_LIST_SYMBOL
    );
    for (what, ir, tail) in [
        ("no identity", ir(Vec::new(), false), empty_cell.as_str()),
        (
            "no permanent image",
            ir(vec![(content, perry_abi::SHAPE_ID_BASE + 9)], true),
            ", i64 0, ptr null }",
        ),
    ] {
        assert!(!ir.contains("@perry_proto_keys_"), "{what}: no records");
        let d = line(&ir, &decl).expect("declaration");
        // No prototype key list (`proto_keys`, `proto_list`); the instance
        // key list fields follow the length.
        assert!(
            d.contains("ptr null, ptr null, i32 ") && d.ends_with(tail),
            "{what}: {d}"
        );
    }
}
