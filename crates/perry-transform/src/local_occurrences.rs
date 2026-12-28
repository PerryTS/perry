//! Complete LocalId census shared by nonescaping-object projections.
use perry_hir::types::{FuncId, LocalId};
use perry_hir::walker::walk_expr_children;
use perry_hir::{BinaryOp, Decorator, Export, Expr, Function, Module, Param, Stmt};
use std::collections::{HashMap, HashSet};
type Counts = HashMap<LocalId, usize>;

pub(crate) fn bump(counts: &mut Counts, id: LocalId) {
    *counts.entry(id).or_insert(0) += 1;
}

/// Count every place a LocalId appears, in every container of the module.
/// Over-counting only makes the pass bail; the container list mirrors
/// `generator::compute_max_local_id` so nothing is under-counted.
pub(crate) fn count_module_occurrences(module: &Module) -> Counts {
    count_module(module, false)
}

/// Which locals anything in the module writes, taken once before a pass
/// that substitutes call arguments for parameters.
pub(crate) struct WriteCensus {
    writes: Counts,
    /// Locals that only ever hold a primitive: declared by a `let` whose
    /// initializer is primitive whatever its operands hold
    /// ([`primitive_valued`]), and never stored anything else.
    primitive_only: HashSet<LocalId>,
    /// Locals declared by a `let` whose initializer gives a Number or throws
    /// ([`number_valued`]), by every one of them.
    number_lets: HashSet<LocalId>,
    /// The loop helpers whose calls the inliner replaces by their bodies.
    helpers: HashSet<FuncId>,
    copies: crate::inline::LoopHelperCopies,
    /// Locals only the body that declares them writes. Taken only with
    /// helpers, as the next.
    private: HashSet<LocalId>,
    /// Parameters with a default.
    defaulted: HashSet<LocalId>,
    /// Ids from here on were allocated after the census; it knows nothing
    /// about their writes.
    limit: LocalId,
}

impl WriteCensus {
    pub(crate) fn of(module: &Module) -> Self {
        let counter = count_module_with(module, true);
        let mut primitive_only = counter.primitive_lets;
        primitive_only.retain(|id| !counter.other_stores.contains(id));
        let number_lets = settle_number_lets(
            counter.number_lets,
            counter.product_lets,
            &counter.other_lets,
            &counter.counts,
        );
        Self {
            writes: counter.counts,
            primitive_only,
            number_lets,
            helpers: HashSet::new(),
            copies: Default::default(),
            private: HashSet::new(),
            defaulted: HashSet::new(),
            limit: crate::generator::compute_max_local_id(module).saturating_add(1),
        }
    }

    /// `helpers`: see [`crate::inline`]'s loop helpers.
    pub(crate) fn with_helpers(
        mut self,
        module: &Module,
        helpers: HashSet<FuncId>,
        copies: crate::inline::LoopHelperCopies,
    ) -> Self {
        self.copies = copies;
        if !helpers.is_empty() {
            let mut counter = Counter::new(true);
            counter.sharing = Some(Sharing::default());
            count_module_into(module, &mut counter);
            let sharing = counter.sharing.unwrap_or_default();
            self.private = sharing.private();
            self.defaulted = sharing.defaulted;
        }
        self.helpers = helpers;
        self
    }

    /// A read of a local only its own body writes: no code that runs in
    /// place of a call changes it, unless that code itself names the local.
    pub(crate) fn is_private_read(&self, expr: &Expr) -> bool {
        matches!(expr, Expr::LocalGet(id) if self.private.contains(id))
    }

    /// `if (p === undefined) p = <default>`, the start of a function whose
    /// parameter `p` has a default.
    pub(crate) fn is_default_test(&self, condition: &Expr) -> bool {
        matches!(condition, Expr::Compare { left, right, .. }
            if matches!((left.as_ref(), right.as_ref()),
                (Expr::LocalGet(id), Expr::Undefined) if self.defaulted.contains(id)))
    }

    pub(crate) fn is_helper(&self, id: FuncId) -> bool {
        self.helpers.contains(&id)
    }

    /// Takes one of the copies the call of `helper` at `byte_offset` has left.
    pub(crate) fn take_copy(&self, helper: FuncId, byte_offset: u32) -> bool {
        self.copies.take(helper, byte_offset)
    }

    pub(crate) fn has_helpers(&self) -> bool {
        !self.helpers.is_empty()
    }

    /// A census of a module that writes no local (unit tests).
    #[cfg(test)]
    pub(crate) fn unwritten() -> Self {
        Self {
            writes: Counts::new(),
            primitive_only: HashSet::new(),
            number_lets: HashSet::new(),
            helpers: HashSet::new(),
            copies: Default::default(),
            private: HashSet::new(),
            defaulted: HashSet::new(),
            limit: LocalId::MAX,
        }
    }

    /// True unless the census shows `id` is never written.
    pub(crate) fn may_be_written(&self, id: LocalId) -> bool {
        id >= self.limit || self.writes.contains_key(&id)
    }

    /// True when the census shows at most one write of `id` in the module.
    pub(crate) fn written_at_most_once(&self, id: LocalId) -> bool {
        id < self.limit && self.writes.get(&id).is_none_or(|n| *n <= 1)
    }

    pub(crate) fn limit(&self) -> LocalId {
        self.limit
    }

    /// Evaluating `expr` does nothing and gives the same value before and
    /// after any code that runs in this place: a read of a local nothing in
    /// the module writes, or arithmetic over such locals and literals that
    /// are Numbers (no conversion, and no BigInt to throw on).
    pub(crate) fn is_fixed(&self, expr: &Expr) -> bool {
        matches!(expr, Expr::LocalGet(id) if !self.may_be_written(*id))
            || self.is_fixed_number(expr)
    }

    fn is_fixed_number(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Integer(_) | Expr::Number(_) => true,
            // Read before its `let` ran, a `var` is `undefined`: no effect.
            Expr::LocalGet(id) => !self.may_be_written(*id) && self.number_lets.contains(id),
            Expr::Binary { .. } => {
                perry_hir::walker::all_expr_children(expr, |child| self.is_fixed_number(child))
            }
            _ => false,
        }
    }

    /// An argument that may be substituted for its parameter: nothing the
    /// callee's body or a later argument does can change what it reads. A
    /// literal, or a read of a local that nothing in the module writes. A
    /// read of any other local, or of a global, is evaluated where the call
    /// is: substituting it would move the read past the body's effects.
    pub(crate) fn is_stable_arg(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Integer(_)
            | Expr::Number(_)
            | Expr::Bool(_)
            | Expr::String(_)
            | Expr::WtfString(_)
            | Expr::Null
            | Expr::Undefined => true,
            Expr::LocalGet(x) => !self.may_be_written(*x),
            _ => false,
        }
    }

    /// The value of `arg` is a primitive whatever the program does: its
    /// conversions (`valueOf`, `toString`) run no code.
    fn primitive_arg(&self, arg: &Expr) -> bool {
        match arg {
            Expr::LocalGet(x) => *x < self.limit && self.primitive_only.contains(x),
            other => primitive_valued(other),
        }
    }

    /// The one rule for substituting the argument at `index` for its
    /// parameter in an inlined `body`. First [`Self::is_stable_arg`]. Second,
    /// a read of any local, written or not, when the read cannot move past
    /// anything that could change it (`arg_read_order`): no later argument
    /// can run code or store to the local, and every read of the parameter
    /// in the body comes before anything in the body that could. An operator
    /// over parameters whose arguments are primitive runs no code.
    pub(crate) fn substitutes_arg(
        &self,
        params: &[Param],
        args: &[Expr],
        index: usize,
        body: &[Stmt],
    ) -> bool {
        use crate::arg_read_order::{enabled, may_run_code, reads_precede_effects};
        let arg = &args[index];
        if self.is_stable_arg(arg) {
            return true;
        }
        let Expr::LocalGet(local) = arg else {
            return false;
        };
        if !enabled() || args[index + 1..].iter().any(|a| may_run_code(a, *local)) {
            return false;
        }
        // A parameter with no argument is `undefined`.
        let primitive = params
            .iter()
            .enumerate()
            .filter(|(i, _)| args.get(*i).is_none_or(|a| self.primitive_arg(a)))
            .map(|(_, p)| p.id)
            .collect();
        reads_precede_effects(body, params[index].id, *local, primitive)
    }
}

/// An expression whose value is a Number whatever its other operands hold
/// (one with a BigInt operand throws instead of giving a value).
fn number_valued(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(_) | Expr::Number(_) => true,
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add => number_valued(left) && number_valued(right),
            BinaryOp::UShr => true,
            _ => number_valued(left) || number_valued(right),
        },
        _ => false,
    }
}

/// `g * PAGE_WORDS`: gives a Number, or throws, if one of these locals holds
/// a Number.
fn number_if_any(expr: &Expr) -> Option<[Option<LocalId>; 2]> {
    let Expr::Binary {
        op, left, right, ..
    } = expr
    else {
        return None;
    };
    let local = |e: &Expr| match e {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    };
    let any = [local(left), local(right)];
    (*op != BinaryOp::Add && any != [None, None]).then_some(any)
}

/// The locals that hold a Number by every one of their `let`s. A local read
/// before its `let` ran is `undefined`, which gives NaN or throws.
fn settle_number_lets(
    mut numbers: HashSet<LocalId>,
    mut open: Vec<(LocalId, [Option<LocalId>; 2])>,
    others: &HashSet<LocalId>,
    writes: &Counts,
) -> HashSet<LocalId> {
    loop {
        let before = open.len();
        let unsettled: HashSet<LocalId> = open.iter().map(|(id, _)| *id).collect();
        open.retain(|(id, any)| {
            let known = any.iter().flatten().any(|x| {
                numbers.contains(x)
                    && !unsettled.contains(x)
                    && !others.contains(x)
                    && !writes.contains_key(x)
            });
            if known {
                numbers.insert(*id);
            }
            !known
        });
        if open.len() == before {
            numbers.retain(|id| !others.contains(id) && !unsettled.contains(id));
            return numbers;
        }
    }
}

/// An expression whose value is a primitive whatever its operands hold: a
/// literal, or an operator that always yields one. A read of a local is not
/// (an annotation is not a proof), so substituting arguments for reads
/// never changes the answer.
pub(crate) fn primitive_valued(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::Bool(_)
        | Expr::String(_)
        | Expr::WtfString(_)
        | Expr::BigInt(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Unary { .. }
        | Expr::Update { .. } => true,
        Expr::Logical { left, right, .. } => primitive_valued(left) && primitive_valued(right),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => primitive_valued(then_expr) && primitive_valued(else_expr),
        _ => false,
    }
}

/// Every place a LocalId appears inside `stmts` and everything nested in
/// them, by the same rules as [`count_module_occurrences`].
pub(crate) fn count_list_occurrences(stmts: &[Stmt]) -> Counts {
    let mut counter = Counter::new(false);
    count_stmts(stmts, &mut counter);
    counter.counts
}

/// The locals that occur outside of the statement list that declares them.
///
/// A `let` or `const` is in scope in its own list and the lists nested in it,
/// with exceptions: the cases of a `switch` are lists of one scope, the body of
/// a `for` is no part of the list of its head, and a `var` belongs to the whole
/// function. A pass that removes a declaration after it rewrote the uses it
/// found in the list must leave these alone. An exported local is one of them:
/// its consumers are not in this HIR.
///
/// Two lists can declare one local. The copies of a closure that the inliner
/// leaves do, and each reads only its own declaration. A declaration nested in
/// the list of another, or one without a value, is a `var` again: a use may
/// read what the other one stored. So may a use before the declaration.
pub(crate) fn locals_used_outside_their_list(module: &Module) -> HashSet<LocalId> {
    let mut counter = Counter::new(false);
    counter.lists = Some(DeclaringLists::default());
    count_module_into(module, &mut counter);
    let mut outside = counter
        .lists
        .map_or_else(HashSet::new, |lists| lists.outside);
    outside.extend(collect_exported_local_ids(module));
    outside
}

fn collect_exported_local_ids(module: &Module) -> HashSet<LocalId> {
    let mut exported_names: HashSet<&str> =
        module.exported_objects.iter().map(String::as_str).collect();
    exported_names.extend(module.exports.iter().filter_map(|export| match export {
        Export::Named { local, .. } => Some(local.as_str()),
        Export::ReExport { .. } | Export::ExportAll { .. } | Export::NamespaceReExport { .. } => {
            None
        }
    }));

    module
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } if exported_names.contains(name.as_str()) => Some(*id),
            _ => None,
        })
        .collect()
}

/// The locals `f` writes (`LocalSet` / `Update` targets) in its parameter
/// defaults, its body and every closure nested in it: [`count_module`]'s
/// writes-only census over one function.
pub(crate) fn count_function_writes(f: &Function) -> Counts {
    let mut counter = Counter::new(true);
    count_function(f, &mut counter);
    counter.counts
}

/// `writes_only`: count just `LocalSet` / `Update` targets.
pub(crate) fn count_module(module: &Module, writes_only: bool) -> Counts {
    count_module_with(module, writes_only).counts
}

fn count_module_with(module: &Module, writes_only: bool) -> Counter {
    let mut counter = Counter::new(writes_only);
    count_module_into(module, &mut counter);
    counter
}

fn count_module_into(module: &Module, c: &mut Counter) {
    for f in &module.functions {
        count_function(f, c);
    }
    count_stmts(&module.init, c);
    for g in &module.globals {
        c.any(g.id);
        if let Some(init) = &g.init {
            count_expr(init, c);
        }
    }
    for class in &module.classes {
        for f in class
            .constructor
            .iter()
            .chain(&class.methods)
            .chain(&class.static_methods)
            .chain(class.getters.iter().map(|(_, f)| f))
            .chain(class.setters.iter().map(|(_, f)| f))
        {
            count_function(f, c);
        }
        for m in &class.computed_members {
            count_expr(&m.key_expr, c);
            count_function(&m.function, c);
        }
        for field in class.fields.iter().chain(&class.static_fields) {
            if let Some(init) = &field.init {
                count_expr(init, c);
            }
            if let Some(key) = &field.key_expr {
                count_expr(key, c);
            }
            count_decorators(&field.decorators, c);
        }
        count_decorators(&class.decorators, c);
        if let Some(e) = &class.extends_expr {
            count_expr(e, c);
        }
    }
}

/// What [`WriteCensus::with_helpers`] asks of the walk besides the writes.
#[derive(Default)]
struct Sharing {
    /// The function or closure the walk is in; 0 is the module's top level.
    body: usize,
    bodies: usize,
    /// The body that declares a local; `None` for two.
    declared: HashMap<LocalId, Option<usize>>,
    written: HashSet<(LocalId, usize)>,
    /// Parameters `arguments` may write.
    aliased: HashSet<LocalId>,
    defaulted: HashSet<LocalId>,
    /// A direct `eval` may write any local by its name.
    by_name: bool,
}

impl Sharing {
    fn declare(&mut self, id: LocalId) {
        let body = self.body;
        self.declared
            .entry(id)
            .and_modify(|b| *b = b.filter(|b| *b == body))
            .or_insert(Some(body));
    }

    fn private(&self) -> HashSet<LocalId> {
        if self.by_name {
            return HashSet::new();
        }
        let home = |id: &LocalId| self.declared.get(id).copied().flatten();
        let mut private: HashSet<LocalId> = self
            .declared
            .keys()
            .filter(|id| home(id).is_some() && !self.aliased.contains(id))
            .copied()
            .collect();
        for (id, body) in &self.written {
            if home(id) != Some(*body) {
                private.remove(id);
            }
        }
        private
    }
}

/// What [`locals_used_outside_their_list`] asks of the walk.
#[derive(Default)]
struct DeclaringLists {
    /// The locals of the lists the walk is in.
    open: HashSet<LocalId>,
    /// The locals of every list so far, and whether each declaration of one
    /// gives it a value.
    declared: HashMap<LocalId, bool>,
    /// The locals of an earlier list that the innermost list declares again
    /// further on.
    again: HashSet<LocalId>,
    outside: HashSet<LocalId>,
}

impl DeclaringLists {
    fn enter(&mut self, stmts: &[Stmt]) -> Vec<LocalId> {
        let mut entered: HashMap<LocalId, bool> = HashMap::new();
        for s in stmts {
            if let Stmt::Let { id, init, .. } = s {
                *entered.entry(*id).or_insert(true) &= init.is_some();
            }
        }
        entered.retain(|id, has_value| {
            let earlier = self.declared.insert(*id, *has_value);
            let nested = !self.open.insert(*id);
            if nested || earlier.is_some_and(|earlier| !(earlier && *has_value)) {
                self.outside.insert(*id);
            } else if earlier.is_some() {
                self.again.insert(*id);
            }
            !nested
        });
        entered.into_keys().collect()
    }
}

struct Counter {
    sharing: Option<Sharing>,
    lists: Option<DeclaringLists>,
    counts: Counts,
    writes_only: bool,
    /// `let` locals whose initializer is [`primitive_valued`].
    primitive_lets: HashSet<LocalId>,
    /// `let` locals whose initializer is [`number_valued`], and the others.
    number_lets: HashSet<LocalId>,
    other_lets: HashSet<LocalId>,
    /// `let` locals that are Numbers if one of the locals is
    /// ([`number_if_any`]).
    product_lets: Vec<(LocalId, [Option<LocalId>; 2])>,
    /// Locals stored a value that is not, or by something that is no plain
    /// store.
    other_stores: HashSet<LocalId>,
}

impl Counter {
    fn new(writes_only: bool) -> Self {
        Counter {
            sharing: None,
            lists: None,
            counts: Counts::new(),
            writes_only,
            primitive_lets: HashSet::new(),
            number_lets: HashSet::new(),
            other_lets: HashSet::new(),
            product_lets: Vec::new(),
            other_stores: HashSet::new(),
        }
    }

    /// The walk goes into a function or closure: the body it leaves.
    fn enter(&mut self) -> usize {
        self.sharing.as_mut().map_or(0, |s| {
            s.bodies += 1;
            std::mem::replace(&mut s.body, s.bodies)
        })
    }

    fn leave(&mut self, outer: usize) {
        if let Some(s) = &mut self.sharing {
            s.body = outer;
        }
    }

    fn declare(&mut self, id: LocalId) {
        if let Some(s) = &mut self.sharing {
            s.declare(id);
        }
    }

    fn param(&mut self, p: &Param) {
        let Some(s) = &mut self.sharing else {
            return;
        };
        s.declare(p.id);
        if p.default.is_some() {
            s.defaulted.insert(p.id);
        }
        if let Some(meta) = &p.arguments_object {
            let aliased = meta.mapped_parameter_ids.iter().map(|(_, id)| *id);
            s.aliased.extend(aliased);
        }
    }

    fn occurs(&mut self, id: LocalId) {
        if let Some(lists) = &mut self.lists
            && (!lists.open.contains(&id) || lists.again.contains(&id))
        {
            lists.outside.insert(id);
        }
    }

    /// Any occurrence that is not a write.
    fn any(&mut self, id: LocalId) {
        self.occurs(id);
        if !self.writes_only {
            bump(&mut self.counts, id);
        }
    }

    fn write(&mut self, id: LocalId) {
        self.occurs(id);
        if let Some(s) = &mut self.sharing {
            s.written.insert((id, s.body));
        }
        bump(&mut self.counts, id);
    }
}

fn count_decorators(decorators: &[Decorator], c: &mut Counter) {
    for d in decorators {
        for a in &d.args {
            count_expr(a, c);
        }
    }
}

fn count_params(params: &[Param], c: &mut Counter) {
    for p in params {
        c.any(p.id);
        c.param(p);
        if let Some(d) = &p.default {
            count_expr(d, c);
        }
        count_decorators(&p.decorators, c);
        if let Some(meta) = &p.arguments_object {
            for (_, local) in &meta.mapped_parameter_ids {
                c.any(*local);
            }
        }
    }
}

fn count_function(f: &Function, c: &mut Counter) {
    let outer = c.enter();
    count_params(&f.params, c);
    count_decorators(&f.decorators, c);
    for id in &f.captures {
        c.any(*id);
    }
    count_stmts(&f.body, c);
    c.leave(outer);
}

fn count_stmts(stmts: &[Stmt], c: &mut Counter) {
    let entered = c.lists.as_mut().map(|lists| lists.enter(stmts));
    for s in stmts {
        count_stmt(s, c);
    }
    if let (Some(lists), Some(entered)) = (&mut c.lists, entered) {
        for id in entered {
            lists.open.remove(&id);
        }
    }
}

fn count_stmt(stmt: &Stmt, c: &mut Counter) {
    match stmt {
        Stmt::Let { id, init, .. } => {
            c.declare(*id);
            // A second `let` of the same id (a rebuilt frame) with any other
            // initializer, or none, takes the local out.
            if init.as_ref().is_some_and(number_valued) {
                c.number_lets.insert(*id);
            } else if let Some(any) = init.as_ref().and_then(number_if_any) {
                c.product_lets.push((*id, any));
            } else {
                c.other_lets.insert(*id);
            }
            if init.as_ref().is_some_and(primitive_valued) {
                c.primitive_lets.insert(*id);
            } else {
                c.other_stores.insert(*id);
            }
            if let Some(e) = init {
                count_expr(e, c);
            }
            if let Some(lists) = &mut c.lists {
                lists.again.remove(id);
            }
            c.any(*id);
        }
        Stmt::Expr(e) | Stmt::Throw(e) => count_expr(e, c),
        Stmt::Return(e, _) => {
            if let Some(e) = e {
                count_expr(e, c);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            count_expr(condition, c);
            count_stmts(then_branch, c);
            if let Some(b) = else_branch {
                count_stmts(b, c);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            count_expr(condition, c);
            count_stmts(body, c);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                count_stmt(i, c);
            }
            if let Some(e) = condition {
                count_expr(e, c);
            }
            if let Some(e) = update {
                count_expr(e, c);
            }
            count_stmts(body, c);
        }
        Stmt::Labeled { body, .. } => count_stmt(body, c),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            count_stmts(body, c);
            if let Some(catch) = catch {
                if let Some((id, _)) = catch.param {
                    c.any(id);
                    c.declare(id);
                }
                count_stmts(&catch.body, c);
            }
            if let Some(f) = finally {
                count_stmts(f, c);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            count_expr(discriminant, c);
            for case in cases {
                if let Some(t) = &case.test {
                    count_expr(t, c);
                }
                count_stmts(&case.body, c);
            }
        }
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) | Stmt::ReleaseBoxes(ids) => {
            for id in ids {
                c.any(*id);
            }
        }
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
    }
}

fn count_expr(expr: &Expr, c: &mut Counter) {
    match expr {
        Expr::LocalGet(id) | Expr::ScopedTemp { id, .. } => c.any(*id),
        Expr::WithSet { fallback, .. } => {
            if let perry_hir::WithSetFallback::Local(id) = fallback {
                c.write(*id);
                c.other_stores.insert(*id);
            }
            if let perry_hir::WithSetFallback::ThrowConstAssignment(id) = fallback {
                c.any(*id);
            }
        }
        Expr::ClassExprFresh {
            evaluation_owner: Some(id),
            ..
        } => c.any(*id),
        Expr::LinkGeneratorPrototype {
            i32_controls,
            i1_controls,
            ..
        } => {
            for id in i32_controls.iter().chain(i1_controls) {
                c.any(*id);
            }
        }
        Expr::LocalSet(id, value) => {
            c.write(*id);
            if !primitive_valued(value) {
                c.other_stores.insert(*id);
            }
        }
        // `++` / `--` store a Number or a BigInt.
        Expr::Update { id, .. } => c.write(*id),
        Expr::ArrayPush { array_id, .. }
        | Expr::ArrayPushSpread { array_id, .. }
        | Expr::ArrayUnshift { array_id, .. }
        | Expr::ArraySplice { array_id, .. }
        | Expr::ArrayCopyWithin { array_id, .. } => c.any(*array_id),
        Expr::ArrayPop(id) | Expr::ArrayShift(id) => c.any(*id),
        Expr::SetAdd { set_id, .. } => c.any(*set_id),
        Expr::Closure {
            params,
            body,
            captures,
            mutable_captures,
            ..
        } => {
            let outer = c.enter();
            // Param defaults are reached by the walker below.
            for p in params {
                c.any(p.id);
                c.param(p);
                count_decorators(&p.decorators, c);
                if let Some(meta) = &p.arguments_object {
                    for (_, local) in &meta.mapped_parameter_ids {
                        c.any(*local);
                    }
                }
            }
            for id in captures.iter().chain(mutable_captures) {
                c.any(*id);
            }
            count_stmts(body, c);
            walk_expr_children(expr, &mut |child| count_expr(child, c));
            c.leave(outer);
            return;
        }
        // A direct `eval` writes the locals it is handed by name.
        Expr::ExternFuncRef { name, .. } if name == "js_eval_in_scope" => {
            if let Some(s) = &mut c.sharing {
                s.by_name = true;
            }
        }
        _ => {}
    }
    walk_expr_children(expr, &mut |child| count_expr(child, c));
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::SwitchCase;
    use perry_hir::types::Type;

    fn declare(id: LocalId) -> Stmt {
        Stmt::Let {
            lexical: true,
            byte_offset: 0,
            id,
            name: format!("local{id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Integer(1)),
        }
    }

    fn read(id: LocalId) -> Stmt {
        Stmt::Expr(Expr::LocalGet(id))
    }

    fn branch(then_branch: Vec<Stmt>) -> Stmt {
        Stmt::If {
            condition: Expr::Bool(true),
            then_branch,
            else_branch: None,
        }
    }

    fn outside(init: Vec<Stmt>) -> Vec<LocalId> {
        let mut module = Module::new("test");
        module.init = init;
        let mut ids: Vec<_> = locals_used_outside_their_list(&module)
            .into_iter()
            .collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn a_use_in_a_nested_list_is_inside_the_declaring_list() {
        assert!(outside(vec![declare(1), read(1), branch(vec![read(1)])]).is_empty());
    }

    #[test]
    fn a_case_that_reads_a_binding_of_another_case_is_outside_its_list() {
        let case = |body| SwitchCase { test: None, body };
        let switch = Stmt::Switch {
            byte_offset: 0,
            discriminant: Expr::Integer(0),
            cases: vec![
                case(vec![declare(1), declare(2), read(1), read(2)]),
                case(vec![read(1)]),
            ],
        };
        assert_eq!(outside(vec![switch]), [1]);
    }

    #[test]
    fn the_head_of_a_for_and_a_var_of_a_block_are_outside_their_list() {
        let head = Stmt::For {
            init: Some(Box::new(declare(1))),
            condition: Some(Expr::LocalGet(1)),
            update: None,
            body: vec![read(1)],
        };
        assert_eq!(outside(vec![head]), [1]);
        assert_eq!(outside(vec![branch(vec![declare(1)]), read(1)]), [1]);
        // The declaration a `var` has at the top of its function as well.
        assert_eq!(outside(vec![declare(1), branch(vec![declare(1)])]), [1]);
    }

    #[test]
    fn copies_of_a_closure_body_each_read_their_own_declaration() {
        let copy = || branch(vec![declare(1), read(1)]);
        assert!(outside(vec![copy(), copy()]).is_empty());
        assert_eq!(outside(vec![copy(), copy(), read(1)]), [1]);
        let early = branch(vec![read(1), declare(1)]);
        assert_eq!(outside(vec![copy(), early]), [1]);
        let mut again = declare(1);
        if let Stmt::Let { init, .. } = &mut again {
            *init = None;
        }
        assert_eq!(outside(vec![copy(), branch(vec![again, read(1)])]), [1]);
    }

    #[test]
    fn an_exported_binding_is_used_outside_its_list() {
        let mut module = Module::new("test");
        module.init = vec![declare(1), declare(2)];
        module.exported_objects.push("local2".to_string());
        assert_eq!(locals_used_outside_their_list(&module), HashSet::from([2]));
    }
}
