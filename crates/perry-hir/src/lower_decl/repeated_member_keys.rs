//! A class that defines one key more than once keeps the last definition.
//!
//! ClassDefinitionEvaluation defines the methods and accessors in the order of
//! the text. A definition replaces what the same key had and keeps its place
//! among the keys; only a getter and a setter of one key live side by side.
//! Lowering keeps methods, getters and setters in separate lists, which do not
//! know of each other, so the replaced definitions are taken out here. Making
//! a method that nothing can reach has no effect a program can see.
//!
//! An evaluated key may be any string: no instance member is moved across one,
//! and the runtime defines them in the order of the text. A class is born with
//! its literal static members, before it evaluates a key, so those may cross
//! one. The definition that is kept then stays where it stands: the runtime
//! asks whether it comes after the evaluated member of the same key.

use std::collections::HashMap;

use super::class_decl::static_method_key;
use super::helpers::symbol_well_known_key;
use swc_ecma_ast as ast;

/// Where the method, the getter and the setter of a key stand in the body.
#[derive(Default)]
struct Held {
    method: Option<usize>,
    getter: Option<usize>,
    setter: Option<usize>,
}

/// `class` with every definition that a later one replaces taken out, and the
/// later one in its place. `None` when no key is repeated so.
pub(super) fn with_last_definitions(class: &ast::Class) -> Option<ast::Class> {
    let mut held: HashMap<(bool, String), Held> = HashMap::new();
    let mut body: Vec<Option<&ast::ClassMember>> = class.body.iter().map(Some).collect();
    let mut evaluated_static = None;
    let mut changed = false;
    for (at, member) in class.body.iter().enumerate() {
        let ast::ClassMember::Method(method) = member else {
            continue;
        };
        if method.function.body.is_none() {
            continue;
        }
        let Some(key) = static_method_key(method) else {
            if let ast::PropName::Computed(key) = &method.key
                && symbol_well_known_key(&key.expr).is_none()
            {
                if method.is_static {
                    evaluated_static = Some(at);
                } else {
                    held.retain(|(is_static, _), _| *is_static);
                }
            }
            continue;
        };
        // A decorator runs for the replaced definition too.
        if !method.function.decorators.is_empty() {
            held.remove(&(method.is_static, key));
            continue;
        }
        let held = held.entry((method.is_static, key)).or_default();
        let same_kind = match method.kind {
            ast::MethodKind::Method => {
                let first = [held.getter.take(), held.setter.take()];
                let accessor = first.into_iter().flatten().min();
                for half in first.into_iter().flatten() {
                    body[half] = None;
                }
                held.method = held.method.or(accessor);
                &mut held.method
            }
            ast::MethodKind::Getter => {
                held.getter = held.getter.or(held.method.take());
                &mut held.getter
            }
            ast::MethodKind::Setter => {
                held.setter = held.setter.or(held.method.take());
                &mut held.setter
            }
        };
        if let Some(place) = *same_kind {
            body[place] = None;
            if !method.is_static || evaluated_static.is_none_or(|key| place > key) {
                body[at] = None;
                body[place] = Some(member);
            } else {
                *same_kind = Some(at);
            }
            changed = true;
        } else {
            *same_kind = Some(at);
        }
    }
    changed.then(|| ast::Class {
        body: body.into_iter().flatten().cloned().collect(),
        ..class.clone()
    })
}

#[cfg(test)]
#[path = "repeated_member_keys_tests.rs"]
mod tests;
