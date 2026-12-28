//! The types of the bindings of a `for...of` over a `Map` or a `Set`: those
//! that the annotation of the collection gives its items. They are hints
//! (`crate::collection_items`).
use super::LoweringContext;
use super::for_head::{resolve_for_of_iterable_type, type_proves_collection};
use crate::collection_items::each_let;
use crate::ir::Module;
use crate::statement_lists::each_list;
use crate::types::{LocalId, Type};
use std::collections::BTreeMap;
use swc_ecma_ast as ast;

/// What a step of a loop over a typed collection yields.
enum Item {
    Element(Type),
    Entry(Type, Type),
}

/// The types of the names that the head of `stmt` binds, in source order.
/// Empty when its source is no typed collection, or the head takes an item
/// apart in another way than `[k, v]`.
pub(crate) fn collection_binding_types(ctx: &LoweringContext, stmt: &ast::ForOfStmt) -> Vec<Type> {
    let ast::ForHead::VarDecl(decl) = &stmt.left else {
        return Vec::new();
    };
    let Some(head) = decl.decls.first().map(|d| &d.name) else {
        return Vec::new();
    };
    match (head, collection_item(ctx, &stmt.right)) {
        (ast::Pat::Ident(_), Some(Item::Element(of))) => vec![of],
        (ast::Pat::Ident(_), Some(Item::Entry(k, v))) => vec![Type::Tuple(vec![k, v])],
        (ast::Pat::Array(pat), Some(Item::Entry(k, v)))
            if pat.elems.len() <= 2
                && pat
                    .elems
                    .iter()
                    .flatten()
                    .all(|e| matches!(e, ast::Pat::Ident(_))) =>
        {
            let slots = pat.elems.iter().zip([k, v]);
            slots
                .filter_map(|(e, ty)| e.is_some().then_some(ty))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The item of a loop over `source`: a collection, or a call of its
/// `entries()`, `keys()` or `values()`.
fn collection_item(ctx: &LoweringContext, source: &ast::Expr) -> Option<Item> {
    let (collection, view) = called_view(source).unwrap_or((source, "default"));
    let ty = resolve_for_of_iterable_type(ctx, collection)?;
    if type_proves_collection(Some(&ty), "Map") {
        let args = map_type_args(&ty)?;
        let [k, v] = args else { return None };
        let (k, v) = (item_type(ctx, k), item_type(ctx, v));
        return Some(match view {
            "keys" => Item::Element(k),
            "values" => Item::Element(v),
            _ => Item::Entry(k, v),
        });
    }
    match &ty {
        Type::Generic { base, type_args } if base == "Set" && view != "entries" => {
            Some(Item::Element(item_type(ctx, type_args.first()?)))
        }
        _ if view == "entries" => Some(Item::Entry(
            Type::Number,
            item_type(ctx, array_element(&ty)?),
        )),
        _ => None,
    }
}

fn called_view(source: &ast::Expr) -> Option<(&ast::Expr, &str)> {
    let ast::Expr::Call(call) = source else {
        return None;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    let ast::Expr::Member(member) = callee.as_ref() else {
        return None;
    };
    let ast::MemberProp::Ident(name) = &member.prop else {
        return None;
    };
    let name = name.sym.as_ref();
    (call.args.is_empty() && matches!(name, "entries" | "keys" | "values"))
        .then_some((&member.obj, name))
}

/// The type arguments of a `Map`, or of the one in a `Map | undefined`.
fn map_type_args(ty: &Type) -> Option<&[Type]> {
    match ty {
        Type::Generic { base, type_args } if base == "Map" => Some(type_args),
        Type::Union(of) => of.iter().find_map(map_type_args),
        _ => None,
    }
}

fn array_element(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Array(of) => Some(of),
        Type::Generic { base, type_args } if base == "Array" => type_args.first(),
        _ => None,
    }
}

/// The type a binding has from `of`, a type argument of the annotation. The
/// lowering reads a member of a local of these host classes from the instance's
/// own layout and does not ask the value: such a binding has no type.
fn item_type(ctx: &LoweringContext, of: &Type) -> Type {
    match of {
        Type::Named(name)
            if matches!(
                name.as_str(),
                "URL" | "URLSearchParams" | "URLPattern" | "TextDecoder"
            ) && !ctx.shadows_unqualified_global(name) =>
        {
            Type::Any
        }
        Type::Array(of) => Type::Array(Box::new(item_type(ctx, of))),
        Type::Tuple(of) => Type::Tuple(of.iter().map(|t| item_type(ctx, t)).collect()),
        _ => of.clone(),
    }
}

impl LoweringContext {
    /// Give the head bindings `ids` the `types` of
    /// [`collection_binding_types`], before the loop's body is lowered. The
    /// loop's `value` is noted with them (`IteratorRecordPlan::drive`).
    pub(crate) fn type_collection_bindings(
        &mut self,
        value: LocalId,
        ids: &[(String, LocalId)],
        types: Vec<Type>,
    ) {
        if types.is_empty() {
            return;
        }
        self.collection_items.insert(value, Type::Any);
        for ((_, id), ty) in ids.iter().zip(types) {
            if let Some((_, _, of)) = self.locals.iter_mut().rev().find(|(_, of, _)| of == id) {
                *of = ty.clone();
            }
            self.collection_items.insert(*id, ty);
        }
    }
}

/// Give the declarations of `items` in `module` their types.
pub(super) fn type_items(module: &mut Module, items: &BTreeMap<LocalId, Type>) {
    if items.is_empty() {
        return;
    }
    each_list(module, &mut |list| {
        each_let(list, &mut |id, _, ty, _| {
            if let Some(of) = items.get(&id) {
                *ty = of.clone();
            }
        })
    });
}
