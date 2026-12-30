//! The key a computed access names.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// The key a computed access names: a string literal, or a binding that
    /// always holds one (`const k = "name"; o[k]`: `Gen::const_key`, the
    /// resolver constant stores and definitions use). A binding read before
    /// its initialization throws (TDZ) and names no key at all.
    pub(crate) fn key_of(&mut self, mi: u32, index: &Expr) -> Key {
        match index {
            Expr::String(s) => Key::Named(self.m.atom(s)),
            _ => match self.const_key(mi, index) {
                Some(s) => Key::Named(self.m.atom(&s)),
                None => Key::any(),
            },
        }
    }

    /// The key of `super[key]` (a read, store or call): the key expression
    /// runs, then ToPropertyKey, whose `@@toPrimitive`, `toString` or
    /// `valueOf` of an object key is program code.
    pub(crate) fn super_key(&mut self, fx: &Fx, key: &Expr) -> Key {
        let kn = self.expr(fx, key);
        self.convert_to_property_key(kn);
        self.key_of(fx.module, key)
    }

    /// The key of a computed READ or method call. `Symbol.iterator` & co.:
    /// the atom of `Expr::WellKnownSymbol` is `@@__perry_wk_<name>`, one
    /// symbol per name, so the read names it. Stores keep
    /// `Key::Any`, which every named read sees; as an atom it can only
    /// merge with a string key of the same spelling (more flow, never less).
    pub(crate) fn read_key(&mut self, mi: u32, index: &Expr) -> Key {
        match index {
            Expr::WellKnownSymbol(name) => Key::Named(
                self.m
                    .atom(&format!("{}{name}", crate::builtins::WK_PREFIX)),
            ),
            Expr::SymbolFor(_) => Key::any(),
            _ => self.key_of(mi, index),
        }
    }

    /// The shape of computed key `e` of module `mi`: its literal parts
    /// (`KeyShape::of`), for a call of one of the module's functions
    /// (HIR `FuncRef`: a declaration the program reassigns is a local, so
    /// the call runs this body) what that body returns
    /// (`KeyShape::of_returns`), for a parameter what its calls pass
    /// (`Gen::key_shape_of`).
    pub(crate) fn key_shape(&mut self, mi: u32, e: &Expr) -> KeyShapeId {
        let s = self.key_shape_of(mi, e, &mut Vec::new());
        self.m.key_shape(s.filter(|s| !s.globs.is_empty()))
    }
}
