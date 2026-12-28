//! `for (… of e)` over a source annotated or constructed as a `Map` or `Set`,
//! and `for (… of a.entries())` over an array: one loop.
//!
//! A TypeScript type is erased, so the loop asks the value once, at entry
//! (`collectionWalkIterator`, `js_collection_walk_iterator`): `undefined` when
//! it is that builtin collection and `GetIterator` would return the intrinsic
//! iterator, else the iterator `GetIterator(e)` returns (ECMA-262 7.4.3; a
//! value that is not iterable throws there).
//!
//! ```text
//! const c = e;
//! const it = collectionWalkIterator(c, isSet, view);
//! const foreign = it !== undefined;
//! const next = foreign ? it.next : undefined;
//! try {
//!   for (let i = 0; foreign ? !step(it, next) : (i = cursor(c, i)) >= 0; ++i) {
//!     const x = foreign ? value : c's entry at i;
//!     body
//!   }
//! } catch / finally: IteratorClose(it) when foreign
//! ```
//!
//! The body is lowered once. `foreign` never changes, so a plain collection
//! pays the entry question and tests of a loop constant: a Boolean, which
//! needs no root as `it` does. Closing the intrinsic
//! iterator is unobservable: its prototype has no `return` and is locked.
use super::LoweringContext;
use super::for_head::map_set_delete_safe_for_of;
use super::stmt_loops::{
    iterator_next_method_call, iterator_step_call, wrap_lazy_for_of_body_close_on_throw,
};
use crate::iterator_record::runtime;
use crate::types::{LocalId, Type};
use crate::{CompareOp, Expr, Stmt, UpdateOp};
use swc_ecma_ast as ast;

/// Which iterable of the collection the loop names. `Keys` / `Values` of a
/// Map come from `for_head::rewrite_collection_view_for_of`, which turned
/// `for (x of m.keys())` into the entry head `[x]`: an iterator's own item is
/// then `x` itself, not an entry.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum CollectionView {
    Default = perry_abi::WALK_VIEW_DEFAULT,
    Entries = perry_abi::WALK_VIEW_ENTRIES,
    Keys = perry_abi::WALK_VIEW_KEYS,
    Values = perry_abi::WALK_VIEW_VALUES,
    /// `for (… of a.entries())` over a source typed as an array: the entry of
    /// index `i` is `[i, a[i]]` while `i < a.length` (ECMA-262 23.1.5.1).
    ArrayEntries = perry_abi::WALK_VIEW_ARRAY_ENTRIES,
}

impl CollectionView {
    /// The view the source loop of a rewritten head called; `Default` for a
    /// loop over the collection itself (`rewritten` false).
    pub(crate) fn of(ctx: &LoweringContext, stmt: &ast::ForOfStmt, rewritten: bool) -> Self {
        let ast::Expr::Call(call) = stmt.right.as_ref() else {
            return Self::Default;
        };
        let ast::Callee::Expr(callee) = &call.callee else {
            return Self::Default;
        };
        match callee.as_ref() {
            ast::Expr::Member(m) if rewritten => match &m.prop {
                ast::MemberProp::Ident(p) if &*p.sym == "entries" => {
                    match super::resolve_for_of_iterable_type(ctx, &m.obj) {
                        Some(ty) if array_element(&ty).is_some() => Self::ArrayEntries,
                        _ => Self::Entries,
                    }
                }
                ast::MemberProp::Ident(p) if &*p.sym == "keys" => Self::Keys,
                ast::MemberProp::Ident(p) if &*p.sym == "values" => Self::Values,
                _ => Self::Default,
            },
            _ => Self::Default,
        }
    }
}

impl CollectionView {
    /// The type the loop's source has as a collection of entries.
    pub(crate) fn source_type(self, ty: Option<Type>) -> Option<Type> {
        match (self, ty.as_ref().and_then(array_element)) {
            (Self::ArrayEntries, Some(of)) => Some(Type::Generic {
                base: "Map".to_string(),
                type_args: vec![Type::Number, of.clone()],
            }),
            _ => ty,
        }
    }

    /// The type of the local that holds the source, whose entries are `entries`.
    pub(crate) fn holder_type(self, entries: Vec<Type>) -> Type {
        match (self, entries.get(1)) {
            (Self::ArrayEntries, Some(of)) => Type::Array(Box::new(of.clone())),
            _ => Type::Generic {
                base: "Map".to_string(),
                type_args: entries,
            },
        }
    }
}

/// The element type of an array type.
pub(super) fn array_element(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Array(of) => Some(of),
        Type::Generic { base, type_args } if base == "Array" => type_args.first(),
        _ => None,
    }
}

/// The type a loop's binding has from `of`, a type argument of the source's
/// annotation. The lowering reads a member of a local of these host classes
/// from the instance's own layout and does not ask the value, which an own
/// iterator may have brought: such a binding has no type.
/// (`collection_walk::untrust_items` takes the other types codegen would not
/// check off a loop the facts do not prove.)
pub(crate) fn collection_item_type(ctx: &LoweringContext, of: &Type) -> Type {
    match of {
        Type::Named(name)
            if matches!(
                name.as_str(),
                "URL" | "URLSearchParams" | "URLPattern" | "TextDecoder"
            ) && !ctx.shadows_unqualified_global(name) =>
        {
            Type::Any
        }
        Type::Array(of) => Type::Array(Box::new(collection_item_type(ctx, of))),
        Type::Tuple(of) => Type::Tuple(of.iter().map(|t| collection_item_type(ctx, t)).collect()),
        _ => of.clone(),
    }
}

pub(crate) struct CollectionWalk {
    collection: LocalId,
    index: LocalId,
    iterator: LocalId,
    foreign: LocalId,
    value: LocalId,
    is_set: bool,
    view: CollectionView,
    byte_offset: u32,
}

fn let_any(id: LocalId, name: String, mutable: bool, init: Expr, byte_offset: u32) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset,
        id,
        name,
        ty: Type::Any,
        mutable,
        init: Some(init),
    }
}

impl CollectionWalk {
    /// `collection` and `index` are the loop's holder and cursor locals; the
    /// holder is already bound in `out`.
    pub(crate) fn new(
        ctx: &mut LoweringContext,
        collection: LocalId,
        index: LocalId,
        is_set: bool,
        view: CollectionView,
        out: &mut Vec<Stmt>,
        byte_offset: u32,
    ) -> Self {
        let iterator = ctx.fresh_local();
        let name = format!("__walk_iter_{iterator}");
        ctx.locals.push((name.clone(), iterator, Type::Any));
        let value = ctx.fresh_local();
        ctx.locals
            .push((format!("__walk_value_{value}"), value, Type::Any));
        let entry = runtime(
            "collectionWalkIterator",
            vec![
                Expr::LocalGet(collection),
                Expr::Bool(is_set),
                Expr::Integer(view as i64),
            ],
            byte_offset,
        );
        out.push(let_any(iterator, name, false, entry, byte_offset));
        let foreign = ctx.fresh_local();
        let foreign_name = format!("__walk_foreign_{foreign}");
        ctx.locals
            .push((foreign_name.clone(), foreign, Type::Boolean));
        out.push(Stmt::Let {
            lexical: false,
            byte_offset,
            id: foreign,
            name: foreign_name,
            ty: Type::Boolean,
            mutable: false,
            init: Some(Expr::Compare {
                byte_offset,
                op: CompareOp::Ne,
                left: Box::new(Expr::LocalGet(iterator)),
                right: Box::new(Expr::Undefined),
            }),
        });
        Self {
            collection,
            index,
            iterator,
            foreign,
            value,
            is_set,
            view,
            byte_offset,
        }
    }

    /// The loop steps an iterator, not the collection's own entries.
    fn foreign(&self) -> Expr {
        Expr::LocalGet(self.foreign)
    }

    fn select(&self, foreign: Expr, own: Expr) -> Expr {
        Expr::Conditional {
            byte_offset: self.byte_offset,
            condition: Box::new(self.foreign()),
            then_expr: Box::new(foreign),
            else_expr: Box::new(own),
        }
    }

    /// Slot `slot` of the entry at the cursor.
    fn entry_slot(&self, slot: usize) -> Expr {
        let of = Box::new(Expr::LocalGet(self.collection));
        let idx = Box::new(Expr::LocalGet(self.index));
        match (self.view, slot) {
            (CollectionView::ArrayEntries, 0) => *idx,
            (CollectionView::ArrayEntries, _) => Expr::index_get_at(of, idx, self.byte_offset),
            (_, 0) => Expr::MapEntryKeyAt { map: of, idx },
            _ => Expr::MapEntryValueAt { map: of, idx },
        }
    }

    /// The item of this step: the iterator's value, or the collection's
    /// element (a fresh `[key, value]` pair for a Map).
    pub(crate) fn item(&self) -> Expr {
        let own = if self.is_set {
            Expr::SetValueAt {
                set: Box::new(Expr::LocalGet(self.collection)),
                idx: Box::new(Expr::LocalGet(self.index)),
            }
        } else {
            Expr::Array(vec![self.entry_slot(0), self.entry_slot(1)], None)
        };
        runtime(
            "arrayRecordForValue",
            vec![self.foreign(), Expr::LocalGet(self.value), own],
            self.byte_offset,
        )
    }

    /// The bindings of an entry head (`[k, v]`, `[k]`, `[, v]`, identifiers
    /// only), read from the entry without its pair. `slots`: per bound slot,
    /// its position, name, local and type. An iterator's item is destructured
    /// first, before the first slot (`collectionWalkEntry`: `count` pulls, then
    /// IteratorClose), and takes the item's place.
    pub(crate) fn entry_bindings(
        &self,
        ctx: &mut LoweringContext,
        count: usize,
        slots: Vec<(usize, String, LocalId, Type)>,
    ) -> Vec<Stmt> {
        let whole_item = matches!(self.view, CollectionView::Keys | CollectionView::Values);
        let mut out = Vec::new();
        let mut pulled = (!whole_item).then(|| {
            let args = vec![Expr::LocalGet(self.value), Expr::Integer(count as i64)];
            let entry = runtime("collectionWalkEntry", args, self.byte_offset);
            Expr::LocalSet(self.value, Box::new(entry))
        });
        if slots.is_empty() {
            let pulled = pulled.take().map(|p| self.select(p, Expr::Undefined));
            out.extend(pulled.map(Stmt::Expr));
        }
        for (slot, name, id, ty) in slots {
            let own = self.entry_slot(slot);
            let init = if whole_item {
                runtime(
                    "arrayRecordForValue",
                    vec![self.foreign(), Expr::LocalGet(self.value), own],
                    self.byte_offset,
                )
            } else {
                let read = Expr::index_get_at(
                    Box::new(Expr::LocalGet(self.value)),
                    Box::new(Expr::Integer(slot as i64)),
                    self.byte_offset,
                );
                let read = match pulled.take() {
                    Some(pulled) => Expr::Sequence(vec![pulled, read]),
                    None => read,
                };
                self.select(read, own)
            };
            out.push(Stmt::Let {
                lexical: false,
                byte_offset: self.byte_offset,
                id,
                name,
                ty,
                mutable: ctx.var_hoisted_ids.contains(&id),
                init: Some(init),
            });
        }
        out
    }

    /// The loop over `body` (the bindings, then the user's statements).
    pub(crate) fn drive(&self, ctx: &mut LoweringContext, body: Vec<Stmt>) -> Vec<Stmt> {
        let at = self.byte_offset;
        let Stmt::Try {
            mut body,
            mut catch,
            mut finally,
            forof_completion,
            ..
        } = wrap_lazy_for_of_body_close_on_throw(ctx, self.iterator, at, body)
        else {
            unreachable!("the close wrapper is a try statement");
        };
        let state_init = body.remove(0);
        let Stmt::Let { id: state, .. } = &state_init else {
            unreachable!("the close wrapper declares its completion state first");
        };
        let state = *state;
        let set_state = |to: f64| Expr::LocalSet(state, Box::new(Expr::Number(to)));
        // Only an iterator is closed.
        let handlers = catch.iter_mut().map(|c| &mut c.body).chain(&mut finally);
        for close in handlers.filter_map(|stmts| stmts.first_mut()) {
            let guarded = std::mem::replace(close, Stmt::Expr(Expr::Undefined));
            *close = Stmt::If {
                condition: self.foreign(),
                then_branch: vec![guarded],
                else_branch: None,
            };
        }
        let (mut out, cursor) = if self.view == CollectionView::ArrayEntries {
            let live = Expr::Compare {
                byte_offset: at,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(self.index)),
                right: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: at,
                    object: Box::new(Expr::LocalGet(self.collection)),
                    property: "length".to_string(),
                }),
            };
            (Vec::new(), live)
        } else {
            let (lets, cursor, prefix) =
                map_set_delete_safe_for_of(ctx, self.collection, self.index, self.is_set, at);
            debug_assert!(prefix.is_empty());
            (lets, cursor)
        };
        let next = ctx.fresh_local();
        let next_name = format!("__walk_next_{next}");
        ctx.locals.push((next_name.clone(), next, Type::Any));
        let next_init = self.select(
            iterator_next_method_call(self.iterator, at),
            Expr::Undefined,
        );
        out.push(let_any(next, next_name, false, next_init, at));
        let value_name = format!("__walk_value_{}", self.value);
        out.push(let_any(self.value, value_name, true, Expr::Undefined, at));
        out.push(state_init);
        // A failed or finished step closes nothing (state 2); the bindings
        // and the body do (state 0). Only the iterator's arm writes it.
        let step = Expr::Sequence(vec![
            set_state(2.0),
            Expr::Conditional {
                byte_offset: at,
                condition: Box::new(iterator_step_call(self.iterator, next, self.value, at)),
                then_expr: Box::new(Expr::Bool(false)),
                else_expr: Box::new(Expr::Sequence(vec![set_state(0.0), Expr::Bool(true)])),
            },
        ]);
        out.push(Stmt::Try {
            byte_offset: at,
            body: vec![Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: at,
                    id: self.index,
                    name: format!("__idx_{}", self.index),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(self.select(step, cursor)),
                update: Some(Expr::Update {
                    id: self.index,
                    op: UpdateOp::Increment,
                    prefix: true,
                }),
                body,
            }],
            catch,
            finally,
            forof_completion,
        });
        out
    }
}
