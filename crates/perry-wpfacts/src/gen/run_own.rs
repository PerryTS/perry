//! Rule R-RUN-OWN: the objects a run of a CommonJS body made itself.
//!
//! The runtime runs the body of a CommonJS module again after its
//! `require.cache` entry left the cache (a deletion, an overwrite, a throw),
//! also while an earlier run is still active. Its stores are in the order of
//! the text within one run only. So a store of a body once *with reload*
//! (`once::Once::Ordered`) has a place in that order only for an object born
//! in the same run: no other run writes such an object through a receiver
//! this module names (`derive`'s `ordered_declared_adds`).
//!
//! A receiver is *run-own* when it is
//!
//! * a local declared once in the statement list of the body, never written
//!   again, whose initializer is an object literal, a declared-keys object,
//!   another run-own local, or `R.k` below ([`Own::Run`]);
//! * `R.k`, with `R` a run-own local of an object literal whose `k` was born
//!   with a run-own value. Code between the birth and the read may have
//!   replaced the value, so this holds only while the solve finds no writer
//!   of `k` after the birth ([`Own::Kept`]). In the wrapper's own `var
//!   exports = __cjs_module.exports` nothing stands between: only
//!   declarations that run no code follow the record's publication
//!   (`registerPathModulePartial`), and what the wrapper runs before it
//!   leaves `exports` alone.
//!
//! A body called once inside such a body sees its locals; it counts only
//! when its call stands in the statement list of that body.

use perry_hir::{Class, Expr, Module, Stmt};

use super::once::Refs;
use crate::pts::{FxHashMap, FxHashSet};

/// Why a local holds an object born in the run (R-RUN-OWN).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Own {
    /// Its value is an object born in this run. `literal`: the object is a
    /// literal of this shape class, with the keys born with a run-own value.
    Run {
        literal: Option<(String, Vec<String>)>,
    },
    /// The value of key `.1` of a literal of shape class `.0` born in this
    /// run: born in it too while nothing writes the key after the birth.
    Kept(String, String),
}

/// The run-own locals of a module and the bodies whose stores may use them.
#[derive(Default)]
pub(crate) struct RunOwnLocals {
    pub(super) locals: FxHashMap<u32, Own>,
    pub(super) bodies: FxHashSet<u32>,
}

impl RunOwnLocals {
    pub(crate) fn is_body(&self, func_id: u32) -> bool {
        self.bodies.contains(&func_id)
    }

    /// What the value of `e` is, evaluated in a body of `bodies`.
    pub(crate) fn of(&self, e: &Expr) -> Option<Own> {
        match e {
            Expr::LocalGet(id) => self.locals.get(id).cloned(),
            Expr::PropertyGet {
                object, property, ..
            } => match object.as_ref() {
                Expr::LocalGet(r) => match self.locals.get(r)? {
                    Own::Run {
                        literal: Some((class, keys)),
                    } if keys.contains(property) => {
                        Some(Own::Kept(class.clone(), property.clone()))
                    }
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }

    /// The declarations of the statement list of a body with reload.
    pub(super) fn body(&mut self, module: &Module, stmts: &[Stmt], params: &[u32], refs: &Refs) {
        // The published record while no user code has run since.
        let mut fresh: Option<u32> = None;
        for s in stmts {
            match s {
                Stmt::Let { id, init, .. } => {
                    let Some(e) = init else { continue };
                    if refs.stays(*id)
                        && !params.contains(id)
                        && let Some(own) = self.born(module, e, fresh)
                    {
                        self.locals.insert(*id, own);
                    }
                    if !runs_nothing(e, fresh) {
                        fresh = None;
                    }
                }
                Stmt::Expr(Expr::NativeMethodCall { method, args, .. })
                    if method == "registerPathModulePartial" =>
                {
                    fresh = match args.get(1) {
                        Some(Expr::LocalGet(r)) => Some(*r),
                        _ => None,
                    };
                }
                Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) => {}
                _ => fresh = None,
            }
        }
    }

    fn born(&self, module: &Module, e: &Expr, fresh: Option<u32>) -> Option<Own> {
        match e {
            Expr::New {
                class_name, args, ..
            } => {
                let c = module.classes.iter().find(|c| c.name == *class_name)?;
                if c.is_declared_keys_record() {
                    return Some(Own::Run { literal: None });
                }
                c.is_literal_shape().then(|| Own::Run {
                    literal: Some((class_name.clone(), self.own_keys(module, c, args))),
                })
            }
            Expr::Object(..) => Some(Own::Run { literal: None }),
            Expr::PropertyGet { object, .. } => match (self.of(e)?, object.as_ref()) {
                (Own::Kept(..), Expr::LocalGet(r)) if fresh == Some(*r) => {
                    Some(Own::Run { literal: None })
                }
                (own, _) => Some(own),
            },
            _ => self.of(e),
        }
    }

    /// The keys of literal `new c(args)` born with a run-own value: argument
    /// `i` is the value of field `i` (`Class::is_literal_shape`).
    fn own_keys(&self, module: &Module, c: &Class, args: &[Expr]) -> Vec<String> {
        if c.fields.len() != args.len() {
            return Vec::new();
        }
        c.fields
            .iter()
            .zip(args)
            .filter(|(_, a)| matches!(self.born(module, a, None), Some(Own::Run { .. })))
            .map(|(f, _)| f.name.clone())
            .collect()
    }
}

/// A declaration's initializer that runs no code and writes nothing.
fn runs_nothing(e: &Expr, fresh: Option<u32>) -> bool {
    match e {
        Expr::Undefined | Expr::LocalGet(_) | Expr::Closure { .. } => true,
        Expr::PropertyGet { object, .. } => {
            matches!((object.as_ref(), fresh), (Expr::LocalGet(o), Some(r)) if *o == r)
        }
        _ => false,
    }
}
