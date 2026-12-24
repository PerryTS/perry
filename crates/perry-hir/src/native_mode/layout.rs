//! The place of every field of a native class: the layout C gives a struct
//! with the same fields in the same order.

use anyhow::Result;
use std::collections::HashMap;

use super::body::position;
use super::ir::{Field, FieldType, Scalar, Struct};
use crate::ir as hir;
use crate::lower_bail;
use crate::types::Type;

/// The structs of a file, in the order of its classes. `scalars` holds the
/// number types the file imports, by their local names.
pub(super) fn structs(
    module: &hir::Module,
    scalars: &HashMap<String, Scalar>,
) -> Result<Vec<Struct>> {
    let classes: HashMap<&str, u32> = module
        .classes
        .iter()
        .zip(0..)
        .map(|(class, index)| (class.name.as_str(), index))
        .collect();
    let field_type = |ty: &Type| match ty {
        Type::Number => Some(FieldType::Scalar(Scalar::F64)),
        Type::Boolean => Some(FieldType::Scalar(Scalar::Bool)),
        Type::Named(name) => match classes.get(name.as_str()) {
            Some(class) => Some(FieldType::Pointer(*class)),
            None => scalars.get(name).copied().map(FieldType::Scalar),
        },
        Type::Union(types) => {
            let mut others = types.iter().filter(|ty| !matches!(ty, Type::Null));
            match (others.next(), others.next()) {
                (Some(Type::Named(name)), None) => {
                    classes.get(name.as_str()).copied().map(FieldType::Pointer)
                }
                _ => None,
            }
        }
        _ => None,
    };
    module
        .classes
        .iter()
        .map(|class| {
            let mut fields = Vec::new();
            for field in &class.fields {
                let Some(ty) = field_type(&field.ty) else {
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

fn place(name: String, fields: Vec<(String, FieldType)>) -> Struct {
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
