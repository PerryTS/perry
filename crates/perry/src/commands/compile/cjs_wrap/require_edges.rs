//! The graph that says whether the target of a `require` can load the module
//! that requires it, while it runs. Such an alias cannot become an import: the
//! import shows the target's exports only once its body has ended, and the
//! edge shows them as they are at the call.
//!
//! A file has an edge to every module its code can load. Where the code does
//! not say which one that is, it can be any: a wrong "yes" costs an alias its
//! import, a wrong "no" makes it silently `undefined`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use perry_parser::reads::{self, AskPath, Remembered};
use swc_common::{BytePos, GLOBALS, Globals, Mark, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

use super::super::package_wildcard::RequirePackages;
use super::super::resolve;

/// What the text of one file says it loads.
#[derive(Debug, Default, PartialEq)]
struct Loads {
    /// The specifiers its `require` calls name.
    requires: Vec<String>,
    /// The specifiers its import and export declarations name.
    imports: Vec<String>,
    /// How the computed specifiers that begin with a package name begin.
    package_starts: Vec<String>,
    /// The forms that can load any module.
    any: Vec<&'static str>,
}

impl Loads {
    fn of(source: &str, path: &Path) -> Self {
        let mut loads = Self {
            requires: super::extract_require_specifiers(source),
            ..Self::default()
        };
        if loads.requires.iter().any(|spec| is_loader_module(spec)) {
            loads.any.push(LOADER_MODULE);
        }
        let filename = if super::is_commonjs_file(source, path) {
            super::analysis_filename(path, "edges")
        } else {
            path.to_string_lossy().into_owned()
        };
        let Ok(mut module) =
            perry_parser::parse_typescript_with_warnings(source, &filename, &mut Vec::new())
        else {
            loads.any.push("a file that does not parse");
            return loads;
        };
        GLOBALS.set(&Globals::new(), || {
            let (unresolved, top_level) = (Mark::new(), Mark::new());
            module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
                unresolved,
                top_level,
                filename.ends_with("ts") || filename.ends_with("tsx"),
            ));
            let names = Names::of(
                &module,
                [unresolved, top_level].map(|m| SyntaxContext::empty().apply_mark(m)),
            );
            module.visit_with(&mut Syntax {
                names,
                loads: &mut loads,
            });
        });
        loads
    }
}

const LOADER_MODULE: &str = "the `module` module";

fn is_loader_module(specifier: &str) -> bool {
    matches!(specifier, "module" | "node:module")
}

/// What the names of one file stand for, wherever in it they are used.
#[derive(Default)]
struct Names {
    /// The context of a name no scope binds, and that of the file's own scope:
    /// a `var require` there is the wrapper's parameter, and any other binding
    /// of the name is taken for it too. A `Function` of the file's own is not
    /// the global.
    free: [SyntaxContext; 2],
    /// Each `F` of a `const F = Function`.
    function_aliases: HashSet<ast::Id>,
    /// The function declarations, and whether they read `this`.
    functions: HashMap<ast::Id, bool>,
    /// The names something else binds or assigns.
    assigned: HashSet<ast::Id>,
    /// Where `module` is written, and whether in a function declaration: that
    /// can run before the statements above it.
    modules: Vec<(BytePos, bool)>,
    /// For each `var module = x`: where the name is, where the statement ends,
    /// and where the block around it does.
    overwrites: Vec<[BytePos; 3]>,
    in_function_declaration: bool,
    /// Does every use of `module` come after a `var module = x`, so that none
    /// sees the wrapper's parameter?
    module_is_overwritten: bool,
}

impl Names {
    fn of(module: &ast::Module, free: [SyntaxContext; 2]) -> Self {
        let mut names = Self {
            free,
            ..Self::default()
        };
        module.visit_with(&mut names);
        names.module_is_overwritten = names.overwrites.iter().any(|&[name, end, block_end]| {
            names
                .modules
                .iter()
                .all(|&(at, early)| at == name || (!early && (end..block_end).contains(&at)))
        });
        names
    }

    fn overwrite<'a>(&mut self, statements: impl Iterator<Item = &'a ast::Stmt>, end: BytePos) {
        for statement in statements {
            let ast::Stmt::Decl(ast::Decl::Var(var)) = statement else {
                continue;
            };
            for declarator in &var.decls {
                if let (ast::Pat::Ident(name), Some(_)) = (&declarator.name, &declarator.init)
                    && name.sym == *"module"
                {
                    self.overwrites
                        .push([name.span.lo, declarator.span.hi, end]);
                }
            }
        }
    }
}

impl Visit for Names {
    fn visit_module(&mut self, module: &ast::Module) {
        let statements = module.body.iter().filter_map(|item| item.as_stmt());
        self.overwrite(statements, module.span.hi);
        module.visit_children_with(self);
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.overwrite(block.stmts.iter(), block.span.hi);
        block.visit_children_with(self);
    }

    fn visit_ident(&mut self, id: &ast::Ident) {
        if id.sym == *"module" && self.free.contains(&id.ctxt) {
            self.modules
                .push((id.span.lo, self.in_function_declaration));
        }
    }

    fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
        self.assigned.insert(binding.to_id());
        binding.id.visit_with(self);
    }

    fn visit_fn_decl(&mut self, declaration: &ast::FnDecl) {
        let reads = reads_this(&declaration.function);
        *self.functions.entry(declaration.ident.to_id()).or_default() |= reads;
        let outer = std::mem::replace(&mut self.in_function_declaration, true);
        declaration.visit_children_with(self);
        self.in_function_declaration = outer;
    }

    fn visit_var_decl(&mut self, var: &ast::VarDecl) {
        if var.kind == ast::VarDeclKind::Const {
            for declarator in &var.decls {
                if let (ast::Pat::Ident(name), Some(value)) = (&declarator.name, &declarator.init)
                    && is_name(value, "Function", &self.free[..1])
                {
                    self.function_aliases.insert(name.to_id());
                }
            }
        }
        var.visit_children_with(self);
    }

    fn visit_export_decl(&mut self, export: &ast::ExportDecl) {
        match &export.decl {
            // Other files see these names.
            ast::Decl::Var(var) => var.decls.visit_with(self),
            declaration => declaration.visit_with(self),
        }
    }
}

fn is_name(expr: &ast::Expr, name: &str, scopes: &[SyntaxContext]) -> bool {
    matches!(peel(expr), ast::Expr::Ident(id) if id.sym == *name && scopes.contains(&id.ctxt))
}

/// Can `function` hand on the object it is called on?
fn reads_this(function: &ast::Function) -> bool {
    struct This(bool);
    impl Visit for This {
        fn visit_this_expr(&mut self, _: &ast::ThisExpr) {
            self.0 = true;
        }
        fn visit_super(&mut self, _: &ast::Super) {
            self.0 = true;
        }
    }
    let mut this = This(false);
    function.visit_with(&mut this);
    this.0
}

/// Does the function that `Function(...texts)` makes load nothing? Its code
/// sees the globals only, and is read like that of a file.
fn is_harmless_code(mut texts: Vec<String>) -> bool {
    let body = texts.pop().unwrap_or_default();
    let code = format!("(function ({}\n) {{\n{body}\n}})", texts.join(","));
    Loads::of(&code, Path::new("code.js")) == Loads::default()
}

/// Collects [`Loads`] from a resolved syntax tree.
struct Syntax<'a> {
    names: Names,
    loads: &'a mut Loads,
}

impl Syntax<'_> {
    fn any(&mut self, form: &'static str) {
        if !self.loads.any.contains(&form) {
            self.loads.any.push(form);
        }
    }

    fn is_free(&self, expr: &ast::Expr, name: &str) -> bool {
        is_name(expr, name, &self.names.free)
            && !(name == "module" && self.names.module_is_overwritten)
    }

    fn is_function(&self, expr: &ast::Expr) -> bool {
        is_name(expr, "Function", &self.names.free[..1])
            || matches!(peel(expr), ast::Expr::Ident(id) if self.names.function_aliases.contains(&id.to_id()))
    }

    /// A module record: `module`, `require.main`, `process.mainModule`, or the
    /// `parent` of one.
    fn is_record(&self, expr: &ast::Expr) -> bool {
        self.is_free(expr, "module")
            || member_of(expr).is_some_and(|member| {
                match perry_hir::patched_builtins::static_member_name(&member.prop).as_deref() {
                    Some("main") => self.is_free(&member.obj, "require"),
                    Some("mainModule") => true,
                    Some("parent") => self.is_record(&member.obj),
                    _ => false,
                }
            })
    }

    /// `expr` where only its truth, its type or its identity counts: a loader
    /// goes nowhere from there.
    fn examined(&mut self, expr: &ast::Expr) {
        let expr = peel(expr);
        if self.is_function(expr)
            || ["require", "module", "eval"]
                .iter()
                .any(|name| self.is_free(expr, name))
        {
            return;
        }
        if self.is_record(expr) {
            if let Some(member) = member_of(expr) {
                self.examined(&member.obj);
            }
            return;
        }
        match expr {
            ast::Expr::Bin(bin) if is_logical(bin.op) => {
                self.examined(&bin.left);
                self.examined(&bin.right);
            }
            _ => expr.visit_with(self),
        }
    }

    fn ident(&mut self, id: &ast::Ident) {
        if self.names.function_aliases.contains(&id.to_id()) {
            self.any("`Function`");
        }
        if !self.names.free.contains(&id.ctxt) {
            return;
        }
        match id.sym.as_ref() {
            "require" => self.any("`require` as a value"),
            "module" if !self.names.module_is_overwritten => self.any("`module` as a value"),
            "eval" => self.any("`eval`"),
            "Function" if id.ctxt == self.names.free[0] => self.any("`Function`"),
            _ => {}
        }
    }

    fn call(&mut self, callee: &ast::Expr, arguments: &[ast::ExprOrSpread]) {
        arguments.visit_with(self);
        if self.is_free(callee, "require") {
            return self.request(arguments);
        }
        if self.is_function(callee) {
            return self.code(arguments);
        }
        if let Some(member) = member_of(callee) {
            let name = perry_hir::patched_builtins::static_member_name(&member.prop);
            // `Function.call(…)` calls `Function`. `Function.call.bind(f)`,
            // which has nothing of `Function` but the method, does not.
            if self.is_function(&member.obj)
                && !matches!(name.as_deref(), Some("toString" | "hasOwnProperty"))
            {
                self.any("`Function`");
            }
            match name.as_deref() {
                Some("require") if self.is_free(&member.obj, "module") => {
                    return self.request(arguments);
                }
                Some("getBuiltinModule") => {
                    if let [only] = arguments
                        && let (None, Some(name)) = (only.spread, literal_text(&only.expr))
                    {
                        if is_loader_module(&name) {
                            self.any(LOADER_MODULE);
                        }
                        return member.obj.visit_with(self);
                    }
                }
                _ => {}
            }
        }
        callee.visit_with(self);
    }

    /// The arguments of a call of `Function`.
    fn code(&mut self, arguments: &[ast::ExprOrSpread]) {
        let texts = arguments
            .iter()
            .map(|text| literal_text(&text.expr).filter(|_| text.spread.is_none()))
            .collect::<Option<Vec<_>>>();
        if !texts.is_some_and(is_harmless_code) {
            self.any("`Function`");
        }
    }

    /// The property and the descriptor of an `Object.defineProperty(module, …)`
    /// that hands the record to nobody.
    fn defined_on_module<'e>(&self, expr: &'e ast::Expr) -> Option<(String, &'e ast::Expr)> {
        let call = peel(expr).as_call()?;
        let callee = member_of(call.callee.as_expr()?)?;
        let method = perry_hir::patched_builtins::static_member_name(&callee.prop)?;
        let [object, key, descriptor] = call.args.as_slice() else {
            return None;
        };
        (method == "defineProperty"
            && is_name(&callee.obj, "Object", &self.names.free[..1])
            && call.args.iter().all(|argument| argument.spread.is_none())
            && self.is_free(&object.expr, "module")
            && self.keeps_its_object(&descriptor.expr))
        .then_some(())?;
        Some((literal_text(&key.expr)?, &*descriptor.expr))
    }

    /// Is `descriptor` written out, with accessors that do not read the object
    /// they are called on?
    fn keeps_its_object(&self, descriptor: &ast::Expr) -> bool {
        let ast::Expr::Object(descriptor) = peel(descriptor) else {
            return false;
        };
        descriptor.props.iter().all(|prop| {
            let ast::PropOrSpread::Prop(prop) = prop else {
                return false;
            };
            match &**prop {
                ast::Prop::KeyValue(pair) => match key_text(&pair.key).as_deref() {
                    Some("get" | "set") => match peel(&pair.value) {
                        ast::Expr::Arrow(_) => true,
                        ast::Expr::Fn(function) => !reads_this(&function.function),
                        ast::Expr::Ident(id) => {
                            self.names.functions.get(&id.to_id()) == Some(&false)
                                && !self.names.assigned.contains(&id.to_id())
                        }
                        _ => false,
                    },
                    Some("value" | "writable" | "enumerable" | "configurable") => true,
                    _ => false,
                },
                ast::Prop::Method(method) => {
                    matches!(key_text(&method.key).as_deref(), Some("get" | "set"))
                        && !reads_this(&method.function)
                }
                _ => false,
            }
        })
    }

    /// The arguments of a call of `require`.
    fn request(&mut self, arguments: &[ast::ExprOrSpread]) {
        // Without an argument the call throws.
        let Some(first) = arguments.first() else {
            return;
        };
        if let Some(name) = literal_text(&first.expr).filter(|_| first.spread.is_none()) {
            if is_loader_module(&name) {
                self.any(LOADER_MODULE);
            }
            if !self.loads.requires.contains(&name) {
                self.loads.requires.push(name);
            }
            return;
        }
        match leading_text(&first.expr).filter(|_| first.spread.is_none()) {
            // The variable part can hold `..`, so the text before it does not
            // keep a path in its folder.
            Some(start)
                if !start.is_empty()
                    && !start.starts_with(['.', '/', '\\', '#'])
                    && !["module", "node:module"]
                        .iter()
                        .any(|m| m.starts_with(&start)) =>
            {
                self.loads.package_starts.push(start)
            }
            _ => self.any("a computed `require`"),
        }
    }

    fn import(&mut self, specifier: &ast::Str) {
        let specifier = specifier.value.to_string_lossy().into_owned();
        if is_loader_module(&specifier) {
            self.any(LOADER_MODULE);
        }
        self.loads.imports.push(specifier);
    }

    fn key(&mut self, name: Option<&str>) {
        match name {
            Some("createRequire") => self.any("`createRequire`"),
            Some("getBuiltinModule") => self.any("`getBuiltinModule`"),
            Some("mainModule") => self.any("a module record"),
            Some("require") => self.any("the `require` of a module record"),
            _ => {}
        }
    }

    /// `name` of a module record.
    fn record_property(&mut self, name: Option<&str>) {
        match name {
            None => self.any("a computed property of a module record"),
            Some("parent") => self.any("a module record"),
            Some("load" | "_compile" | "constructor" | "__proto__" | "valueOf") => {
                self.any("a loader of a module record")
            }
            Some(_) => {}
        }
    }
}

impl Visit for Syntax<'_> {
    fn visit_expr_stmt(&mut self, statement: &ast::ExprStmt) {
        if let Some((key, descriptor)) = self.defined_on_module(&statement.expr) {
            self.key(Some(&key));
            self.record_property(Some(&key));
            return descriptor.visit_with(self);
        }
        statement.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        let is_alias = matches!(&declarator.name, ast::Pat::Ident(name) if self.names.function_aliases.contains(&name.to_id()));
        if !is_alias {
            declarator.visit_children_with(self);
        }
    }

    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        if !self.is_function(&new.callee) {
            return new.visit_children_with(self);
        }
        let arguments = new.args.as_deref().unwrap_or_default();
        arguments.visit_with(self);
        self.code(arguments);
    }

    fn visit_tagged_tpl(&mut self, tagged: &ast::TaggedTpl) {
        if member_of(&tagged.tag).is_some_and(|tag| self.is_function(&tag.obj)) {
            self.any("`Function`");
        }
        tagged.visit_children_with(self);
    }

    /// A store into `x.require` loads nothing. One into the `require` of the
    /// record changes what the file's own `require` does.
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let (
            ast::AssignOp::Assign,
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)),
        ) = (assign.op, &assign.left)
        {
            let name = perry_hir::patched_builtins::static_member_name(&member.prop);
            if name.as_deref() == Some("require") && !self.is_record(&member.obj) {
                member.obj.visit_with(self);
                return assign.right.visit_with(self);
            }
        }
        assign.visit_children_with(self);
    }

    fn visit_expr(&mut self, expr: &ast::Expr) {
        match expr {
            ast::Expr::Ident(id) => self.ident(id),
            _ => expr.visit_children_with(self),
        }
    }

    fn visit_prop(&mut self, prop: &ast::Prop) {
        match prop {
            ast::Prop::Shorthand(id) => self.ident(id),
            _ => prop.visit_children_with(self),
        }
    }

    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        match unary.op {
            ast::UnaryOp::TypeOf | ast::UnaryOp::Bang | ast::UnaryOp::Void => {
                self.examined(&unary.arg)
            }
            _ => unary.arg.visit_with(self),
        }
    }

    fn visit_bin_expr(&mut self, bin: &ast::BinExpr) {
        use ast::BinaryOp::*;
        match bin.op {
            EqEq | NotEq | EqEqEq | NotEqEq | InstanceOf => {
                self.examined(&bin.left);
                self.examined(&bin.right);
            }
            LogicalAnd => {
                self.examined(&bin.left);
                bin.right.visit_with(self);
            }
            _ => bin.visit_children_with(self),
        }
    }

    fn visit_cond_expr(&mut self, cond: &ast::CondExpr) {
        self.examined(&cond.test);
        cond.cons.visit_with(self);
        cond.alt.visit_with(self);
    }

    fn visit_if_stmt(&mut self, statement: &ast::IfStmt) {
        self.examined(&statement.test);
        statement.cons.visit_with(self);
        statement.alt.visit_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        match &call.callee {
            ast::Callee::Expr(callee) => self.call(callee, &call.args),
            // Node runs the target of an `import()` later.
            _ => call.args.visit_with(self),
        }
    }

    fn visit_opt_chain_expr(&mut self, chain: &ast::OptChainExpr) {
        match &*chain.base {
            ast::OptChainBase::Call(call) => self.call(&call.callee, &call.args),
            ast::OptChainBase::Member(member) => member.visit_with(self),
        }
    }

    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        let name = perry_hir::patched_builtins::static_member_name(&member.prop);
        let name = name.as_deref();
        if let ast::MemberProp::Computed(computed) = &member.prop {
            computed.expr.visit_with(self);
        }
        if self.is_free(&member.obj, "require") {
            return match name {
                Some("resolve" | "cache") => {}
                Some("main") => self.any("a module record"),
                _ => self.any("a property of `require`"),
            };
        }
        let method = member_of(&member.obj).filter(|method| self.is_function(&method.obj));
        if method.is_some() || self.is_function(&member.obj) {
            // Each of its methods, and its prototype, name it again.
            let is_symbol = matches!(&member.prop, ast::MemberProp::Computed(key)
            if member_of(&key.expr).is_some_and(|key| {
                is_name(&key.obj, "Symbol", &self.names.free[..1])
            }));
            if matches!(name, None | Some("constructor")) && !is_symbol {
                self.any("`Function`");
            }
            return method
                .into_iter()
                .for_each(|method| method.visit_with(self));
        }
        self.key(name);
        if self.is_record(&member.obj) {
            self.record_property(name);
            return self.examined(&member.obj);
        }
        member.obj.visit_with(self);
    }

    fn visit_object_pat_prop(&mut self, prop: &ast::ObjectPatProp) {
        match prop {
            ast::ObjectPatProp::KeyValue(pair) => self.key(key_text(&pair.key).as_deref()),
            ast::ObjectPatProp::Assign(assign) => self.key(Some(assign.key.id.sym.as_ref())),
            ast::ObjectPatProp::Rest(_) => {}
        }
        prop.visit_children_with(self);
    }

    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        if !import.type_only {
            self.import(&import.src);
        }
    }

    fn visit_export_all(&mut self, export: &ast::ExportAll) {
        if !export.type_only {
            self.import(&export.src);
        }
    }

    fn visit_named_export(&mut self, export: &ast::NamedExport) {
        match &export.src {
            Some(source) if !export.type_only => self.import(source),
            Some(_) => {}
            None => {
                for specifier in &export.specifiers {
                    if let ast::ExportSpecifier::Named(named) = specifier
                        && let ast::ModuleExportName::Ident(id) = &named.orig
                    {
                        self.ident(id);
                    }
                }
            }
        }
    }
}

fn is_logical(op: ast::BinaryOp) -> bool {
    use ast::BinaryOp::*;
    matches!(op, LogicalAnd | LogicalOr | NullishCoalescing)
}

fn peel(expr: &ast::Expr) -> &ast::Expr {
    match expr {
        ast::Expr::Paren(inner) => peel(&inner.expr),
        _ => expr,
    }
}

fn member_of(expr: &ast::Expr) -> Option<&ast::MemberExpr> {
    match peel(expr) {
        ast::Expr::Member(member) => Some(member),
        ast::Expr::OptChain(chain) => match &*chain.base {
            ast::OptChainBase::Member(member) => Some(member),
            ast::OptChainBase::Call(_) => None,
        },
        _ => None,
    }
}

fn key_text(key: &ast::PropName) -> Option<String> {
    match key {
        ast::PropName::Ident(name) => Some(name.sym.to_string()),
        ast::PropName::Str(text) => Some(text.value.to_string_lossy().into_owned()),
        _ => None,
    }
}

fn literal_text(expr: &ast::Expr) -> Option<String> {
    match peel(expr) {
        ast::Expr::Lit(ast::Lit::Str(text)) => Some(text.value.to_string_lossy().into_owned()),
        ast::Expr::Tpl(template) if template.exprs.is_empty() => leading_text(expr),
        _ => None,
    }
}

/// The text a computed string begins with, as far as one literal gives it.
fn leading_text(expr: &ast::Expr) -> Option<String> {
    match peel(expr) {
        ast::Expr::Tpl(template) => {
            let text = template.quasis.first()?.cooked.as_ref()?;
            Some(text.to_string_lossy().into_owned())
        }
        ast::Expr::Bin(bin) if bin.op == ast::BinaryOp::Add => leading_text(&bin.left),
        ast::Expr::Lit(ast::Lit::Str(text)) => Some(text.value.to_string_lossy().into_owned()),
        _ => None,
    }
}

/// The edges of one file.
#[derive(Clone)]
struct Edges {
    files: Arc<[PathBuf]>,
    any: bool,
}

impl Edges {
    fn of(file: &Path, packages: Option<RequirePackages<'_>>) -> Self {
        let mut files: Vec<PathBuf> = Vec::new();
        // JSON and addons load nothing. A file that is not there does not run.
        let is_data = matches!(
            file.extension().and_then(|extension| extension.to_str()),
            Some("json" | "node" | "wasm")
        );
        let Some(source) = (!is_data)
            .then(|| reads::read_to_string(file).ok())
            .flatten()
        else {
            return Self {
                files: files.into(),
                any: false,
            };
        };
        let loads = Loads::of(&source, file);
        let any = !loads.any.is_empty()
            || loads
                .package_starts
                .iter()
                .any(|start| is_start_of_a_package(start, file));
        if !any {
            let required = (loads.requires.iter()).map(|name| required_file(name, file, packages));
            let imported = (loads.imports.iter()).map(|name| imported_file(name, file, packages));
            for target in required.chain(imported).flatten() {
                if !files.contains(&target) {
                    files.push(target);
                }
            }
        }
        Self {
            files: files.into(),
            any,
        }
    }

    /// [`Self::of`], worked out once per build.
    fn known(file: &Path, packages: Option<RequirePackages<'_>>, taken: u64) -> Self {
        static KNOWN: OnceLock<Remembered<(PathBuf, u64), Edges>> = OnceLock::new();
        KNOWN
            .get_or_init(Remembered::default)
            .get_or((file.to_path_buf(), taken), || Self::of(file, packages))
    }
}

/// Is a package that `file` sees named `start` and something more? Any of its
/// files can then be meant.
fn is_start_of_a_package(start: &str, file: &Path) -> bool {
    let Some(folder) = file.parent() else {
        return false;
    };
    let name_ends = start
        .match_indices('/')
        .nth(usize::from(start.starts_with('@')))
        .map(|(at, _)| at);
    // Whether `node_modules` itself is there is not asked: a build makes it for
    // its cache.
    (folder.ancestors())
        .filter(|at| !at.ends_with("node_modules"))
        .map(|at| at.join("node_modules"))
        .any(|packages| match (name_ends, start.rsplit_once('/')) {
            (Some(end), _) => packages.join(&start[..end]).ask_is_dir(),
            // Any package of the scope can be meant.
            (None, Some((scope, ""))) => packages.join(scope).ask_is_dir(),
            (None, _) => packages.join(start).ask_name_start(),
        })
}

/// The file a `require` in `file` runs: the target of its edge, else that of
/// the import an adopted alias becomes.
fn required_file(
    specifier: &str,
    file: &Path,
    packages: Option<RequirePackages<'_>>,
) -> Option<PathBuf> {
    super::wrap::resolve_compiled_require_target(specifier, file, packages)
        .or_else(|| imported_file(specifier, file, packages))
}

/// The file an import in `file` runs, when it is one the compile takes in.
fn imported_file(
    specifier: &str,
    file: &Path,
    packages: Option<RequirePackages<'_>>,
) -> Option<PathBuf> {
    use resolve::subpath_imports::{
        SubpathImportOutcome, default_conditions, resolve_subpath_import,
    };
    if specifier.starts_with('#') {
        match resolve_subpath_import(specifier, file, default_conditions()) {
            Ok(SubpathImportOutcome::File(target)) => return Some(target),
            Ok(SubpathImportOutcome::External(name)) => {
                return imported_file(&name, file, packages);
            }
            Ok(SubpathImportOutcome::NotDefined) => {}
            // The import itself reports it.
            Err(_) => return None,
        }
    }
    let Some(packages) = packages else {
        return resolve::resolve_relative_import_path(specifier, file);
    };
    let (target, kind) = resolve::resolve_import_with_bunfs(
        specifier,
        file,
        packages.project_root.or(file.parent())?,
        packages.listed,
        &Default::default(),
        packages.bunfs_root,
    )?;
    let is_compiled = kind == perry_hir::ModuleKind::NativeCompiled
        || resolve::is_relative_specifier(specifier)
        || resolve::is_absolute_specifier(specifier)
        || packages.takes(&resolve::parse_package_specifier(specifier).0, file);
    is_compiled.then_some(target)
}

/// The specifiers of `specifiers`, required by the module at `source_path`,
/// whose target can load that module back while it runs.
pub(super) fn cyclic_require_specs(
    specifiers: &[String],
    source_path: &Path,
    packages: Option<RequirePackages<'_>>,
) -> HashSet<String> {
    let module = source_path
        .ask_canonicalize()
        .unwrap_or_else(|_| source_path.to_path_buf());
    let taken = packages.map_or(0, |packages| packages.digest());
    // Files a search for an earlier specifier explored without reaching the
    // module. A later one cannot reach it through them either.
    let mut unreachable = HashSet::new();
    specifiers
        .iter()
        .filter(|specifier| {
            required_file(specifier, source_path, packages).is_some_and(|target| {
                reaches(target, &module, &mut unreachable, |file| {
                    Edges::known(file, packages, taken)
                })
            })
        })
        .cloned()
        .collect()
}

/// Can running `from` load `module`? If not, what it can load is added to
/// `unreachable`.
fn reaches(
    from: PathBuf,
    module: &Path,
    unreachable: &mut HashSet<PathBuf>,
    edges: impl Fn(&Path) -> Edges,
) -> bool {
    let mut seen = HashSet::new();
    let mut open = vec![from];
    while let Some(file) = open.pop() {
        if file == module {
            return true;
        }
        if unreachable.contains(&file) || seen.contains(&file) {
            continue;
        }
        let next = edges(&file);
        if next.any {
            return true;
        }
        open.extend(next.files.iter().cloned());
        seen.insert(file);
    }
    unreachable.extend(seen);
    false
}

#[cfg(test)]
#[path = "require_edges_tests.rs"]
mod tests;
