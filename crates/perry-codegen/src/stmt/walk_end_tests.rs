//! `walk_end.rs`: which exits of a walk carry a mark.

use perry_hir::types::Type;
use perry_hir::{BinaryOp, CatchClause, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp};

use super::walk_end::MARK;
use crate::{CompileOptions, compile_module};

const ARRAY: u32 = 1;
const COUNT: u32 = 2;

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.into(),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// The marks in the code of `read(array, count) { body }`.
fn marks(body: Vec<Stmt>) -> usize {
    code(body).matches(MARK).count()
}

fn code(mut body: Vec<Stmt>) -> String {
    body.push(Stmt::Return(Some(Expr::Undefined), 0));
    let mut module = Module::new("walk_end");
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "read".into(),
        type_params: vec![],
        params: vec![
            param(ARRAY, "array", Type::Any),
            param(COUNT, "count", Type::Number),
        ],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let options = CompileOptions {
        emit_ir_only: true,
        target: Some("x86_64-unknown-linux-gnu".into()),
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

fn get(id: u32) -> Box<Expr> {
    Box::new(Expr::LocalGet(id))
}

fn bind(id: u32, ty: Type, mutable: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("__local_{id}"),
        ty,
        mutable,
        init: Some(init),
    }
}

fn runtime(method: &str, args: Vec<Expr>) -> Expr {
    Expr::NativeMethodCall {
        byte_offset: 0,
        module: "__perry_runtime".into(),
        class_name: None,
        object: None,
        method: method.into(),
        args,
    }
}

fn throw() -> Stmt {
    Stmt::Throw(Expr::LocalGet(ARRAY))
}

fn guarded(body: Vec<Stmt>, param: &str) -> Stmt {
    Stmt::Try {
        body,
        catch: Some(CatchClause {
            param: Some((90, param.into())),
            body: vec![],
        }),
        finally: None,
        forof_completion: None,
        byte_offset: 0,
    }
}

fn counted(bound: u32, body: Vec<Stmt>) -> Stmt {
    Stmt::For {
        init: Some(Box::new(bind(20, Type::Number, true, Expr::Integer(0)))),
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: get(20),
            right: get(bound),
        }),
        update: Some(Expr::Update {
            id: 20,
            op: UpdateOp::Increment,
            prefix: true,
        }),
        body,
    }
}

/// `for (const k in array) { body }` as `perry_hir` lowers it.
fn for_in(body: Vec<Stmt>) -> Vec<Stmt> {
    vec![
        bind(10, Type::Any, false, Expr::LocalGet(ARRAY)),
        bind(
            11,
            Type::Array(Box::new(Type::String)),
            false,
            Expr::ForInKeys(get(10)),
        ),
        bind(
            12,
            Type::Number,
            false,
            Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitAnd,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: get(11),
                    property: "length".into(),
                }),
                right: Box::new(Expr::Integer(0x7fff_ffff)),
            },
        ),
        counted(12, body),
    ]
}

/// The first and the last statement of an array pattern over `array`.
fn record() -> Vec<Stmt> {
    vec![
        bind(30, Type::Any, true, Expr::LocalGet(ARRAY)),
        bind(
            31,
            Type::Boolean,
            false,
            runtime(
                "arrayRecordNeedsIterator",
                vec![Expr::LocalSet(30, get(30))],
            ),
        ),
        Stmt::Expr(Expr::LocalSet(30, Box::new(Expr::Undefined))),
    ]
}

#[test]
fn the_loop_of_a_for_in_ends_with_a_mark() {
    assert!(marks(for_in(vec![])) > 0);
    assert_eq!(marks(vec![counted(COUNT, vec![])]), 0);
}

#[test]
fn a_handler_marks_the_walks_its_body_began() {
    // The end of the loop, and the start of the handler.
    assert!(marks(vec![guarded(for_in(vec![throw()]), "e")]) > marks(for_in(vec![throw()])));
    assert_eq!(
        marks(vec![guarded(vec![counted(COUNT, vec![throw()])], "e")]),
        0
    );
}

#[test]
fn the_block_of_a_using_declaration_ends_with_a_mark() {
    assert!(marks(vec![guarded(vec![], "__perry_body_err_0")]) > 0);
    assert_eq!(marks(vec![guarded(vec![], "e")]), 0);
}

#[test]
fn the_release_of_an_iterator_record_is_marked() {
    assert!(marks(record()) > 0);
    let mut other = record();
    other.pop();
    other.push(Stmt::Expr(Expr::LocalSet(32, Box::new(Expr::Undefined))));
    other.insert(0, bind(32, Type::Any, true, Expr::LocalGet(ARRAY)));
    assert_eq!(marks(other), 0);
}

/// Two patterns in a loop are no work in a step: they share the mark behind it.
#[test]
fn a_pattern_in_a_loop_is_marked_behind_the_loop() {
    let two = || [record(), record()].concat();
    let shared = marks(vec![counted(COUNT, two())]);
    assert!(shared > 0);
    assert!(shared < marks(two()));
}

/// `JSON.parse` begins with a collection: the last call-like instruction in
/// front of it is a mark, in every form of the call and inside a `try` too.
#[test]
fn a_json_parse_has_a_mark_in_front_of_it() {
    let rows = |fields: Vec<(String, perry_hir::types::PropertyInfo)>| {
        Type::Array(Box::new(Type::Object(perry_hir::types::ObjectType {
            properties: fields.into_iter().collect(),
            ..Default::default()
        })))
    };
    let field = perry_hir::types::PropertyInfo {
        ty: Type::Number,
        optional: false,
        readonly: false,
    };
    let typed = |ty| Expr::JsonParseTyped {
        text: get(ARRAY),
        ty,
        ordered_keys: Some(vec!["id".into()]),
    };
    for (parse, entry) in [
        (Expr::JsonParse(get(ARRAY)), "@js_json_parse("),
        (typed(Type::Any), "@js_json_parse("),
        (
            typed(rows(vec![("id".into(), field)])),
            "@js_json_parse_typed_array(",
        ),
    ] {
        let step = counted(COUNT, vec![bind(40, Type::Any, false, parse)]);
        for body in [vec![step.clone()], vec![guarded(vec![step], "e")]] {
            let ir = code(body);
            let calls: Vec<_> = ir
                .lines()
                .filter(|l| l.contains(" call ") || l.contains(" invoke "))
                .collect();
            let at: Vec<_> = (0..calls.len())
                .filter(|&i| calls[i].contains(entry))
                .collect();
            assert!(!at.is_empty(), "{entry}: {ir}");
            assert!(
                at.iter().all(|&i| calls[i - 1].contains(MARK)),
                "{entry}: {ir}"
            );
        }
    }
}
