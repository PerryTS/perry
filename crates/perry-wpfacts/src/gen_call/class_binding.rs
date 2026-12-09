//! The runtime keeps the mutable outer binding on the constructor itself.

use crate::delta::Tokens;
use crate::model::*;
use crate::r#gen::Gen;

impl Gen<'_> {
    pub(super) fn class_binding_get(&mut self, class: NodeId) -> NodeId {
        let result = self.tmp("class-binding-get");
        self.m.edge(class, result);
        self.m.cons(class, Cons::ClassBindingGet { dst: result });
        result
    }

    pub(super) fn class_binding_set(&mut self, class: NodeId, value: NodeId) -> NodeId {
        self.m.cons(class, Cons::ClassBindingSet { src: value });
        value
    }
}

impl Gen<'_> {
    /// `js_iterator_result_validate(v)` (`perry-runtime` `symbol/iterator.rs`):
    /// returns `v` when it is an object, else throws a realm TypeError
    /// (IteratorNext / AsyncIteratorClose, ECMA-262 7.4.2 / 7.4.8). The result
    /// is the object values of the argument; the argument does not escape.
    pub(super) fn iterator_result_validate(&mut self, v: NodeId) -> NodeId {
        let result = self.tmp("iterator-result-validate");
        self.m.cons(v, Cons::Objects { dst: result });
        let region = self.region();
        self.m.add_tok(region, self.runtime_error);
        result
    }
}

impl Model {
    fn class_binding_field(&mut self, class: Tok) -> Option<NodeId> {
        if let TokKind::ClassObj(_) = self.toks[class as usize] {
            let key = self.private_atom("#<perry:private-class-lexical-binding>");
            return Some(self.field_r(class, key));
        }
        None
    }

    pub(crate) fn read_class_binding(&mut self, classes: Tokens<'_>, dst: NodeId) {
        for &class in classes {
            if let Some(field) = self.class_binding_field(class) {
                self.edge(field, dst);
            }
        }
    }

    pub(crate) fn write_class_binding(&mut self, classes: Tokens<'_>, src: NodeId) {
        for &class in classes {
            if let Some(field) = self.class_binding_field(class) {
                self.edge(src, field);
            }
        }
    }
}
