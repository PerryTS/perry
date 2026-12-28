//! #15566: postfix `v++` / `v--` on a local that is not proven a Number
//! returns its ToNumeric value, a BigInt pointer for a BigInt local. That value
//! is live across `js_numeric_step`, which allocates the stepped BigInt, so it
//! is held in a root slot across the call and the result is reloaded from it.
//! A prefix update and a discarded postfix update keep no such root. The
//! static-field update (`member_update.rs`) shares the same rooted step.
use crate::expr::class_field_barrier_tests::ir_opts;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp};

const V: u32 = 1;
const BUMP: u32 = 2;
const ARG: u32 = 4;

fn opts() -> CompileOptions {
    let mut o = ir_opts();
    o.is_entry_module = false;
    o
}

#[derive(Clone, Copy, Debug)]
enum Use {
    /// `return v++`: the old value is the result.
    Postfix,
    /// `return ++v`.
    Prefix,
    /// `v++; return v`.
    Discarded,
}

/// Where `v` lives, which picks the `Expr::Update` arm.
#[derive(Clone, Copy, Debug)]
enum Shape {
    /// A plain parameter.
    Plain,
    /// Captured and mutated by a closure: `probe` takes the boxed-local arm,
    /// the closure the captured arm.
    Boxed,
    /// The same for `let v: any = arg`, which `group_scope_boxes` moves into a
    /// scope object (a parameter keeps its own box).
    ScopeEnv,
}

fn body(use_: Use, update: impl Fn(bool) -> Expr) -> Vec<Stmt> {
    match use_ {
        Use::Postfix => vec![Stmt::Return(Some(update(false)), 0)],
        Use::Prefix => vec![Stmt::Return(Some(update(true)), 0)],
        Use::Discarded => vec![
            Stmt::Expr(update(false)),
            Stmt::Return(Some(Expr::LocalGet(V)), 0),
        ],
    }
}

fn local_update(prefix: bool) -> Expr {
    Expr::Update {
        id: V,
        op: UpdateOp::Increment,
        prefix,
    }
}

/// `function probe(v: any) { <body> }`.
fn probe(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: V,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

/// The `define` blocks of `m` that reach `js_numeric_step`.
fn stepping_functions(mut m: Module) -> Vec<String> {
    m.init_kind = ModuleInitKind::Eager;
    let ir =
        String::from_utf8(compile_module(&m, opts()).expect("module compiles")).expect("UTF-8 IR");
    let out: Vec<String> = ir
        .split("\ndefine ")
        .skip(1)
        .map(|f| f.split("\n}\n").next().unwrap_or(f).to_string())
        .filter(|f| f.contains("@js_numeric_step("))
        .collect();
    assert!(
        !out.is_empty(),
        "no function reaches js_numeric_step:\n{ir}"
    );
    out
}

/// `function probe(v: any) { <use of v> }`, plus for a captured shape
/// `const bump = () => { <use of v> }; bump();` ahead of it.
fn local_module(shape: Shape, use_: Use) -> Module {
    let mut stmts = Vec::new();
    if !matches!(shape, Shape::Plain) {
        let closure = Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 3,
            params: Vec::new(),
            return_type: Type::Any,
            body: body(use_, local_update),
            captures: vec![V],
            mutable_captures: vec![V],
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: true,
        };
        stmts.push(Stmt::Let {
            lexical: true,
            byte_offset: 0,
            id: BUMP,
            name: "bump".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(closure),
        });
        stmts.push(Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(BUMP)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }));
    }
    stmts.extend(body(use_, local_update));
    let mut m = Module::new("postfix_update_root.ts");
    let scoped = matches!(shape, Shape::ScopeEnv);
    if scoped {
        stmts.insert(
            0,
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: V,
                name: "v".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::LocalGet(ARG)),
            },
        );
    }
    let mut f = probe(stmts);
    if scoped {
        f.params[0].id = ARG;
        f.params[0].name = "arg".to_string();
    }
    m.functions = vec![f];
    if scoped {
        crate::scope_env::group_scope_boxes(&mut m);
    }
    m
}

/// `class Counter { static n: any = 0 }` and `function probe() { <use of Counter.n> }`.
fn static_field_module(use_: Use) -> Module {
    let mut class = crate::expr::member_update_class_field_tests::counter_class();
    let mut field = class.fields.remove(0);
    field.ty = Type::Any;
    class.static_fields = vec![field];
    let update = |prefix| Expr::PropertyUpdate {
        object: Box::new(Expr::ClassRef(class.name.clone())),
        property: "n".to_string(),
        op: BinaryOp::Add,
        prefix,
        strict: true,
        byte_offset: 0,
        byte_end: 0,
    };
    let mut f = probe(body(use_, update));
    f.params.clear();
    let mut m = Module::new("postfix_update_root.ts");
    m.functions = vec![f];
    m.classes = vec![class];
    m
}

/// Whether the `js_to_numeric` result is stored to a slot before
/// `js_numeric_step` and that slot is loaded after it, so the value the
/// update yields is the one the collector can relocate. A native root stores
/// the value through its `bitcast` and the root box to `ptr addrspace(1)`; the
/// static-field arm stores it through a `select` that keeps only a BigInt.
fn old_value_rooted_across_step(body: &str) -> bool {
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let Some(coerced) = lines
        .iter()
        .find(|l| l.contains("@js_to_numeric("))
        .and_then(|l| l.split(' ').next())
    else {
        return false;
    };
    let Some(step) = lines.iter().position(|l| l.contains("@js_numeric_step(")) else {
        return false;
    };
    let names = |l: &str| -> Vec<String> {
        l.split([' ', ',', '(', ')'])
            .filter(|t| t.starts_with('%'))
            .map(str::to_string)
            .collect()
    };
    let mut aliases = vec![coerced.to_string()];
    let mut slots = Vec::new();
    for l in &lines[..step] {
        let operands = names(l);
        let Some(value) = operands.iter().find(|n| aliases.contains(n)).cloned() else {
            continue;
        };
        if l.starts_with("store ") {
            slots.extend(operands.into_iter().filter(|n| *n != value));
        } else if [" = bitcast ", " = inttoptr ", " = select "]
            .iter()
            .any(|op| l.contains(op))
            || l.split_once(" = ")
                .is_some_and(|(_, rhs)| crate::function::root_box_operand(rhs).is_some())
        {
            aliases.extend(operands.first().cloned());
        }
    }
    lines[step..].iter().any(|l| {
        l.contains(" = load ")
            && names(l.split(" = load ").nth(1).unwrap_or(""))
                .iter()
                .any(|n| slots.contains(n))
    })
}

fn assert_rooted(m: Module, expected_functions: usize, rooted: bool, what: &str) {
    let bodies = stepping_functions(m);
    assert_eq!(
        bodies.len(),
        expected_functions,
        "{what}: functions that step v:\n{bodies:#?}"
    );
    for body in bodies {
        assert_eq!(
            old_value_rooted_across_step(&body),
            rooted,
            "{what}: the old value must be rooted across js_numeric_step exactly when it is the result:\n{body}"
        );
    }
}

#[test]
fn postfix_update_result_is_rooted_across_the_numeric_step() {
    for (shape, functions) in [(Shape::Plain, 1), (Shape::Boxed, 2), (Shape::ScopeEnv, 2)] {
        assert_rooted(
            local_module(shape, Use::Postfix),
            functions,
            true,
            &format!("{shape:?}"),
        );
    }
}

#[test]
fn scope_env_shape_reaches_a_scope_object() {
    let m = local_module(Shape::ScopeEnv, Use::Postfix);
    let ir = String::from_utf8(compile_module(&m, opts()).unwrap()).unwrap();
    assert!(
        ir.contains("@js_scope_alloc("),
        "v must live in a scope object:\n{ir}"
    );
}

#[test]
fn prefix_and_discarded_updates_keep_no_old_value_root() {
    for (shape, functions) in [(Shape::Plain, 1), (Shape::Boxed, 2), (Shape::ScopeEnv, 2)] {
        for use_ in [Use::Prefix, Use::Discarded] {
            assert_rooted(
                local_module(shape, use_),
                functions,
                false,
                &format!("{shape:?} {use_:?}"),
            );
        }
    }
}

#[test]
fn static_field_postfix_result_is_rooted_across_the_numeric_step() {
    assert_rooted(static_field_module(Use::Postfix), 1, true, "static postfix");
    assert_rooted(static_field_module(Use::Prefix), 1, false, "static prefix");
}
