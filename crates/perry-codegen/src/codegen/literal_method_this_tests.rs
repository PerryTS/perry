//! #10906: `this` inside a closed-shape object-literal method.
//!
//! HIR lowers `{ a: 1, m() { … this.a … } }` to
//! `new __AnonShape_<hash>(1, <dynamic-this closure>)`. These pin the two
//! halves of the fix: the closure binds its receiver ONCE at entry into a
//! rooted `this` slot, and `this.field` nominates the literal's shape class for the
//! guarded class-field path instead of the generic per-site IC.

use crate::codegen::class_declarations::DeclaredCells;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Class, ClassField, Expr, Function, Module, Param, Stmt};

const SHAPE: &str = "__AnonShape_00000000000a1906";
const OTHER_SHAPE: &str = "__AnonShape_00000000000b1906";
const METHOD: u32 = 7;
const RECV: u32 = 50;

/// The class `mint_anon_shape_class` synthesizes for `{ a, m }`: shape-only
/// fields and a `this.f = f` constructor.
fn anon_shape(id: u32, name: &str, ctor_id: u32, param_base: u32) -> Class {
    let field_names = ["a", "m"];
    let field = |name: &str| ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty: if name == "a" { Type::Number } else { Type::Any },
        init: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    };
    let params: Vec<Param> = field_names
        .iter()
        .enumerate()
        .map(|(i, name)| Param {
            byte_offset: 0,
            id: param_base + i as u32,
            name: (*name).to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        })
        .collect();
    let body = params
        .iter()
        .map(|p| {
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: p.name.clone(),
                value: Box::new(Expr::LocalGet(p.id)),
                byte_offset: 0,
                byte_end: 0,
            })
        })
        .collect();
    Class {
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: field_names.iter().map(|name| field(name)).collect(),
        constructor: Some(Function {
            byte_offset: 0,
            id: ctor_id,
            name: "constructor".to_string(),
            type_params: Vec::new(),
            params,
            return_type: Type::Void,
            body,
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }),
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn this_a() -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::This),
        property: "a".to_string(),
        byte_offset: 0,
    }
}

/// `m() { this.a = "s"; return this.a + this.a; }` — three `this` uses, a
/// store and two reads. The string store keeps the body off the typed-f64
/// closure clones, so the public symbol is the ordinary body.
fn method(func_id: u32, is_arrow: bool, is_strict: bool) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "a".to_string(),
                value: Box::new(Expr::String("s".to_string())),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(this_a()),
                    right: Box::new(this_a()),
                }),
                0,
            ),
        ],
        captures: Vec::new(),
        mutable_captures: Vec::new(),
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow,
        is_async: false,
        is_generator: false,
        is_strict,
    }
}

/// `const o = new SHAPE(1, <closure>)` at module top level.
fn literal_module(closure: Expr) -> Module {
    let mut hir = Module::new("literal_method_this_test");
    hir.classes.push(anon_shape(1, SHAPE, 90, 60));
    hir.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: RECV,
        name: "o".to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::New {
            byte_end: 0,
            class_name: SHAPE.to_string(),
            args: vec![Expr::Number(1.0), closure],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
    });
    hir
}

fn compile_ir(hir: &Module) -> String {
    let opts = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    String::from_utf8(compile_module(hir, opts).expect("test module compiles"))
        .expect("LLVM IR is UTF-8")
}

/// The body of the closure's public symbol.
fn closure_body(ir: &str, func_id: u32) -> &str {
    let symbol = format!("@perry_closure_literal_method_this_test__{func_id}(");
    let start = ir
        .find(&format!("define double {symbol}"))
        .or_else(|| ir.find(&format!("define internal double {symbol}")))
        .unwrap_or_else(|| panic!("no body for {symbol} in IR:\n{ir}"));
    let body = &ir[start..];
    &body[..body.find("\n}\n").map_or(body.len(), |end| end + 2)]
}

fn calls_to(body: &str, callee: &str) -> usize {
    body.matches(&format!("@{callee}(")).count()
}

/// The register holding the receiver parameter as a double, and the slot it
/// is stored into at entry.
fn entry_receiver_slot(body: &str) -> (String, String) {
    let conv = body
        .lines()
        .find(|l| l.contains("bitcast i64 %js_this to double"))
        .unwrap_or_else(|| panic!("the receiver parameter is never read:\n{body}"));
    let value = conv.split('=').next().unwrap().trim().to_string();
    // The store is either `store double %v, ptr %slot` or, once the
    // root-lowering pass rewrote the slot, the same value through its
    // `bitcast` / root box pair into `store ptr addrspace(1) %s, ptr %slot`.
    let mut names = vec![value.clone()];
    for l in body.lines() {
        let l = l.trim();
        let Some((lhs, rhs)) = l.split_once(" = ") else {
            continue;
        };
        let boxed = crate::function::root_box_operand(rhs)
            .is_some_and(|b| names.iter().any(|n| AsRef::<str>::as_ref(n) == b));
        if boxed
            || (rhs.starts_with("bitcast ") || rhs.starts_with("inttoptr "))
                && names.iter().any(|n| rhs.contains(&format!(" {n} to ")))
        {
            names.push(lhs.trim().to_string());
        }
    }
    let slot = body
        .lines()
        .find_map(|l| {
            let l = l.trim();
            names.iter().find_map(|n| {
                l.strip_prefix(&format!("store double {n}, ptr "))
                    .or_else(|| l.strip_prefix(&format!("store ptr addrspace(1) {n}, ptr ")))
                    .map(|s| s.trim().to_string())
            })
        })
        .unwrap_or_else(|| panic!("receiver {value} is never stored:\n{body}"));
    (value, slot)
}

#[test]
fn literal_method_reads_its_receiver_once_at_entry_into_a_rooted_slot() {
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = compile_ir(&literal_module(method(METHOD, false, false)));
    let body = closure_body(&ir, METHOD);

    assert_eq!(
        body.matches("%js_this").count(),
        2,
        "three `this` uses must share ONE entry read of the parameter:\n{body}"
    );
    assert_eq!(
        calls_to(body, "js_this_coerce_sloppy"),
        1,
        "the sloppy coercion runs once, in the prologue:\n{body}"
    );

    // The receiver lands in a slot the shadow frame roots, so an evacuating
    // minor inside the body rewrites it along with every other root.
    let (_, slot) = entry_receiver_slot(body);
    assert!(
        body.lines().any(|l| l.contains("@js_shadow_slot_bind(")
            && l.trim_end().ends_with(&format!("ptr {slot})"))),
        "`this` slot {slot} must be shadow-bound:\n{body}"
    );
}

#[test]
fn sloppy_prologue_sends_a_symbol_receiver_to_the_coercion() {
    // A Symbol is POINTER_TAG'd like an object, so the object edge itself
    // must tell them apart by the payload's first word.
    let ir = compile_ir(&literal_module(method(METHOD, false, false)));
    let body = closure_body(&ir, METHOD);
    let magic = format!(", {}", crate::runtime_abi::SYMBOL_HEADER_MAGIC as i32);
    assert!(
        body.lines()
            .any(|l| l.contains("icmp eq i32 ") && l.trim_end().ends_with(&magic)),
        "{body}"
    );
}

#[test]
fn strict_literal_method_binds_the_raw_receiver() {
    let ir = compile_ir(&literal_module(method(METHOD, false, true)));
    let body = closure_body(&ir, METHOD);
    let _ = entry_receiver_slot(body);
    assert_eq!(calls_to(body, "js_this_coerce_sloppy"), 0, "{body}");
}

#[test]
fn arrow_keeps_its_per_use_receiver_reads() {
    // An arrow with no captured `this` is outside the change: lexical `this`
    // is `captures_this`'s job. It never reads the receiver parameter; with
    // no enclosing receiver its `this` is module code's (sloppy: globalThis),
    // per use.
    let ir = compile_ir(&literal_module(method(METHOD, true, false)));
    let body = closure_body(&ir, METHOD);
    assert!(!body.contains("bitcast i64 %js_this"), "{body}");
    assert_eq!(calls_to(body, "js_this_coerce_sloppy"), 3, "{body}");
    assert!(!body.contains("@js_class_field_get_ic("), "{body}");
}

#[test]
fn home_classes_name_only_unambiguous_dynamic_this_methods() {
    let mut hir = literal_module(method(METHOD, false, false));
    hir.classes.push(anon_shape(2, OTHER_SHAPE, 91, 70));
    let new_shape = |class: &str, closure: Expr| {
        Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: class.to_string(),
            args: vec![Expr::Number(2.0), closure],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        })
    };
    // An arrow, and a closure seen under TWO shape classes, have no single
    // home; a closure nested in another function body is still found.
    hir.init.push(new_shape(SHAPE, method(8, true, false)));
    hir.init.push(new_shape(SHAPE, method(9, false, false)));
    hir.init
        .push(new_shape(OTHER_SHAPE, method(9, false, false)));
    hir.functions.push(Function {
        byte_offset: 0,
        id: 30,
        name: "make".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![new_shape(OTHER_SHAPE, method(10, false, false))],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    let homes = crate::collectors::literal_method_home_classes(&hir);
    assert_eq!(homes.get(&METHOD).map(String::as_str), Some(SHAPE));
    assert_eq!(homes.get(&10).map(String::as_str), Some(OTHER_SHAPE));
    assert!(!homes.contains_key(&8), "an arrow has lexical `this`");
    assert!(
        !homes.contains_key(&9),
        "two shape classes: no single candidate"
    );
}

/// Byte offset of the first line of `ir` that contains every one of `parts`.
fn first_line_with(ir: &str, parts: &[&str]) -> Option<usize> {
    let mut offset = 0;
    for line in ir.split_inclusive('\n') {
        if parts.iter().all(|p| line.contains(p)) {
            return Some(offset);
        }
        offset += line.len();
    }
    None
}

#[test]
fn anon_shape_is_registered_before_its_shape_id_is_minted() {
    // #11420: the module-init ShapeId minted beside a class's keys global
    // records `class_proto_id(cid)`, which answers the ordinary object
    // prototype only once the id is in the anon-shape set. Registered after
    // the mint, every literal allocation failed
    // `try_birth_stamp_preinstalled_shape`'s proto check, was stamped with a
    // second ShapeId, and every guarded `this.a` / `lit.a` read missed.
    //
    // Init ops are chunked into `__perry_init_strings_*_chunkN` functions
    // that are defined, and called, in emission order, so textual order in
    // the IR is execution order.
    //
    // R-CLASS-KEYS-IMAGE: in a permanent image the literal's keys global is
    // the seed unit's list cell and the seed mints the content (class id 0,
    // the plain prototype) before main, so module init mints nothing for it.
    // The module-init mint, and this order, remain in an unloadable image.
    let hir = literal_module(method(METHOD, false, false));
    let permanent = compile_ir(&hir);
    let keys = format!("perry_class_keys_literal_method_this_test__{SHAPE}");
    assert!(
        crate::codegen::class_keys_cell_in(&permanent, &keys).is_some(),
        "a permanent image's literal keys global is the seed list cell:\n{permanent}"
    );
    assert!(
        first_line_with(
            &permanent,
            &["call i32 @js_object_layout_for_class_keys_static"]
        )
        .is_none()
    );
    let opts = CompileOptions {
        emit_ir_only: true,
        unloadable_image: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&hir, opts).expect("test module compiles"))
        .expect("LLVM IR is UTF-8");
    let register = first_line_with(&ir, &["call void @js_register_class_declaration(i32 1,"])
        .unwrap_or_else(|| panic!("the literal's shape class is never registered:\n{ir}"));
    let mint = ["@js_object_layout_for_class_keys_static"]
        .iter()
        .filter_map(|callee| first_line_with(&ir, &["call i32 ", callee]))
        .min()
        .unwrap_or_else(|| panic!("the literal's ShapeId is never minted:\n{ir}"));
    assert!(
        register < mint,
        "the anonymous descriptor must register before the class ShapeId is minted"
    );
}

/// Cyclic imports can invoke hoisted functions before dependency bodies finish.
/// They may create instances of a declared class and write a module variable, so
/// literals, class records and global roots must all be ready then.
#[test]
fn a_module_is_prepared_before_its_dependencies_run() {
    let mut hir = literal_module(method(METHOD, false, false));
    hir.classes.push(anon_shape(2, "Declared", 91, 70));
    let opts = CompileOptions {
        emit_ir_only: true,
        is_entry_module: false,
        module_init_deps: vec!["consumer_ts".into()],
        module_deferred_init_deps: vec!["consumer_ts".into()],
        module_deferred_readiness: vec!["consumer_ts".into()],
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false.into(),
        process_stdio_unlinked: false.into(),
        module_graph_has_tla: false,
        // R-CLASS-KEYS-IMAGE: a permanent image links the literal's keys
        // global to the seed list cell, so no chunk names it; the literal
        // chunk's keys init is checked where module init still builds it.
        unloadable_image: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&hir, opts).unwrap()).unwrap();
    let body = |symbol: &str| {
        let start = ir
            .lines()
            .find(|line| line.starts_with("define ") && line.contains(&format!("@{symbol}(")))
            .unwrap();
        let at = ir.find(start).unwrap();
        &ir[at..at + ir[at..].find("\n}\n").unwrap()]
    };
    let guard = body("literal_method_this_test__init");
    assert!(guard.contains("@js_run_module_init_guarded("), "{guard}");
    assert!(
        guard.contains("@literal_method_this_test__init_evaluate"),
        "{guard}"
    );
    let wrapper = body("literal_method_this_test__init_evaluate");
    let prepare = wrapper
        .find("@__perry_prepare_literals_literal_method_this_test")
        .unwrap();
    let dependency = wrapper.find("@consumer_ts__init()").unwrap();
    let module_body = wrapper
        .find("@literal_method_this_test__init_body")
        .unwrap();
    assert!(
        prepare < dependency && dependency < module_body,
        "{wrapper}"
    );
    assert_eq!(wrapper.matches("@js_run_module_init_catching(").count(), 2);
    let prepare = body("__perry_prepare_literals_literal_method_this_test");
    assert!(
        prepare.contains("load i8") && prepare.contains("br i1"),
        "{prepare}"
    );
    let chunks = ir
        .split("\n}\n")
        .filter(|chunk| {
            chunk.lines().any(|line| {
                line.starts_with("define ")
                    && line.contains("__perry_init_strings_literal_method_this_test_chunk")
            })
        })
        .collect::<Vec<_>>()
        .join("\n");
    // A dependency in a cycle may create an instance of any class through a
    // hoisted function, so declared classes are prepared with the literals.
    assert!(chunks.contains("call void @js_register_class_declaration"));
    assert!(chunks.contains("@perry_class_keys_literal_method_this_test____AnonShape_"));
    assert!(chunks.contains("@perry_class_keys_literal_method_this_test__Declared"));
    assert!(chunks.contains("call void @js_register_class_constructor"));
    let strings = body("__perry_init_strings_literal_method_this_test");
    assert!(
        strings.contains("@__perry_prepare_literals_") && !strings.contains("_chunk"),
        "every chunk runs in the preparation: {strings}"
    );
    assert!(prepare.contains("_chunk0()"), "{prepare}");
    assert!(
        body("literal_method_this_test__init_body")
            .contains("call void @__perry_init_strings_literal_method_this_test()")
    );
}

#[test]
fn even_memberless_layoutless_classes_get_compiler_role_descriptors() {
    let mut literal = anon_shape(0x32a0, SHAPE, 90, 60);
    literal.fields.clear();
    literal.constructor = None;
    let mut declared = anon_shape(0x32a1, "EmptyDeclared", 91, 70);
    declared.fields.clear();
    declared.constructor = None;
    let records = super::class_declarations::class_declaration_globals(
        &perry_hir::Module::new("class_declarations.ts"),
        &[(literal.id, &literal), (declared.id, &declared)],
        &crate::strings::StringPool::new(),
        "empty_roles",
        &mut |_| panic!("a memberless class must not request a function body"),
        DeclaredCells {
            layouts: &crate::layout_families::ProgramLayouts::default(),
            fresh: &Default::default(),
            instance_cells: &Default::default(),
        },
    );
    assert_eq!(
        records.len(),
        2,
        "neither role may be omitted without members or layout"
    );
    // Role bit 8 (literal) or 16 (declared), plus `CLASS_DECL_NAMES_POOLED` = 32
    // and the static-record flag 64 (R-CLASS-RECORD-STATIC), which every
    // emitted declaration carries.
    assert!(
        records[0].globals[1].contains("i32 104, i32 0, ptr null"),
        "literal role is compiler-owned: {}",
        records[0].globals[1]
    );
    assert!(
        records[1].globals[1].contains("i32 112, i32 0, ptr null"),
        "empty declaration has a distinct role"
    );
}

#[test]
fn member_names_do_not_alias_wtf8_diagnostic_spellings() {
    let mut class = anon_shape(0x32b0, "Utf8Names", 92, 80);
    let template = class.constructor.clone().unwrap();
    let mut pool = crate::strings::StringPool::new();
    pool.intern("plain");
    let lone = pool.intern_wtf8(&[0xED, 0xA0, 0x80]);
    let lone_key = pool.entry(lone).value.clone();
    assert!(pool.lookup(&lone_key).is_none());
    let literal = pool.intern(&lone_key);
    assert_ne!(literal, lone);
    let getter = |id: u32, name: &str| {
        let mut f = template.clone();
        f.id = id;
        f.name = name.to_string();
        (name.to_string(), f)
    };
    class.getters = vec![getter(200, "plain"), getter(201, &lone_key)];
    let records = super::class_declarations::class_declaration_globals(
        &perry_hir::Module::new("class_declarations.ts"),
        &[(class.id, &class)],
        &pool,
        "utf8_names",
        &mut |_| panic!("getters request no function body"),
        DeclaredCells {
            layouts: &crate::layout_families::ProgramLayouts::default(),
            fresh: &Default::default(),
            instance_cells: &Default::default(),
        },
    );
    let members = &records[0].globals[0];
    let plain = members.find("i32 200, i32 0, i8 1, i8 4, i16 -1");
    let diagnostic_literal = members.find("i32 201, i32 0, i8 1, i8 4, i16 -1");
    assert!(plain.is_some() && diagnostic_literal.is_some(), "{members}");
    assert!(members.contains(&format!("ptr @{}", pool.entry(literal).bytes_global)));
    assert!(!members.contains(&format!("ptr @{}", pool.entry(lone).bytes_global)));
}

/// The runtime dedupes a pooled declaration's member names by pointer
/// (`CLASS_DECL_NAMES_POOLED`). That holds only if the emitter gives every
/// member that names `x` the same global, whatever its kind, and different
/// names different globals. Linker string merging is never relied on: the
/// emitted symbols themselves must be equal.
#[test]
fn equal_member_names_of_a_declaration_share_one_emitted_global() {
    let build = |prefix: &str, id: u32| {
        let mut class = anon_shape(id, "Pooled", 93, 90);
        let template = class.constructor.clone().unwrap();
        let mut pool = crate::strings::StringPool::with_prefix(prefix.to_string());
        let func = |fid: u32, name: &str| {
            let mut f = template.clone();
            f.id = fid;
            f.name = name.to_string();
            f
        };
        // Methods x y a; getters x a; setters x y. `a` is also a field name.
        class.methods = vec![func(300, "x"), func(303, "y"), func(305, "a")];
        class.getters = vec![
            ("x".to_string(), func(301, "x")),
            ("a".to_string(), func(306, "a")),
        ];
        class.setters = vec![
            ("x".to_string(), func(302, "x")),
            ("y".to_string(), func(304, "y")),
        ];
        for n in ["x", "y", "a"] {
            pool.intern(n);
        }
        let records = super::class_declarations::class_declaration_globals(
            &perry_hir::Module::new("class_declarations.ts"),
            &[(class.id, &class)],
            &pool,
            prefix,
            &mut |s| format!("@{s}"),
            DeclaredCells {
                layouts: &crate::layout_families::ProgramLayouts::default(),
                fresh: &Default::default(),
                instance_cells: &Default::default(),
            },
        );
        // `{ ptr members, i32 count, i32 birth_shape, i32 flags, ...`: the
        // initializer, past the struct type (whose tail may itself end in
        // `i32 }`).
        let flags: u32 = records[0].globals[1]
            .split_once("} {")
            .map_or("", |(_, init)| init)
            .split("i32 ")
            .nth(3)
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or_else(|| panic!("no flags in {}", records[0].globals[1]));
        assert_ne!(flags & 32, 0, "CLASS_DECL_NAMES_POOLED must be set");
        let names: Vec<String> = records[0].globals[0]
            .split("{ ptr ")
            .skip(1)
            .map(|m| m.split(',').next().unwrap().trim().to_string())
            .collect();
        let sym = |n: &str| format!("@{}", pool.lookup(n).unwrap().bytes_global);
        (names, sym("x"), sym("y"), sym("a"))
    };
    // Two units: each one pools by its own symbols.
    for (prefix, id) in [("unit_a", 0x32c0), ("unit_b", 0x32c1)] {
        let (names, x, y, a) = build(prefix, id);
        assert!(x != y && y != a && x != a);
        let mut want = vec![x.clone(), y.clone(), a.clone(), x.clone(), a, x, y];
        let mut names = names;
        want.sort();
        names.sort();
        assert_eq!(names, want);
    }
}
