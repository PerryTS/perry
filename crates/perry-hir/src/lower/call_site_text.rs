//! The callee of a call as V8's `CallPrinter` (src/ast/prettyprinter.cc)
//! renders it in "X is not a function": the property chain along the callee,
//! with every node it does not print shown as `(intermediate value)`. Node is
//! the oracle, so this follows V8's AST printer, not the source text: TS-only
//! wrappers and parentheses vanish, `o["k"]` prints as `o.k`.

use swc_ecma_ast as ast;

use crate::ir::Expr;

const INTERMEDIATE: &str = "(intermediate value)";

/// Gives every call and dynamic `new` that a user call or `new` lowered to
/// its rendered callee text. A lowering may guard the call with a runtime
/// test (`Conditional`: an optional chain, a patched-namespace check) with
/// the call in its arms, and bind the chain's links in `ScopedTemp`s; a
/// direct call to a known function never fails this way.
pub(crate) fn attach_callee_text(callee: &ast::Expr, lowered: &mut Expr) {
    let mut text = None;
    attach(callee, lowered, &mut text);
}

fn attach(callee_ast: &ast::Expr, lowered: &mut Expr, text: &mut Option<Box<str>>) {
    match lowered {
        Expr::Call {
            callee,
            callee_text,
            ..
        }
        | Expr::CallSpread {
            callee,
            callee_text,
            ..
        } => {
            if callee_text.is_none()
                && !matches!(
                    callee.as_ref(),
                    Expr::FuncRef(_) | Expr::ExternFuncRef { .. }
                )
            {
                *callee_text = Some(
                    text.get_or_insert_with(|| find(callee_ast).into_boxed_str())
                        .clone(),
                );
            }
        }
        Expr::NewDynamic { callee_text, .. }
        | Expr::NewDynamicSpread { callee_text, .. }
        | Expr::StaticMethodCall { callee_text, .. } => {
            if callee_text.is_none() {
                *callee_text = Some(
                    text.get_or_insert_with(|| find(callee_ast).into_boxed_str())
                        .clone(),
                );
            }
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            attach(callee_ast, then_expr, text);
            attach(callee_ast, else_expr, text);
        }
        Expr::ScopedTemp { body, .. } => attach(callee_ast, body, text),
        _ => {}
    }
}

/// The source of a destructuring pattern in "Cannot destructure property 'p' of
/// 'X'". An optional chain is one `(intermediate value)` there.
pub(crate) fn render_pattern_source(e: &ast::Expr) -> String {
    match super::unwrap_transparent(e) {
        ast::Expr::OptChain(_) => INTERMEDIATE.to_string(),
        e => find(e),
    }
}

/// `Find(node, true)`: the node's text, or `(intermediate value)` when it
/// prints nothing.
fn find(e: &ast::Expr) -> String {
    print(e).unwrap_or_else(|| INTERMEDIATE.to_string())
}

fn print(e: &ast::Expr) -> Option<String> {
    Some(match e {
        ast::Expr::Paren(x) => return print(&x.expr),
        ast::Expr::TsAs(x) => return print(&x.expr),
        ast::Expr::TsNonNull(x) => return print(&x.expr),
        ast::Expr::TsSatisfies(x) => return print(&x.expr),
        ast::Expr::TsTypeAssertion(x) => return print(&x.expr),
        ast::Expr::TsConstAssertion(x) => return print(&x.expr),
        ast::Expr::TsInstantiation(x) => return print(&x.expr),
        ast::Expr::Ident(id) => id.sym.to_string(),
        ast::Expr::This(_) => "this".to_string(),
        ast::Expr::Lit(lit) => print_literal(lit)?,
        ast::Expr::Member(m) => format!("{}{}", find(&m.obj), property(&m.prop, false)),
        // `super` prints nothing.
        ast::Expr::SuperProp(m) => match &m.prop {
            ast::SuperProp::Ident(name) => format!("{INTERMEDIATE}.{}", name.sym),
            ast::SuperProp::Computed(key) => {
                format!("{INTERMEDIATE}{}", computed_key(&key.expr, false))
            }
        },
        ast::Expr::OptChain(chain) => match chain.base.as_ref() {
            ast::OptChainBase::Member(m) => {
                format!("{}{}", find(&m.obj), property(&m.prop, chain.optional))
            }
            ast::OptChainBase::Call(c) => format!("{}(...)", find(&c.callee)),
        },
        // A call inside the callee: its own callee, then `(...)`.
        ast::Expr::Call(c) => match &c.callee {
            ast::Callee::Expr(callee) => format!("{}(...)", find(callee)),
            ast::Callee::Super(_) => "super(...)".to_string(),
            ast::Callee::Import(_) => format!("{INTERMEDIATE}(...)"),
        },
        ast::Expr::TaggedTpl(t) => format!("{}(...)", find(&t.tag)),
        ast::Expr::Bin(b) => format!("({} {} {})", chain(b), b.op.as_str(), find(&b.right)),
        ast::Expr::Seq(s) => {
            let parts: Vec<String> = s.exprs.iter().map(|e| find(e)).collect();
            format!("({})", parts.join(" , "))
        }
        // The parser folds a negated number into a literal.
        ast::Expr::Unary(ast::UnaryExpr {
            op: ast::UnaryOp::Minus,
            arg,
            ..
        }) if matches!(&**arg, ast::Expr::Lit(ast::Lit::Num(_))) => format!("-{}", find(arg)),
        ast::Expr::Unary(u) => {
            let op = u.op.as_str();
            let space = if op.chars().all(|c| c.is_ascii_alphabetic()) {
                " "
            } else {
                ""
            };
            format!("({op}{space}{})", find(&u.arg))
        }
        ast::Expr::Update(u) => {
            let op = u.op.as_str();
            if u.prefix {
                format!("({op}{})", find(&u.arg))
            } else {
                format!("({}{op})", find(&u.arg))
            }
        }
        // An assignment prints its target.
        ast::Expr::Assign(a) => match &a.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(id)) => id.id.sym.to_string(),
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m)) => {
                format!("{}{}", find(&m.obj), property(&m.prop, false))
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Object(target)) => {
                format!("{{{}}}", INTERMEDIATE.repeat(target.props.len()))
            }
            _ => return None,
        },
        // `Find(child)` without print: one `(intermediate value)` per operand.
        ast::Expr::Cond(_) => INTERMEDIATE.repeat(3),
        ast::Expr::Await(_) | ast::Expr::Yield(_) | ast::Expr::New(_) => INTERMEDIATE.to_string(),
        ast::Expr::Array(a) => {
            let elems: Vec<String> = a
                .elems
                .iter()
                .map(|el| match el {
                    None => String::new(),
                    Some(ast::ExprOrSpread {
                        spread: Some(_),
                        expr,
                    }) => {
                        format!("(...{})", find(expr))
                    }
                    Some(ast::ExprOrSpread { spread: None, expr }) => find(expr),
                })
                .collect();
            format!("[{}]", elems.join(","))
        }
        ast::Expr::Object(o) => format!("{{{}}}", INTERMEDIATE.repeat(o.props.len())),
        // A template literal prints its substitutions only.
        ast::Expr::Tpl(t) if !t.exprs.is_empty() => {
            t.exprs.iter().map(|e| find(e)).collect::<String>()
        }
        _ => return None,
    })
}

/// The left operand of `b`. The parser makes one node of a left-nested chain of
/// an operator, whatever its parentheses: `(a || b) || c` is `(a || b || c)`.
/// Equalities, comparisons and `**` (precedence 6, 7 and 11) stay nested, and
/// so does a `??` in parentheses.
fn chain(b: &ast::BinExpr) -> String {
    let left = match b.op {
        ast::BinaryOp::NullishCoalescing => &*b.left,
        _ => super::unwrap_transparent(&b.left),
    };
    match left {
        ast::Expr::Bin(left) if left.op == b.op && !matches!(b.op.precedence(), 6 | 7 | 11) => {
            format!("{} {} {}", chain(left), left.op.as_str(), find(&left.right))
        }
        left => find(left),
    }
}

/// A property access: a string-literal key prints as `.key`, any other
/// computed key in brackets; a private name takes the keyed form.
fn property(prop: &ast::MemberProp, optional: bool) -> String {
    let dot = if optional { "?." } else { "." };
    match prop {
        ast::MemberProp::Ident(name) => format!("{dot}{}", name.sym),
        ast::MemberProp::PrivateName(name) => {
            format!("{}[#{}]", if optional { "?." } else { "" }, name.name)
        }
        ast::MemberProp::Computed(key) => computed_key(&key.expr, optional),
    }
}

fn computed_key(key: &ast::Expr, optional: bool) -> String {
    if let ast::Expr::Lit(ast::Lit::Str(s)) = key {
        let dot = if optional { "?." } else { "." };
        return format!("{dot}{}", s.value.to_string_lossy());
    }
    format!("{}[{}]", if optional { "?." } else { "" }, find(key))
}

fn print_literal(lit: &ast::Lit) -> Option<String> {
    Some(match lit {
        // Quoted without escaping, as `PrintLiteral(value, true)` does.
        ast::Lit::Str(s) => format!("\"{}\"", s.value.to_string_lossy()),
        ast::Lit::Num(n) => crate::number::js_number_to_string(n.value),
        ast::Lit::Bool(b) => b.value.to_string(),
        ast::Lit::Null(_) => "null".to_string(),
        ast::Lit::Regex(r) => format!("/{}/{}", r.exp, r.flags),
        ast::Lit::BigInt(_) | ast::Lit::JSXText(_) => return None,
    })
}

#[cfg(test)]
#[path = "call_site_text_tests.rs"]
mod tests;
