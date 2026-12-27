use super::*;

#[test]
fn cjs_literal_registry_paths_do_not_merge_unrelated_exports() {
    let pf = cjs_facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        __perry_register_path_module("/cjsr-right.js", new Right());
        const left = __perry_require_path_module("/cjsr-left.js");
        const right = __perry_require_path_module("/cjsr-right.js");
        console.log(left.x, right.x);
    "#,
    );
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "x").collect();
    assert_eq!(sites.len(), 2, "{}", pf.dump_text());
    assert!(
        sites.iter().all(|s| s.verdict == Verdict::T0Mono),
        "{}",
        pf.dump_text()
    );
    assert_ne!(sites[0].receivers, sites[1].receivers);
}

#[test]
fn cjs_nonliteral_publication_can_replace_literal_path() {
    let pf = cjs_facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        function publish(path) { __perry_register_path_module(path, new Right()); }
        publish("/cjsr-left.js");
        console.log(__perry_require_path_module("/cjsr-left.js").x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_ne!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_dynamic_lookup_keeps_all_publications() {
    let pf = cjs_facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        __perry_register_path_module("/cjsr-right.js", new Right());
        function read(path) { return __perry_require_path_module(path).x; }
        console.log(read("/cjsr-left.js"), read("/cjsr-right.js"));
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    // Two object receivers, plus the nullish TypeError arm of a registry miss
    // (`requirePathModule` may return undefined): the arm is named, not counted.
    assert_eq!(
        site.receivers,
        ["t.ts:Left", "t.ts:Right", "primitive:undefined (TypeError)"],
        "{}",
        pf.dump_text()
    );
    assert_eq!(site.verdict, Verdict::T0Set, "{}", pf.dump_text());
}

#[test]
fn cjs_registry_summary_does_not_reach_every_module() {
    let mut source = String::new();
    for i in 0..20 {
        source.push_str(&format!("class C{i} {{ x = {i}; }} __perry_register_path_module(\"/cjsr-{i}.js\", new C{i}());\n"));
    }
    source.push_str("console.log(__perry_require_path_module(\"/cjsr-0.js\").x);");
    let pf = cjs_facts(&source);
    for i in 0..20 {
        assert!(
            tmpl(&pf, &format!("C{i}")).prefix_stable,
            "{}",
            pf.dump_text()
        );
    }
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_cache_slot_holds_its_own_record() {
    // CJL2: a static edge of a program that is not closed reads its target's
    // cache slot by its literal path. The runtime caches a record under its
    // own canonical path only, so that slot holds the record published under
    // it (and whatever user code stores there), never every record the
    // registry summary holds.
    let pf = cjs_facts(
        r#"
        class A { x = 1; }
        class B { x = 2; }
        const cache = __perry_declared_keys("/cjsc-a.js", "/cjsc-b.js");
        const ra = { exports: new A(), __perry_cjs_record: true };
        const rb = { exports: new B(), __perry_cjs_record: true };
        cache["/cjsc-a.js"] = ra;
        cache["/cjsc-b.js"] = rb;
        __perry_register_path_module("/cjsc-a.js", ra);
        __perry_register_path_module("/cjsc-b.js", rb);
        __perry_cjs_install(cache, undefined);
        const cached = cache["/cjsc-a.js"];
        console.log(cached.exports.x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.receivers.len(), 1, "{}", pf.dump_text());
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

/// `require.cache` (`__perry_declared_keys`) has a null prototype: a read by
/// a computed key holds the records and `undefined`, never what
/// `Object.prototype` holds (its `constructor`: `Object`, `Function`). A
/// store on what such a read returns (the loader's `child.parent = module`)
/// is then a store on a record, not on a builtin (E20), and a call of it is
/// no `Function(...)` call (E14). With `Object.prototype` as the prototype
/// (`__perry_declared_keys_object`) the same read reaches the builtins, and a
/// store under a key the realm does not read back (`name`, `parent`) is
/// their own field (rule R1, `realm_reads_store`).
fn null_proto_read(births: &str, key: &str) -> Option<String> {
    let pf = facts(&format!(
        r#"
        class Parent {{ x = 1; }}
        class Child {{ y = 2; }}
        const cache = {births}("/npr-a.js", "/npr-b.js");
        cache["/npr-a.js"] = new Child();
        function read(path) {{ return cache[path]; }}
        const parent = new Parent();
        const got = read(String(Math.random()));
        if (got !== undefined) got.{key} = parent;
        console.log(parent.x);
    "#
    ));
    tmpl(&pf, "Parent").escape.clone()
}

#[test]
fn a_computed_read_of_a_null_prototype_record_stops_at_the_record() {
    assert_eq!(null_proto_read("__perry_declared_keys", "parent"), None);
    assert_eq!(null_proto_read("__perry_declared_keys", "name"), None);
    assert_eq!(null_proto_read("__perry_declared_keys", "__proto__"), None);
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "name"),
        None
    );
    // The runtime reads by name only (owner 2026-11-24 #1; DEC 250): a
    // `__proto__` store into an Object-prototype record escapes nothing.
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "__proto__"),
        None
    );
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "parent"),
        None
    );
}

#[test]
fn cjs_main_is_one_record_and_does_not_alias_every_export() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), { exports: undefined, __perry_cjs_record: true });
        const first = process.mainModule;
        const second = process.mainModule;
        first.exports = new Value();
        Object.defineProperties(first, { tag: { value: 1 } });
        console.log(second.exports.x);
    "#,
    );
    assert!(tmpl(&pf, "Value").prefix_stable, "{}", pf.dump_text());
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_main_record_reaches_code_through_process_main_module() {
    // The installed main record is what `process.mainModule` reads: a store
    // through it is a store on the record, not lost to unmodeled code.
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), new Value());
        process.mainModule.x = "written";
    "#,
    );
    let x = field(tmpl(&pf, "Value"), "x");
    assert!(!x.readonly, "{}", pf.dump_text());
    assert!(
        x.kind.prims & crate::model::prim::STR != 0,
        "{}",
        pf.dump_text()
    );
}

#[test]
fn define_properties_invokes_own_descriptor_getters() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        const target = {};
        const descriptors = { get a() { return { value: new Value() }; } };
        Object.defineProperties(target, descriptors);
        console.log(target.a.x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert!(
        site.receivers.iter().any(|r| r.ends_with(":Value")),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn cjs_main_can_carry_a_user_iterator_protocol() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), { exports: undefined, __perry_cjs_record: true });
        const main = process.mainModule;
        main[Symbol.iterator] = () => main;
        main.next = () => ({ value: new Value(), done: false });
        for (const value of main) { console.log(value.x); break; }
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert!(
        site.receivers.iter().any(|r| r.ends_with(":Value")),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn own_descriptor_enumeration_observes_late_accessor_constraints() {
    // Solver constraints activate in points-to order, independently of the
    // source order: a previously enumerated holder must retain its getter
    // subscription when a later constraint supplies an own accessor.
    let pf = facts(
        r#"
        class Target {}
        class Value { x = 1; }
        const target = new Target();
        const descriptors = {};
        Object.defineProperties(target, descriptors);
        Object.defineProperty(descriptors, "a", { get() { return { value: new Value() }; } });
        console.log(target.a.x);
    "#,
    );
    // The getter ran: its `{ value: Value }` is a descriptor
    // `defineProperties` reads, so `target.a` holds the `Value`. (FVA 4.3a:
    // `descriptors` gains `a` as an accessor key, so the descriptor value is
    // the getter's result, not an unknown accessor's.)
    let x: Vec<_> = pf.sites.iter().filter(|s| s.key == "x").collect();
    assert!(!x.is_empty(), "{}", pf.dump_text());
    assert!(
        x.iter()
            .all(|s| s.receivers.iter().any(|r| r.ends_with(":Value"))),
        "{}",
        pf.dump_text()
    );
}
