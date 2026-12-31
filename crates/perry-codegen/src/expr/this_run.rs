//! Where a constructor's run of `this.k = v` stores may continue.
//!
//! A run's stores write their slots without another look at the receiver, on
//! the word of one check (`perry_function_run_admits`,
//! `perry_family_run_admits`). Program code that runs after the check can
//! redefine, delete or freeze a key, so the word is good only for a store
//! that directly follows a store of the run. That is a matter of place, not
//! of what stands between, so nothing is listed here that may not: a run is
//! handed from member to member of one list ([`List`]), by the two lowerings
//! that have one: a statement list and a comma list. A member is lowered as a
//! step ([`step`]). The store that IS a step may take the run the member
//! before it left, and leaves its own; a store anywhere else (an operand, a
//! branch, an argument, a loop's head) neither takes nor leaves one. What a store's value
//! does is that store's own question (`layout_read::run_value`): the run it
//! took is out of reach of any store inside the value.

use super::FamilyRun;
use crate::expr::FnCtx;
use perry_hir::Expr;

/// The run after a step, and the store that left it.
pub(crate) struct Left {
    store: *const Expr,
    run: FamilyRun,
    /// [`List::before`] handed it to the step lowered next.
    offered: bool,
}

/// The run of a constructor's `this` stores while its body is lowered.
#[derive(Default)]
pub(crate) struct State {
    /// Left by the store that ended the step just lowered.
    pub(crate) left: Option<Left>,
    /// The step being lowered when it is a `this.k = v` store.
    step: Option<Step>,
}

/// One list while its members are lowered: the run its last member left and
/// the index of the member that may take it.
#[derive(Default)]
pub(crate) struct List(Option<(usize, Left)>);

impl List {
    pub(crate) fn before(&mut self, ctx: &mut FnCtx<'_>, index: usize) {
        ctx.this_run.left = self
            .0
            .take()
            .filter(|(next, _)| *next == index)
            .map(|(_, left)| Left {
                offered: true,
                ..left
            });
    }

    pub(crate) fn after(&mut self, ctx: &mut FnCtx<'_>, index: usize) {
        self.0 = ctx.this_run.left.take().map(|left| (index + 1, left));
    }
}

/// A step that is a store: the value expression that names it, the address
/// its lowering sees that expression at ([`copied`]), and the run it follows.
pub(crate) struct Step {
    store: *const Expr,
    value: *const Expr,
    run: Option<FamilyRun>,
}

/// The value of `this.k = value` with a literal key.
fn this_store(expr: &Expr) -> Option<&Expr> {
    match expr {
        Expr::PropertySet { object, value, .. } if matches!(object.as_ref(), Expr::This) => {
            Some(value)
        }
        Expr::PutValueSet {
            target,
            key,
            receiver,
            value,
            ..
        } if matches!(target.as_ref(), Expr::This)
            && matches!(receiver.as_ref(), Expr::This)
            && matches!(key.as_ref(), Expr::String(_)) =>
        {
            Some(value)
        }
        _ => None,
    }
}

/// Lower one member of a statement or comma list. The run that `lower`
/// leaves stays only when the member is a store and that store left it.
pub(crate) fn step<'c, T>(
    ctx: &mut FnCtx<'c>,
    expr: Option<&Expr>,
    lower: impl FnOnce(&mut FnCtx<'c>) -> T,
) -> T {
    let run = ctx
        .this_run
        .left
        .take()
        .filter(|left| left.offered)
        .map(|left| left.run);
    let store = expr.and_then(this_store).map(|value| value as *const Expr);
    ctx.this_run.step = store.map(|store| Step {
        store,
        value: store,
        run,
    });
    let lowered = lower(ctx);
    ctx.this_run.step = None;
    if ctx.this_run.left.as_ref().map(|left| left.store) != store {
        ctx.this_run.left = None;
    }
    lowered
}

/// The lowering goes on with `copy` in place of the store value `value`.
pub(crate) fn copied(ctx: &mut FnCtx<'_>, value: &Expr, copy: &Expr) {
    if let Some(step) = ctx.this_run.step.as_mut()
        && std::ptr::eq(step.value, value)
    {
        step.value = copy;
    }
}

/// One `this.k = v` store while it is lowered.
pub(crate) struct Turn {
    /// The store is a step.
    store: Option<*const Expr>,
    /// The run it may continue.
    run: Option<FamilyRun>,
    /// The step its value is: `this.k = this.j = v`.
    inner: Option<*const Expr>,
}

impl Turn {
    /// Before the value is lowered.
    pub(crate) fn begin(ctx: &mut FnCtx<'_>, value: &Expr) -> Self {
        ctx.this_run.left = None;
        let step = ctx
            .this_run
            .step
            .take()
            .filter(|step| std::ptr::eq(step.value, value));
        let Some(Step { store, run, .. }) = step else {
            return Turn {
                store: None,
                run: None,
                inner: None,
            };
        };
        // A chained store stands between this one and the step before.
        let Some(inner) = this_store(value).map(|value| value as *const Expr) else {
            return Turn {
                store: Some(store),
                run,
                inner: None,
            };
        };
        ctx.this_run.step = Some(Step {
            store: inner,
            value: inner,
            run,
        });
        Turn {
            store: Some(store),
            run: None,
            inner: Some(inner),
        }
    }

    /// After the value is lowered, before the store.
    pub(crate) fn value_lowered(&mut self, ctx: &mut FnCtx<'_>) {
        ctx.this_run.step = None;
        let left = ctx.this_run.left.take();
        if let Some(inner) = self.inner {
            self.run = left
                .filter(|left| std::ptr::eq(left.store, inner))
                .map(|left| left.run);
        }
    }

    pub(crate) fn run(&self) -> Option<&FamilyRun> {
        self.run.as_ref()
    }

    /// Is [`Self::run`] the one the store's own value left, a chained store?
    pub(crate) fn follows_its_value(&self) -> bool {
        self.inner.is_some()
    }

    /// The store is lowered; `run` is the run after it.
    pub(crate) fn end(self, ctx: &mut FnCtx<'_>, run: Option<FamilyRun>) {
        ctx.this_run.left = self.store.zip(run).map(|(store, run)| Left {
            store,
            run,
            offered: false,
        });
    }
}
