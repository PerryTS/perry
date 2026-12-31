use super::*;

fn keys(v: &[&str]) -> Vec<FamilyKey> {
    v.iter().map(|s| FamilyKey::from(*s)).collect()
}

#[test]
fn a_private_element_never_equals_a_property_name() {
    let spelling = crate::codegen::static_private_class::private_storage_key(7, "#x");
    let private = FamilyKey::Private(spelling.clone());
    assert!(private != spelling.as_str());
    assert!(private != spelling);
    assert_eq!(private.name(), None);
    assert_eq!(private.spelling(), spelling);
    assert!("x" == "x");
    assert!(FamilyKey::Name(spelling.clone()) != private);
}

#[test]
fn a_fixed_state_generator_contributes_its_iterator_result_layout() {
    // The resume body returns raw step values; the runtime births the
    // protocol results on `{value, done}`. Reads of those keys through
    // receivers nothing proves keep their colour slots.
    let mut hir = HirModule::new("generator_results");
    let get = |property: &str| {
        Stmt::Expr(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::LocalGet(1)),
            property: property.to_string(),
        })
    };
    hir.init = vec![
        Stmt::Expr(Expr::LinkGeneratorPrototype {
            obj: Box::new(Expr::Undefined),
            is_async: false,
            fixed_state: true,
            i32_controls: Vec::new(),
            i1_controls: Vec::new(),
        }),
        get("value"),
        get("done"),
    ];
    let colours = colouring(&[("test", &hir)], &FromHir);
    assert_eq!(colours.colored("value").map(|(_, slot)| slot), Some(0));
    assert_eq!(colours.colored("done").map(|(_, slot)| slot), Some(1));
}

/// SEEDCOLOUR1: a `--native-dynamic-layouts` image (`colour` false) shares
/// the application's agent and its one colouring: it colours no key, though
/// the same program colours its reads when it owns its layouts.
#[test]
fn an_image_without_its_own_layouts_colours_no_key() {
    let mut hir = HirModule::new("worker_image");
    for key in ["hasOwnProperty", "apply", "bind", "call"] {
        hir.init.push(Stmt::Expr(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::LocalGet(1)),
            property: key.to_string(),
        }));
    }
    let owner = compute([("worker.js", &hir)], false, &BTreeMap::new());
    assert!(
        owner.colored("apply").is_some(),
        "the fixture must colour its reads when the image owns its layouts"
    );
    let worker = compute_image([("worker.js", &hir)], false, false, &BTreeMap::new());
    assert!(worker.colored.is_empty(), "{:?}", worker.colored);
    assert_eq!(worker.mask_words, 0);
}

#[test]
fn own_member_reads_vote_at_their_declared_storage_slots() {
    let mut hir = HirModule::new("realm_members");
    for key in ["hasOwnProperty", "apply", "bind", "call", "caller"] {
        hir.init.push(Stmt::Expr(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::LocalGet(1)),
            property: key.to_string(),
        }));
    }
    let layouts = colouring(&[("test", &hir)], &FromHir);
    for (key, slot) in [
        ("hasOwnProperty", 3),
        ("apply", 5),
        ("bind", 6),
        ("call", 7),
    ] {
        assert_eq!(layouts.colored(key).map(|(_, slot)| slot), Some(slot));
    }
    assert!(layouts.colored("caller").is_none());
}

#[test]
fn a_field_after_an_unnamed_entry_is_coloured_at_its_own_position() {
    let source = r#"
        class Computed { x = 1; ["k" + 1] = 0; y = 2; }
        class Sub extends Computed { [Symbol.toStringTag] = "S"; w = 3; }
        class Private { p = 1; #q = 2; r = 3; get() { return this.#q; } }
        function read(o) { return o.x + o.y + o.w + o.p + o.r; }
    "#;
    let ast = perry_parser::parse_typescript(source, "colours.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "colours", "colours.ts").unwrap();
    let layouts = colouring(&[("test", &hir)], &FromHir);
    for (key, slot) in [("x", 0), ("y", 2), ("w", 4), ("p", 0), ("r", 2)] {
        assert_eq!(
            layouts.colored(key).map(|(_, slot)| slot),
            Some(slot),
            "{key}"
        );
    }
    assert!(layouts.colored("").is_none());
}

#[test]
fn a_colour_tie_goes_to_the_key_more_layouts_hold() {
    // An enum object's members, each read once and held by one layout,
    // fill the budget; a key read as often but held by thirty layouts
    // (a base class and its subclasses) still gets its colour.
    let names: Vec<String> = (0..MAX_COLOURED_KEYS)
        .map(|i| format!("Kind{i:03}"))
        .collect();
    let mut positions: HashMap<&str, BTreeMap<u32, u32>> = HashMap::new();
    let mut reads: HashMap<String, u64> = HashMap::new();
    for (i, n) in names.iter().enumerate() {
        positions.insert(n.as_str(), BTreeMap::from([(i as u32, 1)]));
        reads.insert(n.clone(), 1);
    }
    positions.insert("spa", BTreeMap::from([(0, 30)]));
    reads.insert("spa".into(), 1);
    positions.insert("data", BTreeMap::from([(1, 1)]));
    reads.insert("data".into(), 9);
    let chosen = super::colouring::colour_candidates(&positions, &reads);
    assert_eq!(chosen.len(), MAX_COLOURED_KEYS);
    assert_eq!(chosen[0], "data");
    assert_eq!(chosen[1], "spa");
    assert!(!chosen.contains(&"Kind126"));
}

#[test]
fn a_subclass_agrees_with_its_base_on_inherited_slots() {
    let raw = vec![
        (
            1,
            0,
            keys(&[
                "pos",
                "end",
                "kind",
                "id",
                "flags",
                "transformFlags",
                "parent",
                "emitNode",
            ]),
            8,
        ),
        (
            2,
            1,
            keys(&[
                "pos",
                "end",
                "kind",
                "id",
                "flags",
                "transformFlags",
                "parent",
                "emitNode",
                "escapedText",
            ]),
            9,
        ),
    ];
    let l = layouts_of(raw, HashMap::new(), ProgramLayouts::default());
    let base = &l.families[&1];
    let sub = &l.families[&2];
    for (k, s) in &base.keys {
        assert_eq!(sub.keys.iter().find(|(x, _)| x == k).unwrap().1, *s, "{k}");
    }
    assert_eq!(sub.slot_count, 9);
    assert!(!l.slots_moved(2));
}

#[test]
fn a_coloured_key_takes_its_free_colour_slot() {
    let raw = vec![
        (1, 0, keys(&["a", "b", "kind"]), 3),
        (2, 1, keys(&["a", "b", "kind", "x", "parent"]), 5),
    ];
    let mut colours = ProgramLayouts::default();
    colours.colored.insert("kind".into(), (0, 0));
    colours.colored.insert("parent".into(), (1, 3));
    let l = layouts_of(raw, HashMap::new(), colours);
    let base = &l.families[&1];
    assert_eq!(
        base.keys,
        vec![("a".into(), 1), ("b".into(), 2), ("kind".into(), 0)]
    );
    let sub = &l.families[&2];
    // Inherited slots agree; `parent` takes its colour 3, `x` slot 4.
    assert_eq!(
        sub.keys,
        vec![
            ("a".into(), 1),
            ("b".into(), 2),
            ("kind".into(), 0),
            ("x".into(), 4),
            ("parent".into(), 3)
        ]
    );
}

#[test]
fn late_keys_take_the_slots_after_the_constructor_keys() {
    let raw = vec![
        (1, 0, keys(&["a", "kind", "late1", "late2"]), 2),
        (
            2,
            1,
            keys(&["a", "kind", "b", "late1", "late2", "late3"]),
            3,
        ),
    ];
    let mut colours = ProgramLayouts::default();
    colours.colored.insert("kind".into(), (0, 0));
    colours.colored.insert("late2".into(), (1, 2));
    let l = layouts_of(raw, HashMap::new(), colours);
    let base = &l.families[&1];
    assert_eq!(
        base.keys,
        vec![
            ("a".into(), 1),
            ("kind".into(), 0),
            ("late1".into(), 3),
            ("late2".into(), 2)
        ]
    );
    assert_eq!(base.own_count, 2);
    let sub = &l.families[&2];
    // `b` cannot keep the parent's late slot 2: constructor keys stay in
    // 0..3 and late keys in 3..6, so `late2` moves off its colour.
    assert_eq!(sub.own_count, 3);
    for (k, s) in &sub.keys[..3] {
        assert!(*s < 3, "{k}");
    }
    for (k, s) in &sub.keys[3..] {
        assert!(*s >= 3, "{k}");
    }
}

fn lower(src: &str) -> HirModule {
    let src = src.to_owned();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "test.ts", &mut cache).unwrap();
            perry_hir::lower_module(&parsed.module, "test", "test.ts").unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// [`lower`] with the program's builtin-patch scan installed, as the
/// driver installs it: a direct namespace call that a program write may
/// replace lowers to its guarded pair.
fn lower_with_patches(src: &str) -> HirModule {
    let src = src.to_owned();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "test.ts", &mut cache).unwrap();
            let mut set = perry_hir::patched_builtins::PatchedBuiltins::new();
            perry_hir::patched_builtins::scan_module(&parsed.module, &mut set);
            perry_hir::patched_builtins::set_patched_builtins(std::sync::Arc::new(set));
            let module = perry_hir::lower_module(&parsed.module, "test", "test.ts").unwrap();
            perry_hir::patched_builtins::clear_patched_builtins();
            module
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_constructor_lists_its_keys_in_the_class_reservation_order() {
    // `this.b = (this.d = .., 2)` and `this.b = this.d = 7` create `d`
    // before `b`: the reservations (`settle_reservations`), the facts'
    // birth and the runtime all order the keys a, d, b, c, and a proven
    // store at d's slot must find `d` there in the family. A branch
    // store (`if (x) this.k = 9`) is a reservation at its place in the
    // text (`constructor_store_keys`), as the facts' birth lists it.
    let hir = lower(
        "class Later { [k: string]: any; constructor() { this.a = 1; this.b = (this.d = \"early\", 2); this.c = 3; this.d = \"late\"; } }\n\
             class Chain { [k: string]: any; constructor() { this.a = 1; this.b = this.d = 7; this.c = 3; } }\n\
             class Br { [k: string]: any; constructor(x: boolean) { this.a = 1; if (x) this.k = 9; this.b = 2; } }\n",
    );
    let names = |class: &str| -> Vec<String> {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        own_keys(c, false, false, &literal_shapes(hir.classes.iter()))
            .unwrap()
            .keys
            .into_iter()
            .map(|(k, _)| k.name().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("Later"), ["a", "d", "b", "c"]);
    assert_eq!(names("Chain"), ["a", "d", "b", "c"]);
    assert_eq!(names("Br"), ["a", "k", "b"]);
}

/// LIFE-C3: a class's keys are in the order of the constructor's first
/// store of each, whether the store is at top level or in an `if`/`else`
/// arm, a nested branch, a loop body, a `try`, `catch` or `finally`, or
/// one arm only; field definitions come first, a parent's keys before a
/// subclass's. The semver shape (`prerelease` in both arms, then
/// `build`) put `build` first and cost every object an overflow table.
#[test]
fn a_constructor_lists_its_keys_in_first_store_order() {
    let hir = lower(
        "class IfElse { [k: string]: any; constructor(i: number) { this.raw = 1; if (i) { this.pre = []; } else { this.pre = [i]; } this.build = []; } }\n\
             class Nested { [k: string]: any; constructor(a: boolean, b: boolean) { this.x = 1; if (a) { if (b) { this.deep = 2; } else { this.shallow = 3; } this.mid = 4; } this.y = 5; } }\n\
             class Loop { [k: string]: any; constructor(n: number) { this.first = 0; for (let i = 0; i < n; i++) { this.count = i; } while (n-- > 0) { this.w = n; } this.last = n; } }\n\
             class Tried { [k: string]: any; constructor(f: boolean) { this.a = 1; try { if (f) throw 1; this.ok = 1; } catch (e) { this.err = 1; } finally { this.fin = 1; } this.z = 2; } }\n\
             class OneArm { [k: string]: any; constructor(t: boolean) { this.p = 1; if (t) { this.opt = 1; } this.q = 2; } }\n\
             class Fields { [k: string]: any; f1 = 1; f2 = 2; constructor(c: boolean) { if (c) { this.cb = 1; } else { this.cb = 2; } this.top = 3; } }\n\
             class Base { [k: string]: any; constructor(c: boolean) { if (c) { this.bk = 1; } this.bt = 1; } }\n\
             class Sub extends Base { constructor(c: boolean) { super(c); if (c) { this.sk = 1; } else { this.sk = 2; } this.st = 2; } }\n\
             class Exit { [k: string]: any; constructor(c: number) { if (c === 1) { this.r = 1; this.only = 1; return; } if (c === 2) { throw 1; } else { this.e = 1; } this.o = 1; this.r = 2; } }\n",
    );
    let names = |class: &str| -> Vec<String> {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        let has_parent = c.extends_name.is_some();
        own_keys(c, has_parent, false, &literal_shapes(hir.classes.iter()))
            .unwrap()
            .keys
            .into_iter()
            .map(|(k, _)| k.name().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("IfElse"), ["raw", "pre", "build"]);
    assert_eq!(names("Nested"), ["x", "deep", "shallow", "mid", "y"]);
    assert_eq!(names("Loop"), ["first", "count", "w", "last"]);
    assert_eq!(names("Tried"), ["a", "ok", "err", "fin", "z"]);
    assert_eq!(names("OneArm"), ["p", "opt", "q"]);
    assert_eq!(names("Fields"), ["f1", "f2", "cb", "top"]);
    assert_eq!(names("Base"), ["bk", "bt"]);
    assert_eq!(names("Sub"), ["sk", "st"]);
    // An arm that leaves the constructor (`return`, `throw`) fixes no
    // position: the path to the end orders `e, o, r`, and a key only that
    // arm stores follows.
    assert_eq!(names("Exit"), ["e", "o", "r", "only"]);
    // The reservations themselves (the class key index and the facts'
    // birth read them) are in the same order: one list.
    let reserved = |class: &str| -> Vec<String> {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        c.fields
            .iter()
            .filter(|f| f.origin == perry_hir::ClassFieldOrigin::ConstructorStore)
            .map(|f| f.name.clone())
            .collect()
    };
    assert_eq!(reserved("IfElse"), ["raw", "pre", "build"]);
    assert_eq!(reserved("Tried"), ["a", "ok", "err", "fin", "z"]);
    assert_eq!(reserved("Sub"), ["sk", "st"]);
    assert_eq!(reserved("Exit"), ["e", "o", "r", "only"]);
}

/// A field keyed by a well-known or registered symbol follows the class's
/// string keys, whose slots do not count it. A computed key that is a string,
/// or a symbol only one module names, still refuses the class.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_symbol_keyed_field_follows_the_string_keys() {
    let hir = lower(
        "const own = Symbol();\n\
         class Mid { a = 1; [Symbol.toStringTag] = \"T\"; b = 2; [Symbol.for(\"r\")] = 3; [Symbol.toStringTag] = 4; c = 5; }\n\
         class Text { a = 1; [\"k\" + 1] = 2; b = 3; }\n\
         class Own { a = 1; [own] = 2; b = 3; }\n",
    );
    let keys = |class: &str| {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        own_keys(c, false, false, &literal_shapes(hir.classes.iter()))
    };
    let mid = keys("Mid").unwrap().keys;
    let names: Vec<_> = mid.iter().map(|(k, _)| k.name()).collect();
    assert_eq!(names, [Some("a"), Some("b"), Some("c"), None, None]);
    let tag = perry_abi::well_known_symbol_number("toStringTag").unwrap();
    assert_eq!(mid[3].0.spelling(), format!("@@wk:{tag}"));
    assert_eq!(mid[4].0.spelling(), "@@for:r");
    assert!(keys("Text").is_err() && keys("Own").is_err());
}

/// `EventEmitter.init` runs in `super()`: a subclass at any depth lists the
/// keys it creates, the two symbols included, before the class's own. A key it
/// did not list would send every instance to an overflow.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn an_event_emitter_subclass_lists_the_initializers_symbols() {
    let hir = lower(
        "import { EventEmitter } from \"node:events\";\n\
         class One extends EventEmitter { n = 0; }\n\
         class Two extends One { m = 0; }\n",
    );
    let layouts = compute([("/m", &hir)], true, &BTreeMap::new());
    let keys = |class: &str| -> Vec<String> {
        let id = hir.classes.iter().find(|c| c.name == class).unwrap().id;
        let family = layouts.families.get(&id).expect("a family");
        family
            .keys
            .iter()
            .map(|(k, _)| k.spelling().to_string())
            .collect()
    };
    let shape_mode = format!("@@rt:{}", perry_abi::RUNTIME_SYMBOL_SHAPE_MODE);
    let capture = format!("@@rt:{}", perry_abi::RUNTIME_SYMBOL_K_CAPTURE);
    let init = [
        "_events",
        "_eventsCount",
        &shape_mode,
        "_maxListeners",
        &capture,
    ];
    assert_eq!(keys("One"), [&init[..], &["n"]].concat());
    assert_eq!(keys("Two"), [&init[..], &["n", "m"]].concat());
}

/// THR3: a constructor's literal data definition is a family key with
/// the definition's attributes, at its statement position; an all-default
/// one, an accessor, a computed key, a key also stored by `[[Set]]` and a
/// definition in a branch stay plain keys or no keys.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_constructor_definition_is_a_family_key_with_its_attributes() {
    let hir = lower(
        "class Dp { [k: string]: any; constructor(v: number) { Object.defineProperty(this, \"id\", { value: v }); this.k = 1; Object.defineProperties(this, { position: { configurable: true, enumerable: true, value: v }, rot: { value: v, writable: true }, all: { value: 1, writable: true, enumerable: true, configurable: true } }); this.name = \"n\"; } }\n\
             class Mixed { [k: string]: any; constructor(f: boolean) { this.a = 1; Object.defineProperty(this, \"a\", { value: 2 }); Object.defineProperty(this, \"g\", { get() { return 1; } }); if (f) Object.defineProperty(this, \"br\", { value: 3 }); this.b = 2; } }\n",
    );
    let keys = |class: &str| -> Vec<(String, u8)> {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        own_keys(c, false, false, &literal_shapes(hir.classes.iter()))
            .unwrap()
            .keys
            .into_iter()
            .map(|(k, _)| (k.name().unwrap().to_string(), k.attrs()))
            .collect()
    };
    let nw = crate::runtime_abi::LAYOUT_KEY_NON_WRITABLE;
    let ne = crate::runtime_abi::LAYOUT_KEY_NON_ENUMERABLE;
    let nc = crate::runtime_abi::LAYOUT_KEY_NON_CONFIGURABLE;
    assert_eq!(
        keys("Dp"),
        [
            ("id".to_string(), nw | ne | nc),
            ("k".to_string(), 0),
            ("position".to_string(), nw),
            ("rot".to_string(), ne | nc),
            ("all".to_string(), 0),
            ("name".to_string(), 0),
        ]
    );
    assert_eq!(keys("Mixed"), [("a".to_string(), 0), ("b".to_string(), 0)]);
}

/// In a program that may replace a member of `Object` (here: a computed-key
/// store onto the global object), a direct `Object.defineProperty(this, …)`
/// lowers to the guarded pair
/// `NamespacePatched("Object") ? globalThis.Object.defineProperty(…) :
/// <intrinsic>`: its keys stay family keys with the definition's attributes
/// (the runtime fills them only from the original builtin), and the
/// statement ends the initialization, since a replacement runs with the
/// receiver.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_guarded_constructor_definition_is_a_family_key_with_its_attributes() {
    let hir = lower_with_patches(
        "let n = 0;\n\
         class Dp { [k: string]: any; constructor(v: number) { this.first = v; Object.defineProperty(this, \"id\", { value: n++ }); this.k = 1; Object.defineProperties(this, { position: { configurable: true, enumerable: true, value: v } }); this.name = \"n\"; } }\n\
         const g: any = globalThis;\n\
         for (const k of [\"a\", \"b\"]) g[k] = 1;\n",
    );
    let c = hir.classes.iter().find(|c| c.name == "Dp").unwrap();
    let ctor = c.constructor.as_ref().unwrap();
    assert!(
        ctor.body.iter().any(|s| matches!(
            s,
            Stmt::Expr(Expr::Conditional { condition, .. })
                if matches!(condition.as_ref(), Expr::NamespacePatched(ns) if ns == "Object")
        )),
        "the fixture must lower its definitions to the guarded pair: {:?}",
        ctor.body
    );
    let own = own_keys(c, false, false, &literal_shapes(hir.classes.iter())).unwrap();
    let keys: Vec<(String, u8, bool)> = own
        .keys
        .iter()
        .map(|(k, init)| (k.name().unwrap().to_string(), k.attrs(), *init))
        .collect();
    let nw = crate::runtime_abi::LAYOUT_KEY_NON_WRITABLE;
    let ne = crate::runtime_abi::LAYOUT_KEY_NON_ENUMERABLE;
    let nc = crate::runtime_abi::LAYOUT_KEY_NON_CONFIGURABLE;
    assert_eq!(
        keys,
        [
            ("first".to_string(), 0, true),
            ("id".to_string(), nw | ne | nc, false),
            ("k".to_string(), 0, false),
            ("position".to_string(), nw, false),
            ("name".to_string(), 0, false),
        ]
    );
    assert!(own.leaks, "a replacement may observe the receiver");
}

/// The classes `Reflect.construct` keeps out of the families, for one module.
fn reflect_refused(src: &str) -> BTreeSet<String> {
    let hir = lower(src);
    reflect_construct_classes([&Heritage::of(&hir).reflect].into_iter())
}

#[test]
fn a_local_only_holding_a_function_as_new_target_refuses_no_class() {
    // react-dom describeNativeComponentFrame: `var Fake = function () {}`.
    let refused = reflect_refused(
        "class P { a: number; constructor() { this.a = 1; } }
         const v = P;
         var Fake = function () {};
         export function probe(fn: any) { return Reflect.construct(fn, [], Fake); }
         export function decl() { return Reflect.construct(fn2, [], F2); }
         function F2() {}
         function fn2() {}
         console.log(v);",
    );
    assert!(refused.is_empty(), "{refused:?}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_local_also_written_another_value_as_new_target_refuses_the_value_classes() {
    let refused = reflect_refused(
        "class P { a: number; constructor() { this.a = 1; } }
         class Q { b: number; constructor() { this.b = 1; } }
         const v = P;
         var Fake: any = function () {};
         export function swap(k: any) { Fake = k; }
         export function probe(fn: any) { return Reflect.construct(fn, [], Fake); }
         swap(Q);
         console.log(v);",
    );
    assert!(
        refused.contains("P") && refused.contains("Q"),
        "{refused:?}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_reassigned_function_declaration_as_new_target_refuses_the_value_classes() {
    let refused = reflect_refused(
        "class P { a: number; constructor() { this.a = 1; } }
         const v = P;
         function Fake() {}
         export function swap(k: any) { (Fake as any) = k; }
         export function probe(fn: any) { return Reflect.construct(fn, [], Fake); }
         swap(P);
         console.log(v);",
    );
    assert!(refused.contains("P"), "{refused:?}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_parameter_as_new_target_refuses_the_value_classes() {
    let refused = reflect_refused(
        "class P { a: number; constructor() { this.a = 1; } }
         const v = P;
         export function probe(fn: any, nt: any) { return Reflect.construct(fn, [], nt); }
         console.log(v);",
    );
    assert!(refused.contains("P"), "{refused:?}");
}

#[test]
fn a_constructor_function_votes_its_keys_in_the_order_it_adds_them() {
    // `this.a = this.b = v` evaluates the store of `b` first, and a minified
    // constructor is one comma expression, or has its stores behind `&&`: each
    // lists the keys an instance gets, so each read takes the slot it has.
    for body in [
        "this.tag = t; this.sibling = this.child = this.up = null; this.lanes = 0;",
        "this.tag = t, this.sibling = this.child = this.up = null, this.lanes = 0;",
        "this.tag = t; t && (this.sibling = this.child = this.up = null); this.lanes = 0;",
    ] {
        let hir = lower(&format!(
            "function Node(t) {{ {body} }}
             function sum(n) {{ return n.tag + n.up + n.child + n.sibling + n.lanes; }}
             sum(new Node(1));"
        ));
        let colours = colouring(&[("test", &hir)], &FromHir);
        for (slot, key) in ["tag", "up", "child", "sibling", "lanes"]
            .iter()
            .enumerate()
        {
            let found = colours.colored(key).map(|(_, slot)| slot);
            assert_eq!(found, Some(slot as u32), "{key} in {body}");
        }
    }
}
