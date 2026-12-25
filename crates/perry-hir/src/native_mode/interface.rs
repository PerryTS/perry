//! What a native file exports, and how a regular file calls it.

use anyhow::Result;
use std::collections::{HashMap, HashSet};

use super::body::{File, Signature};
use super::ir::Scalar;
use super::DeclaredVariables;
use crate::ir as hir;
use crate::types::Type;
use crate::{Export, Expr, ImportSpecifier, Stmt, TypeExport};

/// A native function as regular code sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub symbol: String,
    pub params: Vec<Scalar>,
    pub result: Option<Scalar>,
}

/// The local and the public name of each export.
pub(super) fn exports(module: &hir::Module) -> impl Iterator<Item = (&str, &str)> {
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
    let mut file = File::new(module, &no_variables, 0);
    // What a file imports besides numbers and functions is a class.
    for import in &module.imports {
        for specifier in &import.specifiers {
            if let ImportSpecifier::Named { local, .. } = specifier {
                let class = Scalar::Pointer(u32::MAX);
                file.types.entry(local.clone()).or_insert(class);
            }
        }
    }
    let exported: HashSet<String> = exports(module)
        .map(|(local, _)| local.to_string())
        .collect();
    let mut signatures = HashMap::new();
    let mut hidden: HashSet<String> = HashSet::new();
    for function in &module.functions {
        let signature = file.signature(function)?;
        let mut types = signature.params.iter().chain(&signature.result);
        if types.any(|ty| matches!(ty, Scalar::Pointer(_))) {
            hidden.insert(function.name.clone());
        }
        signatures.insert(function.id, signature);
    }
    drop(file);
    // To regular code a native class is only a type.
    let classes: HashSet<String> = module.classes.drain(..).map(|class| class.name).collect();
    let types = exports(module).filter(|(local, _)| classes.contains(*local));
    let types: Vec<TypeExport> = types
        .map(|(_, exported)| TypeExport::Name {
            exported: exported.to_string(),
        })
        .collect();
    module.type_exports.extend(types);
    // It cannot hold an object yet, so it gets no function that needs one.
    module.exports.retain(|export| match export {
        Export::Named { local, .. } => !classes.contains(local) && !hidden.contains(local),
        _ => true,
    });
    module
        .functions
        .retain(|f| exported.contains(&f.name) && !hidden.contains(&f.name));
    keep_imports_of_constants(module);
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

/// The functions no longer use what the file imports; its constants may.
fn keep_imports_of_constants(module: &mut hir::Module) {
    let mut used = HashSet::new();
    crate::tdz_check::for_each_stmts_expr(&module.init, &mut |expr| {
        if let Expr::ExternFuncRef { name, .. } = expr {
            used.insert(name.clone());
        }
    });
    for import in &mut module.imports {
        import.specifiers.retain(|specifier| match specifier {
            ImportSpecifier::Named { local, .. } => used.contains(local),
            _ => true,
        });
    }
    module
        .imports
        .retain(|import| !super::is_memory_package(&import.source));
}

fn js_type(ty: Scalar) -> Type {
    match ty {
        Scalar::Bool => Type::Boolean,
        Scalar::U64 | Scalar::I64 => Type::BigInt,
        _ => Type::Number,
    }
}
