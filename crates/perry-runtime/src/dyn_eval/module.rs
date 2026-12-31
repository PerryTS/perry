//! The text of a `vm.SourceTextModule`. Its imports and exports become a list,
//! what is left is a strict text that the interpreter runs in one scope of its
//! own. A module links before it runs, so the scope exists, with the functions
//! in it, before the first statement of any module of the graph.
use super::*;
use crate::node_vm::source_text::{Attributes, Export, Import, ModuleText, Origin, Request, What};
use perry_parser::run_time_text::{pattern_names, var_names};
use swc_ecma_visit::{Visit, VisitWith};

/// The name the scope gives the value of `export default <expression>`. No
/// text can spell it, and a function takes its `name` from it.
const DEFAULT: &str = "default";
/// What the rewritten text calls it until the parser is through.
const DEFAULT_PLACEHOLDER: &str = "__perry_module_default__";

/// Where a module runs.
#[derive(Clone, Copy)]
pub(crate) struct Realm {
    pub global: f64,
    pub intrinsics: f64,
    pub strings_allowed: bool,
    pub wasm_allowed: bool,
}

/// `await` outside every function.
#[derive(Default)]
struct TopLevelAwait(bool);

impl Visit for TopLevelAwait {
    fn visit_await_expr(&mut self, _: &ast::AwaitExpr) {
        self.0 = true;
    }
    fn visit_for_of_stmt(&mut self, statement: &ast::ForOfStmt) {
        self.0 |= statement.is_await;
        statement.visit_children_with(self);
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
}

struct Reader<'a> {
    source: &'a str,
    /// Replacements of the text, in source order.
    edits: Vec<(std::ops::Range<usize>, String)>,
    text: ModuleText,
}

fn exported_name(name: &ast::ModuleExportName) -> String {
    match name {
        ast::ModuleExportName::Ident(name) => name.sym.to_string(),
        ast::ModuleExportName::Str(name) => name.value.to_string_lossy().into_owned(),
    }
}

impl Reader<'_> {
    fn request(&mut self, specifier: &ast::Str, with: Option<&ast::ObjectLit>) -> usize {
        let text = |value: &ast::Str| value.value.to_string_lossy().into_owned();
        let mut attributes = Attributes::new();
        for property in with.iter().flat_map(|with| &with.props) {
            if let ast::PropOrSpread::Prop(property) = property
                && let ast::Prop::KeyValue(property) = &**property
                && let ast::Expr::Lit(ast::Lit::Str(value)) = &*property.value
            {
                let key = match &property.key {
                    ast::PropName::Ident(key) => key.sym.to_string(),
                    ast::PropName::Str(key) => text(key),
                    _ => continue,
                };
                attributes.push((key, text(value)));
            }
        }
        let request = Request {
            specifier: text(specifier),
            attributes,
        };
        let requests = &mut self.text.requests;
        if let Some(index) = requests.iter().position(|known| *known == request) {
            return index;
        }
        requests.push(request);
        requests.len() - 1
    }

    /// `text` in the place of `range`. A replacement starts with `;`, which
    /// ends a statement that only its line end closed.
    fn replace(&mut self, range: std::ops::Range<usize>, text: &str) {
        let mut text = format!(";{text}");
        text.extend(self.source[range.clone()].chars().filter(|c| *c == '\n'));
        self.edits.push((range, text));
    }

    fn export_local(&mut self, name: impl Into<String>, local: impl Into<String>) {
        self.text.exports.push(Export {
            name: name.into(),
            origin: Origin::Local(local.into()),
        });
    }

    fn import(&mut self, declaration: &ast::ImportDecl) {
        let request = self.request(&declaration.src, declaration.with.as_deref());
        for specifier in &declaration.specifiers {
            use ast::ImportSpecifier as S;
            let (what, local) = match specifier {
                S::Named(named) => {
                    let name = named.imported.as_ref().map(exported_name);
                    let name = name.unwrap_or_else(|| named.local.sym.to_string());
                    (What::Name(name), &named.local)
                }
                S::Default(default) => (What::Name(DEFAULT.to_string()), &default.local),
                S::Namespace(namespace) => (What::Namespace, &namespace.local),
            };
            self.text.imports.push(Import {
                request,
                what,
                local: local.sym.to_string(),
            });
        }
    }

    fn named(&mut self, declaration: &ast::NamedExport) {
        let request = declaration
            .src
            .as_ref()
            .map(|src| self.request(src, declaration.with.as_deref()));
        for specifier in &declaration.specifiers {
            let (name, what) = match specifier {
                ast::ExportSpecifier::Namespace(namespace) => {
                    (exported_name(&namespace.name), What::Namespace)
                }
                ast::ExportSpecifier::Named(named) => {
                    let local = exported_name(&named.orig);
                    let name = named.exported.as_ref().map(exported_name);
                    (name.unwrap_or_else(|| local.clone()), What::Name(local))
                }
                ast::ExportSpecifier::Default(default) => {
                    let name = default.exported.sym.to_string();
                    (name, What::Name(DEFAULT.to_string()))
                }
            };
            let origin = match (request, what) {
                (Some(request), what) => Origin::Request(request, what),
                (None, What::Name(local)) => Origin::Local(local),
                (None, What::Namespace) => continue,
            };
            self.text.exports.push(Export { name, origin });
        }
    }

    fn default_value(&mut self, statement: std::ops::Range<usize>, value: std::ops::Range<usize>) {
        self.replace(
            statement.start..value.start,
            &format!("const {DEFAULT_PLACEHOLDER} = "),
        );
        self.replace(value.end..value.end, "");
        self.export_local(DEFAULT, DEFAULT);
    }

    fn declaration(&mut self, declaration: &ast::ModuleDecl) -> Result<(), String> {
        use ast::ModuleDecl as D;
        let whole = interp::text_range(declaration, declaration);
        match declaration {
            D::Import(import) => {
                self.import(import);
                self.replace(whole, "");
            }
            D::ExportNamed(named) => {
                self.named(named);
                self.replace(whole, "");
            }
            D::ExportAll(all) => {
                let request = self.request(&all.src, all.with.as_deref());
                self.text.stars.push(request);
                self.replace(whole, "");
            }
            D::ExportDecl(export) => {
                let mut names: Vec<String> = Vec::new();
                match &export.decl {
                    ast::Decl::Class(class) => names.push(class.ident.sym.to_string()),
                    ast::Decl::Fn(function) => names.push(function.ident.sym.to_string()),
                    ast::Decl::Var(variables) => {
                        for variable in &variables.decls {
                            pattern_names(&variable.name, &mut names);
                        }
                    }
                    _ => return Err("Unexpected token".to_string()),
                }
                for name in names {
                    self.export_local(name.clone(), name);
                }
                let value = interp::text_range(&export.decl, &export.decl);
                self.replace(whole.start..value.start, "");
            }
            D::ExportDefaultDecl(export) => {
                let (value, name) = match &export.decl {
                    ast::DefaultDecl::Class(class) => {
                        (interp::text_range(class, class), class.ident.as_ref())
                    }
                    ast::DefaultDecl::Fn(function) => (
                        interp::text_range(function, function),
                        function.ident.as_ref(),
                    ),
                    _ => return Err("Unexpected token".to_string()),
                };
                match name {
                    Some(name) => {
                        self.export_local(DEFAULT, &*name.sym);
                        self.replace(whole.start..value.start, "");
                    }
                    None => self.default_value(whole, value),
                }
            }
            D::ExportDefaultExpr(export) => {
                let value = interp::text_range(&export.expr, &export.expr);
                self.default_value(whole, value);
            }
            _ => return Err("Unexpected token".to_string()),
        }
        Ok(())
    }
}

/// The parts of `source`, or the message of its SyntaxError.
pub(crate) fn parse(source: &str) -> Result<ModuleText, String> {
    crate::snap_funnel!(Parse);
    let mut warnings = Vec::new();
    let module =
        perry_parser::parse_typescript_with_warnings(source, "perry-vm-module.mjs", &mut warnings)
            .map_err(|_| "Invalid module source".to_string())?;
    let mut top_level_await = TopLevelAwait::default();
    module.visit_with(&mut top_level_await);
    let mut reader = Reader {
        source,
        edits: Vec::new(),
        text: ModuleText {
            has_top_level_await: top_level_await.0,
            ..Default::default()
        },
    };
    for item in &module.body {
        if let ast::ModuleItem::ModuleDecl(declaration) = item {
            reader.declaration(declaration)?;
        }
    }
    let Reader { edits, text, .. } = reader;
    let mut script = String::from("\"use strict\";");
    let mut end = 0;
    for (range, replacement) in edits {
        script.push_str(&source[end..range.start]);
        script.push_str(&replacement);
        end = range.end;
    }
    script.push_str(&source[end..]);
    let text = ModuleText { script, ..text };
    if !text.has_top_level_await {
        let mut names = declared(&statements(&text.script)?);
        names.extend(text.imports.iter().map(|import| import.local.clone()));
        for export in &text.exports {
            if let Origin::Local(local) = &export.origin
                && !names.contains(local)
            {
                return Err(format!("Export '{local}' is not defined in module"));
            }
        }
    }
    Ok(text)
}

fn statements(script: &str) -> Result<Vec<ast::Stmt>, String> {
    let mut statements = parse_run_time_text(script, TextPlace::Global)?;
    for statement in &mut statements {
        if let ast::Stmt::Decl(ast::Decl::Var(declaration)) = statement
            && let Some(ast::Pat::Ident(name)) =
                declaration.decls.first_mut().map(|first| &mut first.name)
            && &*name.id.sym == DEFAULT_PLACEHOLDER
        {
            name.id.sym = DEFAULT.into();
        }
    }
    Ok(statements)
}

fn declared(statements: &[ast::Stmt]) -> Vec<String> {
    let mut lexical = Vec::new();
    lexical_names(statements, &mut lexical);
    let mut names: Vec<String> = lexical.iter().map(|name| name.name.to_string()).collect();
    var_names(statements, &mut names);
    names.extend(statements.iter().filter_map(|statement| match statement {
        ast::Stmt::Decl(ast::Decl::Fn(function)) => Some(function.ident.sym.to_string()),
        _ => None,
    }));
    names
}

/// Run `work` with the statements of `script` and the scope at the root index
/// it gets, and return that scope.
fn with_module(
    script: &str,
    realm: Realm,
    env: f64,
    work: impl FnOnce(&interp::Ctx, &[ast::Stmt], usize),
) -> f64 {
    // Interpreted code reaches `process`/`console` by name.
    crate::object::js_install_global_value_surfaces();
    interp_entry(|| {
        let base = roots_len();
        let global_idx = root_push(realm.global);
        let intrinsics_idx = root_push(realm.intrinsics);
        let env_idx = root_push(env);
        let this_idx = root_push(bridge::undefined());
        let ret_idx = root_push(bridge::undefined());
        let parsed = statements(script).unwrap_or_else(|error| bridge::throw_syntax_error(&error));
        let (owner_fn, module) = register_statements(script, parsed);
        let ctx = interp::Ctx {
            this_idx,
            ret_idx,
            global_idx,
            intrinsics_idx,
            variable_env_idx: env_idx,
            strict: true,
            strings_allowed: realm.strings_allowed,
            wasm_allowed: realm.wasm_allowed,
            owner_fn,
            may_eval: true,
            makes_closures: true,
        };
        work(&ctx, script_statements(&module), env_idx);
        let env = root_get(env_idx);
        roots_truncate(base);
        env
    })
}

/// The scope of a module inside `parent` and the live bindings of its
/// imports: every function has its value, nothing else has run.
pub(crate) fn instantiate(text: &ModuleText, realm: Realm, parent: f64, imports: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let global = scope.root_nanbox_f64(realm.global);
    let intrinsics = scope.root_nanbox_f64(realm.intrinsics);
    let parent = env::env_new_object(Some(parent), imports);
    let realm = Realm {
        global: global.get_nanbox_f64(),
        intrinsics: intrinsics.get_nanbox_f64(),
        ..realm
    };
    if text.has_top_level_await {
        return env::env_new(parent);
    }
    with_module(&text.script, realm, parent, |ctx, statements, env_idx| {
        let mut names = Vec::new();
        lexical_names(statements, &mut names);
        root_set(env_idx, env::env_new_block(root_get(env_idx), &names));
        let mut vars = Vec::new();
        var_names(statements, &mut vars);
        for name in &vars {
            env::define(root_get(env_idx), name, bridge::undefined());
        }
        interp::hoist_declarations(ctx, statements, env_idx, true);
    })
}

/// Run the statements of a module in its scope.
pub(crate) fn run(script: &str, awaits: bool, realm: Realm, env: f64) {
    if awaits {
        bridge::throw_unsupported("top-level await in a vm module");
    }
    with_module(script, realm, env, |ctx, statements, env_idx| {
        let _ = interp::exec_stmts(ctx, statements, env_idx);
    });
}
