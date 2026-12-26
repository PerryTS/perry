//! `this.items.push(value)`: the head a growing push returns goes back into
//! the field through `js_array_field_head_store`, which leaves a field that by
//! then holds something else, and the field's object is found again without
//! running program code.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Param, Stmt};

fn field(object: Expr, property: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: property.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

fn private(object: Expr) -> Expr {
    private_of_kind(object, 0)
}

/// Kind 0 is a field; the others are methods and accessors.
fn private_of_kind(object: Expr, kind: u8) -> Expr {
    let guard = Expr::PrivateGuard {
        class_name: "C".into(),
        class_id: 1,
        field_name: "#items".into(),
        kind,
        op: 0,
        receiver_is_brand_owner: false,
        object: Box::new(object),
    };
    field(guard, "#<perry:private-value:1:#items>")
}

/// `function f(a) { return <receiver>.push(5); }`
fn push_ir(receiver: Expr) -> String {
    push_ir_of(receiver, Expr::Number(5.0))
}

/// `function f(a) { return <receiver>.push(<argument>); }`
fn push_ir_of(receiver: Expr, argument: Expr) -> String {
    push_ir_with(receiver, argument, Default::default())
}

fn push_ir_with(receiver: Expr, argument: Expr, facts: crate::ProgramFactsView) -> String {
    let mut hir = HirModule::new("field_head_test");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "a".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![Stmt::Return(
            Some(Expr::NativeMethodCall {
                module: "array".to_string(),
                class_name: None,
                object: Some(Box::new(receiver)),
                method: "push_single".to_string(),
                args: vec![argument],
                byte_offset: 0,
            }),
            0,
        )],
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
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        program_facts: facts,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

/// The calls of the write-back arm, up to its branch out.
fn write_back(ir: &str) -> &str {
    let (_, arm) = ir
        .split_once("\narr.push.wb")
        .expect("the push has a write-back arm");
    arm.split_once("\n  br label").expect("the arm ends").0
}

#[test]
fn a_grown_head_goes_back_through_the_testing_store() {
    for receiver in [
        field(Expr::LocalGet(0), "items"),
        private(Expr::LocalGet(0)),
    ] {
        let ir = push_ir(receiver);
        let arm = write_back(&ir);
        assert!(arm.contains("@js_array_field_head_store("), "{arm}");
        assert!(!arm.contains("@js_object_set_field_by_name("), "{arm}");
        assert!(!arm.contains("@js_private_guard"), "{arm}");
    }
}

#[test]
fn a_longer_chain_is_read_again_as_own_data() {
    let ir = push_ir(field(field(Expr::LocalGet(0), "inner"), "items"));
    let arm = write_back(&ir);
    let read = arm
        .find("@js_own_data_or_undefined(")
        .expect("the link is read as own data");
    let store = arm.find("@js_array_field_head_store(").expect("the store");
    assert!(read < store, "{arm}");
    for other in ["js_object_get_field", "perry_probe_get", "js_native_call"] {
        assert!(!arm.contains(other), "{other} reads the link:\n{arm}");
    }
}

fn call() -> Expr {
    call_with(Vec::new())
}

fn call_with(args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Box::new(Expr::LocalGet(0)),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

#[test]
fn an_object_that_only_a_call_gives_is_not_asked_for_again() {
    let ir = push_ir(field(call(), "items"));
    let arm = write_back(&ir);
    assert!(!arm.contains("call "), "{arm}");
}

/// The object of a private field that only running it gives is held: the
/// write-back arm reads it from its root and calls nothing but the store.
#[test]
fn a_computed_object_of_a_private_field_is_held_for_the_write_back() {
    let element = Expr::IndexGet {
        object: Box::new(Expr::LocalGet(0)),
        index: Box::new(Expr::Integer(0)),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    };
    for owner in [
        call(),
        element,
        private_of_kind(Expr::LocalGet(0), 2),
        field(call(), "inner"),
    ] {
        let ir = push_ir(private(owner));
        let arm = write_back(&ir);
        let calls = arm
            .lines()
            .filter(|line| line.contains("call ") && line.contains(" @"));
        assert_eq!(calls.count(), 1, "{arm}");
        assert!(arm.contains("@js_array_field_head_store("), "{arm}");
        let roots = arm.matches(" = load ptr addrspace(1), ptr %").count();
        assert_eq!(roots, 1, "the object's root is read, once:\n{arm}");
    }
}

/// The right-hand side of the definition of `register`, and where it stands.
fn definition<'ir>(ir: &'ir str, register: &str) -> (usize, &'ir str) {
    let head = format!("\n  {register} = ");
    let at = ir.find(&head).expect("a defined register") + head.len();
    (at, ir[at..].lines().next().unwrap())
}

/// Back from `register` through the casts to the load it comes from: where
/// the load stands, and what it loads.
fn load_of<'ir>(ir: &'ir str, mut register: &'ir str) -> (usize, &'ir str) {
    loop {
        let (at, value) = definition(ir, register);
        assert!(
            !value.contains(" @"),
            "the result of a call, not a load: {register} = {value}"
        );
        let operand = value.find('%').expect("an operand");
        let end = value[operand..].find([' ', ',', ')']);
        let operand = &value[operand..end.map_or(value.len(), |end| operand + end)];
        if value.starts_with("load ") {
            return (at, operand);
        }
        register = operand;
    }
}

/// `f().#items.push(g(7))`: the argument may collect and move the object, so
/// the object the store takes is loaded from the root after that call; the
/// register `f()` left it in is stale by then.
#[test]
fn the_held_object_is_loaded_after_an_argument_that_may_collect() {
    let ir = push_ir_of(private(call()), call_with(vec![Expr::Number(7.0)]));
    let arm_at = ir.find("\narr.push.wb").expect("the write-back arm");
    let argument_at = ir[..arm_at]
        .rfind("double 7.0")
        .expect("the argument's call comes before the arm");
    let arm = write_back(&ir);
    let (_, store) = arm.split_once("@js_array_field_head_store(").unwrap();
    let register = store.split(',').next().unwrap().rsplit(' ').next().unwrap();
    let (loaded_at, slot) = load_of(&ir, register);
    assert!(argument_at < loaded_at, "loaded before the argument ran");
    let stored = ir[..argument_at]
        .lines()
        .any(|line| line.contains("store ") && line.ends_with(&format!("ptr {slot}")));
    assert!(stored, "{slot} is the root the object was stored to");
}

/// Where the write-back arm defines the head its store takes; `None` when the
/// store takes the register the push left it in.
fn head_definition(arm: &str) -> Option<usize> {
    let (_, call) = arm.split_once("@js_array_field_head_store(").unwrap();
    let head = call.split(')').next().unwrap().rsplit(' ').next().unwrap();
    arm.find(&format!("  {head} = "))
}

#[test]
fn the_head_is_read_again_after_every_link_and_only_there() {
    for receiver in [
        private(private(Expr::LocalGet(0))),
        field(private(Expr::LocalGet(0)), "items"),
        private(field(Expr::LocalGet(0), "inner")),
        private(private(private(Expr::LocalGet(0)))),
    ] {
        let ir = push_ir(receiver);
        let arm = write_back(&ir);
        let link = arm.rfind("@js_own_data_or_undefined(").expect("a link");
        let head = head_definition(arm).expect("the head is read from its root");
        assert!(link < head, "the head crosses a link in a register:\n{arm}");
    }
    for receiver in [
        private(Expr::LocalGet(0)),
        field(Expr::LocalGet(0), "items"),
    ] {
        let ir = push_ir(receiver);
        let arm = write_back(&ir);
        assert_eq!(head_definition(arm), None, "a root with no link:\n{arm}");
    }
}

/// A push whose receiver the facts prove an Array has no test of it, and its
/// arm lowers the arguments first. The field is read before an argument that
/// may assign it, and the array is loaded from its root after it.
#[test]
fn a_proven_push_reads_the_field_before_an_argument_that_may_assign_it() {
    use perry_hir::folded_call::{Site, SITE_ARRAY_MEMBER};
    const READ: u32 = 41;
    let mut receiver = field(Expr::LocalGet(0), "items");
    if let Expr::PropertyGet { byte_offset, .. } = &mut receiver {
        *byte_offset = READ;
    }
    let facts = || {
        let mut elision = crate::codegen::ElisionFacts::default();
        let site = (Site::Recv(READ), "push".to_string());
        elision.method_sites.insert(site, SITE_ARRAY_MEMBER);
        crate::ProgramFactsView {
            elision: std::sync::Arc::new(elision),
            ..Default::default()
        }
    };
    let ir = push_ir_with(
        receiver.clone(),
        call_with(vec![Expr::Number(7.0)]),
        facts(),
    );
    assert!(!ir.contains("ownoverride.folded"), "the site is proven");
    let body = &ir[ir.find("\ndefine ").unwrap()..];
    let read_at = body.find(".handle").expect("the read of `items`");
    let argument_at = body.find("double 7.0").expect("the argument's call");
    let push = "@js_array_push_f64(i64 ";
    let push_at = body.find(push).expect("the append");
    assert!(read_at < argument_at, "the argument runs before the read");
    assert!(argument_at < push_at);
    let array = body[push_at + push.len()..].split(',').next().unwrap();
    let (loaded_at, _) = load_of(body, array);
    assert!(argument_at < loaded_at, "loaded before the argument ran");

    // An argument that cannot tell needs no root: the read follows it.
    let ir = push_ir_with(receiver, Expr::Number(7.0), facts());
    assert!(!ir.contains("ownoverride.folded"), "the site is proven");
    assert_eq!(ir.matches("@js_array_push_f64(i64 ").count(), 1);
}
