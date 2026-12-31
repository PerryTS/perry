//! Fold reads of module-level `const` literals into the literal — run by the
//! driver on every module AFTER the whole transform phase, immediately before
//! code generation.
//!
//! `export const COMPONENT_ID_MAX = 1023;` lowers to a `Stmt::Let { mutable:
//! false, init: Some(Integer(1023)) }` in `module.init`, and every function in
//! the module reads it as a plain `LocalGet` of that module-scope id. Such a
//! read is opaque to the typed-ABI clone rules: `isComponentId(id)`, whose
//! body is `id >= 1 && id <= COMPONENT_ID_MAX`, was refused its `i1` clone
//! (`ReturnExprNotTypedI1Safe`), so every call ran the boxed body — a module
//! global load and the full dynamic tag-coercion compare on both operands —
//! instead of a guard and two `fcmp`s. With the literal in place of the read,
//! the body is straight-line typed and the clone is admitted.
//!
//! Why this is NOT a pipeline pass: the cross-module inliner admits only
//! bodies whose locals are their own, and the folded predicates qualify. Run
//! inside the pipeline, the fold made them harvestable, they consumed the
//! caller's inline budget, and a hot `world.set` lost `resolveSetOperation`
//! (a 43% regression); with a larger budget the inlined bodies still did the
//! dynamic compare on the untyped call-site value, a wash. Run after every
//! module has been transformed (harvests already taken from the unfolded
//! bodies), the fold changes no inlining decision and only what codegen sees.
//!
//! Admission: a top-level `module.init` `let` that is immutable, whose
//! initializer is a number, integer, string, boolean, `null` or `undefined`
//! literal (R-FOLD-NULL: `x === NO_TASK` over `const NO_TASK = null` then
//! compares against the literal), and that no
//! `LocalSet` / `Update` in the module writes (a `const` cannot be, but the
//! scan is cheap and keeps the pass honest against synthesized bindings).
//! Reads are folded in every function, method, accessor and constructor
//! body, in closure bodies (the id is then dropped from the closure's capture
//! lists — the value it would have captured is the literal), and in
//! `module.init` statements AFTER the declaration. Reads before the
//! declaration are left alone: they are in the temporal dead zone and must
//! keep throwing.
use std::collections::{HashMap, HashSet};

use perry_hir::types::LocalId;
use perry_hir::walker::walk_expr_children_mut;
use perry_hir::{Expr, Function, Module, Stmt};

use crate::closure_local_inline::{for_each_expr_in_stmt_mut, nested_stmt_lists};

mod imports;
pub use imports::{fold_imported_consts, importable_bindings, literal_exports};

pub fn run(module: &mut Module) {
    fold_module_consts(module);
    crate::immutable_numeric_arrays::run(module);
    // Phase 2 runs unconditionally — see `rewrite_literal_index_gets`.
    rewrite_literal_index_gets(module);
}

fn fold_module_consts(module: &mut Module) {
    fold_string_initializers(module);
    if number_initializers_from_env(std::env::var("PERRY_CONST_ARITH").ok().as_deref()) {
        fold_number_initializers(module);
    }
    let mut consts: HashMap<LocalId, Expr> = HashMap::new();
    let mut decl_index: HashMap<LocalId, usize> = HashMap::new();
    for (index, stmt) in module.init.iter().enumerate() {
        if let Stmt::Let {
            id,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
            && is_foldable_literal(init)
        {
            consts.insert(*id, init.clone());
            decl_index.insert(*id, index);
        }
    }
    if consts.is_empty() {
        return;
    }
    // Anything written anywhere in the module is not a constant.
    let mut written: HashSet<LocalId> = HashSet::new();
    for_each_function(module, &mut |f| {
        collect_written_in_stmts(&f.body, &mut written)
    });
    collect_written_in_stmts(&module.init, &mut written);
    for id in written {
        consts.remove(&id);
        decl_index.remove(&id);
    }
    if consts.is_empty() {
        return;
    }
    for_each_function(module, &mut |f| fold_stmts(&mut f.body, &consts));
    // `module.init`: only statements after each declaration.
    for (index, stmt) in module.init.iter_mut().enumerate() {
        let visible: HashMap<LocalId, Expr> = consts
            .iter()
            .filter(|(id, _)| decl_index.get(*id).is_some_and(|d| *d < index))
            .map(|(id, lit)| (*id, lit.clone()))
            .collect();
        if visible.is_empty() {
            continue;
        }
        fold_stmt(stmt, &visible);
    }
}

/// A top-level `const` whose initializer concatenates strings the module
/// already knows — literals and earlier immutable string `const`s, joined by
/// `+` or a template literal (`const args = \`${TypeId}/args\``, effect's
/// `internal/core.js`) — binds that string. Its initializer becomes the
/// literal, so the binding is an image literal like any `const K = "…"`: a
/// program atom at birth, whose keyed reads, writes and calls find the atom
/// from its flag instead of hashing a run-time-built string, and which the
/// phases below fold into the module's own reads.
///
/// Only bindings declared EARLIER in `module.init` are known (a later one is
/// in its temporal dead zone when this initializer runs and must keep
/// throwing), and only bindings nothing in the module writes. A template
/// substitution of a string is that string (ToString), and `+` of two strings
/// is their concatenation, so the folded value is the value the initializer
/// computes; reading a `const` string has no effect to preserve.
fn fold_string_initializers(module: &mut Module) {
    let mut written: HashSet<LocalId> = HashSet::new();
    for_each_function(module, &mut |f| {
        collect_written_in_stmts(&f.body, &mut written)
    });
    collect_written_in_stmts(&module.init, &mut written);
    let mut known: HashMap<LocalId, String> = HashMap::new();
    for stmt in module.init.iter_mut() {
        let Stmt::Let {
            id,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
        else {
            continue;
        };
        if written.contains(id) {
            continue;
        }
        if let Expr::String(_) = init {
            if let Some(text) = known_string(init, &known) {
                known.insert(*id, text);
            }
            continue;
        }
        if !is_string_concat(init) {
            continue;
        }
        if let Some(text) = known_string(init, &known) {
            *init = Expr::String(text.clone());
            known.insert(*id, text);
        }
    }
}

/// `+` or a template literal (HIR lowers one to a `+` chain over
/// `TemplateStringCoerce` substitutions), as opposed to a bare binding read.
fn is_string_concat(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::TemplateStringCoerce(_)
            | Expr::Binary {
                op: perry_hir::BinaryOp::Add,
                ..
            }
    )
}

/// The string `expr` evaluates to when it is built only from string
/// literals and `known` bindings.
fn known_string(expr: &Expr, known: &HashMap<LocalId, String>) -> Option<String> {
    match expr {
        // A path below the run-time install root is known only then.
        Expr::String(text) if perry_hir::source_remap::is_install_relative(text) => None,
        Expr::String(text) => Some(text.clone()),
        Expr::LocalGet(id) => known.get(id).cloned(),
        // A TDZ-checked read of a binding declared earlier: the check passes.
        Expr::Sequence(parts)
            if parts.len() == 2
                && perry_hir::tdz_check::checked_binding(&parts[0]).is_some()
                && matches!(&parts[1], Expr::LocalGet(id)
                    if perry_hir::tdz_check::checked_binding(&parts[0]) == Some(*id)) =>
        {
            known_string(&parts[1], known)
        }
        Expr::TemplateStringCoerce(inner) => known_string(inner, known),
        Expr::Binary {
            op: perry_hir::BinaryOp::Add,
            left,
            right,
            ..
        } => {
            let mut text = known_string(left, known)?;
            text.push_str(&known_string(right, known)?);
            Some(text)
        }
        _ => None,
    }
}

/// `PERRY_CONST_ARITH=0`: a `const` over number constants keeps its
/// arithmetic (A/B arm).
fn number_initializers_from_env(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "off" | "false"))
}

/// The number half of [`fold_string_initializers`]: `const CAP = (WORDS - 6)
/// / 2` binds a number the module already knows, so the initializer becomes
/// that literal and every read of `CAP` folds like one of `WORDS`. The rules
/// for which bindings are known are the same.
fn fold_number_initializers(module: &mut Module) {
    let mut written: HashSet<LocalId> = HashSet::new();
    for_each_function(module, &mut |f| {
        collect_written_in_stmts(&f.body, &mut written)
    });
    collect_written_in_stmts(&module.init, &mut written);
    let mut known: HashMap<LocalId, f64> = HashMap::new();
    for stmt in module.init.iter_mut() {
        let Stmt::Let {
            id,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
        else {
            continue;
        };
        if written.contains(id) {
            continue;
        }
        let Some(value) = known_number(init, &known) else {
            continue;
        };
        if matches!(init, Expr::Binary { .. } | Expr::Unary { .. }) {
            // NaN and the infinities stay computed: they have no literal.
            if !value.is_finite() {
                continue;
            }
            *init = number_literal(value);
        }
        known.insert(*id, value);
    }
}

/// `value` as the literal the lowering of source text makes of it.
fn number_literal(value: f64) -> Expr {
    const SAFE: f64 = 9_007_199_254_740_991.0;
    let whole = value.trunc() == value && value.abs() <= SAFE;
    if whole && !(value == 0.0 && value.is_sign_negative()) {
        Expr::Integer(value as i64)
    } else {
        Expr::Number(value)
    }
}

/// The Number `expr` evaluates to when it is arithmetic over number literals
/// and `known` bindings. `+ - * /` round as the double operations they are;
/// `%` is `fmod`; the bitwise operators work on ToInt32 / ToUint32. `**` is
/// left out: its rounding is the runtime's.
fn known_number(expr: &Expr, known: &HashMap<LocalId, f64>) -> Option<f64> {
    use perry_hir::{BinaryOp, UnaryOp};
    match expr {
        Expr::Unary { op, operand, .. } => {
            let value = known_number(operand, known)?;
            match op {
                UnaryOp::Neg => Some(-value),
                UnaryOp::Pos => Some(value),
                UnaryOp::BitNot => Some(f64::from(!to_int32(value))),
                _ => None,
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let (l, r) = (known_number(left, known)?, known_number(right, known)?);
            let count = to_int32(r) as u32 & 31;
            Some(match op {
                BinaryOp::Add => l + r,
                BinaryOp::Sub => l - r,
                BinaryOp::Mul => l * r,
                BinaryOp::Div => l / r,
                BinaryOp::Mod => l % r,
                BinaryOp::BitAnd => f64::from(to_int32(l) & to_int32(r)),
                BinaryOp::BitOr => f64::from(to_int32(l) | to_int32(r)),
                BinaryOp::BitXor => f64::from(to_int32(l) ^ to_int32(r)),
                BinaryOp::Shl => f64::from(to_int32(l).wrapping_shl(count)),
                BinaryOp::Shr => f64::from(to_int32(l) >> count),
                BinaryOp::UShr => f64::from((to_int32(l) as u32) >> count),
                _ => return None,
            })
        }
        leaf => number_leaf(leaf, known),
    }
}

fn number_leaf(expr: &Expr, known: &HashMap<LocalId, f64>) -> Option<f64> {
    match expr {
        Expr::Integer(n) => {
            let value = *n as f64;
            (value as i64 == *n).then_some(value)
        }
        Expr::Number(n) => Some(*n),
        Expr::LocalGet(id) => known.get(id).copied(),
        // A TDZ-checked read of a binding declared earlier: the check passes.
        Expr::Sequence(parts) if parts.len() == 2 => {
            let id = perry_hir::tdz_check::checked_binding(&parts[0])?;
            if !matches!(&parts[1],Expr::LocalGet(read) if *read==id) {
                return None;
            }
            known.get(&id).copied()
        }
        _ => None,
    }
}

/// ECMAScript ToInt32 of a Number.
fn to_int32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32 as i32
}

fn is_foldable_literal(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Integer(_)
            | Expr::Number(_)
            | Expr::String(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Undefined
    )
}

fn for_each_function(module: &mut Module, f: &mut dyn FnMut(&mut Function)) {
    for function in &mut module.functions {
        f(function);
    }
    for class in &mut module.classes {
        if let Some(ctor) = &mut class.constructor {
            f(ctor);
        }
        for m in class
            .methods
            .iter_mut()
            .chain(class.static_methods.iter_mut())
        {
            f(m);
        }
        for (_, g) in &mut class.getters {
            f(g);
        }
        for (_, s) in &mut class.setters {
            f(s);
        }
        for cm in &mut class.computed_members {
            f(&mut cm.function);
        }
    }
}

fn collect_written_in_stmts(stmts: &[Stmt], written: &mut HashSet<LocalId>) {
    fn visit(expr: &Expr, written: &mut HashSet<LocalId>) {
        match expr {
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
                written.insert(*id);
            }
            _ => {}
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| visit(child, written));
    }
    for stmt in stmts {
        walk_stmt_exprs(stmt, &mut |expr| visit(expr, written));
    }
}

fn walk_stmt_exprs(stmt: &Stmt, f: &mut dyn FnMut(&Expr)) {
    perry_hir::walker::stmt_any_expr(stmt, &mut |expr| {
        f(expr);
        false
    });
}

fn fold_stmts(stmts: &mut [Stmt], consts: &HashMap<LocalId, Expr>) {
    for stmt in stmts.iter_mut() {
        fold_stmt(stmt, consts);
    }
}

fn fold_stmt(stmt: &mut Stmt, consts: &HashMap<LocalId, Expr>) {
    for inner in nested_stmt_lists(stmt) {
        fold_stmts(inner, consts);
    }
    for_each_expr_in_stmt_mut(stmt, &mut |e| fold_expr(e, consts));
}

fn fold_expr(expr: &mut Expr, consts: &HashMap<LocalId, Expr>) {
    // #11826: a TDZ check's binding operand tests the binding's slot, which
    // still holds the dead-zone sentinel when the check matters; folding it
    // to the literal the declarator installs later would make the check pass.
    if perry_hir::tdz_check::for_each_check_value_mut(expr, &mut |value| fold_expr(value, consts)) {
        return;
    }
    if let Expr::LocalGet(id) = expr
        && let Some(lit) = consts.get(id)
    {
        *expr = lit.clone();
        return;
    }
    if let Expr::Closure {
        body,
        captures,
        mutable_captures,
        ..
    } = expr
    {
        captures.retain(|id| !consts.contains_key(id));
        mutable_captures.retain(|id| !consts.contains_key(id));
        fold_stmts(body, consts);
    }
    walk_expr_children_mut(expr, &mut |child| fold_expr(child, consts));
}

/// Phase 2 (#10761) — rewrite `o[<string literal>]` into `o.<name>`.
///
/// This is the SAME rewrite the AST→HIR member lowering already applies to a
/// literal key written in source (`lower/expr_member/member_tail.rs`, the
/// issue #529 fold), re-applied here because phase 1 above — and the inliner
/// before it — *create* `IndexGet { _, String(_) }` nodes AFTER that matcher
/// has run, and nothing re-ran it.
///
/// The gap is worth 7.3x. A hoisted `const K = "a"` is folded to its literal
/// by phase 1, but the enclosing node stays an `IndexGet`, and codegen's
/// `IndexGet` arm for a static string key
/// (`expr/index_get.rs`, the `Expr::String(literal)` branch) calls
/// `js_typed_feedback_object_get_field_by_name_f64` — a full by-name runtime
/// resolution per read: UTF-8-validate the key, hash it for the accessor
/// Bloom summary, classify the receiver, then scan the shape's key array.
/// Measured on `O[K] + O[J]` over `{a:1,b:2,c:3}`: **618 instructions per
/// read**, against **24** for the identical read spelled `O.a`, which reaches
/// the per-site monomorphic inline cache in
/// `expr/property_get/generic_dispatch.rs`. `O["a"]` written in source is
/// already 24 — only the spelling that goes through a binding was stranded.
///
/// Numeric-index strings are excluded, exactly as the source-level fold
/// excludes them: `arr["0"]` keeps `IndexGet` semantics (string-coerced
/// element access on an array), and that is the disambiguator the spec itself
/// uses between indexed and named properties.
///
/// Everything else about the read is unchanged, because the produced node is
/// bit-identical to the one `o["name"]` produces in source: the same
/// `PropertyGet`, the same receiver expression, the same key string. There is
/// no new fast path here and no new guard — the rewrite moves a read onto a
/// lowering the whole test suite already exercises.
fn rewrite_literal_index_gets(module: &mut Module) {
    for_each_function(module, &mut |f| {
        let consts = local_string_consts(&f.body);
        rewrite_stmts(&mut f.body, &consts, &HashSet::new());
    });
    let consts = init_string_consts(module);
    rewrite_stmts(&mut module.init, &consts, &HashSet::new());
}

/// The `local_string_consts` of `module.init`: a `const K = "<literal>"` in a
/// block, loop or branch of the module's top level (`{ const K = "c"; o[K] =
/// v }`) is the literal exactly as one in a function body is, under the same
/// visibility rule. A top-level one is a module const that phase 1 already
/// substituted; it is a candidate here too, which changes nothing. Hoisted
/// function bodies may name a module-init binding, so a write anywhere in
/// the module removes the candidate.
fn init_string_consts(module: &mut Module) -> HashMap<LocalId, String> {
    let mut consts = HashMap::new();
    collect_local_string_consts(&module.init, &mut consts);
    if consts.is_empty() {
        return consts;
    }
    let mut written = HashSet::new();
    collect_written_deep(&module.init, &mut written);
    for_each_function(module, &mut |f| collect_written_deep(&f.body, &mut written));
    consts.retain(|id, _| !written.contains(id));
    consts
}

/// A function-local `const K = "<literal>"` used as a key: `o[K]`.
///
/// Phase 1 substitutes MODULE consts only, so the same read spelled with a
/// binding declared inside the function (`function f() { const K = "c"; …
/// o[K] … }`) stayed an `IndexGet` on a `LocalGet` and resolved the key by
/// name at runtime on every read — 834 instructions against 9 for `o.c`
/// (#10753). The binding IS the literal: it is immutable, its initializer is
/// a string literal, and nothing in the function writes it. So the key
/// position is rewritten exactly as phase 2 rewrites a literal key, and the
/// read lands on the `PropertyGet` lowering `o["c"]` and `o.c` share.
///
/// Only the key position is rewritten; every other read of the binding stays
/// a read, so the function's typing, captures and closure layout are what they
/// were. A read is rewritten only where the declaration has already run: in a
/// statement AFTER the `Let` in the same list, or anywhere nested inside such
/// a statement (blocks, closures created there). A read before it is in the
/// temporal dead zone and must keep throwing, so it keeps its `LocalGet`.
///
/// The map is `id -> literal` for every candidate in the function; whether a
/// given read may use it is decided by the `visible` set the walk carries.
fn local_string_consts(body: &[Stmt]) -> HashMap<LocalId, String> {
    let mut consts = HashMap::new();
    collect_local_string_consts(body, &mut consts);
    if consts.is_empty() {
        return consts;
    }
    let mut written = HashSet::new();
    collect_written_deep(body, &mut written);
    consts.retain(|id, _| !written.contains(id));
    consts
}

fn collect_local_string_consts(stmts: &[Stmt], out: &mut HashMap<LocalId, String>) {
    fn visit_expr(expr: &Expr, out: &mut HashMap<LocalId, String>) {
        if let Expr::Closure { body, .. } = expr {
            collect_local_string_consts(body, out);
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| visit_expr(child, out));
    }
    // `walk_stmt_exprs` already reaches every expression of the statements
    // nested in `stmt`, so the nested statement lists are only searched for
    // their `Let`s. Re-walking them through this function instead visited each
    // expression once per enclosing statement list — quadratic in the nesting
    // depth, which a minified bundle's `else if` chains make hundreds deep.
    fn collect_lets(stmt: &Stmt, out: &mut HashMap<LocalId, String>) {
        if let Stmt::Let {
            id,
            mutable: false,
            init: Some(Expr::String(lit)),
            ..
        } = stmt
        {
            out.insert(*id, lit.clone());
        }
        for inner in nested_stmt_lists_shared(stmt) {
            for stmt in inner {
                collect_lets(stmt, out);
            }
        }
    }
    for stmt in stmts {
        collect_lets(stmt, out);
        walk_stmt_exprs(stmt, &mut |expr| visit_expr(expr, out));
    }
}

/// Every local written anywhere in `stmts`, closure bodies included (a write
/// from a closure makes the binding non-constant just as a direct one does).
fn collect_written_deep(stmts: &[Stmt], written: &mut HashSet<LocalId>) {
    fn visit(expr: &Expr, written: &mut HashSet<LocalId>) {
        match expr {
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
                written.insert(*id);
            }
            Expr::Closure { body, .. } => collect_written_deep(body, written),
            _ => {}
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| visit(child, written));
    }
    for stmt in stmts {
        walk_stmt_exprs(stmt, &mut |expr| visit(expr, written));
    }
}

/// `nested_stmt_lists` for a shared borrow: `walk_stmt_exprs` already visits
/// every nested list's expressions, but the `Let`s that declare candidates sit
/// in those lists as statements.
fn nested_stmt_lists_shared(stmt: &Stmt) -> Vec<&Vec<Stmt>> {
    match stmt {
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            let mut v = vec![then_branch];
            v.extend(else_branch.iter());
            v
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            vec![body]
        }
        Stmt::Labeled { body, .. } => nested_stmt_lists_shared(body),
        Stmt::Switch { cases, .. } => cases.iter().map(|c| &c.body).collect(),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            let mut v = vec![body];
            if let Some(c) = catch {
                v.push(&c.body);
            }
            v.extend(finally.iter());
            v
        }
        _ => Vec::new(),
    }
}

/// A key that JavaScript resolves as an array index rather than a name.
///
/// Mirrors `member_tail.rs`'s test verbatim so the two folds admit exactly the
/// same key set; if they ever diverge, `o["0"]` and a `const Z = "0"` spelling
/// of it would compile to different lowerings.
fn is_numeric_index_string(key: &str) -> bool {
    !key.is_empty()
        && key.chars().all(|c| c.is_ascii_digit())
        && !(key.len() > 1 && key.starts_with('0'))
}

/// Rewrite one statement list. `visible` holds the function-local constants
/// whose declaration has already run where this list starts; each `Let` of a
/// candidate in the list makes it visible to the statements after it.
fn rewrite_stmts(
    stmts: &mut [Stmt],
    consts: &HashMap<LocalId, String>,
    visible: &HashSet<LocalId>,
) {
    let mut visible = visible.clone();
    for stmt in stmts.iter_mut() {
        rewrite_stmt(stmt, consts, &visible);
        if let Stmt::Let { id, .. } = stmt
            && consts.contains_key(id)
        {
            visible.insert(*id);
        }
    }
}

fn rewrite_stmt(stmt: &mut Stmt, consts: &HashMap<LocalId, String>, visible: &HashSet<LocalId>) {
    for inner in nested_stmt_lists(stmt) {
        rewrite_stmts(inner, consts, visible);
    }
    for_each_expr_in_stmt_mut(stmt, &mut |e| rewrite_expr(e, consts, visible));
}

fn rewrite_expr(expr: &mut Expr, consts: &HashMap<LocalId, String>, visible: &HashSet<LocalId>) {
    if let Expr::IndexGet {
        object,
        index,
        byte_offset,
        byte_end,
        ..
    } = expr
    {
        let (byte_offset, byte_end) = (*byte_offset, *byte_end);
        let property = match index.as_ref() {
            Expr::String(key) if !is_numeric_index_string(key) => Some(key.clone()),
            Expr::LocalGet(id) if visible.contains(id) => consts
                .get(id)
                .filter(|key| !is_numeric_index_string(key))
                .cloned(),
            _ => None,
        };
        if let Some(property) = property {
            // The index is a literal (or a constant binding whose declaration
            // has run, so reading it has no effect and cannot throw), so there
            // is no key expression to keep alive and no evaluation-order
            // obligation: `o[k]` evaluates `o` then `k`, and `k` is already a
            // value.
            let object = std::mem::replace(object.as_mut(), Expr::Integer(0));
            // The read is the `IndexGet` it replaces: it stands at that
            // member's offset.
            *expr = Expr::PropertyGet {
                byte_end,
                byte_offset,
                object: Box::new(object),
                property,
            };
        }
    }
    // The store spelling: `o[K] = v` with `K` a visible string constant is
    // `o["name"] = v`, whose key the lowering already gives `o.name = v` too
    // (`lower::expr_assign`). The key read has no effect and cannot throw, so
    // only the key operand changes; an index-like literal keeps the indexed
    // path, as its source spelling does.
    if let Expr::PutValueSet { key, .. } = expr
        && let Expr::LocalGet(id) = key.as_ref()
    {
        let name = consts
            .get(id)
            .filter(|name| visible.contains(id) && !is_numeric_index_string(name))
            .cloned();
        if let Some(name) = name {
            **key = Expr::String(name);
        }
    }
    // `walk_expr_children_mut` does not descend into a closure's STATEMENT
    // body; phase 1 has the same explicit arm for the same reason.
    if let Expr::Closure { body, .. } = expr {
        rewrite_stmts(body, consts, visible);
    }
    walk_expr_children_mut(expr, &mut |e| rewrite_expr(e, consts, visible));
}

#[cfg(test)]
mod string_initializer_tests {
    use super::*;
    use perry_hir::BinaryOp;
    use perry_hir::types::Type;

    fn let_const(id: u32, mutable: bool, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("k{id}"),
            ty: Type::Any,
            mutable,
            init: Some(init),
        }
    }

    fn template(binding: u32, tail: &str) -> Expr {
        Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::TemplateStringCoerce(Box::new(Expr::LocalGet(
                binding,
            )))),
            right: Box::new(Expr::String(tail.into())),
        }
    }

    fn init_of(m: &Module, index: usize) -> &Expr {
        match &m.init[index] {
            Stmt::Let { init: Some(e), .. } => e,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_template_over_earlier_string_consts_binds_its_literal() {
        let mut m = Module::new("tpl");
        m.init = vec![
            let_const(1, false, Expr::String("~effect/Effect".into())),
            let_const(2, false, template(1, "/args")),
            let_const(3, false, template(2, "/x")),
        ];
        fold_string_initializers(&mut m);
        assert!(matches!(init_of(&m, 1), Expr::String(s) if s == "~effect/Effect/args"));
        assert!(matches!(init_of(&m, 2), Expr::String(s) if s == "~effect/Effect/args/x"));
    }

    #[test]
    fn a_path_below_the_run_time_root_is_not_joined() {
        let mut m = Module::new("tpl");
        let folder = perry_hir::source_remap::INSTALL_ROOT_MARK;
        m.init = vec![
            let_const(1, false, Expr::String(folder.into())),
            let_const(2, false, template(1, " (see https://example.com/a)")),
            let_const(3, false, template(2, "/x")),
        ];
        fold_string_initializers(&mut m);
        assert!(!matches!(init_of(&m, 1), Expr::String(_)));
        assert!(!matches!(init_of(&m, 2), Expr::String(_)));
    }

    #[test]
    fn a_later_mutable_or_written_binding_is_not_known() {
        let mut m = Module::new("tpl");
        m.init = vec![
            // Reads binding 2 before its declaration: TDZ, kept.
            let_const(1, false, template(2, "/a")),
            let_const(2, false, Expr::String("t".into())),
            let_const(3, true, Expr::String("m".into())),
            let_const(4, false, template(3, "/b")),
            let_const(5, false, Expr::String("w".into())),
            Stmt::Expr(Expr::LocalSet(5, Box::new(Expr::String("v".into())))),
            let_const(6, false, template(5, "/c")),
            // A number substitution is not folded (ToString of a number).
            let_const(
                7,
                false,
                Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::TemplateStringCoerce(Box::new(Expr::Integer(1)))),
                    right: Box::new(Expr::String("x".into())),
                },
            ),
        ];
        fold_string_initializers(&mut m);
        for index in [0, 3, 6, 7] {
            assert!(
                !matches!(init_of(&m, index), Expr::String(_)),
                "statement {index} folded"
            );
        }
    }
}

#[cfg(test)]
mod number_initializer_tests {
    use super::*;
    use perry_hir::BinaryOp;
    use perry_hir::types::Type;

    fn let_const(id: u32, mutable: bool, init: Expr) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("k{id}"),
            ty: Type::Any,
            mutable,
            init: Some(init),
        }
    }

    fn math(op: BinaryOp, left: Expr, right: Expr) -> Expr {
        Expr::Binary {
            byte_offset: 0,
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    fn init_of(m: &Module, index: usize) -> &Expr {
        match &m.init[index] {
            Stmt::Let { init: Some(e), .. } => e,
            other => panic!("{other:?}"),
        }
    }

    fn folded(init: Vec<Stmt>) -> Module {
        let mut m = Module::new("arith");
        m.init = init;
        fold_number_initializers(&mut m);
        m
    }

    /// `const W = 4096; const CAP = (W - 6) / 2; const T = CAP >>> 1;`
    #[test]
    fn arithmetic_over_earlier_number_consts_binds_its_literal() {
        let cap = math(
            BinaryOp::Div,
            math(BinaryOp::Sub, Expr::LocalGet(1), Expr::Integer(6)),
            Expr::Integer(2),
        );
        let mut m = Module::new("arith");
        m.init = vec![
            let_const(1, false, Expr::Integer(4096)),
            let_const(2, false, cap),
            let_const(
                3,
                false,
                math(BinaryOp::UShr, Expr::LocalGet(2), Expr::Integer(1)),
            ),
        ];
        run(&mut m);
        assert!(matches!(init_of(&m, 1), Expr::Integer(2045)));
        assert!(matches!(init_of(&m, 2), Expr::Integer(1022)));
    }

    #[test]
    fn a_value_with_no_integer_literal_keeps_its_exact_double() {
        let m = folded(vec![
            let_const(
                1,
                false,
                math(BinaryOp::Div, Expr::Integer(1), Expr::Integer(3)),
            ),
            let_const(
                2,
                false,
                math(BinaryOp::Mul, Expr::Integer(0), Expr::Integer(-1)),
            ),
            let_const(
                3,
                false,
                math(
                    BinaryOp::Add,
                    Expr::Integer(9_007_199_254_740_991),
                    Expr::Integer(1),
                ),
            ),
        ]);
        assert!(matches!(init_of(&m, 0), Expr::Number(n) if *n == 1.0 / 3.0));
        assert!(matches!(init_of(&m, 1), Expr::Number(n) if *n == 0.0 && n.is_sign_negative()));
        assert!(matches!(init_of(&m, 2), Expr::Number(n) if *n == 9_007_199_254_740_992.0));
    }

    #[test]
    fn the_bitwise_operators_wrap_their_operands() {
        let shift = |op, l: f64, r| math(op, Expr::Number(l), Expr::Integer(r));
        let m = folded(vec![
            let_const(1, false, shift(BinaryOp::Shl, 1.0, 33)),
            let_const(2, false, shift(BinaryOp::BitOr, 4_294_967_295.0, 0)),
            let_const(3, false, shift(BinaryOp::UShr, -1.0, 0)),
            let_const(4, false, shift(BinaryOp::Shr, -5.5, 1)),
            let_const(5, false, shift(BinaryOp::BitXor, 1.0e300, 7)),
        ]);
        for (index, expected) in [2, -1, 4_294_967_295, -3, 7].into_iter().enumerate() {
            assert!(
                matches!(init_of(&m, index), Expr::Integer(n) if *n == expected),
                "{index}: {:?}",
                init_of(&m, index)
            );
        }
    }

    #[test]
    fn a_later_mutable_written_or_unbounded_value_is_kept() {
        let plus = |id| math(BinaryOp::Add, Expr::LocalGet(id), Expr::Integer(1));
        let m = folded(vec![
            // Reads binding 2 before its declaration: TDZ, kept.
            let_const(1, false, plus(2)),
            let_const(2, false, Expr::Integer(5)),
            let_const(3, true, Expr::Integer(5)),
            let_const(4, false, plus(3)),
            let_const(5, false, Expr::Integer(5)),
            Stmt::Expr(Expr::LocalSet(5, Box::new(Expr::Integer(6)))),
            let_const(6, false, plus(5)),
            let_const(
                7,
                false,
                math(BinaryOp::Div, Expr::Integer(1), Expr::Integer(0)),
            ),
            let_const(
                8,
                false,
                math(BinaryOp::Add, Expr::Integer(1), Expr::String("x".into())),
            ),
        ]);
        for index in [0, 3, 6, 7, 8] {
            assert!(
                matches!(init_of(&m, index), Expr::Binary { .. }),
                "statement {index} folded"
            );
        }
    }

    #[test]
    fn the_switch_turns_it_off() {
        assert!(number_initializers_from_env(None));
        assert!(number_initializers_from_env(Some("1")));
        for off in ["0", "off", "false"] {
            assert!(!number_initializers_from_env(Some(off)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::types::Type;
    use perry_hir::{CompareOp, Param};

    fn func(id: u32, body: Vec<Stmt>) -> Function {
        Function {
            byte_offset: 0,
            id,
            name: format!("f{id}"),
            type_params: Vec::new(),
            params: vec![Param {
                byte_offset: 0,
                id: 8,
                name: "x".to_string(),
                ty: Type::Number,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            }],
            return_type: Type::Boolean,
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

    fn le_const(const_id: u32) -> Stmt {
        Stmt::Return(
            Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Le,
                left: Box::new(Expr::LocalGet(8)),
                right: Box::new(Expr::LocalGet(const_id)),
            }),
            0,
        )
    }

    /// #11826: the binding operand of a TDZ check tests the binding's slot; a
    /// read the check guards is an ordinary read and still folds.
    #[test]
    fn a_tdz_check_keeps_its_binding_operand_and_the_guarded_read_folds() {
        let mut m = module_with_const(false, Expr::Integer(1023));
        m.functions = vec![func(
            1,
            vec![Stmt::Return(
                Some(Expr::Sequence(vec![
                    perry_hir::tdz_check::check(3, "COMPONENT_ID_MAX", 0),
                    Expr::LocalGet(3),
                ])),
                0,
            )],
        )];
        run(&mut m);
        let Stmt::Return(Some(Expr::Sequence(parts)), _) = &m.functions[0].body[0] else {
            panic!("{:?}", m.functions[0].body)
        };
        assert_eq!(
            perry_hir::tdz_check::checked_binding(&parts[0]),
            Some(3),
            "{parts:?}"
        );
        assert!(matches!(parts[1], Expr::Integer(1023)), "{parts:?}");
    }

    fn module_with_const(mutable: bool, init: Expr) -> Module {
        let mut m = Module::new("types.ts");
        m.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "COMPONENT_ID_MAX".to_string(),
            ty: Type::Number,
            mutable,
            init: Some(init),
        });
        m.functions.push(func(1, vec![le_const(3)]));
        m
    }

    #[test]
    fn an_immutable_literal_module_binding_folds_into_its_readers() {
        let mut m = module_with_const(false, Expr::Integer(1023));
        run(&mut m);
        assert!(
            matches!(
                &m.functions[0].body[0],
                Stmt::Return(Some(Expr::Compare { right, .. }), _)
                    if matches!(right.as_ref(), Expr::Integer(1023))
            ),
            "{:?}",
            m.functions[0].body[0]
        );
    }

    /// R-FOLD-NULL: `const NO_TASK = null` (Richards) and `const N =
    /// undefined` fold like any other literal, each to its own value.
    #[test]
    fn a_null_or_undefined_module_binding_folds_to_that_literal() {
        let mut m = module_with_const(false, Expr::Null);
        run(&mut m);
        assert!(
            matches!(
                &m.functions[0].body[0],
                Stmt::Return(Some(Expr::Compare { right, .. }), _)
                    if matches!(right.as_ref(), Expr::Null)
            ),
            "{:?}",
            m.functions[0].body[0]
        );
        let mut m = module_with_const(false, Expr::Undefined);
        run(&mut m);
        assert!(
            matches!(
                &m.functions[0].body[0],
                Stmt::Return(Some(Expr::Compare { right, .. }), _)
                    if matches!(right.as_ref(), Expr::Undefined)
            ),
            "{:?}",
            m.functions[0].body[0]
        );
    }

    #[test]
    fn a_mutable_binding_or_a_non_literal_initializer_is_left_alone() {
        let mut m = module_with_const(true, Expr::Integer(1023));
        run(&mut m);
        assert!(matches!(
            &m.functions[0].body[0],
            Stmt::Return(Some(Expr::Compare { right, .. }), _) if matches!(right.as_ref(), Expr::LocalGet(3))
        ));
        let mut m = module_with_const(
            false,
            Expr::Binary {
                byte_offset: 0,
                op: perry_hir::BinaryOp::Mul,
                left: Box::new(Expr::Integer(2)),
                // Not a number the module knows.
                right: Box::new(Expr::LocalGet(9)),
            },
        );
        run(&mut m);
        assert!(matches!(
            &m.functions[0].body[0],
            Stmt::Return(Some(Expr::Compare { right, .. }), _) if matches!(right.as_ref(), Expr::LocalGet(3))
        ));
    }

    #[test]
    fn a_read_before_the_declaration_in_init_keeps_its_tdz_and_a_later_one_folds() {
        let mut m = module_with_const(false, Expr::Integer(7));
        m.init.insert(0, Stmt::Expr(Expr::LocalGet(3)));
        m.init.push(Stmt::Expr(Expr::LocalGet(3)));
        run(&mut m);
        assert!(matches!(&m.init[0], Stmt::Expr(Expr::LocalGet(3))));
        assert!(matches!(&m.init[2], Stmt::Expr(Expr::Integer(7))));
    }

    #[test]
    fn a_closure_reading_the_constant_drops_it_from_its_captures() {
        let mut m = module_with_const(false, Expr::Integer(5));
        m.functions[0].body = vec![Stmt::Return(
            Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 77,
                params: Vec::new(),
                return_type: Type::Boolean,
                body: vec![le_const(3)],
                captures: vec![3],
                mutable_captures: Vec::new(),
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: true,
            }),
            0,
        )];
        run(&mut m);
        let Stmt::Return(Some(Expr::Closure { body, captures, .. }), _) = &m.functions[0].body[0]
        else {
            panic!("closure expected");
        };
        assert!(captures.is_empty(), "{captures:?}");
        assert!(matches!(
            &body[0],
            Stmt::Return(Some(Expr::Compare { right, .. }), _) if matches!(right.as_ref(), Expr::Integer(5))
        ));
    }

    // ---- phase 2 (#10761): the literal-index rewrite -------------------

    /// The module-level fold substitutes the literal, and phase 2 then moves
    /// the read onto the SAME node `o["a"]` produces in source. Without
    /// phase 2 this stays an `IndexGet` and codegen resolves it by name at
    /// runtime — 618 instructions per read against 24.
    #[test]
    fn a_const_string_key_read_becomes_a_property_get() {
        let mut m = Module::new("k.ts");
        m.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "K".to_string(),
            ty: Type::String,
            mutable: false,
            init: Some(Expr::String("a".to_string())),
        });
        m.functions.push(func(
            1,
            vec![Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(8)),
                    index: Box::new(Expr::LocalGet(3)),
                }),
                0,
            )],
        ));
        run(&mut m);
        let Stmt::Return(
            Some(Expr::PropertyGet {
                object, property, ..
            }),
            _,
        ) = &m.functions[0].body[0]
        else {
            panic!("expected a PropertyGet, got {:?}", m.functions[0].body[0]);
        };
        assert_eq!(property, "a");
        assert!(matches!(object.as_ref(), Expr::LocalGet(8)));
    }

    /// GUARD WITNESS for `is_numeric_index_string`. An array index key must
    /// keep `IndexGet` semantics; `arr["0"]` is a string-coerced ELEMENT read,
    /// not a named one, and that is the disambiguator the spec itself uses.
    /// Delete the guard in `rewrite_expr` and this assertion fails.
    ///
    /// Note honestly what this test is and is not: at RUNTIME both spellings
    /// happen to resolve a numeric name on an Array, a TypedArray and a String
    /// through the same ladder, so the removal is behaviour-neutral on every
    /// receiver I could construct. What removing it does cost is measured —
    /// `Int32Array[K]` with `const K = "1"` goes from 969 to 1343 instructions
    /// per read (+38.5%), because the folded form leaves the element lane.
    #[test]
    fn an_array_index_key_is_not_folded() {
        for key in ["0", "1", "42", "4294967294"] {
            let mut m = Module::new("k.ts");
            m.functions.push(func(
                1,
                vec![Stmt::Return(
                    Some(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(8)),
                        index: Box::new(Expr::String(key.to_string())),
                    }),
                    0,
                )],
            ));
            run(&mut m);
            assert!(
                matches!(
                    &m.functions[0].body[0],
                    Stmt::Return(Some(Expr::IndexGet { .. } | Expr::RegionOut { .. }), _)
                ),
                "key {key:?} must stay an IndexGet, got {:?}",
                m.functions[0].body[0]
            );
        }
    }

    /// The keys the guard does NOT claim: a leading zero, a fraction, a sign
    /// and the empty string are property NAMES, not indices, and must fold —
    /// exactly as `member_tail.rs` folds them when written in source.
    #[test]
    fn a_non_index_numeric_looking_key_is_folded() {
        for key in ["07", "1.5", "-1", "", "1e3", "NaN"] {
            let mut m = Module::new("k.ts");
            m.functions.push(func(
                1,
                vec![Stmt::Return(
                    Some(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(8)),
                        index: Box::new(Expr::String(key.to_string())),
                    }),
                    0,
                )],
            ));
            run(&mut m);
            assert!(
                matches!(
                    &m.functions[0].body[0],
                    Stmt::Return(Some(Expr::PropertyGet { property, .. }), _) if property == key
                ),
                "key {key:?} must fold, got {:?}",
                m.functions[0].body[0]
            );
        }
    }

    /// Phase 2 runs even when phase 1 folded nothing: a literal index can be
    /// put there by the inliner, and `run` early-returns out of phase 1 when
    /// the module declares no foldable const.
    #[test]
    fn the_rewrite_runs_with_no_module_consts_at_all() {
        let mut m = Module::new("k.ts");
        m.init.push(Stmt::Expr(Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(8)),
            index: Box::new(Expr::String("name".to_string())),
        }));
        run(&mut m);
        assert!(matches!(
            &m.init[0],
            Stmt::Expr(Expr::PropertyGet { property, .. }) if property == "name"
        ));
    }

    // ---- #10753: a function-local const key ------------------------------

    fn local_const_k(id: u32, lit: &str) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: "K".to_string(),
            ty: Type::String,
            mutable: false,
            init: Some(Expr::String(lit.to_string())),
        }
    }

    fn read_k(id: u32) -> Expr {
        Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(8)),
            index: Box::new(Expr::LocalGet(id)),
        }
    }

    fn is_property_get(stmt: &Stmt, name: &str) -> bool {
        matches!(stmt, Stmt::Return(Some(Expr::PropertyGet { property, .. }), _) | Stmt::Expr(Expr::PropertyGet { property, .. }) if property == name)
    }

    /// `function f(o) { const K = "c"; return o[K]; }` reads `o.c`.
    #[test]
    fn a_function_local_const_key_read_becomes_a_property_get() {
        let mut m = Module::new("k.ts");
        m.functions.push(func(
            1,
            vec![local_const_k(5, "c"), Stmt::Return(Some(read_k(5)), 0)],
        ));
        run(&mut m);
        assert!(
            is_property_get(&m.functions[0].body[1], "c"),
            "{:?}",
            m.functions[0].body[1]
        );
        // The declaration itself is kept: other reads of K still name it.
        assert!(matches!(&m.functions[0].body[0], Stmt::Let { id: 5, .. }));
    }

    /// A read the declaration has not reached yet is in the temporal dead
    /// zone and must keep throwing; one nested in a later block or closure
    /// folds.
    #[test]
    fn a_local_const_key_read_before_its_declaration_keeps_its_tdz() {
        let mut m = Module::new("k.ts");
        let closure = Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 78,
            params: Vec::new(),
            return_type: Type::Number,
            body: vec![Stmt::Return(Some(read_k(5)), 0)],
            captures: vec![5],
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: true,
        };
        m.functions.push(func(
            1,
            vec![
                Stmt::Expr(read_k(5)),
                Stmt::Expr(closure.clone()),
                local_const_k(5, "c"),
                Stmt::If {
                    condition: Expr::Bool(true),
                    then_branch: vec![Stmt::Expr(read_k(5))],
                    else_branch: None,
                },
                Stmt::Expr(closure),
            ],
        ));
        run(&mut m);
        let body = &m.functions[0].body;
        assert!(
            matches!(
                &body[0],
                Stmt::Expr(Expr::IndexGet { .. } | Expr::RegionOut { .. })
            ),
            "{:?}",
            body[0]
        );
        let Stmt::Expr(Expr::Closure { body: early, .. }) = &body[1] else {
            panic!("closure expected");
        };
        assert!(
            matches!(
                &early[0],
                Stmt::Return(Some(Expr::IndexGet { .. } | Expr::RegionOut { .. }), _)
            ),
            "{early:?}"
        );
        let Stmt::If { then_branch, .. } = &body[3] else {
            panic!("if expected");
        };
        assert!(
            is_property_get(&then_branch[0], "c"),
            "{:?}",
            then_branch[0]
        );
        let Stmt::Expr(Expr::Closure { body: late, .. }) = &body[4] else {
            panic!("closure expected");
        };
        assert!(is_property_get(&late[0], "c"), "{late:?}");
    }

    fn store_k(id: u32) -> Stmt {
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(8)),
            key: Box::new(Expr::LocalGet(id)),
            value: Box::new(Expr::Integer(1)),
            receiver: Box::new(Expr::LocalGet(8)),
            strict: true,
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        })
    }

    fn store_key(stmt: &Stmt) -> &Expr {
        match stmt {
            Stmt::Expr(Expr::PutValueSet { key, .. }) => key,
            other => panic!("{other:?}"),
        }
    }

    /// `const K = "c"; o[K] = 1` stores with the key `o.c = 1` has; a store
    /// before the declaration keeps its dead-zone read, and an index-like
    /// literal keeps the indexed path.
    #[test]
    fn a_function_local_const_key_store_takes_the_literal_key() {
        let mut m = Module::new("k.ts");
        m.functions.push(func(
            1,
            vec![
                store_k(5),
                local_const_k(5, "c"),
                store_k(5),
                local_const_k(6, "7"),
                store_k(6),
            ],
        ));
        run(&mut m);
        let body = &m.functions[0].body;
        assert!(matches!(store_key(&body[0]), Expr::LocalGet(5)));
        assert!(matches!(store_key(&body[2]), Expr::String(k) if k == "c"));
        assert!(matches!(store_key(&body[4]), Expr::LocalGet(6)));
    }

    /// `{ const K = "c"; o[K] = 1 }` at the module's top level stores with
    /// the literal key, as the same block in a function does; a store before
    /// the declaration keeps its dead-zone read, and a binding a function
    /// writes is not a candidate.
    #[test]
    fn a_module_block_const_key_store_takes_the_literal_key() {
        let mut m = Module::new("k.ts");
        m.init.push(Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![
                store_k(5),
                local_const_k(5, "c"),
                store_k(5),
                local_const_k(6, "d"),
                store_k(6),
            ],
            else_branch: None,
        });
        m.functions.push(func(
            1,
            vec![Stmt::Expr(Expr::LocalSet(
                6,
                Box::new(Expr::String("e".to_string())),
            ))],
        ));
        run(&mut m);
        let Stmt::If { then_branch, .. } = &m.init[0] else {
            panic!("if expected");
        };
        assert!(matches!(store_key(&then_branch[0]), Expr::LocalGet(5)));
        assert!(matches!(store_key(&then_branch[2]), Expr::String(k) if k == "c"));
        assert!(matches!(store_key(&then_branch[4]), Expr::LocalGet(6)));
    }

    /// A binding something writes (here from a closure), a mutable one, a
    /// non-literal initializer and an array-index literal are not keys this
    /// fold may claim.
    #[test]
    fn a_written_mutable_or_index_local_key_is_left_alone() {
        let write_in_closure = Stmt::Expr(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 79,
            params: Vec::new(),
            return_type: Type::Void,
            body: vec![Stmt::Expr(Expr::LocalSet(
                5,
                Box::new(Expr::String("d".to_string())),
            ))],
            captures: Vec::new(),
            mutable_captures: vec![5],
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: true,
        });
        let mutable = Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 5,
            name: "K".to_string(),
            ty: Type::String,
            mutable: true,
            init: Some(Expr::String("c".to_string())),
        };
        let computed = Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 5,
            name: "K".to_string(),
            ty: Type::String,
            mutable: false,
            init: Some(Expr::LocalGet(8)),
        };
        for body in [
            vec![
                local_const_k(5, "c"),
                write_in_closure,
                Stmt::Return(Some(read_k(5)), 0),
            ],
            vec![mutable, Stmt::Return(Some(read_k(5)), 0)],
            vec![computed, Stmt::Return(Some(read_k(5)), 0)],
            vec![local_const_k(5, "0"), Stmt::Return(Some(read_k(5)), 0)],
        ] {
            let mut m = Module::new("k.ts");
            m.functions.push(func(1, body));
            run(&mut m);
            let last = m.functions[0].body.last().unwrap();
            assert!(
                matches!(
                    last,
                    Stmt::Return(Some(Expr::IndexGet { .. } | Expr::RegionOut { .. }), _)
                ),
                "{last:?}"
            );
        }
    }

    /// The receiver subtree is moved, not dropped: a nested read rewrites at
    /// both levels and keeps its inner object.
    #[test]
    fn a_nested_literal_index_rewrites_at_every_level() {
        let mut m = Module::new("k.ts");
        m.init.push(Stmt::Expr(Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(8)),
                index: Box::new(Expr::String("outer".to_string())),
            }),
            index: Box::new(Expr::String("inner".to_string())),
        }));
        run(&mut m);
        let Stmt::Expr(Expr::PropertyGet {
            object, property, ..
        }) = &m.init[0]
        else {
            panic!("expected outer PropertyGet, got {:?}", m.init[0]);
        };
        assert_eq!(property, "inner");
        assert!(matches!(
            object.as_ref(),
            Expr::PropertyGet { property, .. } if property == "outer"
        ));
    }
}
