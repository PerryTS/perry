//! The names a module only ever gives a `new Map` to.
//!
//! `new Map()` constructs with the live global, so the binding has no type
//! (`infer_decl_type`). A for-of over it may still be lowered as the loop of a
//! Map (`collection_walk`), which asks the value at its entry: a wrong name
//! costs time, never the meaning. Names are kept without their scope; one that
//! is also bound to something else is left out, because its loops are likely
//! to be over that.

use std::collections::{HashMap, HashSet};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::lower::LoweringContext;
use crate::types::Type;

#[derive(Default)]
struct Names {
    maps: HashMap<String, Vec<Type>>,
    others: HashSet<String>,
}

impl Names {
    fn bind(&mut self, name: String, init: &ast::Expr) {
        let Some(types) = constructed_map(init) else {
            self.others.insert(name);
            return;
        };
        let seen = self.maps.entry(name).or_insert_with(|| types.clone());
        if *seen != types {
            *seen = vec![Type::Any, Type::Any];
        }
    }

    fn type_of(&self, name: &str) -> Option<Type> {
        if self.others.contains(name) {
            return None;
        }
        Some(Type::Generic {
            base: "Map".to_string(),
            type_args: self.maps.get(name)?.clone(),
        })
    }
}

#[derive(Default)]
pub(crate) struct MapNames {
    bindings: Names,
    fields: Names,
}

impl MapNames {
    /// The Map type of a loop's source, by the name it reads.
    pub(crate) fn type_of(&self, subject: &ast::Expr) -> Option<Type> {
        match subject {
            ast::Expr::Ident(id) => self.bindings.type_of(&id.sym),
            ast::Expr::Member(m) => match &m.prop {
                ast::MemberProp::Ident(p) => self.fields.type_of(&p.sym),
                ast::MemberProp::PrivateName(p) => self.fields.type_of(&format!("#{}", p.name)),
                ast::MemberProp::Computed(_) => None,
            },
            _ => None,
        }
    }
}

pub(crate) fn pre_scan_map_names(module: &ast::Module, ctx: &mut LoweringContext) {
    module.visit_with(&mut ctx.map_names);
}

/// The key and value types of `new Map<K, V>(..)`.
fn constructed_map(init: &ast::Expr) -> Option<Vec<Type>> {
    let ast::Expr::New(new) = init else {
        return None;
    };
    if !matches!(new.callee.as_ref(), ast::Expr::Ident(id) if &*id.sym == "Map") {
        return None;
    }
    let written = new.type_args.iter().flat_map(|args| &args.params);
    let mut types: Vec<Type> = written
        .map(|ty| crate::lower_types::extract_ts_type(ty))
        .collect();
    types.resize(2, Type::Any);
    Some(types)
}

impl MapNames {
    fn field(
        &mut self,
        name: String,
        annotation: &Option<Box<ast::TsTypeAnn>>,
        value: &Option<Box<ast::Expr>>,
    ) {
        // An annotated field has its own type.
        if let (None, Some(value)) = (annotation, value) {
            self.fields.bind(name, value);
        }
        value.visit_with(self);
    }
}

impl Visit for MapNames {
    fn visit_var_declarator(&mut self, decl: &ast::VarDeclarator) {
        match (&decl.name, &decl.init) {
            (ast::Pat::Ident(id), Some(init)) if id.type_ann.is_none() => {
                self.bindings.bind(id.id.sym.to_string(), init);
            }
            // Declared without a value: its assignments are not looked at.
            (ast::Pat::Ident(_), _) => {}
            (pattern, _) => pattern.visit_with(self),
        }
        decl.init.visit_with(self);
    }

    fn visit_binding_ident(&mut self, id: &ast::BindingIdent) {
        if id.type_ann.is_none() {
            self.bindings.others.insert(id.id.sym.to_string());
        }
    }

    fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
        if let ast::PropName::Ident(key) = &prop.key {
            self.field(key.sym.to_string(), &prop.type_ann, &prop.value);
        } else {
            prop.visit_children_with(self);
        }
    }

    fn visit_private_prop(&mut self, prop: &ast::PrivateProp) {
        self.field(format!("#{}", prop.key.name), &prop.type_ann, &prop.value);
    }
}
