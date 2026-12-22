//! Rule R-JSON-NAME-TEXT: the property names the program text names.
//!
//! ParseJSON (ECMA-262 25.5.1) makes every object and array of its result
//! fresh, at one position of the tree. Any function from the tree path to
//! a class is therefore a sound partition of those objects: which names
//! get a child class of their own (`JsonStep::Named`) is a choice of
//! precision. The choice: a name the program text names. A child under any
//! other name is a member of its parent's wildcard class, the class a
//! reader of the unnamed keys holds for the same object (`field_any`), so
//! no object has two abstractions.
//!
//! Why the text: the solver itself asks for named fields the program reads
//! none of (a for-in copy whose path gate is open reads every member name
//! of the built-in prototype chains, `forin_copy`). A class per asked name
//! gave every JSON class about a hundred children, each holding every
//! class again once the program aliases the tree.
//!
//! The names, over every module of the analysis, walked or not (whether a
//! body has been walked yet is a fact about the solve, not the program):
//! - the name of a member expression: `o.k`, `o.k = v`, `o.k++`, `o.k()`,
//!   `super.k`, a destructuring pattern's key, an identifier resolved in a
//!   `with` object;
//! - a key of an object literal and of a rest pattern's exclusions;
//! - every string literal as a whole (a computed key `o["k"]`, `const K =
//!   "k"; o[K]`, `"k" in o`, a key list, a template's literal parts);
//! - every numeric literal in its property key spelling (7.1.19
//!   ToPropertyKey, 6.1.6.1.20 Number::toString): `o[1]` names `"1"`.
//!
//! A private name is no property key (7.3.26 PrivateElementFind) and names
//! nothing here.
//!
//! Names from elsewhere add nothing: a key the program composes (`"a" +
//! "b"`, rule R-KEY-CONCAT), a name only another separately compiled unit
//! or interpreted code (`eval`, `new Function`) spells, a name the solver
//! asks by itself. The field of such a name exists like any other (it
//! takes the stores under that name and under an unknown key, and what
//! unmodeled code holding the object stores); its parse child is the
//! parent's wildcard class.

use perry_hir::{Expr, Module, ObjectPart};

use crate::pts::FxHashSet;

pub(crate) fn text_names(sorted: &[(&str, &Module)]) -> FxHashSet<Box<str>> {
    let mut names: FxHashSet<Box<str>> = FxHashSet::default();
    let mut add = |s: &str| {
        if !names.contains(s) {
            names.insert(s.into());
        }
    };
    for (_, module) in sorted {
        perry_hir::walker::module_for_each_expr(module, &mut |e| match e {
            Expr::PropertyGet {
                object, property, ..
            }
            | Expr::PropertySet {
                object, property, ..
            }
            | Expr::PropertyUpdate {
                object, property, ..
            } => {
                if !matches!(object.as_ref(), Expr::PrivateGuard { kind: 0, .. }) {
                    add(property);
                }
            }
            Expr::WithGet { property, .. }
            | Expr::WithSet { property, .. }
            | Expr::SuperPropertyGet { property } => add(property),
            Expr::SuperMethodCall { method, .. } | Expr::SuperMethodCallSpread { method, .. } => {
                add(method)
            }
            Expr::Object(props) => props.iter().for_each(|(k, _)| add(k)),
            Expr::ObjectSpread { parts } => {
                for p in parts {
                    if let ObjectPart::Define(k, _) = p {
                        add(k);
                    }
                }
            }
            Expr::LiteralSlotInit { key, .. } => add(key),
            Expr::ObjectRest { exclude_keys, .. } => exclude_keys.iter().for_each(|k| add(k)),
            Expr::String(s) => add(s),
            Expr::TaggedTemplateStrings { raw, .. } => raw.iter().for_each(|s| add(s)),
            Expr::Number(n) => add(&perry_hir::js_number_to_string(*n)),
            Expr::Integer(i) => add(&i.to_string()),
            _ => {}
        });
    }
    names
}
