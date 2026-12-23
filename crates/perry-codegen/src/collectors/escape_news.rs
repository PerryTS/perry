use std::collections::{HashMap, HashSet};

use super::*;

pub fn collect_non_escaping_news(
    stmts: &[perry_hir::Stmt],
    boxed_vars: &HashSet<u32>,
    module_globals: &std::collections::HashMap<u32, String>,
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    module_dispatch: &super::ModuleDispatchFacts,
) -> std::collections::HashMap<u32, String> {
    // Pass 1: find candidates — Let bindings of New that aren't boxed/global.
    let mut candidates: std::collections::HashMap<u32, String> = std::collections::HashMap::new();
    find_new_candidates(stmts, boxed_vars, module_globals, &mut candidates);

    if candidates.is_empty() {
        return candidates;
    }

    // Pass 2: walk all stmts/exprs checking every use of each candidate.
    // Any unsafe use marks the id as escaped.
    let mut escaped: HashSet<u32> = HashSet::new();
    check_escapes_in_stmts(stmts, &candidates, classes, &mut escaped);

    // Pass 3 (issue #313): if the candidate's class constructor or any
    // instance-field initializer materializes `this` as a value, scalar
    // replacement cannot soundly inline it — `Expr::This` reads from the
    // dummy `this_stack` slot allocated at stmt.rs:316, which is never
    // populated (there is no real heap `this` in scalar replacement). Mark
    // such candidates as escaped so they take the heap-allocated path.
    for (id, class_name) in &candidates {
        if escaped.contains(id) {
            continue;
        }
        if let Some(class) = classes.get(class_name) {
            if class_uses_this_as_value(class, classes) {
                escaped.insert(*id);
            }
            // Issue #573: classes extending built-in Error / TypeError /
            // etc. need the heap path so `lower_new`'s Error-init fallback
            // can populate `this.message` / `this.name` via
            // `js_object_set_field_by_name`. Scalar replacement allocates
            // per-field allocas keyed by declared field names, but Error
            // subclasses typically declare neither field — the runtime
            // adds them via SuperCall / lower_new fallback. Without this
            // check, `class MyError extends Error {}` skips the heap path
            // and the scalar-replaced object has no slots for `message` /
            // `name`, so reads return undefined or crash.
            else if class_chain_extends_builtin_error(class, classes) {
                escaped.insert(*id);
            }
            // Issue #6343: the class chain reaches a base whose construction
            // codegen cannot see — a NATIVE base that stamps its method
            // surface onto the instance as own properties (`extends
            // EventEmitter`, `extends Readable`, …), a dynamic `extends
            // <expr>` parent, or a parent name that resolves to no visible
            // class. Scalar replacement promotes only the DECLARED fields of
            // the chain, so a runtime-installed own property has no slot in
            // the promoted set: `class X extends EventEmitter { a = 1 }` read
            // `x.a` correctly but `typeof x.emit` as `undefined`. The heap
            // path runs the real subclass-init and looks the property up on
            // the object. Same family as the #573 check above and the #5872
            // dispatch-stability pass below — a chain of ordinary user classes
            // is fully modeled and stays scalar-replaced.
            else if class_chain_has_unmodeled_base(class, classes) {
                escaped.insert(*id);
            }
            // #8969: a private field's definition is a claim on the object
            // (`js_private_field_add`), and a private method or accessor
            // installs the class brand on it (`js_private_brand_add`): both
            // take the instance itself. A scalar-replaced binding has no
            // object, only the per-field allocas and an uninitialised dummy
            // `this`, so the claim received a stale stack word and threw
            // "Cannot initialize #x on this object".
            else if class_chain_has_private_instance_elements(class, classes) {
                escaped.insert(*id);
            }
            // Lowering the body that declares this binding would lower that
            // body again: `constructor(v) { const t = new D(..); }` in `D`,
            // or in a class `D` extends. A closure of that body captures the
            // parameters that the inlined copy would bind again.
            if constructor_chain_declares(class, classes, *id) {
                escaped.insert(*id);
            }
            // Scalar replacement binds the inlined constructor's parameters
            // to the `new`-site arguments one by one. A rest or `arguments`
            // parameter takes the argument list packed into an array, which
            // the heap path's `lower_new` builds.
            if inlined_constructor(class, classes).is_some_and(|(_, ctor)| {
                ctor.params
                    .iter()
                    .any(|p| p.is_rest || p.arguments_object.is_some())
            }) {
                escaped.insert(*id);
            }
        }
    }

    // Pass 4 (issue #5872): a method call only keeps its receiver scalar-
    // replaced when `simple_scalar_method_summary` accepts it (see the
    // `Expr::Call` arm of `check_escapes_in_expr`). The summary proves the
    // method *body* is a numeric read of `this.<field>` — it does NOT prove
    // that `obj.method` still RESOLVES to that class method. An own-property
    // write (`(obj as any).getValue = () => 99`) or a prototype mutation
    // (`C.prototype.getValue = fn`, possibly from another function or from the
    // constructor) replaces the target, and the inlined field read then returns
    // the wrong value. Escape those receivers so they take the ordinary
    // heap-allocate + dispatch path.
    super::mark_unstable_scalar_method_receivers(
        stmts,
        &candidates,
        classes,
        module_dispatch,
        &mut escaped,
    );

    candidates.retain(|id, _| !escaped.contains(id));
    candidates
}

/// Does a constructor that inlining `new class` lowers, its own or one that a
/// `super()` reaches, declare the binding `id`, itself or in a closure it
/// makes? Cycle- and depth-guarded.
fn constructor_chain_declares(
    class: &perry_hir::Class,
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
    id: u32,
) -> bool {
    let mut current = Some(class);
    let mut depth = 0usize;
    while let Some(c) = current {
        if let Some(ctor) = &c.constructor {
            if declares(&ctor.body, id) {
                return true;
            }
        }
        depth += 1;
        if depth > 64 {
            return true;
        }
        current = c
            .extends_name
            .as_deref()
            .and_then(|name| classes.get(name).copied());
    }
    false
}

/// Do `body` or the closures in it declare the binding `id`?
fn declares(body: &[perry_hir::Stmt], id: u32) -> bool {
    let mut declared = HashSet::new();
    super::collect_let_ids(body, &mut declared);
    let mut found = declared.contains(&id);
    crate::scope_env::for_each_closure_in_stmts(body, &mut |_, inner| {
        found = found || declares(inner, id);
    });
    found
}

#[cfg(test)]
#[path = "escape_news_recursion_tests.rs"]
mod recursion_tests;

/// Does constructing `class` define a private element on the instance, from
/// `class` or any class it extends? Cycle- and depth-guarded; a parent this
/// module does not see is `class_chain_has_unmodeled_base`'s case.
fn class_chain_has_private_instance_elements(
    class: &perry_hir::Class,
    classes: &std::collections::HashMap<String, &perry_hir::Class>,
) -> bool {
    let mut current = Some(class);
    let mut depth = 0usize;
    while let Some(c) = current {
        if c.has_private_instance_elements() {
            return true;
        }
        depth += 1;
        if depth > 64 {
            return true;
        }
        current = c
            .extends_name
            .as_deref()
            .and_then(|name| classes.get(name).copied());
    }
    false
}

/// For scalar-replaced `new` locals, collect the fields that are accessed
/// through the local after construction — reads, read-modify-write updates, and WRITES.
///
/// The set decides which fields get a stack alloca in `stmt/let_stmt.rs`'s
/// scalar-replacement arm, for the synthetic `__AnonShape_*` classes that object
/// literals lower to.
///
/// A written-but-unread field still needs its slot: `let_stmt.rs` registers `ctx.locals[id]`
/// as an uninitialized DUMMY alloca for a scalar-replaced binding, so a store with no field
/// slot falls through to lanes that load that dummy as an `ObjectHeader*` (#9460).
///
/// Reserving a slot for a written-but-unread field is the fix at the source
/// rather than in each lane: `Expr::PropertySet`, `Expr::PutValueSet` and the
/// write IC all resolve the slot the same way, so one answer here covers all of
/// them. It costs nothing at runtime — a store into an alloca nothing loads is
/// removed by LLVM — and it is the same shape as #9024's rule one step further:
/// #9024 escapes a write to an UNDECLARED property because it would have no
/// slot; this gives a slot to a DECLARED property that would otherwise have
/// none.
pub fn collect_non_escaping_new_used_fields(
    stmts: &[perry_hir::Stmt],
    non_escaping_news: &HashMap<u32, String>,
) -> HashMap<u32, HashSet<String>> {
    let mut used = HashMap::new();
    if non_escaping_news.is_empty() {
        return used;
    }
    collect_used_new_fields_in_stmts(stmts, non_escaping_news, &mut used);
    used
}

fn collect_used_new_fields_in_stmts(
    stmts: &[perry_hir::Stmt],
    non_escaping_news: &HashMap<u32, String>,
    used: &mut HashMap<u32, HashSet<String>>,
) {
    use perry_hir::Stmt;
    for stmt in stmts {
        match stmt {
            Stmt::Expr(e) | Stmt::Throw(e) => {
                collect_used_new_fields_in_expr(e, non_escaping_news, used)
            }
            Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    collect_used_new_fields_in_expr(e, non_escaping_news, used);
                }
            }
            Stmt::Let { init, .. } => {
                if let Some(e) = init {
                    collect_used_new_fields_in_expr(e, non_escaping_news, used);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_used_new_fields_in_expr(condition, non_escaping_news, used);
                collect_used_new_fields_in_stmts(then_branch, non_escaping_news, used);
                if let Some(else_branch) = else_branch {
                    collect_used_new_fields_in_stmts(else_branch, non_escaping_news, used);
                }
            }
            Stmt::While { condition, body } => {
                collect_used_new_fields_in_expr(condition, non_escaping_news, used);
                collect_used_new_fields_in_stmts(body, non_escaping_news, used);
            }
            Stmt::DoWhile { body, condition } => {
                collect_used_new_fields_in_stmts(body, non_escaping_news, used);
                collect_used_new_fields_in_expr(condition, non_escaping_news, used);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    collect_used_new_fields_in_stmts(
                        std::slice::from_ref(init.as_ref()),
                        non_escaping_news,
                        used,
                    );
                }
                if let Some(condition) = condition {
                    collect_used_new_fields_in_expr(condition, non_escaping_news, used);
                }
                if let Some(update) = update {
                    collect_used_new_fields_in_expr(update, non_escaping_news, used);
                }
                collect_used_new_fields_in_stmts(body, non_escaping_news, used);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_used_new_fields_in_stmts(body, non_escaping_news, used);
                if let Some(catch) = catch {
                    collect_used_new_fields_in_stmts(&catch.body, non_escaping_news, used);
                }
                if let Some(finally) = finally {
                    collect_used_new_fields_in_stmts(finally, non_escaping_news, used);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                collect_used_new_fields_in_expr(discriminant, non_escaping_news, used);
                for case in cases {
                    if let Some(test) = &case.test {
                        collect_used_new_fields_in_expr(test, non_escaping_news, used);
                    }
                    collect_used_new_fields_in_stmts(&case.body, non_escaping_news, used);
                }
            }
            Stmt::Labeled { body, .. } => {
                collect_used_new_fields_in_stmts(
                    std::slice::from_ref(body.as_ref()),
                    non_escaping_news,
                    used,
                );
            }
            Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
        }
    }
}

fn collect_used_new_fields_in_expr(
    expr: &perry_hir::Expr,
    non_escaping_news: &HashMap<u32, String>,
    used: &mut HashMap<u32, HashSet<String>>,
) {
    use perry_hir::{ArrayElement, CallArg, Expr};

    match expr {
        Expr::PropertyGet {
            object, property, ..
        }
        | Expr::PropertyUpdate {
            object, property, ..
        } => {
            if let Expr::LocalGet(id) = object.as_ref() {
                if non_escaping_news.contains_key(id) {
                    used.entry(*id).or_default().insert(property.clone());
                    return;
                }
            }
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
        }
        Expr::PropertySet {
            object,
            property,
            value,
            ..
        } => {
            // #9460: a WRITE reserves the field's slot — see this function's
            // doc comment. Without it the store lowering finds no slot and
            // dereferences the dummy `ctx.locals[id]` alloca.
            if let Expr::LocalGet(id) = object.as_ref() {
                if non_escaping_news.contains_key(id) {
                    used.entry(*id).or_default().insert(property.clone());
                    collect_used_new_fields_in_expr(value, non_escaping_news, used);
                    return;
                }
            }
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        // #9460: `o.x = v` lowers to `PutValueSet`, not `PropertySet` — and this
        // walker had NO arm for it at all, so neither the written field nor the
        // value's own nested uses were recorded. Same rule as `PropertySet`
        // above, on the same shape `escape_check.rs`'s `PutValueSet` arm
        // recognises: a static string key with `target` and `receiver` naming
        // the one candidate local.
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            if let (Expr::LocalGet(id), Expr::LocalGet(receiver_id), Expr::String(property)) =
                (target.as_ref(), receiver.as_ref(), key.as_ref())
            {
                if id == receiver_id && non_escaping_news.contains_key(id) {
                    used.entry(*id).or_default().insert(property.clone());
                    collect_used_new_fields_in_expr(value, non_escaping_news, used);
                    return;
                }
            }
            collect_used_new_fields_in_expr(target, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            collect_used_new_fields_in_expr(receiver, non_escaping_news, used);
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. }
        | Expr::MathPow(left, right)
        | Expr::ObjectIs(left, right)
        | Expr::ObjectHasOwn(left, right)
        | Expr::PathRelative(left, right)
        | Expr::PathMatchesGlob(left, right)
        | Expr::PathResolveJoin(left, right)
        | Expr::FsWriteFileSync(left, right)
        | Expr::JsonParseWithReviver(left, right)
        | Expr::PathBasenameExt(left, right) => {
            collect_used_new_fields_in_expr(left, non_escaping_news, used);
            collect_used_new_fields_in_expr(right, non_escaping_news, used);
        }
        Expr::JsonParseReviver { text, reviver } => {
            collect_used_new_fields_in_expr(text, non_escaping_news, used);
            collect_used_new_fields_in_expr(reviver, non_escaping_news, used);
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Await(operand, _)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand)
        | Expr::IsFinite(operand)
        | Expr::IsNaN(operand)
        | Expr::NumberIsNaN(operand)
        | Expr::NumberIsFinite(operand)
        | Expr::NumberIsInteger(operand)
        | Expr::ParseFloat(operand)
        | Expr::ObjectKeys(operand)
        | Expr::ForInKeys(operand)
        | Expr::ObjectValues(operand)
        | Expr::ObjectEntries(operand)
        | Expr::SetSize(operand)
        | Expr::MathSqrt(operand)
        | Expr::MathFloor(operand)
        | Expr::MathCeil(operand)
        | Expr::MathRound(operand)
        | Expr::MathTrunc(operand)
        | Expr::MathSign(operand)
        | Expr::MathAbs(operand)
        | Expr::MathF16round(operand)
        | Expr::MathMinSpread(operand)
        | Expr::MathMaxSpread(operand)
        | Expr::ArrayFrom(operand, _)
        | Expr::ArrayFromArrayLikeHoley(operand)
        | Expr::IteratorFrom(operand)
        | Expr::Uint8ArrayFrom(operand)
        | Expr::JsonParse(operand)
        | Expr::JsonStringify(operand)
        | Expr::JsonRawJson(operand)
        | Expr::JsonIsRawJson(operand)
        | Expr::IteratorToArray(operand)
        | Expr::GetIterator(operand)
        | Expr::GetAsyncIterator(operand)
        | Expr::ForOfToArray(operand)
        | Expr::ForAwaitToArray(operand)
        | Expr::WeakRefNew(operand)
        | Expr::WeakRefDeref(operand)
        | Expr::FinalizationRegistryNew(operand)
        | Expr::QueueMicrotask(operand)
        | Expr::ArrayIsArray(operand)
        | Expr::SetNewFromArray(operand)
        | Expr::Atob(operand)
        | Expr::Btoa(operand) => collect_used_new_fields_in_expr(operand, non_escaping_news, used),
        Expr::JsonParseTyped { text, .. } => {
            collect_used_new_fields_in_expr(text, non_escaping_news, used)
        }
        Expr::ObjectRest {
            object,
            computed_keys,
            ..
        } => {
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
            for key in computed_keys {
                collect_used_new_fields_in_expr(key, non_escaping_news, used);
            }
        }
        Expr::StructuredClone { value, options } => {
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            collect_used_new_fields_in_expr(options, non_escaping_news, used);
        }
        Expr::ProcessNextTick { callback, args } => {
            collect_used_new_fields_in_expr(callback, non_escaping_news, used);
            for a in args {
                collect_used_new_fields_in_expr(a, non_escaping_news, used);
            }
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            collect_used_new_fields_in_expr(condition, non_escaping_news, used);
            collect_used_new_fields_in_expr(then_expr, non_escaping_news, used);
            collect_used_new_fields_in_expr(else_expr, non_escaping_news, used);
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            collect_used_new_fields_in_expr(callee, non_escaping_news, used);
            for arg in args {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::CallSpread { callee, args, .. } => {
            collect_used_new_fields_in_expr(callee, non_escaping_news, used);
            for arg in args {
                match arg {
                    CallArg::Expr(e) | CallArg::Spread(e) => {
                        collect_used_new_fields_in_expr(e, non_escaping_news, used)
                    }
                }
            }
        }
        Expr::NativeMethodCall { object, args, .. } => {
            if let Some(object) = object {
                collect_used_new_fields_in_expr(object, non_escaping_news, used);
            }
            for arg in args {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
            collect_used_new_fields_in_expr(index, non_escaping_news, used);
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
            collect_used_new_fields_in_expr(index, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        Expr::IndexUpdate { object, index, .. } => {
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
            collect_used_new_fields_in_expr(index, non_escaping_news, used);
        }
        Expr::Array(elements, _) => {
            for element in elements {
                collect_used_new_fields_in_expr(element, non_escaping_news, used);
            }
        }
        Expr::ArraySpread(elements) => {
            for element in elements {
                match element {
                    ArrayElement::Expr(e) | ArrayElement::Spread(e) => {
                        collect_used_new_fields_in_expr(e, non_escaping_news, used)
                    }
                    ArrayElement::Hole => {}
                }
            }
        }
        Expr::Object(props) => {
            for (_, value) in props {
                collect_used_new_fields_in_expr(value, non_escaping_news, used);
            }
        }
        Expr::ObjectSpread { parts } => {
            for value in parts.iter().flatten() {
                collect_used_new_fields_in_expr(value, non_escaping_news, used);
            }
        }
        Expr::New { args, .. }
        | Expr::SuperCall(args, _)
        | Expr::StaticMethodCall { args, .. }
        | Expr::SuperMethodCall { args, .. }
        | Expr::MathMin(args)
        | Expr::MathMax(args)
        | Expr::PathJoin(args)
        | Expr::PathWin32Join(args) => {
            for arg in args {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::ObjectSuperPropertyGet {
            home,
            key,
            receiver,
        } => {
            collect_used_new_fields_in_expr(home, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(receiver, non_escaping_news, used);
        }
        Expr::SuperPropertySet { key, value, .. } => {
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        Expr::ObjectSuperPropertySet {
            home,
            key,
            value,
            receiver,
        } => {
            collect_used_new_fields_in_expr(home, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            collect_used_new_fields_in_expr(receiver, non_escaping_news, used);
        }
        Expr::ObjectSuperMethodCall {
            home,
            key,
            receiver,
            args,
            ..
        } => {
            collect_used_new_fields_in_expr(home, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(receiver, non_escaping_news, used);
            for arg in args {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::NewDynamic { callee, args, .. } => {
            collect_used_new_fields_in_expr(callee, non_escaping_news, used);
            for arg in args {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::LocalSet(_, value) => collect_used_new_fields_in_expr(value, non_escaping_news, used),
        Expr::Sequence(values) => {
            for value in values {
                collect_used_new_fields_in_expr(value, non_escaping_news, used);
            }
        }
        Expr::Closure { body, .. } => {
            collect_used_new_fields_in_stmts(body, non_escaping_news, used);
        }
        Expr::ArrayMap { array, callback }
        | Expr::ArrayFilter { array, callback }
        | Expr::ArraySome { array, callback }
        | Expr::ArrayEvery { array, callback }
        | Expr::ArrayFind { array, callback }
        | Expr::ArrayFindIndex { array, callback }
        | Expr::ArrayFindLast { array, callback }
        | Expr::ArrayFindLastIndex { array, callback }
        | Expr::ArrayForEach { array, callback }
        | Expr::ArrayFlatMap { array, callback }
        | Expr::ArraySort {
            array,
            comparator: callback,
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(callback, non_escaping_news, used);
        }
        Expr::ArrayReduce {
            array,
            callback,
            initial,
        }
        | Expr::ArrayReduceRight {
            array,
            callback,
            initial,
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(callback, non_escaping_news, used);
            if let Some(initial) = initial {
                collect_used_new_fields_in_expr(initial, non_escaping_news, used);
            }
        }
        Expr::ArrayPush { value, .. }
        | Expr::ArrayUnshift { value, .. }
        | Expr::SetAdd { value, .. }
        | Expr::StaticFieldSet { value, .. } => {
            collect_used_new_fields_in_expr(value, non_escaping_news, used)
        }
        Expr::ArraySplice {
            start,
            delete_count,
            items,
            ..
        } => {
            collect_used_new_fields_in_expr(start, non_escaping_news, used);
            if let Some(delete_count) = delete_count {
                collect_used_new_fields_in_expr(delete_count, non_escaping_news, used);
            }
            for item in items {
                collect_used_new_fields_in_expr(item, non_escaping_news, used);
            }
        }
        Expr::MapSet { map, key, value } => {
            collect_used_new_fields_in_expr(map, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        Expr::MapGet { map, key } | Expr::MapHas { map, key } | Expr::MapDelete { map, key } => {
            collect_used_new_fields_in_expr(map, non_escaping_news, used);
            collect_used_new_fields_in_expr(key, non_escaping_news, used);
        }
        Expr::SetHas { set, value } | Expr::SetDelete { set, value } => {
            collect_used_new_fields_in_expr(set, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        Expr::ErrorNew(opt, _) | Expr::Yield { value: opt, .. } => {
            if let Some(value) = opt {
                collect_used_new_fields_in_expr(value, non_escaping_news, used);
            }
        }
        Expr::ArrayJoin { array, separator } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            if let Some(separator) = separator {
                collect_used_new_fields_in_expr(separator, non_escaping_news, used);
            }
        }
        Expr::ArraySlice {
            array, start, end, ..
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(start, non_escaping_news, used);
            if let Some(end) = end {
                collect_used_new_fields_in_expr(end, non_escaping_news, used);
            }
        }
        Expr::ArrayIncludes {
            array,
            value,
            from_index,
        }
        | Expr::ArrayIndexOf {
            array,
            value,
            from_index,
        }
        | Expr::ArrayLastIndexOf {
            array,
            value,
            from_index,
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            if let Some(fi) = from_index {
                collect_used_new_fields_in_expr(fi, non_escaping_news, used);
            }
        }
        Expr::I18nString { params, .. } => {
            for (_, value) in params {
                collect_used_new_fields_in_expr(value, non_escaping_news, used);
            }
        }
        Expr::ParseInt { string, radix } => {
            collect_used_new_fields_in_expr(string, non_escaping_news, used);
            if let Some(radix) = radix {
                collect_used_new_fields_in_expr(radix, non_escaping_news, used);
            }
        }
        Expr::JsonStringifyFull(value, replacer, indent) => {
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            collect_used_new_fields_in_expr(replacer, non_escaping_news, used);
            collect_used_new_fields_in_expr(indent, non_escaping_news, used);
        }
        Expr::In { property, object } => {
            collect_used_new_fields_in_expr(property, non_escaping_news, used);
            collect_used_new_fields_in_expr(object, non_escaping_news, used);
        }
        Expr::InstanceOf { expr, ty_expr, .. } => {
            collect_used_new_fields_in_expr(expr, non_escaping_news, used);
            if let Some(t) = ty_expr {
                collect_used_new_fields_in_expr(t, non_escaping_news, used);
            }
        }
        Expr::ProcessOn { event, handler } => {
            collect_used_new_fields_in_expr(event, non_escaping_news, used);
            collect_used_new_fields_in_expr(handler, non_escaping_news, used);
        }
        Expr::FinalizationRegistryRegister {
            registry,
            target,
            held,
            token,
        } => {
            collect_used_new_fields_in_expr(registry, non_escaping_news, used);
            collect_used_new_fields_in_expr(target, non_escaping_news, used);
            collect_used_new_fields_in_expr(held, non_escaping_news, used);
            if let Some(token) = token {
                collect_used_new_fields_in_expr(token, non_escaping_news, used);
            }
        }
        Expr::FinalizationRegistryUnregister { registry, token } => {
            collect_used_new_fields_in_expr(registry, non_escaping_news, used);
            collect_used_new_fields_in_expr(token, non_escaping_news, used);
        }
        Expr::ArrayFromMapped {
            iterable,
            map_fn,
            this_arg,
        } => {
            collect_used_new_fields_in_expr(iterable, non_escaping_news, used);
            collect_used_new_fields_in_expr(map_fn, non_escaping_news, used);
            if let Some(t) = this_arg {
                collect_used_new_fields_in_expr(t, non_escaping_news, used);
            }
        }
        Expr::ObjectGroupBy {
            items: iterable,
            key_fn: map_fn,
        }
        | Expr::MapGroupBy {
            items: iterable,
            key_fn: map_fn,
        } => {
            collect_used_new_fields_in_expr(iterable, non_escaping_news, used);
            collect_used_new_fields_in_expr(map_fn, non_escaping_news, used);
        }
        Expr::ArrayToSorted { array, comparator } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            if let Some(comparator) = comparator {
                collect_used_new_fields_in_expr(comparator, non_escaping_news, used);
            }
        }
        Expr::ArrayToReversed { array }
        | Expr::ArrayReverseValue { receiver: array }
        | Expr::ArrayFlat { array }
        | Expr::ArrayEntries(array)
        | Expr::ArrayKeys(array)
        | Expr::ArrayValues(array) => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
        }
        Expr::ArrayToSpliced {
            array,
            start,
            delete_count,
            items,
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(start, non_escaping_news, used);
            collect_used_new_fields_in_expr(delete_count, non_escaping_news, used);
            for item in items {
                collect_used_new_fields_in_expr(item, non_escaping_news, used);
            }
        }
        Expr::ArrayWith {
            array,
            index,
            value,
        } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(index, non_escaping_news, used);
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
        }
        Expr::ArrayCopyWithin {
            target, start, end, ..
        } => {
            collect_used_new_fields_in_expr(target, non_escaping_news, used);
            collect_used_new_fields_in_expr(start, non_escaping_news, used);
            if let Some(end) = end {
                collect_used_new_fields_in_expr(end, non_escaping_news, used);
            }
        }
        Expr::ArrayCopyWithinValue {
            receiver,
            target,
            start,
            end,
        } => {
            collect_used_new_fields_in_expr(receiver, non_escaping_news, used);
            collect_used_new_fields_in_expr(target, non_escaping_news, used);
            collect_used_new_fields_in_expr(start, non_escaping_news, used);
            if let Some(end) = end {
                collect_used_new_fields_in_expr(end, non_escaping_news, used);
            }
        }
        Expr::ArrayAt { array, index } => {
            collect_used_new_fields_in_expr(array, non_escaping_news, used);
            collect_used_new_fields_in_expr(index, non_escaping_news, used);
        }
        Expr::TypedArrayNew { arg, .. } => {
            if let Some(arg) = arg {
                collect_used_new_fields_in_expr(arg, non_escaping_news, used);
            }
        }
        Expr::ChildProcessExecSync { command, options } => {
            collect_used_new_fields_in_expr(command, non_escaping_news, used);
            if let Some(options) = options {
                collect_used_new_fields_in_expr(options, non_escaping_news, used);
            }
        }
        Expr::ChildProcessSpawnSync {
            command,
            args,
            options,
        }
        | Expr::ChildProcessSpawn {
            command,
            args,
            options,
        } => {
            collect_used_new_fields_in_expr(command, non_escaping_news, used);
            if let Some(args) = args {
                collect_used_new_fields_in_expr(args, non_escaping_news, used);
            }
            if let Some(options) = options {
                collect_used_new_fields_in_expr(options, non_escaping_news, used);
            }
        }
        Expr::ChildProcessExec {
            command,
            options,
            callback,
        } => {
            collect_used_new_fields_in_expr(command, non_escaping_news, used);
            if let Some(options) = options {
                collect_used_new_fields_in_expr(options, non_escaping_news, used);
            }
            if let Some(callback) = callback {
                collect_used_new_fields_in_expr(callback, non_escaping_news, used);
            }
        }
        Expr::ChildProcessExecFile {
            file,
            args,
            options,
            callback,
        } => {
            collect_used_new_fields_in_expr(file, non_escaping_news, used);
            if let Some(args) = args {
                collect_used_new_fields_in_expr(args, non_escaping_news, used);
            }
            if let Some(options) = options {
                collect_used_new_fields_in_expr(options, non_escaping_news, used);
            }
            if let Some(callback) = callback {
                collect_used_new_fields_in_expr(callback, non_escaping_news, used);
            }
        }
        Expr::ChildProcessExecFileSync {
            file,
            args,
            options,
        } => {
            collect_used_new_fields_in_expr(file, non_escaping_news, used);
            if let Some(args) = args {
                collect_used_new_fields_in_expr(args, non_escaping_news, used);
            }
            if let Some(options) = options {
                collect_used_new_fields_in_expr(options, non_escaping_news, used);
            }
        }
        Expr::ChildProcessSpawnBackground {
            command,
            args,
            log_file,
            env_json,
        } => {
            collect_used_new_fields_in_expr(command, non_escaping_news, used);
            if let Some(args) = args {
                collect_used_new_fields_in_expr(args, non_escaping_news, used);
            }
            collect_used_new_fields_in_expr(log_file, non_escaping_news, used);
            if let Some(env_json) = env_json {
                collect_used_new_fields_in_expr(env_json, non_escaping_news, used);
            }
        }
        Expr::ChildProcessGetProcessStatus(handle) | Expr::ChildProcessKillProcess(handle) => {
            collect_used_new_fields_in_expr(handle, non_escaping_news, used);
        }
        Expr::FetchGetWithAuth { url, auth_header } => {
            collect_used_new_fields_in_expr(url, non_escaping_news, used);
            collect_used_new_fields_in_expr(auth_header, non_escaping_news, used);
        }
        Expr::FetchPostWithAuth {
            url,
            auth_header,
            body,
        } => {
            collect_used_new_fields_in_expr(url, non_escaping_news, used);
            collect_used_new_fields_in_expr(auth_header, non_escaping_news, used);
            collect_used_new_fields_in_expr(body, non_escaping_news, used);
        }
        Expr::JsonStringifyPretty {
            value,
            replacer,
            space,
        } => {
            collect_used_new_fields_in_expr(value, non_escaping_news, used);
            if let Some(replacer) = replacer {
                collect_used_new_fields_in_expr(replacer, non_escaping_news, used);
            }
            collect_used_new_fields_in_expr(space, non_escaping_news, used);
        }
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::Bool(_)
        | Expr::String(_)
        | Expr::Undefined
        | Expr::Null
        | Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::This
        | Expr::FuncRef(_)
        | Expr::ClassMethodHome { .. }
        | Expr::ClassRef(_)
        | Expr::ExternFuncRef { .. }
        | Expr::DateNow
        | Expr::PerformanceNow
        | Expr::MapNew
        | Expr::SetNew
        | Expr::EnumMember { .. }
        | Expr::StaticFieldGet { .. }
        | Expr::RegExp { .. }
        | Expr::Uint8ArrayNew(None)
        | Expr::ArrayPop(_)
        | Expr::ArrayShift(_)
        | Expr::Update { .. }
        | Expr::BigInt(_) => {}
        // Every other variant: walk its operands. A field read this
        // collector does not see gets no slot, and the scalar read of a
        // missing slot folds to `undefined`, so skipping a variant is not
        // conservative. A `ClassExprFresh` heritage operand
        // (`class M extends mod.Base` with `mod` scalar-replaced) read
        // `undefined` and threw "Class extends value is not a constructor"
        // (#9502). Reserving a slot for a field that turns out unread costs
        // one alloca.
        _ => perry_hir::walker::walk_expr_children(expr, &mut |child| {
            collect_used_new_fields_in_expr(child, non_escaping_news, used)
        }),
    }
}

// ── Escape analysis for scalar replacement of non-escaping array literals ──

/// Upper bound on array length for scalar replacement. Larger literals pay
/// per-element alloca + store even when every slot is dead, and the gain over
/// the exact-sized arena allocator shrinks as N grows. 16 matches the old
/// `MIN_ARRAY_CAPACITY` ceiling so we cover every size the previous allocator
/// would have padded anyway.
pub(crate) const MAX_SCALAR_ARRAY_LEN: usize = 16;
