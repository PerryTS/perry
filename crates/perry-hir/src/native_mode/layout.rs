//! The place of every field of a native class: the layout C gives a struct
//! with the same fields in the same order.

use anyhow::Result;
use std::collections::HashMap;

use super::body::position;
use super::ir::{Field, Scalar, Struct};
use crate::ir as hir;
use crate::lower_bail;
use crate::types::Type;

/// The type of a value that fits one register. `types` holds the number types
/// a file imports and its classes, by their local names.
pub(super) fn scalar(ty: &Type, types: &HashMap<String, Scalar>) -> Option<Scalar> {
    match ty {
        Type::Number => Some(Scalar::F64),
        Type::Boolean => Some(Scalar::Bool),
        Type::Named(name) => types.get(name).copied(),
        Type::Union(all) => {
            let mut others = all.iter().filter(|ty| !matches!(ty, Type::Null));
            let only = others.next().filter(|_| others.next().is_none())?;
            scalar(only, types).filter(|ty| matches!(ty, Scalar::Pointer(_)))
        }
        _ => None,
    }
}

/// The structs of a file, in the order of its classes.
pub(super) fn structs(
    module: &hir::Module,
    types: &HashMap<String, Scalar>,
) -> Result<Vec<Struct>> {
    module
        .classes
        .iter()
        .map(|class| {
            let mut fields = Vec::new();
            for field in &class.fields {
                let Some(ty) = scalar(&field.ty, types) else {
                    lower_bail!(
                        position(field.byte_offset),
                        "the field `{}` cannot have this type in native code yet",
                        field.name
                    );
                };
                fields.push((field.name.clone(), ty));
            }
            Ok(place(class.name.clone(), fields))
        })
        .collect()
}

fn place(name: String, fields: Vec<(String, Scalar)>) -> Struct {
    let (mut size, mut align) = (0, 1);
    let fields = fields
        .into_iter()
        .map(|(name, ty)| {
            // A type is aligned to its size on every target native mode has.
            let bytes = ty.size();
            let offset = u32::next_multiple_of(size, bytes);
            size = offset + bytes;
            align = align.max(bytes);
            Field { name, ty, offset }
        })
        .collect();
    Struct {
        name,
        fields,
        size: size.next_multiple_of(align),
        align,
    }
}
