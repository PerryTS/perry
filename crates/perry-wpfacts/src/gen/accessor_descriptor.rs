//! Accessor-literal descriptor admission for property modeling.
use super::*;

impl<'a> Gen<'a> {
    /// An own data property of a freshly constructed descriptor supplies
    /// the first Get in ToPropertyDescriptor (7.3.8). An omitted flag
    /// may be inherited. A literal false cannot make a key enumerable.
    pub(super) fn non_enumerable_literal(&self, mi: u32, d: &Expr) -> bool {
        let classes = match d {
            Expr::New { class_name, .. } => {
                let Some(c) = self.modules[mi as usize]
                    .1
                    .classes
                    .iter()
                    .find(|c| &c.name == class_name)
                else {
                    return false;
                };
                std::slice::from_ref(c)
            }
            Expr::Object(_) => &[],
            _ => return false,
        };
        let shapes = crate::ctor_phase::plain_shapes(classes);
        crate::ctor_phase::literal_parts(&shapes, d).is_some_and(|fields| {
            fields
                .iter()
                .rev()
                .find(|(k, _)| *k == "enumerable")
                .is_some_and(|(_, e)| matches!(e, Expr::Bool(false)))
                && perry_hir::descriptor::literal_descriptor_attrs(&fields).is_some()
        })
    }

    /// FVA 4.3a: `d` is an accessor descriptor literal: a closed literal
    /// layout whose keys are within get/set/enumerable/configurable and
    /// name a getter or a setter (no value, no writable).
    pub(super) fn accessor_descriptor(&self, mi: u32, d: &Expr) -> bool {
        let Expr::New { class_name, .. } = d else {
            return false;
        };
        let Some(&tm) = self.mods[mi as usize].classes.get(class_name) else {
            return false;
        };
        let tpl = &self.m.tmpls[tm as usize];
        if !matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: true,
                ..
            }
        ) {
            return false;
        }
        let keys: Vec<&str> = tpl
            .birth_keys
            .iter()
            .map(|a| self.m.atoms[*a as usize].as_str())
            .collect();
        keys.iter()
            .all(|k| matches!(*k, "get" | "set" | "enumerable" | "configurable"))
            && keys.iter().any(|k| matches!(*k, "get" | "set"))
    }
}
