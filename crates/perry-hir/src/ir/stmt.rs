//! Statement-level HIR: Stmt enum, SwitchCase, CatchClause. Re-exported from
//! `super`.

use super::*;
use crate::types::{FuncId, LocalId, Type};

/// Statement in function body
#[derive(Debug, Clone)]
pub enum Stmt {
    /// Local variable declaration: let/const x = expr
    Let {
        id: LocalId,
        name: String,
        ty: Type,
        mutable: bool,
        init: Option<Expr>,
        /// Source byte offset (`span.lo.0`) of the declaration this binding
        /// belongs to; a compiler-built binding takes the offset of the
        /// construct it is made for.
        byte_offset: u32,
        /// A `let` / `const` declarator's binding (or a temp its lowering
        /// makes): a read before the initializer has run throws (TDZ,
        /// ECMA-262 9.1.1.1.6 GetBindingValue), so every read sees a value
        /// of `init`. False for `var` (a read before it is `undefined`) and
        /// for every other compiler-built binding (not known lexical).
        lexical: bool,
    },
    /// Expression statement
    Expr(Expr),
    /// Return statement. The second field is the source byte offset
    /// (`span.lo.0`) of the `return` statement; a synthesized return takes
    /// the offset of the source construct it is made for (a concise arrow
    /// body, the generator/async function its driver belongs to, a rewritten
    /// return). Read through [`Stmt::byte_offset`].
    Return(Option<Expr>, u32),
    /// If statement
    If {
        condition: Expr,
        then_branch: Vec<Stmt>,
        else_branch: Option<Vec<Stmt>>,
    },
    /// While loop
    While { condition: Expr, body: Vec<Stmt> },
    /// Do-while loop (body runs at least once, condition checked at the end)
    DoWhile { body: Vec<Stmt>, condition: Expr },
    /// For loop (lowered from various JS for loops)
    For {
        init: Option<Box<Stmt>>,
        condition: Option<Expr>,
        update: Option<Expr>,
        body: Vec<Stmt>,
    },
    /// Labeled statement: `label: for/while/do/block`
    Labeled { label: String, body: Box<Stmt> },
    /// Break statement
    Break,
    /// Continue statement
    Continue,
    /// Labeled break: `break label;`
    LabeledBreak(String),
    /// Labeled continue: `continue label;`
    LabeledContinue(String),
    /// Throw statement
    Throw(Expr),
    /// Try-catch-finally
    Try {
        body: Vec<Stmt>,
        catch: Option<CatchClause>,
        finally: Option<Vec<Stmt>>,
        /// Set only on the try that lowers a synchronous `for...of` body or an
        /// array pattern holding a `yield` (which uses states 0 and 1): the
        /// loop-completion local (0 normal, 1 outgoing break/return, 2 close
        /// started) its `finally` reads. A generator `return()` completion that
        /// leaves the try from a yield sets it to 1 before running that
        /// `finally` (ECMA-262 14.7.5.7 IteratorClose with a return completion).
        forof_completion: Option<LocalId>,
        /// Source byte offset (`span.lo.0`) of the `try` statement, or of the
        /// construct a synthesized try desugars.
        byte_offset: u32,
    },
    /// Switch statement
    Switch {
        discriminant: Expr,
        cases: Vec<SwitchCase>,
        /// Source byte offset (`span.lo.0`) of the `switch` statement.
        byte_offset: u32,
    },
    /// Pre-allocate slot+box for a set of LocalIds at function-body
    /// entry. Emitted by `lower_fn_body_block_stmt` to support hoisted
    /// inner `function`-declarations that capture sibling FnDecls or
    /// forward `let`/`const` bindings whose own `Stmt::Let` would
    /// otherwise lazily allocate the box at source position. Issue #569.
    PreallocateBoxes(Vec<LocalId>),
    /// Like `PreallocateBoxes`, but seeds each box with the TAG_TDZ sentinel
    /// (Temporal Dead Zone) instead of `undefined`. Emitted for lexical
    /// `let`/`const`/`class` bindings that are referenced (directly or via a
    /// closure) BEFORE their declaration in the same function/module body. A
    /// read of such a box before its `Stmt::Let` runs throws a spec
    /// ReferenceError; the `Stmt::Let` (or `let x;` with no init) overwrites
    /// the sentinel with the real value / `undefined`, ending the dead zone.
    /// Nested lexical scopes emit this at block entry: every execution must
    /// allocate a fresh cell, even when codegen emits multiple copies of that
    /// block (such as a finally body on normal and exceptional paths).
    PreallocateTdzBoxes(Vec<LocalId>),
    /// Hand the heap box cells behind a set of boxed LocalIds to the async
    /// activation lifetime tracker (#7933 / #8213). A cell no closure captures
    /// is cleared, de-registered, and parked when the activation's queued and
    /// running steps drain. A closure-captured cell remains live until the GC
    /// proves the final capturing closure dead.
    ///
    /// Semantics are a *reclamation hint*: dropping this statement is always
    /// correct (the cells just stay live). Carrying it
    /// through a pass that renumbers LocalIds WITHOUT remapping these ids is
    /// NOT correct — the release would then free a live local's cell — so any
    /// id-substitution pass must either remap the list like a `LocalSet`
    /// target or drop the statement.
    ReleaseBoxes(Vec<LocalId>),
}

/// A case in a switch statement
#[derive(Debug, Clone)]
pub struct SwitchCase {
    /// Test expression (None for default case)
    pub test: Option<Expr>,
    /// Statements in this case (including fallthrough)
    pub body: Vec<Stmt>,
}

/// Catch clause in try statement
#[derive(Debug, Clone)]
pub struct CatchClause {
    pub param: Option<(LocalId, String)>,
    pub body: Vec<Stmt>,
}

impl Stmt {
    /// Source byte offset of the statement, for the variants that carry one
    /// (`if` and loops: their condition's).
    pub fn byte_offset(&self) -> Option<u32> {
        match self {
            Stmt::Return(_, o) => Some(*o),
            Stmt::Try { byte_offset, .. } => Some(*byte_offset),
            Stmt::Switch { byte_offset, .. } => Some(*byte_offset),
            // A loop or branch stands at its condition.
            Stmt::If { condition, .. }
            | Stmt::While { condition, .. }
            | Stmt::DoWhile { condition, .. } => condition.byte_offset(),
            Stmt::For {
                condition: Some(c), ..
            } => c.byte_offset(),
            _ => None,
        }
    }
}

/// The name of the `let` in front of the statements the inliner copied from
/// a function that keeps a frame in `err.stack`, before the function's id.
/// The binding is never read; codegen emits nothing for it and names the
/// function at every call the copied statements make.
const COPIED_FRAME: &str = "%copied.frame ";

/// The name of the `let` behind such statements.
const COPIED_FRAME_END: &str = "%copied.frame.end";
const EMPTIED_BODY: &str = "%copied.emptied";

/// A border of statements copied from a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopiedFrame {
    Start(FuncId),
    End,
    /// The whole body of a function whose every call became such a copy.
    /// Nothing enters it; were it entered all the same, it stops the program.
    Emptied,
}

impl CopiedFrame {
    /// The border as a statement; `id` is a new local.
    pub fn stmt(self, id: LocalId) -> Stmt {
        Stmt::Let {
            id,
            name: match self {
                Self::Start(func) => format!("{COPIED_FRAME}{func}"),
                Self::End => COPIED_FRAME_END.to_owned(),
                Self::Emptied => EMPTIED_BODY.to_owned(),
            },
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::Integer(0)),
            byte_offset: 0,
            lexical: false,
        }
    }

    pub fn of(stmt: &Stmt) -> Option<Self> {
        let Stmt::Let { name, .. } = stmt else {
            return None;
        };
        if name == COPIED_FRAME_END {
            return Some(Self::End);
        }
        if name == EMPTIED_BODY {
            return Some(Self::Emptied);
        }
        let func = name.strip_prefix(COPIED_FRAME)?;
        Some(Self::Start(func.parse().ok()?))
    }
}
