//! Rule R-CASE-ENDS: whether running a statement list may reach its end.
//!
//! One answer for every place that asks: the clause of a `switch` that hands
//! control to the next one, the arm of an `if` after which nothing runs, the
//! function body that returns `undefined`.
//!
//! ECMA-262: a list goes on after a statement only when it completes normally
//! (14.2.2); CaseBlockEvaluation goes on to the next clause only when the one
//! before did (14.12.2). A `break`, `continue`, `return` or `throw` is an
//! abrupt completion wherever it is written, so what it leaves behind is not
//! part of the path to the end. The answer reads the structure of the
//! statements only, and errs to "may complete".
use perry_hir::{Expr, Stmt};
use std::cell::Cell;

/// How `PERRY_FACTS_SABOTAGE` changes the rule for an analysis.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaseEnds {
    Rule,
    /// `caseends`: the whole rule off. A clause or an arm leaves only when
    /// its last statement is a jump; a block hides what it holds.
    Off,
    /// `casefalls`, the negative control: no clause falls into the next.
    NoFall,
}

thread_local! {
    /// Set when an analysis begins (`lib.rs` `generate`), which runs on the
    /// thread of its caller.
    static MODE: Cell<CaseEnds> = const { Cell::new(CaseEnds::Rule) };
}

pub(crate) fn set_case_ends(mode: CaseEnds) {
    MODE.set(mode);
}

/// How the runs of a statement (list) may end, besides `return` and `throw`.
#[derive(Default)]
struct Ends<'a> {
    /// Its end is reached.
    normal: bool,
    /// An unlabeled `break` leaves it.
    breaks: bool,
    /// An unlabeled `continue` leaves it.
    continues: bool,
    /// The labels of the `break`s that leave it.
    labels: Vec<&'a str>,
    /// It holds a labeled `continue` (its target is not looked up).
    labeled_continue: bool,
}

impl<'a> Ends<'a> {
    fn normal() -> Self {
        Ends {
            normal: true,
            ..Ends::default()
        }
    }

    /// Either of the two runs.
    fn or(mut self, other: Ends<'a>) -> Self {
        self.normal |= other.normal;
        self.jumps_of(other);
        self
    }

    /// The jumps of `other`, without its normal end.
    fn jumps_of(&mut self, other: Ends<'a>) {
        self.breaks |= other.breaks;
        self.continues |= other.continues;
        self.labels.extend(other.labels);
        self.labeled_continue |= other.labeled_continue;
    }
}

fn list(ss: &[Stmt]) -> Ends<'_> {
    let mut all = Ends::normal();
    for s in ss {
        let e = one(s);
        all.normal = e.normal;
        all.jumps_of(e);
        if !all.normal {
            break;
        }
    }
    all
}

fn one(s: &Stmt) -> Ends<'_> {
    match s {
        Stmt::Return(_, _) | Stmt::Throw(_) => Ends::default(),
        Stmt::Break => Ends {
            breaks: true,
            ..Ends::default()
        },
        Stmt::Continue => Ends {
            continues: true,
            ..Ends::default()
        },
        Stmt::LabeledBreak(l) => Ends {
            labels: vec![l.as_str()],
            ..Ends::default()
        },
        Stmt::LabeledContinue(_) => Ends {
            labeled_continue: true,
            ..Ends::default()
        },
        // A block statement (perry-hir `lexical_block`): it ends as its list.
        Stmt::If {
            condition: Expr::Bool(true),
            then_branch,
            ..
        } if MODE.get() != CaseEnds::Off => list(then_branch),
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => list(then_branch).or(else_branch.as_deref().map_or_else(Ends::normal, list)),
        // 14.7.1.1 LoopContinues: the loop takes its own `break` and
        // `continue`. One whose test is the literal `true`, or absent, ends
        // only by a `break`.
        Stmt::While { condition, body } => {
            repeated(list(body), !matches!(condition, Expr::Bool(true)))
        }
        // 14.7.2.2: the test runs after the body, when the body completes
        // normally or by a `continue`. perry-hir writes a labeled block as
        // `do { .. } while (false)`.
        Stmt::DoWhile { condition, body } => {
            let e = list(body);
            let tested = e.normal || e.continues || e.labeled_continue;
            repeated(e, tested && !matches!(condition, Expr::Bool(true)))
        }
        Stmt::For {
            condition, body, ..
        } => repeated(
            list(body),
            !matches!(condition, None | Some(Expr::Bool(true))),
        ),
        Stmt::Labeled { label, body } => {
            let mut e = one(body);
            if e.labels.contains(&label.as_str()) {
                e.normal = true;
                e.labels.retain(|l| l != label);
            }
            e
        }
        // 14.12.4: every run enters a clause only when there is a `default`;
        // one that enters ends in a jump, or reaches the end of the last.
        Stmt::Switch { cases, .. } => {
            let mut all = Ends::default();
            let mut last = true;
            for c in cases {
                let e = list(&c.body);
                last = e.normal;
                all.jumps_of(e);
            }
            all.normal = last || all.breaks || !cases.iter().any(|c| c.test.is_none());
            all.breaks = false;
            all
        }
        // 14.15.3: an abrupt `finally` replaces how the rest ended.
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            let mut all = list(body);
            if let Some(c) = catch {
                all = all.or(list(&c.body));
            }
            if let Some(f) = finally {
                let f = list(f);
                if !f.normal {
                    return f;
                }
                all.jumps_of(f);
            }
            all
        }
        Stmt::Let { .. }
        | Stmt::Expr(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => Ends::normal(),
    }
}

/// A loop whose body ends as `e`; `falsy`: its test may end it.
fn repeated(mut e: Ends<'_>, falsy: bool) -> Ends<'_> {
    e.normal = falsy || e.breaks;
    e.breaks = false;
    e.continues = false;
    e
}

/// Whether running `ss` may reach its end. When it may not, what follows
/// `ss` never runs after it: a clause of a `switch` does not fall into the
/// next.
pub(crate) fn may_complete(ss: &[Stmt]) -> bool {
    if MODE.get() == CaseEnds::Off {
        return !matches!(
            ss.last(),
            Some(
                Stmt::Return(_, _)
                    | Stmt::Throw(_)
                    | Stmt::Break
                    | Stmt::Continue
                    | Stmt::LabeledBreak(_)
                    | Stmt::LabeledContinue(_)
            )
        );
    }
    list(ss).normal
}

/// `may_complete` of a function body, which then returns `undefined`.
pub(crate) fn body_may_complete(ss: &[Stmt]) -> bool {
    list(ss).normal
}

/// Whether every run of `ss` ends by `return` or `throw`.
pub(crate) fn only_returns_or_throws(ss: &[Stmt]) -> bool {
    let e = list(ss);
    !(e.normal || e.breaks || e.continues || e.labeled_continue) && e.labels.is_empty()
}

/// Whether clause `c` hands control to the next one.
pub(crate) fn falls_through(c: &perry_hir::SwitchCase) -> bool {
    MODE.get() != CaseEnds::NoFall && may_complete(&c.body)
}
