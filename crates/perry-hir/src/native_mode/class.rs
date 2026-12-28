//! Native classes: plain memory for the fields, plain functions for the rest.

use anyhow::Result;
use std::collections::HashMap;

use super::body::{Body, File, Global, Program, Signature};
use super::expr::Use;
use super::ir::{self, Access, Callee, FieldId, Machine, Scalar, Value};
use super::memory::atomic_parts;
use super::number::{Kind, Typed};
use crate::ir as hir;
use crate::lower_bail;
use crate::{BinaryOp, Expr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Member {
    Constructor,
    Method,
    Getter,
    Setter,
    Static,
}

/// The functions of the classes, by class and name.
pub(super) type Members = HashMap<(u32, Member, String), (Callee, Signature)>;

/// A function that native code is made from.
pub(super) struct Source {
    pub function: hir::Function,
    /// The class whose object is `this`, the first parameter.
    pub this: Option<u32>,
    pub member: Option<(u32, Member, String)>,
}

/// Every function of a file: the declared ones, then those of its classes.
/// `first_class` is the number of its first class in `structs`.
pub(super) fn functions(
    module: &hir::Module,
    first_class: u32,
    structs: &[ir::Struct],
) -> Vec<Source> {
    let mut sources: Vec<Source> = module
        .functions
        .iter()
        .map(|function| Source {
            function: function.clone(),
            this: None,
            member: None,
        })
        .collect();
    for (index, class) in (first_class..).zip(&module.classes) {
        let layout = &structs[index as usize];
        let mut add = |member: Member, name: &str, mut function: hir::Function| {
            let kind = match member {
                Member::Constructor | Member::Method => "",
                Member::Getter => "get ",
                Member::Setter => "set ",
                Member::Static => "static ",
            };
            function.name = format!("{kind}{}.{name}", class.name);
            function.is_exported = false;
            sources.push(Source {
                function,
                this: (member != Member::Static).then_some(index),
                member: Some((index, member, name.to_string())),
            });
        };
        add(
            Member::Constructor,
            "constructor",
            constructor(module, class, layout),
        );
        for method in &class.methods {
            add(Member::Method, &method.name, method.clone());
        }
        for method in &class.static_methods {
            add(Member::Static, &method.name, method.clone());
        }
        for (name, getter) in &class.getters {
            add(Member::Getter, name, getter.clone());
        }
        for (name, setter) in &class.setters {
            add(Member::Setter, name, setter.clone());
        }
    }
    sources
}

/// Whether an object of the class is all zero bytes after `new`.
pub(super) fn starts_as_zeros(class: &hir::Class) -> bool {
    let is_zero = |init: &Expr| match init {
        Expr::Integer(value) => *value == 0,
        Expr::Number(value) => value.to_bits() == 0,
        Expr::BigInt(digits) => digits == "0",
        Expr::Bool(value) => !value,
        Expr::Null => true,
        _ => false,
    };
    class.constructor.is_none()
        && class
            .fields
            .iter()
            .all(|field| field.init.as_ref().is_none_or(is_zero))
}

/// Sets every field to its start value, then runs what the class declares.
fn constructor(module: &hir::Module, class: &hir::Class, layout: &ir::Struct) -> hir::Function {
    let mut function = class.constructor.clone().unwrap_or_else(|| hir::Function {
        id: 0,
        byte_offset: module.byte_offset,
        name: String::new(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: crate::types::Type::Void,
        body: Vec::new(),
        is_async: false,
        is_generator: false,
        is_strict: true,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
    });
    let starts = class
        .fields
        .iter()
        .zip(&layout.fields)
        .map(|(field, place)| {
            // LLVM drops this zero where the constructor sets the field.
            let nothing = || match Kind::of(place.ty) {
                Kind::Bool => Expr::Bool(false),
                Kind::Int(_) | Kind::Float => Expr::Integer(0),
                Kind::Big(_) => Expr::BigInt("0".to_string()),
                Kind::Object(_) | Kind::Memory(_) => Expr::Null,
            };
            hir::Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: field.name.clone(),
                value: Box::new(field.init.clone().unwrap_or_else(nothing)),
                byte_offset: field.byte_offset,
                byte_end: 0,
            })
        });
    function.body = starts.chain(std::mem::take(&mut function.body)).collect();
    function
}

/// The object and the name of a member; a private one is wrapped in a check
/// native code does not need.
fn member<'e>(object: &'e Expr, property: &'e str) -> (&'e Expr, &'e str) {
    match object {
        Expr::PrivateGuard {
            object, field_name, ..
        } => (object, field_name),
        _ => (object, property),
    }
}

/// The parts of `object.property = value`.
pub(super) fn store(expr: &Expr) -> Option<(&Expr, &str, &Expr)> {
    match expr {
        Expr::PropertySet {
            object,
            property,
            value,
            ..
        } => Some((object, property, value)),
        Expr::PutValueSet {
            target, key, value, ..
        } => match &**key {
            Expr::String(property) => Some((target, property, value)),
            _ => None,
        },
        _ => None,
    }
}

impl Program {
    fn field(&self, class: u32, name: &str) -> Option<(FieldId, Scalar)> {
        let fields = &self.structs[class as usize].fields;
        let index = fields.iter().position(|field| field.name == name)?;
        let field = FieldId {
            class,
            field: index as u32,
        };
        Some((field, fields[index].ty))
    }

    pub(super) fn member(
        &self,
        class: u32,
        member: Member,
        name: &str,
    ) -> Option<&(Callee, Signature)> {
        self.members.get(&(class, member, name.to_string()))
    }
}

impl File<'_> {
    pub(super) fn class_index(&self, name: &str) -> Option<u32> {
        match self.types.get(name) {
            Some(Scalar::Pointer(class)) => Some(*class),
            _ => None,
        }
    }
}

impl<'a> Body<'a> {
    /// An object as an address, and its class.
    fn object(&mut self, expr: &Expr) -> Result<(Typed, u32)> {
        let value = self.expr(expr, Use::Exact)?;
        let class = self.class_of_object(&value)?;
        Ok((value, class))
    }

    fn class_of_object(&self, value: &Typed) -> Result<u32> {
        match value.kind {
            Kind::Object(Some(class)) => Ok(class),
            Kind::Object(None) => lower_bail!(
                self.span(),
                "this is `null` here; declare the variable with a type such as `Item | null`"
            ),
            kind => lower_bail!(
                self.span(),
                "a {} has no properties in native code",
                self.name(kind)
            ),
        }
    }

    fn no_member<T>(&self, class: u32, what: &str, name: &str) -> Result<T> {
        let class = &self.program.structs[class as usize].name;
        lower_bail!(self.span(), "`{class}` has no {what} `{name}`")
    }

    pub(super) fn read_property(
        &mut self,
        object: &Expr,
        property: &str,
        at: u32,
    ) -> Result<Typed> {
        let (object, name) = member(object, property);
        let object = self.expr(object, Use::Exact)?;
        self.at = at;
        if let Kind::Memory(ty) = object.kind {
            return self.read_memory_property(object, ty, name);
        }
        let class = self.class_of_object(&object)?;
        self.read_member(object, class, name)
    }

    fn read_member(&self, object: Typed, class: u32, name: &str) -> Result<Typed> {
        if let Some((field, ty)) = self.program.field(class, name) {
            let object = self.live(object.value, class);
            let value = Value::Load(Box::new(object), Access::Field(field), ty.machine());
            return Ok(Self::from_memory(value, ty));
        }
        let Some((getter, signature)) = self.program.member(class, Member::Getter, name) else {
            return self.no_member(class, "field or getter", name);
        };
        let Some(ty) = signature.result else {
            lower_bail!(self.span(), "declare the type of the getter `{name}`");
        };
        let object = self.live(object.value, class);
        let value = Value::Call(*getter, Some(ty.machine()), vec![object]);
        Ok(Self::from_memory(value, ty))
    }

    /// The type a value stored in this member gets.
    fn stored_type(&self, class: u32, name: &str) -> Result<Scalar> {
        if let Some((_, ty)) = self.program.field(class, name) {
            return Ok(ty);
        }
        match self.program.member(class, Member::Setter, name) {
            Some((_, signature)) => Ok(signature.params[1]),
            None => self.no_member(class, "field or setter", name),
        }
    }

    /// Stores a value that already has the member's type in memory.
    fn write_member(
        &mut self,
        object: Value,
        class: u32,
        name: &str,
        value: Value,
        out: &mut Vec<ir::Stmt>,
    ) {
        let object = self.live(object, class);
        if let Some((field, _)) = self.program.field(class, name) {
            out.push(ir::Stmt::Store(object, Access::Field(field), value));
        } else if let Some((setter, _)) = self.program.member(class, Member::Setter, name) {
            let call = Value::Call(*setter, None, vec![object, value]);
            out.push(ir::Stmt::Do(call));
        }
    }

    /// `object.property = value`, for what it does.
    pub(super) fn write_property(
        &mut self,
        (object, property, value): (&Expr, &str, &Expr),
        out: &mut Vec<ir::Stmt>,
    ) -> Result<()> {
        let (object, name) = member(object, property);
        let (object, class) = self.object(object)?;
        let ty = self.stored_type(class, name)?;
        let value = self.typed(value, ty)?;
        self.write_member(object.value, class, name, value, out);
        Ok(())
    }

    /// `object.property = value`, as the value.
    pub(super) fn write_property_value(
        &mut self,
        (object, property, value): (&Expr, &str, &Expr),
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        let (object, name) = member(object, property);
        let (object, class) = self.object(object)?;
        let object = self.keep(object, out);
        let ty = self.stored_type(class, name)?;
        let value = self.typed(value, ty)?;
        let value = self.keep(Self::from_memory(value, ty), out);
        let stored = value.clone().trusted(ty);
        self.write_member(object.value, class, name, stored, out);
        Ok(value)
    }

    /// `object.property++` and the like.
    pub(super) fn update_property(
        &mut self,
        expr: &Expr,
        needs_value: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        let Expr::PropertyUpdate {
            object,
            property,
            op,
            prefix,
            byte_offset,
            ..
        } = expr
        else {
            lower_bail!(self.span(), "native code cannot do this yet");
        };
        self.at = *byte_offset;
        let (object, name) = member(object, property);
        let (object, class) = self.object(object)?;
        let object = self.keep(object, out);
        let ty = self.stored_type(class, name)?;
        let mut old = self.read_member(object.clone(), class, name)?;
        if needs_value && !prefix {
            old = self.keep(old, out);
        }
        let by = if *op == BinaryOp::Add { 1 } else { -1 };
        let mut new = self.stepped_in(old.clone(), by, Some(ty), false, out)?;
        if needs_value && *prefix {
            new = self.keep(Self::from_memory(new.trusted(ty), ty), out);
        }
        self.write_member(object.value, class, name, new.clone().trusted(ty), out);
        Ok(if *prefix { new } else { old })
    }

    /// `new Class(...)`.
    pub(super) fn create(&mut self, class_name: &str, args: &[Expr], at: u32) -> Result<Typed> {
        self.at = at;
        let Some(class) = self.file.class_index(class_name) else {
            lower_bail!(
                self.span(),
                "native code can only create objects of a native class, not of `{class_name}`"
            );
        };
        let kind = Kind::Object(Some(class));
        let mut before = Vec::new();
        let size = self.program.structs[class as usize].size;
        let value = match self.is_debug() {
            true => self.allocation(Value::Int(Machine::I64, 1), size),
            false => Value::New(class),
        };
        let value = Typed { value, kind };
        let object = self.keep(value, &mut before);
        let target = self
            .program
            .member(class, Member::Constructor, "constructor");
        let target = target.expect("every class has a constructor");
        let (call, _) = self.call_with(target, Some(object.value.clone()), args)?;
        before.push(ir::Stmt::Do(call));
        Ok(Self::after(before, object))
    }

    pub(super) fn call_method(
        &mut self,
        object: &Expr,
        property: &str,
        args: &[Expr],
    ) -> Result<(Value, Option<Scalar>)> {
        let at = self.at;
        let (object, name) = member(object, property);
        let object = self.expr(object, Use::Exact)?;
        self.at = at;
        if let Kind::Memory(ty) = object.kind {
            return self.call_memory_method(object, ty, name, args);
        }
        let class = self.class_of_object(&object)?;
        let program = self.program;
        match program.member(class, Member::Method, name) {
            Some(target) => {
                let object = self.live(object.value, class);
                self.call_with(target, Some(object), args)
            }
            None => self.no_member(class, "method", name),
        }
    }

    pub(super) fn call_static(
        &mut self,
        class_name: &str,
        name: &str,
        args: &[Expr],
    ) -> Result<(Value, Option<Scalar>)> {
        let program = self.program;
        let target = self
            .file
            .class_index(class_name)
            .and_then(|class| program.member(class, Member::Static, name));
        match target {
            Some(target) => self.call_with(target, None, args),
            None => lower_bail!(
                self.span(),
                "`{class_name}` has no static method `{name}` native code can call"
            ),
        }
    }

    /// `free(object)`.
    pub(super) fn free(&mut self, args: &[Expr]) -> Result<(Value, Option<Scalar>)> {
        let [object] = args else {
            lower_bail!(self.span(), "`free` takes one object");
        };
        let object = self.expr(object, Use::Exact)?;
        if !matches!(object.kind, Kind::Object(_) | Kind::Memory(_)) {
            lower_bail!(
                self.span(),
                "`free` takes an object, not a {}",
                object.kind.name()
            );
        }
        if object.kind == Kind::Memory(Scalar::Thread) {
            lower_bail!(
                self.span(),
                "`free` takes memory; a thread is done with once `join` returns"
            );
        }
        Ok((self.release(object), None))
    }

    pub(super) fn this(&self) -> Result<Typed> {
        match self.this {
            Some(class) => Ok(Typed {
                value: Value::Local(0, Machine::Ptr),
                kind: Kind::Object(Some(class)),
            }),
            None => lower_bail!(self.span(), "there is no `this` here"),
        }
    }

    /// The type of an expression that names a place or calls a function, known
    /// before it is lowered.
    pub(super) fn type_of(&self, expr: &Expr) -> Option<Scalar> {
        match expr {
            Expr::This => self.this.map(Scalar::Pointer),
            Expr::New { class_name, .. } => self.file.class_index(class_name).map(Scalar::Pointer),
            Expr::LocalGet(id) | Expr::LocalSet(id, _) => {
                let kind = match self.file.globals.get(id) {
                    Some(Global::Constant(value)) => value.kind,
                    Some(Global::Variable(_, ty)) => return Some(*ty),
                    None => *self.kinds.get(id)?,
                };
                match kind {
                    Kind::Object(class) => class.map(Scalar::Pointer),
                    Kind::Memory(ty) => Some(ty),
                    _ => None,
                }
            }
            Expr::PropertyGet {
                object, property, ..
            }
            | Expr::PropertyUpdate {
                object, property, ..
            } => self.member_type(object, property),
            Expr::PropertySet { .. } | Expr::PutValueSet { .. } => {
                let (object, property, _) = store(expr)?;
                let (object, name) = member(object, property);
                self.stored_type(self.class_of(object)?, name).ok()
            }
            Expr::Call { .. } if atomic_parts(expr).is_some() => self.element_type(expr),
            Expr::Call { callee, args, .. } => match &**callee {
                Expr::PropertyGet {
                    object, property, ..
                } => {
                    let (object, name) = member(object, property);
                    match self.type_of(object)? {
                        Scalar::Pointer(class) => {
                            self.program.member(class, Member::Method, name)?.1.result
                        }
                        Scalar::Arena => self.allocated_type(args),
                        ty => Some(ty),
                    }
                }
                callee => match self.callee(callee) {
                    Some((_, signature)) => signature.result,
                    None => self.built_in_type(callee, args),
                },
            },
            Expr::StaticMethodCall {
                class_name,
                method_name,
                ..
            } => {
                let class = self.file.class_index(class_name)?;
                self.program
                    .member(class, Member::Static, method_name)?
                    .1
                    .result
            }
            Expr::Logical { .. } => {
                let mut ty = None;
                crate::walker::walk_expr_children(expr, &mut |child| {
                    if ty.is_none() {
                        ty = self.type_of(child);
                    }
                });
                ty
            }
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => self.type_of(then_expr).or_else(|| self.type_of(else_expr)),
            Expr::Sequence(exprs) => self.type_of(exprs.last()?),
            _ => self.element_type(expr),
        }
    }

    fn member_type(&self, object: &Expr, property: &str) -> Option<Scalar> {
        let (object, name) = member(object, property);
        let class = self.class_of(object)?;
        match self.program.field(class, name) {
            Some((_, ty)) => Some(ty),
            None => self.program.member(class, Member::Getter, name)?.1.result,
        }
    }

    fn class_of(&self, expr: &Expr) -> Option<u32> {
        match self.type_of(expr)? {
            Scalar::Pointer(class) => Some(class),
            _ => None,
        }
    }
}

/// Adds the classes of a file to the types it can name.
pub(super) fn add_types(
    module: &hir::Module,
    first_class: u32,
    types: &mut HashMap<String, Scalar>,
) {
    for (index, class) in (first_class..).zip(&module.classes) {
        types.insert(class.name.clone(), Scalar::Pointer(index));
    }
}
