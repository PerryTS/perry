//! What a native file offers to other files, and how a regular file calls it.

use anyhow::Result;
use std::collections::{HashMap, HashSet};

use super::body::{position, File, Global, Signature};
use super::ir::Scalar;
use super::number::Typed;
use super::DeclaredVariables;
use crate::ir as hir;
use crate::types::Type;
use crate::{lower_bail, Export, Expr, Stmt};

/// The functions and constants a native file exports, by their public names.
#[derive(Debug, Clone, Default)]
pub struct Interface {
    pub(super) functions: HashMap<String, Import>,
    pub(super) constants: HashMap<String, Typed>,
}

/// A native function as another file sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub symbol: String,
    pub params: Vec<Scalar>,
    pub result: Option<Scalar>,
}

/// The interface of a native file. `symbol` names a function in object files.
pub fn interface(module: &hir::Module, symbol: &dyn Fn(&str) -> String) -> Result<Interface> {
    let no_variables = DeclaredVariables::new();
    let mut file = File::new(module, &no_variables);
    file.lower_globals(module)?;
    let globals: HashMap<&str, &Global> = module
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let { id, name, .. } => Some((name.as_str(), file.globals.get(id)?)),
            _ => None,
        })
        .collect();
    let mut interface = Interface::default();
    for (local, exported) in exports(module) {
        if file.class_index(local).is_some() {
            lower_bail!(
                position(module.byte_offset),
                "a native file cannot export the class `{local}` yet"
            );
        }
        if let Some(function) = module.functions.iter().find(|f| f.name == local) {
            let signature = file.signature(function)?;
            super::class::stays_inside(function, &signature)?;
            let Signature { params, result } = signature;
            let import = Import {
                symbol: symbol(local),
                params,
                result,
            };
            interface.functions.insert(exported.to_string(), import);
        }
        match globals.get(local) {
            Some(Global::Constant(value)) => {
                let value = value.clone();
                interface.constants.insert(exported.to_string(), value);
            }
            Some(Global::Variable(..)) => lower_bail!(
                position(module.byte_offset),
                "a native file cannot export `{local}`, which changes; export a function that \
                 returns it"
            ),
            None => {}
        }
    }
    Ok(interface)
}

/// The local and the public name of each export.
fn exports(module: &hir::Module) -> impl Iterator<Item = (&str, &str)> {
    module.exports.iter().filter_map(|export| match export {
        Export::Named { local, exported } => Some((local.as_str(), exported.as_str())),
        _ => None,
    })
}

/// The module native code is made from: the lowered file without the checks
/// only regular code needs.
pub fn native_module(module: &hir::Module) -> hir::Module {
    let mut module = module.clone();
    crate::lower::module_tdz::remove_checks(&mut module);
    module
}

/// Turns the module that regular files import into one that only calls the
/// native object: every exported function converts its arguments, calls the
/// native symbol and converts the result. Returns those symbols.
pub fn call_native_object(
    module: &mut hir::Module,
    symbol: &dyn Fn(&str) -> String,
) -> Result<Vec<Import>> {
    let no_variables = DeclaredVariables::new();
    let file = File::new(module, &no_variables);
    let exported: HashSet<String> = exports(module)
        .map(|(local, _)| local.to_string())
        .collect();
    let mut signatures = HashMap::new();
    for function in &module.functions {
        signatures.insert(function.id, file.signature(function)?);
    }
    drop(file);
    // Only native code uses the rest.
    module.classes.clear();
    module.functions.retain(|f| exported.contains(&f.name));
    let mut imports = Vec::new();
    for function in &mut module.functions {
        let Some(Signature { params, result }) = signatures.remove(&function.id) else {
            continue;
        };
        let import = Import {
            symbol: symbol(&function.name),
            params,
            result,
        };
        let at = function.byte_offset;
        let call = Expr::Call {
            callee: Box::new(Expr::ExternFuncRef {
                name: import.symbol.clone(),
                param_types: Vec::new(),
                return_type: result.map_or(Type::Void, js_type),
            }),
            args: function
                .params
                .iter()
                .map(|param| Expr::LocalGet(param.id))
                .collect(),
            type_args: Vec::new(),
            byte_offset: at,
            byte_end: 0,
            callee_text: None,
        };
        function.body = match result {
            Some(_) => vec![Stmt::Return(Some(call), at)],
            None => vec![Stmt::Expr(call)],
        };
        function.return_type = result.map_or(Type::Void, js_type);
        // The conversion checks what a caller passes, so nothing is assumed.
        for param in &mut function.params {
            param.ty = Type::Any;
        }
        imports.push(import);
    }
    Ok(imports)
}

fn js_type(ty: Scalar) -> Type {
    match ty {
        Scalar::Bool => Type::Boolean,
        Scalar::U64 | Scalar::I64 => Type::BigInt,
        _ => Type::Number,
    }
}
