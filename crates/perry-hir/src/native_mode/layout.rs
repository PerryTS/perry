//! The place of every field of a native class: the layout C gives a struct
//! with the same fields in the same order.

use anyhow::Result;
use std::collections::HashMap;

use super::body::position;
use super::ir::{Field, Scalar, Struct};
use crate::ir as hir;
use crate::lower_bail;
use crate::types::Type;

/// The machine form of a type. `types` holds the types a file imports and its
/// classes, by their local names.
pub(super) fn scalar(ty: &Type, types: &HashMap<String, Scalar>) -> Option<Scalar> {
    match ty {
        Type::Number => Some(Scalar::F64),
        Type::Boolean => Some(Scalar::Bool),
        Type::Named(name) => types.get(name).copied().or_else(|| number_array(name)),
        Type::Generic { base, type_args } => match types.get(base) {
            Some(Scalar::Structs(_)) => match scalar(type_args.first()?, types)? {
                Scalar::Pointer(class) => Some(Scalar::Structs(class)),
                _ => None,
            },
            // `Uint8Array<ArrayBuffer>`.
            _ => number_array(base),
        },
        Type::Union(all) => {
            let mut others = all.iter().filter(|ty| !matches!(ty, Type::Null));
            let only = others.next().filter(|_| others.next().is_none())?;
            scalar(only, types).filter(|ty| ty.is_reference())
        }
        _ => None,
    }
}

static NUMBERS: [Scalar; 10] = [
    Scalar::U8,
    Scalar::U16,
    Scalar::U32,
    Scalar::U64,
    Scalar::I8,
    Scalar::I16,
    Scalar::I32,
    Scalar::I64,
    Scalar::F32,
    Scalar::F64,
];

/// The type of an array with these elements.
pub(super) fn array_of(element: Scalar) -> Option<Scalar> {
    if let Scalar::Pointer(class) = element {
        return Some(Scalar::Structs(class));
    }
    let number = NUMBERS.iter().find(|number| **number == element)?;
    Some(Scalar::Numbers(number))
}

fn number_array(name: &str) -> Option<Scalar> {
    array_of(Scalar::from_name(super::number_array_element(name)?)?)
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
            let offset = u32::next_multiple_of(size, ty.align());
            size = offset + ty.size();
            align = align.max(ty.align());
            Field { name, ty, offset }
        })
        .collect();
    Struct {
        name,
        fields,
        size: size.next_multiple_of(align).max(1),
        align,
        is_addressed: false,
    }
}
