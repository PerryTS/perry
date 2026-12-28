//! `"use native"`: the check that a file holds only what compiles to machine
//! code without the runtime or the garbage collector.
//!
//! The check is an allowlist over the syntax tree, so syntax it does not know
//! is refused. It never changes what a file means.

mod body;
mod class;
mod debug;
mod expr;
mod header;
mod interface;
pub mod ir;
mod layout;
mod library;
mod memory;
mod number;
mod sum;

pub use body::{Entry, EntryType, FileError, SourceFile, entries, lower_program};
pub use interface::{call_native_object, native_module};
pub use library::Library;

use anyhow::Result;
use std::collections::HashSet;
use swc_common::{Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::lower::string_directive_stmt_lit;
use crate::lower_bail;

#[cfg(test)]
mod array_tests;
#[cfg(test)]
mod checksum_tests;
#[cfg(test)]
mod class_tests;
#[cfg(test)]
mod debug_tests;
#[cfg(test)]
mod external_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod lower_tests;
#[cfg(test)]
mod platform_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod thread_tests;

/// The npm name and the compiler's own name of the memory package.
pub fn is_memory_package(source: &str) -> bool {
    matches!(source, "@perryts/native" | "perry/native")
}

/// The module of the memory package that declares functions of the C library:
/// for Perry a native file like any other.
fn is_c_module(source: &str) -> bool {
    source == "@perryts/native/c"
}

/// Perry's constant for the system a program is compiled for.
const PLATFORM: &str = "__platform__";

/// Each number array class with the element type `alloc` takes for it.
const NUMBER_ARRAYS: [(&str, &str); 10] = [
    ("Uint8Array", "u8"),
    ("Uint16Array", "u16"),
    ("Uint32Array", "u32"),
    ("BigUint64Array", "u64"),
    ("Int8Array", "i8"),
    ("Int16Array", "i16"),
    ("Int32Array", "i32"),
    ("BigInt64Array", "i64"),
    ("Float32Array", "f32"),
    ("Float64Array", "f64"),
];

fn number_array_element(name: &str) -> Option<&'static str> {
    NUMBER_ARRAYS
        .iter()
        .find_map(|(array, element)| (*array == name).then_some(*element))
}

/// Does `module` start with the directive? Only TypeScript files count: the
/// directive needs types, and packages carry directives for other tools.
pub fn is_native(module: &ast::Module, path: &str) -> bool {
    crate::is_typescript_source(std::path::Path::new(path))
        && module
            .body
            .iter()
            .map_while(|item| match item {
                ast::ModuleItem::Stmt(stmt) => string_directive_stmt_lit(stmt),
                ast::ModuleItem::ModuleDecl(_) => None,
            })
            .any(|directive| {
                matches!(
                    directive.raw.as_deref(),
                    Some("\"use native\"" | "'use native'")
                )
            })
}

/// The variables a native file declares with a type, by name and the position
/// of their declaration. The HIR also gives types to the others, by guessing.
pub type DeclaredVariables = HashSet<(u32, String)>;

/// What lowering needs to know about a native file; `None` for a file that is
/// not native, and an error for a native file that uses more than it may.
pub(crate) fn check_module(module: &ast::Module, path: &str) -> Result<Option<DeclaredVariables>> {
    if !is_native(module, path) {
        return Ok(None);
    }
    let mut names = DeclaredNames::default();
    module.visit_with(&mut names);
    let check = Check { names };
    for item in &module.body {
        check.module_item(item)?;
    }
    Ok(Some(check.names.typed_variables))
}

/// `for (const x of array)` as a loop that counts. In a native file it can
/// only go over an array of numbers or of structs, whose length is fixed.
pub(crate) fn counted_for_of(repeat: &ast::ForOfStmt) -> ast::ForStmt {
    let span = repeat.span;
    let name = |name: &str| ast::Ident::new_no_ctxt(name.into(), span);
    let read = |name: ast::Ident| Box::new(ast::Expr::Ident(name));
    let (array, index) = (name("__perry_array"), name("__perry_index"));
    let variable = |name: ast::Ident, init: Box<ast::Expr>| ast::VarDeclarator {
        span,
        name: ast::Pat::Ident(name.into()),
        init: Some(init),
        definite: false,
    };
    let member = |prop: ast::MemberProp| {
        Box::new(ast::Expr::Member(ast::MemberExpr {
            span,
            obj: read(array.clone()),
            prop,
        }))
    };
    let element = member(ast::MemberProp::Computed(ast::ComputedPropName {
        span,
        expr: read(index.clone()),
    }));
    let set_element = match &repeat.left {
        ast::ForHead::VarDecl(vars) => {
            let mut vars = vars.clone();
            if let Some(var) = vars.decls.first_mut() {
                var.init = Some(element);
            }
            ast::Stmt::Decl(ast::Decl::Var(vars))
        }
        ast::ForHead::UsingDecl(_) => unreachable!("the check refuses this"),
        ast::ForHead::Pat(pattern) => {
            let ast::Pat::Ident(name) = &**pattern else {
                unreachable!("the check refuses this")
            };
            let target = ast::SimpleAssignTarget::Ident(name.clone());
            ast::Stmt::Expr(ast::ExprStmt {
                span,
                expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
                    span,
                    op: ast::AssignOp::Assign,
                    left: ast::AssignTarget::Simple(target),
                    right: element,
                })),
            })
        }
    };
    let zero = ast::Expr::Lit(ast::Lit::Num(0.0.into()));
    ast::ForStmt {
        span,
        init: Some(ast::VarDeclOrExpr::VarDecl(Box::new(ast::VarDecl {
            span,
            ctxt: Default::default(),
            kind: ast::VarDeclKind::Let,
            declare: false,
            decls: vec![
                variable(index.clone(), Box::new(zero)),
                variable(array.clone(), repeat.right.clone()),
            ],
        }))),
        test: Some(Box::new(ast::Expr::Bin(ast::BinExpr {
            span,
            op: ast::BinaryOp::Lt,
            left: read(index.clone()),
            right: member(ast::MemberProp::Ident(ast::IdentName::new(
                "length".into(),
                span,
            ))),
        }))),
        update: Some(Box::new(ast::Expr::Update(ast::UpdateExpr {
            span,
            op: ast::UpdateOp::PlusPlus,
            prefix: true,
            arg: read(index),
        }))),
        body: Box::new(ast::Stmt::Block(ast::BlockStmt {
            span,
            ctxt: Default::default(),
            stmts: vec![set_element, (*repeat.body).clone()],
        })),
    }
}

/// Every value and type name the file declares or imports, in any scope.
#[derive(Default)]
struct DeclaredNames {
    values: HashSet<String>,
    types: HashSet<String>,
    typed_variables: DeclaredVariables,
}

impl Visit for DeclaredNames {
    fn visit_var_decl(&mut self, decl: &ast::VarDecl) {
        for var in &decl.decls {
            if let ast::Pat::Ident(name) = &var.name {
                if name.type_ann.is_some() {
                    for at in [decl.span.lo.0, var.span.lo.0] {
                        self.typed_variables.insert((at, name.id.sym.to_string()));
                    }
                }
            }
        }
        decl.visit_children_with(self);
    }
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.values.insert(name.id.sym.to_string());
    }
    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        self.values.insert(decl.ident.sym.to_string());
        decl.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, decl: &ast::ClassDecl) {
        self.values.insert(decl.ident.sym.to_string());
        self.types.insert(decl.ident.sym.to_string());
        decl.visit_children_with(self);
    }
    fn visit_ts_type_alias_decl(&mut self, decl: &ast::TsTypeAliasDecl) {
        self.types.insert(decl.id.sym.to_string());
    }
    fn visit_import_named_specifier(&mut self, name: &ast::ImportNamedSpecifier) {
        self.values.insert(name.local.sym.to_string());
        self.types.insert(name.local.sym.to_string());
    }
}

/// The first `return` with a value.
struct ReturnedValue(Option<Span>);

impl Visit for ReturnedValue {
    fn visit_return_stmt(&mut self, stmt: &ast::ReturnStmt) {
        if self.0.is_none() && stmt.arg.is_some() {
            self.0 = Some(stmt.span);
        }
    }
}

struct Check {
    names: DeclaredNames,
}

impl Check {
    fn module_item(&self, item: &ast::ModuleItem) -> Result<()> {
        match item {
            ast::ModuleItem::ModuleDecl(decl) => self.module_decl(decl),
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => self.top_level_decl(decl),
            ast::ModuleItem::Stmt(ast::Stmt::Empty(_)) => Ok(()),
            ast::ModuleItem::Stmt(stmt) if string_directive_stmt_lit(stmt).is_some() => Ok(()),
            ast::ModuleItem::Stmt(stmt) => lower_bail!(
                stmt.span(),
                "a native file runs no code at its top level; move this into an exported function"
            ),
        }
    }

    fn module_decl(&self, decl: &ast::ModuleDecl) -> Result<()> {
        match decl {
            ast::ModuleDecl::Import(import) => check_import(import),
            ast::ModuleDecl::ExportDecl(export) => self.top_level_decl(&export.decl),
            ast::ModuleDecl::ExportNamed(export) if export.src.is_none() => Ok(()),
            ast::ModuleDecl::ExportNamed(_) | ast::ModuleDecl::ExportAll(_) => lower_bail!(
                decl.span(),
                "a native file cannot re-export; import from the other file directly"
            ),
            ast::ModuleDecl::ExportDefaultDecl(_) | ast::ModuleDecl::ExportDefaultExpr(_) => {
                lower_bail!(
                    decl.span(),
                    "a native file has no default export; export a name instead"
                )
            }
            _ => lower_bail!(
                decl.span(),
                "a native file uses only `import {{ ... }}` and `export` declarations"
            ),
        }
    }

    fn top_level_decl(&self, decl: &ast::Decl) -> Result<()> {
        match decl {
            ast::Decl::Class(class) => self.class(&class.class),
            ast::Decl::Fn(function) if function.declare => self.c_function(&function.function),
            ast::Decl::Fn(function) => self.function(&function.function),
            ast::Decl::Var(vars) if vars.declare => platform_constant(vars),
            ast::Decl::Var(vars) => {
                for var in self.variables(vars)? {
                    match &var.init {
                        Some(init) => check_constant(init)?,
                        None => lower_bail!(
                            var.span,
                            "a top-level variable of a native file starts with a constant value"
                        ),
                    }
                }
                Ok(())
            }
            ast::Decl::TsTypeAlias(alias) => {
                no_type_parameters(alias.type_params.as_deref())?;
                self.ty(&alias.type_ann)
            }
            ast::Decl::TsInterface(interface) => lower_bail!(
                interface.span,
                "an interface has no memory layout; use a class in a native file"
            ),
            ast::Decl::TsEnum(decl) => lower_bail!(
                decl.span,
                "a native file cannot declare an enum; use `const` numbers"
            ),
            ast::Decl::Using(using) => lower_bail!(
                using.span,
                "a native file runs no code at its top level; `using` belongs in a function"
            ),
            ast::Decl::TsModule(module) => {
                lower_bail!(module.span, "a native file cannot declare a namespace")
            }
        }
    }

    fn class(&self, class: &ast::Class) -> Result<()> {
        no_type_parameters(class.type_params.as_deref())?;
        no_decorators(&class.decorators)?;
        if let Some(parent) = &class.super_class {
            lower_bail!(
                parent.span(),
                "inheritance is not supported in a native file"
            );
        }
        if class.is_abstract {
            lower_bail!(class.span, "a native file cannot declare an abstract class");
        }
        class.body.iter().try_for_each(|member| self.member(member))
    }

    fn member(&self, member: &ast::ClassMember) -> Result<()> {
        match member {
            ast::ClassMember::Empty(_) => Ok(()),
            ast::ClassMember::Constructor(constructor) => {
                for param in &constructor.params {
                    match param {
                        ast::ParamOrTsParamProp::Param(param) => self.param(param)?,
                        ast::ParamOrTsParamProp::TsParamProp(param) => lower_bail!(
                            param.span,
                            "declare this as a field and assign it in the constructor; \
                             a native class lists its fields in memory order"
                        ),
                    }
                }
                match &constructor.body {
                    Some(body) => self.statements(&body.stmts),
                    None => no_overloads(constructor.span),
                }
            }
            ast::ClassMember::Method(method) => {
                check_name(&method.key)?;
                self.function(&method.function)
            }
            ast::ClassMember::PrivateMethod(method) => self.function(&method.function),
            ast::ClassMember::ClassProp(field) => {
                check_name(&field.key)?;
                self.field(
                    field.span,
                    field.is_static,
                    field.is_optional || field.declare || field.is_abstract,
                    &field.decorators,
                    field.type_ann.as_deref(),
                    field.value.as_deref(),
                )
            }
            ast::ClassMember::PrivateProp(field) => self.field(
                field.span,
                field.is_static,
                field.is_optional,
                &field.decorators,
                field.type_ann.as_deref(),
                field.value.as_deref(),
            ),
            ast::ClassMember::StaticBlock(block) => lower_bail!(
                block.span,
                "a native class has no static block; it would run code at the top level"
            ),
            ast::ClassMember::TsIndexSignature(_) | ast::ClassMember::AutoAccessor(_) => {
                lower_bail!(
                    member.span(),
                    "a native class has only fields, methods, getters and setters"
                )
            }
        }
    }

    fn field(
        &self,
        span: Span,
        is_static: bool,
        may_be_absent: bool,
        decorators: &[ast::Decorator],
        ty: Option<&ast::TsTypeAnn>,
        value: Option<&ast::Expr>,
    ) -> Result<()> {
        no_decorators(decorators)?;
        if is_static {
            lower_bail!(
                span,
                "a native class has no static fields; use a top-level variable"
            );
        }
        if may_be_absent {
            lower_bail!(
                span,
                "a native field cannot be optional; use a type such as `Item | null`"
            );
        }
        let Some(ty) = ty else {
            lower_bail!(
                span,
                "a native field needs a type, which decides its place in memory"
            );
        };
        self.ty(&ty.type_ann)?;
        value.map_or(Ok(()), |value| self.expr(value))
    }

    fn function(&self, function: &ast::Function) -> Result<()> {
        if function.is_async {
            lower_bail!(function.span, "a native function cannot be async");
        }
        if function.is_generator {
            lower_bail!(function.span, "a native function cannot be a generator");
        }
        no_type_parameters(function.type_params.as_deref())?;
        no_decorators(&function.decorators)?;
        function
            .params
            .iter()
            .try_for_each(|param| self.param(param))?;
        if let Some(ty) = &function.return_type {
            self.return_type(&ty.type_ann)?;
        }
        match &function.body {
            Some(body) if function.return_type.is_none() => {
                let mut returns = ReturnedValue(None);
                body.visit_with(&mut returns);
                if let Some(span) = returns.0 {
                    lower_bail!(
                        span,
                        "declare the type this function returns, such as `number` or `u32`"
                    );
                }
                self.statements(&body.stmts)
            }
            Some(body) => self.statements(&body.stmts),
            None => no_overloads(function.span),
        }
    }

    /// `declare function name(params): result`: the C function of that name.
    /// What C would get as a string, a function or a struct by value has no
    /// form here yet.
    fn c_function(&self, function: &ast::Function) -> Result<()> {
        no_type_parameters(function.type_params.as_deref())?;
        for param in &function.params {
            let ast::Pat::Ident(name) = &param.pat else {
                lower_bail!(
                    param.span,
                    "a parameter of a C function is a name with a type, such as `fd: i32`"
                );
            };
            let Some(ty) = name.type_ann.as_ref().filter(|_| !name.id.optional) else {
                lower_bail!(
                    param.span,
                    "a parameter of a C function is a name with a type, such as `fd: i32`"
                );
            };
            self.c_type(&ty.type_ann)?;
            self.ty(&ty.type_ann)?;
        }
        match &function.return_type {
            Some(ty) => {
                self.c_type(&ty.type_ann)?;
                self.return_type(&ty.type_ann)
            }
            None => lower_bail!(
                function.span,
                "declare what the C function returns, `void` if it returns nothing"
            ),
        }
    }

    /// What a C function would take or return and a native file has no form
    /// for.
    fn c_type(&self, ty: &ast::TsType) -> Result<()> {
        match ty {
            ast::TsType::TsKeywordType(keyword)
                if keyword.kind == ast::TsKeywordTypeKind::TsStringKeyword =>
            {
                lower_bail!(
                    keyword.span,
                    "a C function declared in a native file takes and returns no string; pass \
                     the bytes in a `Uint8Array` that ends with 0"
                )
            }
            ast::TsType::TsFnOrConstructorType(function) => lower_bail!(
                function.span(),
                "a C function declared in a native file takes and returns no function; C \
                 cannot call native code back yet"
            ),
            _ => Ok(()),
        }
    }

    fn param(&self, param: &ast::Param) -> Result<()> {
        no_decorators(&param.decorators)?;
        match &param.pat {
            ast::Pat::Ident(name) if name.id.optional => lower_bail!(
                param.span,
                "a native function has no optional parameters; pass every argument"
            ),
            ast::Pat::Ident(name) => match &name.type_ann {
                Some(ty) => self.ty(&ty.type_ann),
                None => lower_bail!(param.span, "a parameter of a native function needs a type"),
            },
            ast::Pat::Assign(_) => lower_bail!(
                param.span,
                "a native function has no default values; pass every argument"
            ),
            ast::Pat::Rest(_) => lower_bail!(
                param.span,
                "a native function has no rest parameter, which would allocate an array"
            ),
            pattern => destructuring(pattern.span()),
        }
    }

    /// The declarators, their names and types checked but not their values.
    fn variables<'a>(&self, vars: &'a ast::VarDecl) -> Result<&'a [ast::VarDeclarator]> {
        if vars.kind == ast::VarDeclKind::Var {
            lower_bail!(vars.span, "use `let` or `const` in a native file");
        }
        if vars.declare {
            lower_bail!(
                vars.span,
                "a native file cannot `declare` outside variables, except \
                 `declare const __platform__: number` at its top level"
            );
        }
        for var in &vars.decls {
            self.binding(&var.name)?;
        }
        Ok(&vars.decls)
    }

    fn binding(&self, pattern: &ast::Pat) -> Result<()> {
        match pattern {
            ast::Pat::Ident(name) => match &name.type_ann {
                Some(ty) => self.ty(&ty.type_ann),
                None => Ok(()),
            },
            pattern => destructuring(pattern.span()),
        }
    }

    fn statements(&self, stmts: &[ast::Stmt]) -> Result<()> {
        stmts.iter().try_for_each(|stmt| self.stmt(stmt))
    }

    fn declarators(&self, vars: &[ast::VarDeclarator]) -> Result<()> {
        for var in vars {
            self.binding(&var.name)?;
            if let Some(init) = &var.init {
                self.expr(init)?;
            }
        }
        Ok(())
    }

    fn using(&self, using: &ast::UsingDecl) -> Result<()> {
        if using.is_await {
            lower_bail!(using.span, "a native function cannot be async");
        }
        self.declarators(&using.decls)
    }

    fn stmt(&self, stmt: &ast::Stmt) -> Result<()> {
        match stmt {
            ast::Stmt::Empty(_) | ast::Stmt::Break(_) | ast::Stmt::Continue(_) => Ok(()),
            ast::Stmt::Block(block) => self.statements(&block.stmts),
            ast::Stmt::Expr(expr) => self.expr(&expr.expr),
            ast::Stmt::Return(ret) => ret.arg.as_ref().map_or(Ok(()), |arg| self.expr(arg)),
            ast::Stmt::Labeled(labeled) => self.stmt(&labeled.body),
            ast::Stmt::If(branch) => {
                self.expr(&branch.test)?;
                self.stmt(&branch.cons)?;
                branch.alt.as_ref().map_or(Ok(()), |alt| self.stmt(alt))
            }
            ast::Stmt::Switch(switch) => {
                self.expr(&switch.discriminant)?;
                for case in &switch.cases {
                    if let Some(test) = &case.test {
                        self.expr(test)?;
                    }
                    self.statements(&case.cons)?;
                }
                Ok(())
            }
            ast::Stmt::While(repeat) => {
                self.expr(&repeat.test)?;
                self.stmt(&repeat.body)
            }
            ast::Stmt::DoWhile(repeat) => {
                self.stmt(&repeat.body)?;
                self.expr(&repeat.test)
            }
            ast::Stmt::For(repeat) => {
                match &repeat.init {
                    Some(ast::VarDeclOrExpr::VarDecl(vars)) => {
                        self.declarators(self.variables(vars)?)?
                    }
                    Some(ast::VarDeclOrExpr::Expr(init)) => self.expr(init)?,
                    None => {}
                }
                for expr in [&repeat.test, &repeat.update].into_iter().flatten() {
                    self.expr(expr)?;
                }
                self.stmt(&repeat.body)
            }
            ast::Stmt::ForOf(repeat) => {
                if repeat.is_await {
                    lower_bail!(repeat.span, "a native function cannot be async");
                }
                match &repeat.left {
                    ast::ForHead::VarDecl(vars) => self.declarators(self.variables(vars)?)?,
                    ast::ForHead::UsingDecl(using) => lower_bail!(
                        using.span,
                        "`using` takes what `alloc` or `arena` returns, not an element"
                    ),
                    ast::ForHead::Pat(pattern) => self.binding(pattern)?,
                }
                self.expr(&repeat.right)?;
                self.stmt(&repeat.body)
            }
            ast::Stmt::Decl(ast::Decl::Var(vars)) => self.declarators(self.variables(vars)?),
            ast::Stmt::Decl(ast::Decl::Using(using)) => self.using(using),
            ast::Stmt::Decl(ast::Decl::Fn(function)) => closure(function.function.span),
            ast::Stmt::Decl(decl) => lower_bail!(
                decl.span(),
                "declare a class or a type at the top level of a native file"
            ),
            ast::Stmt::Throw(_) | ast::Stmt::Try(_) => lower_bail!(
                stmt.span(),
                "native code has no exceptions; return a value the caller can check"
            ),
            ast::Stmt::ForIn(_) => lower_bail!(
                stmt.span(),
                "a native file has no for-in loop; count over an index"
            ),
            ast::Stmt::With(_) | ast::Stmt::Debugger(_) => {
                lower_bail!(
                    stmt.span(),
                    "this statement is not available in a native file"
                )
            }
        }
    }

    fn expr(&self, expr: &ast::Expr) -> Result<()> {
        match expr {
            ast::Expr::This(_) => Ok(()),
            ast::Expr::Lit(literal) => check_literal(literal),
            ast::Expr::Ident(name) => self.value_name(name),
            ast::Expr::Paren(inner) => self.expr(&inner.expr),
            ast::Expr::Unary(unary) => match unary.op {
                ast::UnaryOp::Minus
                | ast::UnaryOp::Plus
                | ast::UnaryOp::Bang
                | ast::UnaryOp::Tilde => self.expr(&unary.arg),
                op => not_available(unary.span, op.as_str()),
            },
            ast::Expr::Update(update) => self.expr(&update.arg),
            ast::Expr::Bin(binary) => {
                if matches!(binary.op, ast::BinaryOp::In | ast::BinaryOp::InstanceOf) {
                    return not_available(binary.span, binary.op.as_str());
                }
                self.expr(&binary.left)?;
                self.expr(&binary.right)
            }
            ast::Expr::Assign(assign) => {
                match &assign.left {
                    ast::AssignTarget::Simple(target) => self.assign_target(target)?,
                    ast::AssignTarget::Pat(pattern) => return destructuring(pattern.span()),
                }
                self.expr(&assign.right)
            }
            ast::Expr::Member(member) => self.member_access(member),
            ast::Expr::Cond(cond) => {
                self.expr(&cond.test)?;
                self.expr(&cond.cons)?;
                self.expr(&cond.alt)
            }
            ast::Expr::Seq(seq) => seq.exprs.iter().try_for_each(|expr| self.expr(expr)),
            ast::Expr::Call(call) => {
                match &call.callee {
                    ast::Callee::Expr(callee) => self.expr(callee)?,
                    ast::Callee::Import(_) => {
                        lower_bail!(call.span, "a native file cannot import at run time")
                    }
                    ast::Callee::Super(_) => {
                        lower_bail!(call.span, "inheritance is not supported in a native file")
                    }
                }
                no_type_arguments(call.type_args.as_deref())?;
                self.arguments(&call.args)
            }
            ast::Expr::New(new) => {
                self.constructed(new)?;
                no_type_arguments(new.type_args.as_deref())?;
                self.arguments(new.args.as_deref().unwrap_or_default())
            }
            ast::Expr::TsAs(cast) => {
                self.expr(&cast.expr)?;
                self.ty(&cast.type_ann)
            }
            ast::Expr::TsTypeAssertion(cast) => {
                self.expr(&cast.expr)?;
                self.ty(&cast.type_ann)
            }
            ast::Expr::TsSatisfies(cast) => {
                self.expr(&cast.expr)?;
                self.ty(&cast.type_ann)
            }
            ast::Expr::TsNonNull(inner) => self.expr(&inner.expr),
            ast::Expr::TsConstAssertion(inner) => self.expr(&inner.expr),
            ast::Expr::Object(_) => lower_bail!(
                expr.span(),
                "an object literal needs the garbage collector; declare a class and use `new`"
            ),
            ast::Expr::Array(_) => lower_bail!(
                expr.span(),
                "an array literal needs the garbage collector; use `alloc`"
            ),
            ast::Expr::Fn(_) | ast::Expr::Arrow(_) => closure(expr.span()),
            ast::Expr::Tpl(_) | ast::Expr::TaggedTpl(_) => no_strings(expr.span()),
            ast::Expr::Class(_) => lower_bail!(
                expr.span(),
                "declare a class at the top level of a native file"
            ),
            ast::Expr::OptChain(_) => lower_bail!(
                expr.span(),
                "`?.` gives `undefined`, which native code does not have; compare with `null`"
            ),
            ast::Expr::Await(_) | ast::Expr::Yield(_) => lower_bail!(
                expr.span(),
                "a native function cannot be async or a generator"
            ),
            ast::Expr::SuperProp(_) => {
                lower_bail!(expr.span(), "inheritance is not supported in a native file")
            }
            _ => lower_bail!(
                expr.span(),
                "this expression is not available in a native file"
            ),
        }
    }

    fn assign_target(&self, target: &ast::SimpleAssignTarget) -> Result<()> {
        match target {
            ast::SimpleAssignTarget::Ident(name) => self.value_name(&name.id),
            ast::SimpleAssignTarget::Member(member) => self.member_access(member),
            ast::SimpleAssignTarget::Paren(inner) => self.expr(&inner.expr),
            ast::SimpleAssignTarget::TsNonNull(inner) => self.expr(&inner.expr),
            _ => lower_bail!(
                target.span(),
                "assign to a variable, a field or an array element in a native file"
            ),
        }
    }

    fn member_access(&self, member: &ast::MemberExpr) -> Result<()> {
        self.expr(&member.obj)?;
        match &member.prop {
            ast::MemberProp::Computed(index) => self.expr(&index.expr),
            ast::MemberProp::Ident(_) | ast::MemberProp::PrivateName(_) => Ok(()),
        }
    }

    fn arguments(&self, args: &[ast::ExprOrSpread]) -> Result<()> {
        for arg in args {
            if let Some(spread) = arg.spread {
                lower_bail!(
                    spread,
                    "a spread needs the runtime; pass each argument by itself"
                );
            }
            self.expr(&arg.expr)?;
        }
        Ok(())
    }

    fn constructed(&self, new: &ast::NewExpr) -> Result<()> {
        let ast::Expr::Ident(class) = &*new.callee else {
            lower_bail!(new.span, "`new` takes the name of a class in a native file");
        };
        if self.names.types.contains(&*class.sym) {
            return Ok(());
        }
        match number_array_element(&class.sym) {
            Some(element) => lower_bail!(
                new.span,
                "`new {}` needs the garbage collector; use `alloc({element}, length)`",
                class.sym
            ),
            None => lower_bail!(
                new.span,
                "`{}` is not a class of a native file, so `new` would need the runtime",
                class.sym
            ),
        }
    }

    fn value_name(&self, name: &ast::Ident) -> Result<()> {
        if self.names.values.contains(&*name.sym) {
            return Ok(());
        }
        match &*name.sym {
            "Math" | "BigInt" | "Number" | "Atomics" | "NaN" | "Infinity" => Ok(()),
            "undefined" => lower_bail!(
                name.span,
                "native code does not have `undefined`; use `null`"
            ),
            other => lower_bail!(
                name.span,
                "`{other}` needs the runtime, which a native file does not have"
            ),
        }
    }

    fn return_type(&self, ty: &ast::TsType) -> Result<()> {
        match ty {
            ast::TsType::TsKeywordType(keyword)
                if keyword.kind == ast::TsKeywordTypeKind::TsVoidKeyword =>
            {
                Ok(())
            }
            ty => self.ty(ty),
        }
    }

    /// A type with a fixed size in memory.
    fn ty(&self, ty: &ast::TsType) -> Result<()> {
        use ast::TsKeywordTypeKind as Keyword;
        match ty {
            ast::TsType::TsKeywordType(keyword) => match keyword.kind {
                Keyword::TsNumberKeyword | Keyword::TsBooleanKeyword => Ok(()),
                Keyword::TsBigIntKeyword => lower_bail!(
                    keyword.span,
                    "a `bigint` has no fixed size; use `u64` or `i64` in a native file"
                ),
                kind => lower_bail!(
                    keyword.span,
                    "`{}` has no fixed layout in memory",
                    keyword_name(kind)
                ),
            },
            ast::TsType::TsParenthesizedType(inner) => self.ty(&inner.type_ann),
            ast::TsType::TsTypeRef(reference) => self.type_reference(reference),
            ast::TsType::TsUnionOrIntersectionType(
                ast::TsUnionOrIntersectionType::TsUnionType(union),
            ) => {
                let mut types = union.types.iter().filter(|ty| !is_null_type(ty));
                match (types.next(), types.next(), union.types.len()) {
                    (Some(only), None, 2) => self.ty(only),
                    _ => lower_bail!(
                        union.span,
                        "the only union with a fixed layout is `T | null`"
                    ),
                }
            }
            ast::TsType::TsArrayType(array) => lower_bail!(
                array.span,
                "an ordinary array needs the garbage collector; use a type `alloc` returns, \
                 such as `Uint32Array` or `Structs<T>`"
            ),
            ty => lower_bail!(ty.span(), "this type has no fixed layout in memory"),
        }
    }

    fn type_reference(&self, reference: &ast::TsTypeRef) -> Result<()> {
        let ast::TsEntityName::Ident(name) = &reference.type_name else {
            lower_bail!(
                reference.span,
                "a native file cannot use a type from a namespace"
            );
        };
        if self.names.types.contains(&*name.sym) {
            let args = reference.type_params.as_ref().map(|args| &args.params);
            return args.map_or(Ok(()), |args| args.iter().try_for_each(|arg| self.ty(arg)));
        }
        // `Uint8Array<ArrayBuffer>` names the same class as `Uint8Array`.
        if number_array_element(&name.sym).is_some() {
            return Ok(());
        }
        lower_bail!(
            reference.span,
            "`{}` is not a type a native file declares or imports",
            name.sym
        )
    }
}

/// `declare const __platform__: number`, the number of the system the program
/// is compiled for. A native file can declare no other outside variable.
fn platform_constant(vars: &ast::VarDecl) -> Result<()> {
    let is_platform = |var: &ast::VarDeclarator| {
        let ast::Pat::Ident(name) = &var.name else {
            return false;
        };
        let is_number = name.type_ann.as_ref().is_some_and(|ty| {
            matches!(&*ty.type_ann, ast::TsType::TsKeywordType(keyword)
                if keyword.kind == ast::TsKeywordTypeKind::TsNumberKeyword)
        });
        &*name.id.sym == PLATFORM && is_number
    };
    if vars.kind == ast::VarDeclKind::Const && vars.decls.iter().all(is_platform) {
        return Ok(());
    }
    lower_bail!(
        vars.span,
        "a native file cannot `declare` outside variables, except \
         `declare const __platform__: number`"
    )
}

fn check_import(import: &ast::ImportDecl) -> Result<()> {
    if import.type_only {
        return Ok(());
    }
    if import.specifiers.is_empty() {
        lower_bail!(
            import.span,
            "a native file imports named functions and classes; this import only runs code"
        );
    }
    let mut imports_a_value = false;
    for specifier in &import.specifiers {
        let ast::ImportSpecifier::Named(named) = specifier else {
            lower_bail!(
                specifier.span(),
                "a native file uses only named imports: `import {{ name }} from ...`"
            );
        };
        imports_a_value |= !named.is_type_only;
    }
    let source = import.src.value.to_string_lossy();
    let is_file = source.starts_with("./") || source.starts_with("../");
    if imports_a_value && !is_file && !is_memory_package(&source) && !is_c_module(&source) {
        lower_bail!(
            import.span,
            "a native file cannot call `{source}`; it imports from other native files \
             and \"@perryts/native\""
        );
    }
    Ok(())
}

/// A value the compiler can write into the program, so that no code runs when
/// the program starts.
fn check_constant(expr: &ast::Expr) -> Result<()> {
    match expr {
        ast::Expr::Lit(literal) => check_literal(literal),
        ast::Expr::Ident(name) if &*name.sym != "undefined" => Ok(()),
        ast::Expr::Paren(inner) => check_constant(&inner.expr),
        ast::Expr::TsAs(inner) => check_constant(&inner.expr),
        ast::Expr::TsSatisfies(inner) => check_constant(&inner.expr),
        ast::Expr::TsConstAssertion(inner) => check_constant(&inner.expr),
        ast::Expr::Cond(choice) => {
            check_constant(&choice.test)?;
            check_constant(&choice.cons)?;
            check_constant(&choice.alt)
        }
        ast::Expr::Unary(unary)
            if matches!(
                unary.op,
                ast::UnaryOp::Minus | ast::UnaryOp::Plus | ast::UnaryOp::Bang | ast::UnaryOp::Tilde
            ) =>
        {
            check_constant(&unary.arg)
        }
        ast::Expr::Bin(binary)
            if !matches!(binary.op, ast::BinaryOp::In | ast::BinaryOp::InstanceOf) =>
        {
            check_constant(&binary.left)?;
            check_constant(&binary.right)
        }
        _ => lower_bail!(
            expr.span(),
            "a top-level variable of a native file starts with a constant number, \
             boolean, bigint or `null`"
        ),
    }
}

fn check_literal(literal: &ast::Lit) -> Result<()> {
    match literal {
        ast::Lit::Bool(_) | ast::Lit::Null(_) | ast::Lit::Num(_) | ast::Lit::BigInt(_) => Ok(()),
        ast::Lit::Regex(regex) => {
            lower_bail!(regex.span, "a regular expression needs the runtime")
        }
        ast::Lit::Str(_) | ast::Lit::JSXText(_) => no_strings(literal.span()),
    }
}

/// A name written in the source, which one place in memory can stand for.
fn check_name(name: &ast::PropName) -> Result<()> {
    match name {
        ast::PropName::Ident(_) => Ok(()),
        name => lower_bail!(name.span(), "a member of a native class has a plain name"),
    }
}

fn is_null_type(ty: &ast::TsType) -> bool {
    matches!(ty, ast::TsType::TsKeywordType(keyword)
        if keyword.kind == ast::TsKeywordTypeKind::TsNullKeyword)
}

fn keyword_name(kind: ast::TsKeywordTypeKind) -> &'static str {
    use ast::TsKeywordTypeKind as Keyword;
    match kind {
        Keyword::TsAnyKeyword => "any",
        Keyword::TsUnknownKeyword => "unknown",
        Keyword::TsNumberKeyword => "number",
        Keyword::TsObjectKeyword => "object",
        Keyword::TsBooleanKeyword => "boolean",
        Keyword::TsBigIntKeyword => "bigint",
        Keyword::TsStringKeyword => "string",
        Keyword::TsSymbolKeyword => "symbol",
        Keyword::TsVoidKeyword => "void",
        Keyword::TsUndefinedKeyword => "undefined",
        Keyword::TsNullKeyword => "null",
        Keyword::TsNeverKeyword => "never",
        Keyword::TsIntrinsicKeyword => "intrinsic",
    }
}

fn no_type_parameters(params: Option<&ast::TsTypeParamDecl>) -> Result<()> {
    match params {
        Some(params) => lower_bail!(
            params.span,
            "a native file cannot declare generic functions, classes or types"
        ),
        None => Ok(()),
    }
}

fn no_type_arguments(args: Option<&ast::TsTypeParamInstantiation>) -> Result<()> {
    match args {
        Some(args) => lower_bail!(args.span, "a native file cannot call generic functions"),
        None => Ok(()),
    }
}

fn no_decorators(decorators: &[ast::Decorator]) -> Result<()> {
    match decorators.first() {
        Some(decorator) => lower_bail!(decorator.span, "a decorator needs the runtime"),
        None => Ok(()),
    }
}

fn no_overloads(span: Span) -> Result<()> {
    lower_bail!(span, "a native function has one signature and a body")
}

fn no_strings(span: Span) -> Result<()> {
    lower_bail!(
        span,
        "a string needs the garbage collector; native code works on bytes"
    )
}

fn closure(span: Span) -> Result<()> {
    lower_bail!(
        span,
        "a closure needs the garbage collector; declare the function at the top level"
    )
}

fn destructuring(span: Span) -> Result<()> {
    lower_bail!(
        span,
        "destructuring is not available in a native file; read each field by its name"
    )
}

fn not_available(span: Span, operator: &str) -> Result<()> {
    lower_bail!(
        span,
        "`{operator}` needs the runtime, which a native file does not have"
    )
}
