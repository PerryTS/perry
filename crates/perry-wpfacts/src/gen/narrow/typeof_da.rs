use super::*;

/// `this` is a narrowing host of rule G1 only (`this.f === b`), not of
/// rule G2 (`if (this.f)`); `PERRY_WPF_THIS_HOST=all` makes it a host of
/// both.
/// Rule T7: `Object.prototype`, `Object` the bare global name (HIR:
/// `PropertyGet { PropertyGet { GlobalGet(0), "Object" }, "prototype" }`).
pub(super) fn object_prototype(e: &Expr) -> bool {
    match e {
        Expr::PropertyGet {
            object, property, ..
        } if property == "prototype" => matches!(
            object.as_ref(),
            Expr::PropertyGet { object, property, .. }
                if property == "Object" && matches!(object.as_ref(), Expr::GlobalGet(0))
        ),
        _ => false,
    }
}

pub(super) fn this_host_bool() -> bool {
    !std::env::var("PERRY_WPF_THIS_HOST").is_ok_and(|v| v == "all")
}

/// The host of a field test `host.key`: a local, or `this` of the body the
/// guard is in (`depth` 0: a predicate's `this` is its own call's). `this`
/// is one value in one invocation of a function with its own `this` binding
/// (ECMA-262 9.4.4 ResolveThisBinding; nothing assigns it).
/// Rule G3: the guard test `=== e` true implies of the other operand: the
/// type of the literal `e` (ECMA-262 7.2.16 step 1).
pub(crate) fn literal_type_test(e: &Expr) -> Option<u8> {
    use crate::model::guard;
    match e {
        Expr::String(_) => Some(guard::IS_STR),
        Expr::Number(_) | Expr::Integer(_) => Some(guard::IS_NUM),
        Expr::Null => Some(guard::IS_NULL),
        Expr::Undefined => Some(guard::UNDEF),
        _ => None,
    }
}

/// Rule T5: `typeof NAME` (HIR: `typeof js_global_get_optional("NAME")`,
/// a name with no binding) compared with the String "undefined" (either
/// order): NAME.
pub(super) fn typeof_unbound_global<'e>(a: &'e Expr, b: &'e Expr) -> Option<&'e String> {
    let ((Expr::TypeOf(o), Expr::String(s)) | (Expr::String(s), Expr::TypeOf(o))) = (a, b) else {
        return None;
    };
    if s != "undefined" {
        return None;
    }
    let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = o.as_ref()
    else {
        return None;
    };
    let Expr::ExternFuncRef { name, .. } = callee.as_ref() else {
        return None;
    };
    match (name.as_str(), args.as_slice()) {
        ("js_global_get_optional", [Expr::String(n)]) => Some(n),
        _ => None,
    }
}

/// Rule G4: `typeof host.key` compared with the String "number", "string"
/// or "undefined" (either order): the host, the key and the G3 test of that
/// type (ECMA-262 13.5.3: "number" iff a Number, "string" iff a String,
/// "undefined" iff `undefined`). "object", "function", "boolean", "bigint"
/// and "symbol" have no test that admits exactly their values: `None`.
pub(super) fn typeof_member_test<'e>(
    a: &'e Expr,
    b: &'e Expr,
) -> Option<(&'e Expr, &'e String, u8)> {
    use crate::model::guard;
    let ((Expr::TypeOf(o), Expr::String(s)) | (Expr::String(s), Expr::TypeOf(o))) = (a, b) else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = o.as_ref()
    else {
        return None;
    };
    let test = match s.as_str() {
        "number" => guard::IS_NUM,
        "string" => guard::IS_STR,
        "undefined" => guard::UNDEF,
        _ => return None,
    };
    Some((object.as_ref(), property, test))
}

/// R9READ6: a fact the left operand of `&&` (`||` false) implies still
/// holds after the right operand ran (13.13: the right runs between the
/// test and the code it guards): the right writes not the local (an
/// assignment or update in it; a predicate body has none), and for a
/// clip, whose bound may name other locals, writes no local at all.
pub(super) fn holds_past(f: &Implied, right: &Expr) -> bool {
    match f {
        // Rule R-IDX-MEMBER: the filter also reads the array binding.
        Implied::Present(id, Presence::Member(array, _)) => !expr_has(right, &mut |e| {
            writes(e, *id) || matches!(array.as_ref(), Expr::LocalGet(a) if writes(e, *a))
        }),
        Implied::Present(id, _) => !expr_has(right, &mut |e| writes(e, *id)),
        _ => !expr_has(right, &mut |e| written_local(e).is_some()),
    }
}

/// `PERRY_FACTS_FORIN_NARROW=0`: rule FORIN-NARROW off (`Gen::narrow_scope_covers`).
pub(super) fn forin_narrow_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_FORIN_NARROW").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_TYPEOF_OBJECT=0`: rule TYPEOF-OBJECT off (`typeof_local_mask`).
pub(super) fn typeof_object_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_TYPEOF_OBJECT").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_NOT_INSTANCE=0`: rule NOT-INSTANCE off (a failed
/// `instanceof Array` / `instanceof Date` narrows nothing).
pub(super) fn not_instance_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_NOT_INSTANCE").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_PROTO_EQ=0`: rule PROTO-EQ off (`Object.getPrototypeOf(x)
/// === Object.prototype` narrows nothing).
pub(super) fn proto_eq_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_PROTO_EQ").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_TYPEOF_CALL=0`: rule TYPEOF-CALL off (`Presence::ObjectOr`
/// keeps every object, callable or not).
pub(super) fn typeof_call_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_TYPEOF_CALL").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_CASE_TYPEOF=0`: rule CASE-TYPEOF off (`Gen::case_narrow`).
pub(super) fn case_typeof_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_CASE_TYPEOF").as_deref() != Ok("0"))
}

/// Rule T6: `typeof x` (x a local read) compared with "string", "number",
/// "boolean", "symbol" or "undefined" (either order): `x` and the primitive mask of
/// that type (13.5.3), `Presence::TypeIs`.
/// Rule TYPEOF-OBJECT: "object" (`null`, or an Object without [[Call]]) and
/// "function" (an Object with [[Call]]): `Presence::ObjectOr`, every object
/// kept and of the primitives `null` ("object") or none ("function"); every
/// other primitive type has its own result in the table.
/// `PERRY_FACTS_TYPEOF_OBJECT=0` turns it off. "symbol" (the mask of
/// `prim::SYMBOL`) is `TypeIs`; "bigint": `None`.
pub(super) fn typeof_local_mask<'e>(a: &'e Expr, b: &'e Expr) -> Option<(&'e Expr, Presence)> {
    use crate::model::prim;
    let ((Expr::TypeOf(o), Expr::String(s)) | (Expr::String(s), Expr::TypeOf(o))) = (a, b) else {
        return None;
    };
    if !matches!(o.as_ref(), Expr::LocalGet(_)) {
        return None;
    }
    let presence = match s.as_str() {
        "string" => Presence::TypeIs(prim::STR),
        "number" => Presence::TypeIs(prim::NUM),
        "boolean" => Presence::TypeIs(prim::BOOL),
        "undefined" => Presence::TypeIs(prim::UNDEF),
        "symbol" => Presence::TypeIs(prim::SYMBOL),
        "object" if typeof_object_on() => Presence::ObjectOr(prim::NULL),
        "function" if typeof_object_on() => Presence::ObjectOr(0),
        _ => return None,
    };
    Some((o.as_ref(), presence))
}

/// A clause body that never completes normally into the next clause: its
/// last statement leaves (the rule M1 test, `Stmt::Switch` in `walk`).
pub(super) fn case_leaves(c: &perry_hir::SwitchCase) -> bool {
    matches!(
        c.body.last(),
        Some(
            Stmt::Break
                | Stmt::Continue
                | Stmt::LabeledBreak(_)
                | Stmt::LabeledContinue(_)
                | Stmt::Return(_, _)
                | Stmt::Throw(_)
        )
    )
}

pub(super) fn host_of(e: &Expr, subst: &dyn Fn(u32) -> Option<Bound>, depth: u8) -> Option<u32> {
    match e {
        Expr::This if depth == 0 => Some(THIS_LOCAL),
        _ => match bound_of(e, subst)? {
            Bound::Local(id) => Some(id),
            _ => None,
        },
    }
}

pub(super) fn bound_of(e: &Expr, subst: &dyn Fn(u32) -> Option<Bound>) -> Option<Bound> {
    use crate::model::RangeOp;
    use perry_hir::BinaryOp;
    let pair = |op: RangeOp, a: &Expr, b: &Expr| -> Option<Bound> {
        let x = bound_of(a, subst)?;
        let y = bound_of(b, subst)?;
        (!matches!(x, Bound::Char(_)) && !matches!(y, Bound::Char(_)))
            .then(|| Bound::Op(op, std::rc::Rc::new((x, Some(y)))))
    };
    match e {
        Expr::Integer(v) => Some(Bound::Lit(*v as f64)),
        Expr::Number(v) => Some(Bound::Lit(*v)),
        Expr::String(s) => {
            let c = crate::model::range::char_literal(s);
            (!c.is_top()).then_some(Bound::Char(c.lo))
        }
        Expr::LocalGet(l) => subst(*l),
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(o) => match subst(*o)? {
                Bound::Local(x) => Some(Bound::Length(x)),
                _ => None,
            },
            _ => None,
        },
        Expr::Binary {
            op, left, right, ..
        } => {
            let op = match op {
                BinaryOp::Add => RangeOp::Add,
                BinaryOp::Sub => RangeOp::Sub,
                BinaryOp::Mul => RangeOp::Mul,
                BinaryOp::BitAnd => RangeOp::BitAnd,
                BinaryOp::BitOr => RangeOp::BitOr,
                BinaryOp::Shr => RangeOp::Shr,
                _ => return None,
            };
            pair(op, left, right)
        }
        Expr::MathMin(xs) | Expr::MathMax(xs) if xs.len() == 2 => {
            let op = if matches!(e, Expr::MathMin(_)) {
                RangeOp::Min
            } else {
                RangeOp::Max
            };
            pair(op, &xs[0], &xs[1])
        }
        Expr::MathAbs(x) => {
            let b = bound_of(x, subst)?;
            (!matches!(b, Bound::Char(_)))
                .then(|| Bound::Op(RangeOp::Abs, std::rc::Rc::new((b, None))))
        }
        _ => None,
    }
}

/// A function whose body is one `return <expr>` and whose parameters are
/// plain (no default, no rest, no destructuring capture).
pub(crate) fn predicate_of(f: &perry_hir::Function) -> Option<Predicate<'_>> {
    if f.is_async || f.is_generator || f.params.iter().any(|p| p.is_rest || p.default.is_some()) {
        return None;
    }
    match f.body.as_slice() {
        // A write in the expression would make a later read of a parameter
        // no longer the argument.
        [Stmt::Return(Some(e), _)]
            if !expr_has(e, &mut |x| {
                written_local(x).is_some() || matches!(x, Expr::Closure { .. })
            }) =>
        {
            Some((&f.params, e))
        }
        _ => None,
    }
}

/// Rule ASSERT-CALL: the leading guards of an asserting function `f`, each
/// `if (C) <throws>` (no `else`): the maximal prefix of its body of such
/// statements (box preallocations skipped). On every normal completion of
/// a call of `f` every one of them ran with `C` false: nothing before a
/// guard can complete the call (a guard's branch leaves by `throw` only,
/// ECMA-262 14.14.1; a throw completion propagates out of the call,
/// 10.2.1.4), and nothing before it writes a parameter, so a parameter
/// read in `C` is the argument (10.2.11). Not for an async function (its
/// throw rejects the promise it returns; the call completes normally) or a
/// generator (its body runs at `next()`), nor for a rest or defaulted
/// parameter (not the argument value).
pub(crate) fn asserts_of(f: &perry_hir::Function) -> Option<(&[perry_hir::Param], Vec<&Expr>)> {
    if f.is_async || f.is_generator || f.params.iter().any(|p| p.is_rest || p.default.is_some()) {
        return None;
    }
    let mut guards = Vec::new();
    for st in &f.body {
        match st {
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) => {}
            Stmt::If {
                condition,
                then_branch,
                else_branch: None,
            } if always_exits(then_branch)
                && throws_only(then_branch)
                && !expr_has(condition, &mut |x| {
                    written_local(x).is_some() || matches!(x, Expr::Closure { .. })
                }) =>
            {
                guards.push(condition)
            }
            _ => break,
        }
    }
    (!guards.is_empty()).then_some((f.params.as_slice(), guards))
}

type DiffGuard = (u32, Bound, u32, usize);

/// Rule ALIAS-GUARD: the `(v, x)` pairs of the statements `let v = x` (`x`
/// a local) in the run right before the early-exit guard `ss[i]` of such
/// lets and early-exit guards (no `else`) whose tests write nothing; empty
/// when the test of `ss[i]` writes. Where `ss[i]`'s test runs, `v` holds
/// the value `x` holds: the let copied it (ECMA-262 14.3.1.2), and nothing
/// between writes either (a let of a local read, a test without a write,
/// a branch that always leaves and so never reaches here). So what the
/// test implies of `v` it implies of `x`.
///
/// "Nothing between writes either" is of the text of the run only where
/// no other code can write the binding. A test may call (a function, a
/// getter, a `valueOf`/`toString`, a Proxy trap) or suspend (`await`,
/// `yield`), and the code that runs then may write `v` through a closure
/// (9.1.1.1.5 SetMutableBinding): the test then reads the written value,
/// which `x` never held. So a pair is taken only for a `v` no code but the
/// run's own text can write: a `const` (its initialization is its one
/// write, 14.3.1.2 / 9.1.1.1.4; a read before it throws), or a binding
/// `own` holds of (the body's narrowing scope, `scope_locals`: no closure
/// writes it and no hoisted box holds it). `x` is under the same condition
/// where the fact is applied (`Gen::narrow_guard_facts`: outside the scope
/// it is a cell, and no cell is narrowed through a copy). Each pair of a
/// chain (`let v = x; let w = v`) is judged alone. A `var` declarator
/// stores into the binding that exists (14.3.2.1: `var v = x; var v = y`
/// leaves `v` holding `y`'s value; `var v = x; var x = z` rewrites `x`),
/// so a pair is not taken when a statement of the run nearer the guard
/// declares its `v` or its `x` again. The inliner binds a
/// parameter so: `validateString(path)` becomes `let value = path; if
/// (typeof value !== "string") throw ..`.
/// `PERRY_FACTS_SABOTAGE=aliaswrite` takes every pair (`own` always true).
///
/// Rule R-DIFF-CLIP, the second list: the `(v, d, x)` of the statements
/// `let v = d - x` of the same run (`d` a Number literal or a local other
/// than `x`). Where the test runs `v` holds the difference of the values
/// `d` and `x` held at the let, and `x` still holds its value, when no
/// statement of the run after that let declares `v`, `x` or `d` again (a
/// `var` declarator stores into the existing binding) and no closure
/// writes `v` or `x` (`Gen::narrow_guard_skip` checks both as scope
/// locals where the alias is used; `d` it reads off the whole local
/// otherwise). The subtraction itself writes nothing: an operand whose
/// conversion could run code has no interval, and then nothing is
/// clipped. `run_sabotage` (`PERRY_FACTS_SABOTAGE=diffclip-run`): the
/// differences are collected across every statement before the guard.
/// The fourth member is the let's index in `ss`.
pub(crate) fn guard_aliases(
    ss: &[Stmt],
    i: usize,
    own: &dyn Fn(u32) -> bool,
    run_sabotage: bool,
) -> (Vec<(u32, u32)>, Vec<DiffGuard>) {
    let writes = |c: &Expr| {
        expr_has(c, &mut |x| {
            written_local(x).is_some() || matches!(x, Expr::Closure { .. })
        })
    };
    let mut out = Vec::new();
    let mut diffs = Vec::new();
    let Some(Stmt::If { condition, .. }) = ss.get(i) else {
        return (out, diffs);
    };
    if writes(condition) {
        return (out, diffs);
    }
    // The locals the statements already seen (nearer the guard) declare.
    let mut later: Vec<u32> = Vec::new();
    let mut run = true;
    for (j, st) in ss[..i].iter().enumerate().rev() {
        match st {
            Stmt::Let {
                id,
                mutable,
                init: Some(Expr::LocalGet(x)),
                ..
            } if run => {
                if (!*mutable || own(*id)) && !later.contains(id) && !later.contains(x) {
                    out.push((*id, *x))
                }
                later.push(*id);
            }
            Stmt::Let {
                id,
                init:
                    Some(Expr::Binary {
                        op: perry_hir::BinaryOp::Sub,
                        left,
                        right,
                        ..
                    }),
                ..
            } if diff_clip_on() => {
                let d = match left.as_ref() {
                    Expr::Integer(v) => Some(Bound::Lit(*v as f64)),
                    Expr::Number(v) => Some(Bound::Lit(*v)),
                    Expr::LocalGet(l) => Some(Bound::Local(*l)),
                    _ => None,
                };
                let (Some(d), Expr::LocalGet(x)) = (d, right.as_ref()) else {
                    if run_sabotage {
                        continue;
                    }
                    break;
                };
                let again = |l: &u32| later.contains(l) && !run_sabotage;
                let d_again = matches!(&d, Bound::Local(l) if again(l) || l == x || l == id);
                if !(again(id) || again(x) || d_again || id == x) {
                    diffs.push((*id, d, *x, j));
                }
                later.push(*id);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch: None,
            } if always_exits(then_branch) && !writes(condition) => {}
            _ if run_sabotage => run = false,
            _ => break,
        }
    }
    (out, diffs)
}

/// Statements that leave, when they leave, only by `throw`: no `return`,
/// `break`, `continue` or `try` (which could turn the throw into a normal
/// completion) among them.
pub(super) fn throws_only(ss: &[Stmt]) -> bool {
    ss.iter().all(|st| match st {
        Stmt::Expr(_) | Stmt::Let { .. } | Stmt::Throw(_) => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => throws_only(then_branch) && else_branch.as_deref().is_none_or(throws_only),
        _ => false,
    })
}

/// How a statement leaves for a local `x` (rule DA, `Gen::def_assign_begin`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Da {
    /// Every way out of it that lands at the statement after it has written
    /// `x`, and it may land there.
    Assigns,
    /// It never lands at the statement after it: `return`, `throw`, an
    /// unlabeled `continue`, or (outside the `switch` being judged) an
    /// unlabeled `break`; they land past the statement list.
    Exits,
    /// It may complete normally without writing `x`.
    Through,
    /// It may land after the judged statement without writing `x` (a
    /// `break` of the judged `switch`, any labeled jump).
    Escape,
}

/// `ss` in order: the first statement that does not complete normally
/// without writing `x` decides. `sw`: inside a clause of the judged
/// `switch`, where an unlabeled `break` lands after it.
pub(super) fn da_list(ss: &[Stmt], x: u32, sw: bool) -> Da {
    for s in ss {
        match da_stmt(s, x, sw) {
            Da::Through => {}
            d => return d,
        }
    }
    Da::Through
}

pub(super) fn da_stmt(s: &Stmt, x: u32, sw: bool) -> Da {
    match s {
        Stmt::Expr(Expr::LocalSet(l, _)) if *l == x => Da::Assigns,
        Stmt::Return(_, _) | Stmt::Throw(_) | Stmt::Continue => Da::Exits,
        Stmt::Break if sw => Da::Escape,
        Stmt::Break => Da::Exits,
        Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => Da::Escape,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            let a = da_list(then_branch, x, sw);
            let b = else_branch
                .as_deref()
                .map_or(Da::Through, |e| da_list(e, x, sw));
            match (a, b) {
                (Da::Escape, _) | (_, Da::Escape) => Da::Escape,
                (Da::Exits, Da::Exits) => Da::Exits,
                (Da::Assigns | Da::Exits, Da::Assigns | Da::Exits) => Da::Assigns,
                _ => Da::Through,
            }
        }
        Stmt::Switch { cases, .. } => da_switch(cases, x),
        // Any other statement is not followed inside: it may complete
        // without writing `x`, and it escapes when a jump in it may land
        // after the judged statement.
        _ => {
            let one = std::slice::from_ref(s);
            if !jumps_leave(one) || (sw && breaks_out(one)) {
                Da::Escape
            } else {
                Da::Through
            }
        }
    }
}

/// A `switch` (ECMA-262 14.12.4): with a `default` clause every run enters
/// some clause and runs the clauses from it on until a `break` (which lands
/// after the `switch`) or an abrupt completion. Each entry decides like a
/// statement list over the bodies from its clause on.
pub(super) fn da_switch(cases: &[perry_hir::SwitchCase], x: u32) -> Da {
    if !cases.iter().all(|c| jumps_leave(&c.body)) {
        return Da::Escape;
    }
    if !cases.iter().any(|c| c.test.is_none()) {
        return Da::Through;
    }
    let mut all_exit = true;
    for i in 0..cases.len() {
        let mut d = Da::Through;
        for s in cases[i..].iter().flat_map(|c| c.body.iter()) {
            d = da_stmt(s, x, true);
            if d != Da::Through {
                break;
            }
        }
        match d {
            Da::Assigns => all_exit = false,
            Da::Exits => {}
            // A `break` of this switch, or falling off its end.
            _ => return Da::Through,
        }
    }
    if all_exit { Da::Exits } else { Da::Assigns }
}

/// Rule DA-G: an `if` one arm of which writes `x` on every normal
/// completion (`Da::Assigns`) while the other (or the missing `else`)
/// may complete normally without writing it (`Da::Through`), and whose
/// test does not write `x`. The arm that may leave `x` unwritten runs only
/// when the test has the outcome that selects it (ECMA-262 14.6.2: `if`
/// evaluates the test once, ToBoolean, and runs the arm it selects), so
/// on that path `x` after the `if` holds what the test leaves it (the
/// guard's narrowing, `narrow_guard`) or a write in that arm. `Some(p)`:
/// the outcome `p` of the test that selects the arm that may not write.
pub(super) fn da_half(s: &Stmt, x: u32, writes_reach: impl Fn(&[Stmt]) -> bool) -> Option<bool> {
    let Stmt::If {
        condition,
        then_branch,
        else_branch,
    } = s
    else {
        return None;
    };
    if expr_has(condition, &mut |e| writes(e, x)) {
        return None;
    }
    let a = da_list(then_branch, x, false);
    let b = else_branch
        .as_deref()
        .map_or(Da::Through, |e| da_list(e, x, false));
    // The writing arm must reach the statement after the `if`: an arm that
    // always leaves (`x = e; continue;`) is rule DA's vacuous case, and its
    // writes do not reach the reads after the `if` ("Writes on a leaving
    // path"; the early-exit guard after the `if` narrows those reads).
    // `may_complete` counts a `break` or `continue` as reaching the end (a
    // function body's view); an arm that ends in one still leaves the `if`
    // (`always_exits`).
    // Its writes must also reach those reads by the leaving-write rule
    // (`Gen::branch_writes_reach_after`, `writes_reach`): the collector
    // stands for the reads after the `if`, so it takes the arm's writes
    // only where that rule lets them reach those reads.
    let reaches = |ss: &[Stmt]| may_complete(ss) && !always_exits(ss) && writes_reach(ss);
    match (a, b) {
        (Da::Assigns, Da::Through) if reaches(then_branch) => Some(false),
        (Da::Through, Da::Assigns) if else_branch.as_deref().is_some_and(reaches) => Some(true),
        _ => None,
    }
}

/// Rule R-SUM-GUARD, rule DA-G for a cell `x` (module docs of `narrow`): `s`
/// is `if (test) { ..; x = v; }` with no `else`, `test` a cell test of `x`
/// that does not write it, the arm's last statement the write `x = v;`, and
/// every write of `x` in `s` a statement `x = e;` of the arm's own list (so
/// the text order of the arm's writes is their run order, and the last one
/// is the last step of every normal completion of the arm).
pub(super) fn cell_half(s: &Stmt, x: u32) -> bool {
    let Stmt::If {
        condition,
        then_branch,
        else_branch: None,
    } = s
    else {
        return false;
    };
    let own = |st: &Stmt| matches!(st, Stmt::Expr(Expr::LocalSet(l, v)) if *l == x && !expr_has(v, &mut |e| writes(e, x)));
    if super::cell_test(condition, true) != Some(x)
        || expr_has(condition, &mut |e| writes(e, x))
        || !then_branch.last().is_some_and(own)
    {
        return false;
    }
    let mut all = 0usize;
    stmt_has(s, &mut |e| {
        if writes(e, x) {
            all += 1;
        }
        false
    });
    all == then_branch.iter().filter(|st| own(st)).count()
}

impl<'a> Gen<'a> {
    /// Rule DA (definite assignment). ECMA-262 14.2.2: the statement after
    /// `s` in a statement list runs only when `s` completes normally (14.6
    /// `if`, 14.12 `switch`); an arm that completes abruptly (14.14 `throw`,
    /// `return`, a `break`/`continue` that lands past the list) never
    /// reaches it. When every normal completion of the `if`/`switch` `s`
    /// has run a write `x = e` of a local of the body being walked that no
    /// other code can write (`scope_locals`), a read of `x` after `s`, until
    /// the next write, holds a value one of the writes in `s` produced, and
    /// never the value `x` held before `s` (a `let x;` declaration's
    /// `undefined`, 14.3.1). Before `s` is walked: one collector node per
    /// such local, which every write of it in `s` reaches
    /// (`narrowed_write`); `def_assign_end` makes it the version after `s`.
    /// Whether the local's own node holds the earlier values is unchanged.
    pub(crate) fn def_assign_begin(&mut self, fx: &Fx, s: &Stmt) -> usize {
        if !matches!(s, Stmt::If { .. } | Stmt::Switch { .. }) {
            return 0;
        }
        if !self.narrow_scope_covers(fx.f) {
            return 0;
        }
        let Some((_, scope)) = self.narrow_scope.as_ref() else {
            return 0;
        };
        let mut ids: Vec<u32> = Vec::new();
        stmt_has(s, &mut |e| {
            if let Expr::LocalSet(l, _) = e
                && scope.contains(l)
                && !ids.contains(l)
            {
                ids.push(*l);
            }
            false
        });
        // Rule DA-G (`da_half`): an `if` that writes `x` on one arm only,
        // its other arm narrowed by the test's outcome.
        ids.retain(|&x| {
            da_stmt(s, x, false) == Da::Assigns
                || da_half(s, x, |b| self.branch_writes_reach_after(b)).is_some()
        });
        // Rule R-SUM-GUARD: the cell the `if`'s test guards (`cell_half`).
        if self.sum_guard_on
            && let Stmt::If { condition, .. } = s
            && let Some(x) = super::cell_test(condition, true)
            && self
                .narrow_cells
                .as_ref()
                .is_some_and(|(cf, cs)| *cf == fx.f && cs.contains(&x))
            && cell_half(s, x)
            && da_half(s, x, |b| self.branch_writes_reach_after(b)) == Some(false)
        {
            ids.push(x);
        }
        // Rule WEB: the web of the statement's writes of each local.
        for &x in &ids {
            let mut sites = Vec::new();
            stmt_has(s, &mut |e| {
                if matches!(e, Expr::LocalSet(l, _) if *l == x) {
                    sites.push(crate::r#gen::webs::Site::expr(e));
                }
                false
            });
            let mut web = None;
            for (i, site) in sites.into_iter().enumerate() {
                let w = self.def_web(fx.module, site, x);
                web = if i == 0 || web == w { w } else { None };
                if web.is_none() {
                    break;
                }
            }
            self.def_collect_web.push(web);
        }
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        for &x in &ids {
            let c = self.tmp("defassign");
            self.zs_carrier(c);
            self.def_collect.push((fx.module, x, fx.f, c));
        }
        self.m.cur_fn = prev;
        ids.len()
    }

    /// After `s` (`def_assign_begin` pushed `k`): each collector becomes
    /// the start of a version of its local for the rest of the list, as an
    /// assignment's (`narrow_assigned`). How many it pushed.
    ///
    /// Rule DA-G (`da_half`): the collector of a local the `if` writes on
    /// one arm only also holds what a read of it sees under the outcome of
    /// the test that selects the other arm (`narrow_guard`): the value the
    /// local held before the `if`, less what that outcome excludes, which
    /// is what it holds when that arm completes without writing it. A write
    /// in that arm reaches the collector itself (`narrowed_write`).
    pub(crate) fn def_assign_end(&mut self, fx: &Fx, s: &Stmt, k: usize) -> usize {
        let at = self.def_collect.len() - k;
        let done: Vec<_> = self.def_collect.drain(at..).collect();
        let done_webs: Vec<Option<u32>> = self.def_collect_web.drain(at..).collect();
        if let Stmt::If { condition, .. } = s {
            for (&(mi, id, f, start), &web) in done.iter().zip(&done_webs) {
                if da_stmt(s, id, false) == Da::Assigns {
                    continue;
                }
                let Some(positive) = da_half(s, id, |b| self.branch_writes_reach_after(b)) else {
                    continue;
                };
                let g = self.narrow_guard(fx, condition, positive);
                let prev = std::mem::replace(&mut self.m.cur_fn, f);
                // Rule WEB: the value the other arm keeps reaches the reads
                // the statement's writes reach, so it is of their web.
                let src = self.web_read(mi, id, web);
                self.m.edge(src, start);
                self.m.cur_fn = prev;
                self.narrow_pop(g);
            }
        }
        let cells: Vec<u32> = done
            .iter()
            .map(|d| d.1)
            .filter(|id| {
                !self
                    .narrow_scope
                    .as_ref()
                    .is_some_and(|(_, ls)| ls.contains(id))
            })
            .collect();
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        for (&(mi, id, f, start), &web) in done.iter().zip(&done_webs) {
            let end = self.tmp("defassign-end");
            self.zs_carrier(end);
            self.m.edge(start, end);
            let i = self.local(mi, id);
            self.named_reads(i, &[start, end]);
            self.narrow.push(Narrow {
                mi,
                id,
                f,
                start,
                end,
                written: false,
                in_update: false,
                stepped: false,
                jumps: self.jumps,
                tries: self.tries,
                below_length: None,
                below_local: None,
                assigned: true,
                head: NO_NODE,
                web,
                // Rule R-SUM-GUARD: a cell's version ends at the first
                // interleaving point.
                cell: cells.contains(&id),
                dead: false,
            });
        }
        self.m.cur_fn = prev;
        done.len()
    }
}
