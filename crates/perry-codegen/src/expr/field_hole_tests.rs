//! R-FIELD-HOLE (GCCONC slice 3, phase 4; /root/GCCONC3/DESIGN_p4_fieldhole.md):
//! a base class's field definitions at the inline `new` site that just
//! allocated the instance fill birth holes. Their run stores are `l2b`
//! (`SlotStore::Init`: no marking arm); every phase that is not provably
//! from birth keeps `l2i` with its marking arm.

use crate::compile_module;

/// Compile `source` with the driver's family and birth-shape prepasses, so
/// field definitions reach the family run stores.
fn compile(source: &str, name: &str) -> String {
    // The parser takes a file's module/script mode from the nearest
    // package.json, and a relative name starts that search at the cwd (the
    // repository root declares "type": "module"; the crate directory does not).
    // A directory no package.json reaches pins the fixture to one mode.
    let file = format!("/nonexistent-perry-fixture-root/{name}.ts");
    let ast = perry_parser::parse_typescript(source, &file).unwrap();
    let hir = perry_hir::lower_module(&ast, name, &file).unwrap();
    let mut opts = crate::temp_root_coverage::entry_opts();
    opts.program_layouts = std::sync::Arc::new(crate::layout_families::compute(
        [(file.as_str(), &hir)],
        true,
        &Default::default(),
    ));
    let births = crate::module_birth_shapes(&hir, opts.clone()).unwrap();
    opts.static_shape_ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape))
        .into_iter()
        .collect();
    let ir = String::from_utf8(compile_module(&hir, opts).expect("fixture compiles")).unwrap();
    if let Ok(dir) = std::env::var("FH_DUMP") {
        std::fs::write(format!("{dir}/{name}.ll"), &ir).unwrap();
    }
    ir
}

/// The bodies of the fixture's `mk` functions (the inline `new` sites; the
/// standalone `<C>_constructor` takes its `this` from callers and is never
/// a birth phase).
fn maker_bodies(ir: &str) -> String {
    ir.split("\ndefine ")
        .skip(1)
        .filter(|f| {
            f.lines()
                .next()
                .is_some_and(|l| l.contains("__mk(") || l.contains("__mk$"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The census probe of stem `l2b`: a base class's birth phase with scalar and
/// pointer-carrying field values.
pub(super) fn birth_ir() -> String {
    compile(
        r#"
        class B { a = 0; b = 0; m: any = [2]; k: any = [0, 1]; n: any = null; }
        function mk(i: number) { const o = new B(); o.a = i; return o; }
        const keep: any[] = [];
        for (let i = 0; i < 3; i++) keep.push(mk(i));
        console.log(keep.length, keep[1].m, keep[2].n);
        "#,
        "field_hole_birth",
    )
}

/// Block labels of `ir` that start with `prefix` (`<prefix><n>:` lines).
fn count_labels(ir: &str, prefix: &str) -> usize {
    ir.lines()
        .filter(|l| l.starts_with(prefix) && l.trim_end().ends_with(':'))
        .count()
}

/// Every run store of the maker keeps its marking arm: a scalar from-birth
/// store emits no label of its own, so the arms are counted against the
/// stores (`l2i.gate`).
fn assert_not_birth(source: &str, name: &str) {
    let ir = maker_bodies(&compile(source, name));
    let stores = count_labels(&ir, "l2i.gate.");
    let arms = count_labels(&ir, "l2i.satb_scalar.") + count_labels(&ir, "l2i.satb_numeric.")
        - count_labels(&ir, "l2i.satb_numeric.gate.");
    assert!(
        stores > 0,
        "{name}: the fixture must reach the family run stores"
    );
    assert_eq!(
        arms, stores,
        "{name}: a phase not provably from birth keeps the marking arm on every run store"
    );
    assert!(!ir.contains("l2b."), "{name}: no from-birth (l2b) store");
}

#[test]
fn birth_phase_fills_holes_without_a_marking_arm() {
    let ir = maker_bodies(&birth_ir());
    assert!(
        ir.contains("l2i.gate"),
        "the inline `new` site reaches the run stores"
    );
    assert!(
        ir.contains("l2b.gc_bookkeeping."),
        "the pointer-carrying field keeps its obligations call under l2b"
    );
    for arm in ["l2i.satb_", "l2b.satb_"] {
        assert!(
            !ir.contains(arm),
            "a from-birth field definition owes no marking arm, found `{arm}`"
        );
    }
}

/// The first value runs user code that can store a pointer into a later key
/// (`this.b = {}`): the later definition would drop it without the log.
#[test]
fn a_value_that_runs_code_ends_the_birth_phase() {
    assert_not_birth(
        r#"
        function mk2(o: any): any { o.b = { p: 1 }; return 1; }
        class R { a: any = mk2(this); b: any = 0; c: any = [3]; }
        const keep: any[] = [];
        function mk() { return new R(); }
        for (let i = 0; i < 3; i++) keep.push(mk());
        console.log(keep.length, keep[0].b, keep[0].c);
        "#,
        "field_hole_runs",
    );
}

#[test]
fn a_private_field_ends_the_birth_phase() {
    assert_not_birth(
        r#"
        function mk2(o: any): any { o.b = { p: 1 }; return 1; }
        class P { #p: any = mk2(this); b: any = 0; c: any = [3]; get p() { return this.#p; } }
        const keep: any[] = [];
        function mk() { return new P(); }
        for (let i = 0; i < 3; i++) keep.push(mk());
        console.log(keep.length, keep[0].b, keep[0].c, keep[0].p);
        "#,
        "field_hole_private",
    );
}

/// A derived class's fields run after `super()`: the parent ran code on the
/// instance (and a parent's `return o` can hand over a non-fresh object).
#[test]
fn a_derived_class_has_no_birth_phase() {
    assert_not_birth(
        r#"
        class P0 { p: any = 0; q: any = [1]; }
        class D extends P0 { d: any = 0; e: any = [2]; }
        const keep: any[] = [];
        function mk() { return new D(); }
        for (let i = 0; i < 3; i++) keep.push(mk());
        console.log(keep.length, keep[0].p, keep[0].e);
        "#,
        "field_hole_derived",
    );
}
