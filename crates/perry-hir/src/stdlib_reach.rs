//! What a module takes from the runtime: every member of a builtin module and
//! every guarded global that its source reaches, with the place.
//!
//! `perry.permissions`, `perry.allowedHosts` and `--lockdown` judge these uses.
//! The scan reads the source and not the lowered module, where one function has
//! many shapes. It works on resolved names and follows a value through imports,
//! loaders (`require`, `createRequire`, `getBuiltinModule`, `import()`), aliases,
//! destructuring, conditionals and the global object. A member counts where it is
//! read, so it does not matter how it is called. A module that is used in a way
//! the scan cannot follow counts as [`WHOLE`]: all of its members.

use std::collections::{BTreeMap, BTreeSet};

use swc_common::{Mark, Span, Spanned};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::eval_classifier::const_string_of;
use crate::patched_builtins::peel;

/// The member of a use that is not one known member.
pub const WHOLE: &str = "*";
/// The module of a use of a global.
pub const GLOBAL: &str = "global";
/// The module of what is known only at run time: a load by a computed name, or
/// a text that is run.
pub const COMPUTED: &str = "a computed module or program text";

/// Where a call connects to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Url(String),
    Host(String),
    /// No host is given, so it is this machine.
    Local,
    /// Known only at run time.
    Computed,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StdlibUse {
    /// The name without `node:`, [`GLOBAL`] or [`COMPUTED`].
    pub module: String,
    pub member: String,
    /// For a member that opens a connection.
    pub target: Option<Target>,
}

impl StdlibUse {
    pub fn label(&self) -> String {
        match (self.module.as_str(), self.member.as_str()) {
            (GLOBAL, member) => member.to_string(),
            (module, WHOLE) => module.to_string(),
            (module, member) => format!("{module}.{member}"),
        }
    }
}

/// Does calling this member open a connection?
pub fn connects(module: &str, member: &str) -> bool {
    match module {
        GLOBAL => matches!(
            member,
            "fetch" | "WebSocket" | "EventSource" | "WebTransport" | "XMLHttpRequest" | WHOLE
        ),
        "fetch" => true,
        "http" | "https" => matches!(
            member,
            "get" | "request" | "ClientRequest" | "WebSocket" | WHOLE
        ),
        "http2" => matches!(member, "connect" | WHOLE),
        "net" | "tls" => matches!(
            member,
            "connect" | "createConnection" | "Socket" | "Stream" | "TLSSocket" | WHOLE
        ),
        "dgram" => matches!(member, "createSocket" | "Socket" | WHOLE),
        "bun" => matches!(member, "connect" | "udpSocket" | "fetch" | WHOLE),
        COMPUTED => true,
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Value {
    Global,
    Module(String),
    Member(String, String),
    /// `require`: a call with a name gives that module.
    Loader,
    /// `createRequire`: a call gives a [`Value::Loader`].
    LoaderMaker,
}

/// What [`scan`] finds in a module.
#[derive(Default)]
pub struct Scanned {
    pub uses: BTreeSet<StdlibUse>,
    /// The constant program texts that need no permission, as
    /// `dynamic_code::constant_source` writes them.
    pub free_texts: BTreeSet<String>,
}

/// The uses of `module`. The lines up to `wrapper_lines` are the CommonJS
/// wrapper's: what they bind is followed, and they use nothing themselves.
pub fn scan(module: &ast::Module, wrapper_lines: u32) -> Scanned {
    let mut uses = BTreeSet::new();
    scan_into(module, wrapper_lines, &mut uses);
    let texts = crate::eval_refusal::texts(module);
    if texts.computed {
        uses.insert(StdlibUse {
            module: COMPUTED.to_string(),
            member: WHOLE.to_string(),
            target: Some(Target::Computed),
        });
    }
    let mut free_texts = BTreeSet::new();
    for source in texts.constant {
        if let Ok(body) = perry_parser::parse_typescript(&source, "<constant text>.cjs") {
            // With the texts inside this one.
            let mut taken = scan(&body, 0).uses;
            if crate::capability::needs_none(&taken) {
                free_texts.insert(source);
            }
            uses.append(&mut taken);
        }
    }
    Scanned { uses, free_texts }
}

fn scan_into(module: &ast::Module, wrapper_lines: u32, uses: &mut BTreeSet<StdlibUse>) {
    crate::realm_reach::with_resolved(module, |module, unresolved| {
        let mut names = Names {
            unresolved,
            values: BTreeMap::new(),
            constants: BTreeMap::new(),
            symbols: BTreeSet::new(),
            changed: true,
        };
        while std::mem::take(&mut names.changed) {
            module.visit_with(&mut names);
        }
        module.visit_with(&mut Uses {
            names: &names,
            wrapper_lines: wrapper_lines as usize,
            uses,
        });
    });
}

/// Where the driver puts the modules that it generates.
const GENERATED: &str = "synthetic-modules";

/// The file that the driver generates for the builtin `module`, below its cache
/// directory. A namespace import and `export *` of the builtin read this file.
pub fn generated_file(module: &str) -> std::path::PathBuf {
    let hex: String = module.bytes().map(|byte| format!("{byte:02x}")).collect();
    std::path::Path::new(GENERATED).join(format!("native-esm-{hex}.ts"))
}

/// The builtin of a [`generated_file`].
fn generated_for(specifier: &str) -> Option<String> {
    let mut parts = specifier.rsplit(['/', '\\']);
    let name = parts.next()?;
    let hex = name.strip_prefix("native-esm-")?.strip_suffix(".ts")?;
    if parts.next() != Some(GENERATED) {
        return None;
    }
    let bytes = (0..hex.len()).step_by(2);
    let bytes = bytes.map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok());
    String::from_utf8(bytes.collect::<Option<_>>()?).ok()
}

fn native_module(specifier: &str) -> Option<String> {
    if let Some(module) = generated_for(specifier) {
        return Some(module);
    }
    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
    let known = name != specifier
        || name.starts_with("bun:")
        || crate::ir::is_node_builtin_module(name)
        || crate::ir::NATIVE_MODULES.contains(&name);
    known.then(|| name.to_string())
}

/// The functions TypeScript, Babel and esbuild put around `require(...)`.
fn is_interop_helper(callee: &ast::Expr) -> bool {
    let name = match peel(callee) {
        ast::Expr::Ident(name) => name.sym.to_string(),
        ast::Expr::Member(member) => match &member.prop {
            ast::MemberProp::Ident(name) => name.sym.to_string(),
            _ => return false,
        },
        _ => return false,
    };
    let name = name.trim_start_matches('_');
    name.starts_with("interopRequire")
        || name.starts_with("importStar")
        || name.starts_with("importDefault")
        || name.starts_with("toESM")
        || name.starts_with("interop_require")
}

/// The value of `module.member`.
fn member_of(module: &str, member: &str) -> Value {
    let nested = |name: &str| Value::Module(name.to_string());
    match (module, member) {
        ("fs" | "dns" | "timers" | "stream" | "readline" | "inspector", "promises") => {
            nested(&format!("{module}/promises"))
        }
        ("path", "posix" | "win32") => nested("path"),
        ("module", "createRequire") => Value::LoaderMaker,
        ("process", "getBuiltinModule") => Value::Loader,
        (_, "default" | "module.exports") => nested(module),
        _ => Value::Member(module.to_string(), member.to_string()),
    }
}

fn global(name: &str) -> Value {
    match name {
        "process" | "crypto" => Value::Module(name.to_string()),
        "Bun" => Value::Module("bun".to_string()),
        "require" => Value::Loader,
        _ if crate::dynamic_code::is_global_object_name(name) => Value::Global,
        _ => Value::Member(GLOBAL.to_string(), name.to_string()),
    }
}

struct Names {
    unresolved: Mark,
    values: BTreeMap<ast::Id, BTreeSet<Value>>,
    constants: BTreeMap<ast::Id, String>,
    /// The `const`s that hold a symbol.
    symbols: BTreeSet<ast::Id>,
    changed: bool,
}

impl Names {
    fn text(&self, expr: &ast::Expr) -> Option<String> {
        match peel(expr) {
            ast::Expr::Ident(name) => self.constants.get(&name.to_id()).cloned(),
            ast::Expr::Bin(sum) if sum.op == ast::BinaryOp::Add => {
                Some(self.text(&sum.left)? + &self.text(&sum.right)?)
            }
            expr => const_string_of(expr),
        }
    }

    fn key(&self, prop: &ast::MemberProp) -> Option<String> {
        match prop {
            ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
            ast::MemberProp::Computed(name) => self.text(&name.expr),
            ast::MemberProp::PrivateName(name) => Some(format!("#{}", name.name)),
        }
    }

    fn prop_name(&self, name: &ast::PropName) -> Option<String> {
        match name {
            ast::PropName::Ident(name) => Some(name.sym.to_string()),
            ast::PropName::Str(name) => Some(name.value.to_string_lossy().into_owned()),
            ast::PropName::Computed(name) => self.text(&name.expr),
            _ => None,
        }
    }

    /// `Symbol(...)`, `Symbol.for(...)` or `Symbol.iterator`.
    fn makes_symbol(&self, expr: &ast::Expr) -> bool {
        let symbol = |expr: &ast::Expr| self.values(expr) == [global("Symbol")];
        match peel(expr) {
            ast::Expr::Member(member) => symbol(&member.obj),
            ast::Expr::Call(call) => match &call.callee {
                ast::Callee::Expr(callee) => symbol(callee) || self.makes_symbol(callee),
                _ => false,
            },
            _ => false,
        }
    }

    fn ident(&self, name: &ast::Ident) -> Vec<Value> {
        // The CommonJS wrapper declares a `require` of its own.
        if name.sym == "require" {
            return vec![Value::Loader];
        }
        if name.ctxt.outer() == self.unresolved {
            return vec![global(&name.sym)];
        }
        self.bound(&name.to_id())
    }

    fn bound(&self, id: &ast::Id) -> Vec<Value> {
        self.values
            .get(id)
            .map(|values| values.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn take(values: &[Value], key: &str) -> Vec<Value> {
        let of = |value: &Value| match value {
            Value::Global => Some(global(key)),
            Value::Module(module) => Some(member_of(module, key)),
            _ => None,
        };
        values.iter().filter_map(of).collect()
    }

    fn values(&self, expr: &ast::Expr) -> Vec<Value> {
        match peel(expr) {
            ast::Expr::Ident(name) => self.ident(name),
            ast::Expr::Member(member) => self.member(member),
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => self.member(member),
                ast::OptChainBase::Call(call) => self.call(&call.callee, &call.args),
            },
            ast::Expr::Call(call) => match &call.callee {
                ast::Callee::Expr(callee) => self.call(callee, &call.args),
                ast::Callee::Import(_) => self.load(&call.args),
                ast::Callee::Super(_) => Vec::new(),
            },
            ast::Expr::Await(wait) => self.values(&wait.arg),
            ast::Expr::Seq(seq) => seq
                .exprs
                .last()
                .map(|last| self.values(last))
                .unwrap_or_default(),
            ast::Expr::Assign(assign) => self.values(&assign.right),
            ast::Expr::Cond(cond) => [self.values(&cond.cons), self.values(&cond.alt)].concat(),
            ast::Expr::Bin(bin)
                if matches!(
                    bin.op,
                    ast::BinaryOp::LogicalAnd
                        | ast::BinaryOp::LogicalOr
                        | ast::BinaryOp::NullishCoalescing
                ) =>
            {
                [self.values(&bin.left), self.values(&bin.right)].concat()
            }
            _ => Vec::new(),
        }
    }

    fn member(&self, member: &ast::MemberExpr) -> Vec<Value> {
        let Some(key) = self.key(&member.prop) else {
            return Vec::new();
        };
        let taken = Self::take(&self.values(&member.obj), &key);
        // On any object: `proc.getBuiltinModule`, `module.require`.
        if taken.is_empty() {
            return match key.as_str() {
                "getBuiltinModule" | "require" => vec![Value::Loader],
                "createRequire" => vec![Value::LoaderMaker],
                _ => taken,
            };
        }
        taken
    }

    fn load(&self, args: &[ast::ExprOrSpread]) -> Vec<Value> {
        let name = args.first().filter(|arg| arg.spread.is_none());
        name.and_then(|name| self.text(&name.expr))
            .and_then(|name| native_module(&name))
            .map(|name| vec![Value::Module(name)])
            .unwrap_or_default()
    }

    fn call(&self, callee: &ast::Expr, args: &[ast::ExprOrSpread]) -> Vec<Value> {
        let callees = self.values(callee);
        if callees.contains(&Value::Loader) {
            return self.load(args);
        }
        if callees.contains(&Value::LoaderMaker) {
            return vec![Value::Loader];
        }
        let returns_global = |name: &str| callees.contains(&global(name));
        if returns_global("eval") || returns_global("Function") {
            // `eval("this")`.
            return if args.last().is_some_and(|text| self.is_this(&text.expr)) {
                vec![Value::Global]
            } else {
                Vec::new()
            };
        }
        // `Function("return this")()`.
        if let ast::Expr::Call(_) = peel(callee) {
            return self
                .values(callee)
                .into_iter()
                .filter(|value| *value == Value::Global)
                .collect();
        }
        if let Some((object, key)) = self.reflect_get(callee, args) {
            return Self::take(&self.values(object), &key);
        }
        match args.first() {
            Some(first) if is_interop_helper(callee) => self
                .values(&first.expr)
                .into_iter()
                .filter(|value| matches!(value, Value::Module(_)))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `Reflect.get(object, "key")`.
    fn reflect_get<'e>(
        &self,
        callee: &ast::Expr,
        args: &'e [ast::ExprOrSpread],
    ) -> Option<(&'e ast::Expr, String)> {
        let ast::Expr::Member(member) = peel(callee) else {
            return None;
        };
        let reflect = self.key(&member.prop).as_deref() == Some("get")
            && self.values(&member.obj) == [global("Reflect")];
        match args {
            [object, key, ..] if reflect && object.spread.is_none() => {
                Some((&object.expr, self.text(&key.expr)?))
            }
            _ => None,
        }
    }

    fn is_this(&self, text: &ast::Expr) -> bool {
        self.text(text).is_some_and(|text| {
            let text = text.trim().trim_end_matches(';').trim_end();
            matches!(text, "this" | "return this")
        })
    }

    fn insert(&mut self, id: ast::Id, values: Vec<Value>) {
        if values.is_empty() {
            return;
        }
        let known = self.values.entry(id).or_default();
        for value in values {
            self.changed |= known.insert(value);
        }
    }

    fn bind(&mut self, target: &ast::Pat, values: Vec<Value>) {
        if values.is_empty() {
            return;
        }
        match target {
            ast::Pat::Ident(name) => self.insert(name.to_id(), values),
            ast::Pat::Assign(assign) => self.bind(&assign.left, values),
            ast::Pat::Object(object) => {
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => {
                            if let Some(key) = self.prop_name(&prop.key) {
                                let taken = Self::take(&values, &key);
                                self.bind(&prop.value, taken);
                            }
                        }
                        ast::ObjectPatProp::Assign(name) => {
                            let taken = Self::take(&values, &name.key.sym);
                            self.insert(name.key.to_id(), taken);
                        }
                        ast::ObjectPatProp::Rest(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// The pattern an assignment writes.
fn assigned(target: &ast::AssignTarget) -> Option<ast::Pat> {
    match target {
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(name)) => {
            Some(ast::Pat::Ident(name.clone()))
        }
        ast::AssignTarget::Pat(ast::AssignTargetPat::Object(object)) => {
            Some(ast::Pat::Object(object.clone()))
        }
        _ => None,
    }
}

fn export_name(name: &ast::ModuleExportName) -> String {
    match name {
        ast::ModuleExportName::Ident(name) => name.sym.to_string(),
        ast::ModuleExportName::Str(name) => name.value.to_string_lossy().into_owned(),
    }
}

/// `(function (root) { ... })(globalThis)`: the parameters of a function
/// called where it is written.
fn parameters_of_called(callee: &ast::Expr) -> Vec<&ast::Pat> {
    match peel(callee) {
        ast::Expr::Fn(function) => {
            let parameters = function.function.params.iter();
            parameters.map(|parameter| &parameter.pat).collect()
        }
        ast::Expr::Arrow(arrow) => arrow.params.iter().collect(),
        // `(function (root) { ... }).call(this, globalThis)` has another list.
        _ => Vec::new(),
    }
}

impl Visit for Names {
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee {
            for (parameter, arg) in parameters_of_called(callee).into_iter().zip(&call.args) {
                let values = self.values(&arg.expr);
                self.bind(parameter, values);
            }
        }
        call.visit_children_with(self);
    }
    fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
        let Some(module) = native_module(&import.src.value.to_string_lossy()) else {
            return;
        };
        if import.type_only {
            return;
        }
        for specifier in &import.specifiers {
            let (local, value) = match specifier {
                ast::ImportSpecifier::Named(named) if named.is_type_only => continue,
                ast::ImportSpecifier::Named(named) => {
                    let imported = named.imported.as_ref();
                    let imported =
                        imported.map_or_else(|| named.local.sym.to_string(), export_name);
                    (&named.local, member_of(&module, &imported))
                }
                ast::ImportSpecifier::Default(name) => (&name.local, Value::Module(module.clone())),
                ast::ImportSpecifier::Namespace(name) => {
                    (&name.local, Value::Module(module.clone()))
                }
            };
            self.insert(local.to_id(), vec![value]);
        }
    }
    fn visit_var_decl(&mut self, declaration: &ast::VarDecl) {
        for declarator in &declaration.decls {
            let Some(init) = &declarator.init else {
                continue;
            };
            if let (ast::VarDeclKind::Const, ast::Pat::Ident(name)) =
                (declaration.kind, &declarator.name)
            {
                if let Some(text) = self.text(init) {
                    self.changed |= self.constants.insert(name.to_id(), text).is_none();
                } else if self.makes_symbol(init) {
                    self.symbols.insert(name.to_id());
                }
            }
            let values = self.values(init);
            self.bind(&declarator.name, values);
        }
        declaration.visit_children_with(self);
    }
    fn visit_assign_pat(&mut self, assign: &ast::AssignPat) {
        let values = self.values(&assign.right);
        self.bind(&assign.left, values);
        assign.visit_children_with(self);
    }
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let Some(target) = assigned(&assign.left) {
            let values = self.values(&assign.right);
            self.bind(&target, values);
        }
        assign.visit_children_with(self);
    }
}

struct Uses<'a> {
    names: &'a Names,
    wrapper_lines: usize,
    uses: &'a mut BTreeSet<StdlibUse>,
}

impl Uses<'_> {
    fn in_wrapper(&self, span: Span) -> bool {
        self.wrapper_lines > 0
            && crate::ir::current_module_line_at(span.lo.0)
                .is_some_and(|line| line <= self.wrapper_lines)
    }

    fn add(&mut self, module: &str, member: &str, target: Option<Target>, span: Span) {
        if self.in_wrapper(span) {
            return;
        }
        let target = target.or_else(|| connects(module, member).then_some(Target::Computed));
        self.uses.insert(StdlibUse {
            module: module.to_string(),
            member: member.to_string(),
            target,
        });
    }

    /// `values` are used in a way that the scan does not follow.
    fn escape(&mut self, values: Vec<Value>, span: Span) {
        for value in values {
            match value {
                Value::Module(module) => self.add(&module, WHOLE, None, span),
                Value::Member(module, member) => self.add(&module, &member, None, span),
                Value::Loader | Value::LoaderMaker => self.add(COMPUTED, WHOLE, None, span),
                Value::Global => {}
            }
        }
    }

    /// Every name that `pattern` binds is read elsewhere.
    fn escape_bound(&mut self, pattern: &ast::Pat) {
        match pattern {
            ast::Pat::Ident(name) => self.escape(self.names.bound(&name.to_id()), name.span),
            ast::Pat::Assign(assign) => self.escape_bound(&assign.left),
            ast::Pat::Object(object) => {
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => self.escape_bound(&prop.value),
                        ast::ObjectPatProp::Assign(name) => {
                            self.escape(self.names.bound(&name.key.to_id()), name.key.span);
                        }
                        // `pattern` counts the whole source for these.
                        ast::ObjectPatProp::Rest(_) => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// An expression whose value goes to a place that [`Names`] follows: what
    /// it reads counts, and a module, loader or connecting function does not
    /// escape.
    fn followed(&mut self, expr: &ast::Expr) {
        match peel(expr) {
            ast::Expr::Ident(name) => {
                let values = self.names.ident(name);
                self.read(values, name.span);
            }
            ast::Expr::Member(member) => self.member(member, true),
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => self.member(member, true),
                ast::OptChainBase::Call(call) => self.call(&call.callee, &call.args, call.span),
            },
            ast::Expr::Call(call) => self.call_expr(call),
            ast::Expr::Await(wait) => self.followed(&wait.arg),
            ast::Expr::Seq(seq) => seq.exprs.iter().for_each(|expr| self.followed(expr)),
            ast::Expr::Cond(cond) => {
                cond.test.visit_with(self);
                self.followed(&cond.cons);
                self.followed(&cond.alt);
            }
            ast::Expr::Bin(bin) if !self.names.values(expr).is_empty() => {
                self.followed(&bin.left);
                self.followed(&bin.right);
            }
            expr => expr.visit_with(self),
        }
    }

    /// Count the members among `values` that need no call to be judged.
    fn read(&mut self, values: Vec<Value>, span: Span) {
        for value in values {
            if let Value::Member(module, member) = value
                && !connects(&module, &member)
            {
                self.add(&module, &member, None, span);
            }
        }
    }

    /// `key` is read from the functions among `values`. `fetch.call` and
    /// `require.bind` run the function in a way that the scan does not follow.
    fn function_member(&mut self, values: &[Value], key: Option<&str>, span: Span) {
        for value in values {
            let runs = match value {
                Value::Member(module, member) => {
                    connects(module, member)
                        && !matches!(
                            key,
                            Some("name" | "length" | "CONNECTING" | "OPEN" | "CLOSING" | "CLOSED")
                        )
                }
                Value::Loader | Value::LoaderMaker => {
                    matches!(key, None | Some("call" | "apply" | "bind"))
                }
                Value::Global | Value::Module(_) => false,
            };
            if runs {
                self.escape(vec![value.clone()], span);
            }
        }
    }

    fn member(&mut self, member: &ast::MemberExpr, followed: bool) {
        let object = self.names.values(&member.obj);
        let holds_module = |value: &Value| matches!(value, Value::Module(_));
        let key = self.names.key(&member.prop);
        self.function_member(&object, key.as_deref(), member.span);
        match key {
            Some(_) => {
                let values = self.names.member(member);
                if followed {
                    self.read(values, member.span);
                } else {
                    self.escape(values, member.span);
                }
                if object.is_empty() {
                    member.obj.visit_with(self);
                } else {
                    self.followed(&member.obj);
                }
            }
            None => {
                if object.iter().any(holds_module) || object.is_empty() {
                    member.obj.visit_with(self);
                } else if object.contains(&Value::Global) && !self.is_symbol(&member.prop) {
                    self.add(GLOBAL, WHOLE, None, member.span);
                }
                member.prop.visit_with(self);
            }
        }
    }

    /// `globalThis[Symbol.for("...")]` is none of the runtime's functions.
    fn is_symbol(&self, prop: &ast::MemberProp) -> bool {
        let ast::MemberProp::Computed(key) = prop else {
            return false;
        };
        match peel(&key.expr) {
            ast::Expr::Ident(name) => self.names.symbols.contains(&name.to_id()),
            key => self.names.makes_symbol(key),
        }
    }

    fn call_expr(&mut self, call: &ast::CallExpr) {
        match &call.callee {
            ast::Callee::Expr(callee) => self.call(callee, &call.args, call.span),
            ast::Callee::Import(_) => self.load(&call.args, call.span),
            ast::Callee::Super(_) => call.args.visit_with(self),
        }
    }

    fn load(&mut self, args: &[ast::ExprOrSpread], span: Span) {
        let name = args.first().filter(|arg| arg.spread.is_none());
        // The text of a module is in a `data:` address.
        let runs_text = |name: String| name.trim_start().to_lowercase().starts_with("data:");
        if name.is_none_or(|name| self.names.text(&name.expr).is_none_or(runs_text)) {
            self.add(COMPUTED, WHOLE, None, span);
        }
        args.visit_with(self);
    }

    /// A call or `new`.
    fn call(&mut self, callee: &ast::Expr, args: &[ast::ExprOrSpread], span: Span) {
        let callees = self.names.values(callee);
        self.followed(callee);
        for value in &callees {
            match value {
                Value::Loader => return self.load(args, span),
                Value::Member(module, member) if connects(module, member) => {
                    let target = self.target(module, member, args);
                    self.add(module, member, Some(target), span);
                }
                // `fetch(url)` of `import fetch from "fetch"`.
                Value::Module(module) => {
                    let target =
                        connects(module, "default").then(|| self.target(module, "default", args));
                    self.add(module, "default", target, span);
                }
                _ => {}
            }
        }
        if is_interop_helper(callee)
            && let Some((first, rest)) = args.split_first()
        {
            self.followed(&first.expr);
            return rest.visit_with(self);
        }
        let parameters = parameters_of_called(callee);
        if parameters.len() >= args.len() && args.iter().all(|arg| arg.spread.is_none()) {
            for (parameter, arg) in parameters.into_iter().zip(args) {
                let values = self.names.values(&arg.expr);
                self.followed(&arg.expr);
                self.pattern(parameter, &values);
            }
            return;
        }
        // `new Worker(text, { eval: true })`.
        if callees.contains(&member_of("worker_threads", "Worker"))
            && args
                .get(1)
                .is_some_and(|options| !self.leaves_out(&options.expr, "eval"))
        {
            self.add(COMPUTED, WHOLE, None, span);
        }
        if let Some((object, key)) = self.names.reflect_get(callee, args) {
            let values = self.names.values(object);
            self.function_member(&values, Some(&key), span);
            return self.followed(object);
        }
        args.visit_with(self);
    }

    /// Is `expr` an object literal without `key`?
    fn leaves_out(&self, expr: &ast::Expr, key: &str) -> bool {
        let ast::Expr::Object(object) = peel(expr) else {
            return false;
        };
        object.props.iter().all(|prop| match prop {
            ast::PropOrSpread::Prop(prop) => match prop.as_ref() {
                ast::Prop::KeyValue(prop) => self
                    .names
                    .prop_name(&prop.key)
                    .is_some_and(|name| name != key),
                ast::Prop::Shorthand(name) => name.sym != key,
                _ => false,
            },
            ast::PropOrSpread::Spread(_) => false,
        })
    }

    fn target(&self, module: &str, member: &str, args: &[ast::ExprOrSpread]) -> Target {
        let at = |i: usize| {
            let before = args.get(..=i)?;
            (before.iter().all(|arg| arg.spread.is_none())).then(|| &*before[i].expr)
        };
        let Some(first) = at(0) else {
            return Target::Computed;
        };
        match (module, member) {
            ("net" | "tls", "connect" | "createConnection") => {
                if let ast::Expr::Object(options) = peel(first) {
                    return self.options(options);
                }
                // `connect(port, host)`; `connect(value)` can be an options object.
                match at(1) {
                    Some(host) if !matches!(peel(host), ast::Expr::Arrow(_) | ast::Expr::Fn(_)) => {
                        match (self.names.text(host), peel(host)) {
                            (Some(host), _) => Target::Host(host),
                            (None, ast::Expr::Object(options)) => self.options(options),
                            _ => Target::Computed,
                        }
                    }
                    _ if matches!(peel(first), ast::Expr::Lit(ast::Lit::Num(_))) => Target::Local,
                    _ => Target::Computed,
                }
            }
            (GLOBAL | "fetch" | "http" | "https" | "http2", _) => {
                // The options of `http.get(url, options)` win over the URL.
                let overrides = |options: &ast::Expr| match peel(options) {
                    ast::Expr::Arrow(_) | ast::Expr::Fn(_) => false,
                    ast::Expr::Object(options) => self.options(options) != Target::Local,
                    _ => true,
                };
                if module.starts_with("http") && (args.len() > 1) && at(1).is_none_or(overrides) {
                    return Target::Computed;
                }
                match (self.names.text(first), peel(first)) {
                    (Some(url), _) => Target::Url(url),
                    (None, ast::Expr::Object(options)) => self.options(options),
                    // `fetch(new URL("https://..."))`.
                    (None, ast::Expr::New(new))
                        if self.names.values(&new.callee) == [global("URL")] =>
                    {
                        match new.args.as_deref() {
                            Some([url]) if url.spread.is_none() => self
                                .names
                                .text(&url.expr)
                                .map_or(Target::Computed, Target::Url),
                            _ => Target::Computed,
                        }
                    }
                    _ => Target::Computed,
                }
            }
            _ => Target::Computed,
        }
    }

    /// The host of an options literal.
    fn options(&self, options: &ast::ObjectLit) -> Target {
        let mut found = Target::Local;
        for prop in &options.props {
            let ast::PropOrSpread::Prop(prop) = prop else {
                return Target::Computed;
            };
            let (key, value) = match prop.as_ref() {
                ast::Prop::KeyValue(prop) => (
                    self.names.prop_name(&prop.key),
                    self.names.text(&prop.value),
                ),
                ast::Prop::Shorthand(name) => (
                    Some(name.sym.to_string()),
                    self.names.constants.get(&name.to_id()).cloned(),
                ),
                _ => (None, None),
            };
            match key.as_deref() {
                // `hostname` wins over `host`; naming both is not worth proving.
                Some("host" | "hostname") if found == Target::Local => {
                    found = value.map_or(Target::Computed, Target::Host);
                }
                Some("host" | "hostname") | None => return Target::Computed,
                // These reach the server in another way.
                Some("lookup" | "createConnection" | "agent" | "socket" | "href") => {
                    return Target::Computed;
                }
                _ => {}
            }
        }
        found
    }

    /// The members a pattern takes from `values`.
    fn pattern(&mut self, target: &ast::Pat, values: &[Value]) {
        match target {
            ast::Pat::Ident(name) => self.read(values.to_vec(), name.span),
            ast::Pat::Assign(assign) => {
                self.pattern(&assign.left, values);
                self.followed(&assign.right);
            }
            ast::Pat::Object(object) => {
                for prop in &object.props {
                    let (key, span) = match prop {
                        ast::ObjectPatProp::KeyValue(prop) => {
                            (self.names.prop_name(&prop.key), prop.key.span())
                        }
                        ast::ObjectPatProp::Assign(prop) => {
                            if let Some(value) = &prop.value {
                                self.followed(value);
                            }
                            (Some(prop.key.sym.to_string()), prop.key.span)
                        }
                        ast::ObjectPatProp::Rest(rest) => (None, rest.span()),
                    };
                    let Some(key) = key else {
                        self.escape(values.to_vec(), span);
                        continue;
                    };
                    self.function_member(values, Some(&key), span);
                    let taken = Names::take(values, &key);
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => self.pattern(&prop.value, &taken),
                        _ => self.read(taken, span),
                    }
                }
            }
            target => {
                self.escape(values.to_vec(), target.span());
                target.visit_with(self);
            }
        }
    }
}

impl Visit for Uses<'_> {
    fn visit_ts_type(&mut self, _: &ast::TsType) {}
    fn visit_ts_expr_with_type_args(&mut self, _: &ast::TsExprWithTypeArgs) {}
    fn visit_ts_interface_decl(&mut self, _: &ast::TsInterfaceDecl) {}
    fn visit_ts_type_alias_decl(&mut self, _: &ast::TsTypeAliasDecl) {}
    fn visit_import_decl(&mut self, _: &ast::ImportDecl) {}

    fn visit_expr(&mut self, expr: &ast::Expr) {
        match peel(expr) {
            ast::Expr::Ident(name) => {
                let values = self.names.ident(name);
                self.escape(values, name.span);
            }
            ast::Expr::Member(member) => self.member(member, false),
            ast::Expr::OptChain(chain) => match chain.base.as_ref() {
                ast::OptChainBase::Member(member) => self.member(member, false),
                ast::OptChainBase::Call(call) => {
                    self.call(&call.callee, &call.args, call.span);
                    let values = self.names.values(expr);
                    self.escape(values, call.span);
                }
            },
            ast::Expr::Call(call) => {
                self.call_expr(call);
                let values = self.names.values(expr);
                self.escape(values, call.span);
            }
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::TypeOf => {
                // `typeof globalThis[name]` runs nothing.
                match peel(&unary.arg) {
                    ast::Expr::Member(member)
                        if self.names.values(&member.obj) == [Value::Global] =>
                    {
                        member.prop.visit_with(self);
                    }
                    arg if self.names.values(arg).is_empty() => arg.visit_with(self),
                    _ => {}
                }
            }
            peeled => peeled.visit_children_with(self),
        }
    }
    fn visit_expr_stmt(&mut self, statement: &ast::ExprStmt) {
        // The value goes nowhere.
        self.followed(&statement.expr);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        self.call(&new.callee, new.args.as_deref().unwrap_or(&[]), new.span);
    }
    fn visit_prop(&mut self, prop: &ast::Prop) {
        if let ast::Prop::Shorthand(name) = prop {
            let values = self.names.ident(name);
            self.escape(values, name.span);
        }
        prop.visit_children_with(self);
    }
    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        let Some(init) = &declarator.init else {
            return;
        };
        let values = self.names.values(init);
        if values.is_empty() {
            declarator.visit_children_with(self);
        } else {
            self.followed(init);
            self.pattern(&declarator.name, &values);
        }
    }
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        let values = self.names.values(&assign.right);
        match assigned(&assign.left) {
            Some(target) if !values.is_empty() => {
                self.followed(&assign.right);
                self.pattern(&target, &values);
            }
            _ => assign.visit_children_with(self),
        }
    }
    fn visit_simple_assign_target(&mut self, target: &ast::SimpleAssignTarget) {
        match target {
            // Writing `process.env` or a member of a module is a use of it too.
            ast::SimpleAssignTarget::Member(member)
                if self.names.values(&member.obj) == [Value::Global] =>
            {
                member.prop.visit_with(self);
            }
            ast::SimpleAssignTarget::Member(member) => self.member(member, true),
            ast::SimpleAssignTarget::Ident(_) => {}
            target => target.visit_children_with(self),
        }
    }
    fn visit_assign_pat(&mut self, assign: &ast::AssignPat) {
        let values = self.names.values(&assign.right);
        if values.is_empty() {
            assign.visit_children_with(self);
        } else {
            self.followed(&assign.right);
            self.pattern(&assign.left, &values);
        }
    }
    fn visit_named_export(&mut self, export: &ast::NamedExport) {
        if export.type_only {
            return;
        }
        let source = export.src.as_ref();
        let module = source.map(|source| native_module(&source.value.to_string_lossy()));
        for specifier in &export.specifiers {
            let values = match (&module, specifier) {
                (_, ast::ExportSpecifier::Named(named)) if named.is_type_only => continue,
                (Some(None), _) => continue,
                (Some(Some(module)), ast::ExportSpecifier::Named(named)) => {
                    vec![member_of(module, &export_name(&named.orig))]
                }
                (Some(Some(module)), _) => vec![Value::Module(module.clone())],
                (None, ast::ExportSpecifier::Named(named)) => match &named.orig {
                    ast::ModuleExportName::Ident(name) => self.names.ident(name),
                    ast::ModuleExportName::Str(_) => continue,
                },
                (None, _) => continue,
            };
            self.escape(values, export.span);
        }
    }
    fn visit_export_all(&mut self, export: &ast::ExportAll) {
        if !export.type_only
            && let Some(module) = native_module(&export.src.value.to_string_lossy())
        {
            self.add(&module, WHOLE, None, export.span);
        }
    }
    fn visit_export_decl(&mut self, export: &ast::ExportDecl) {
        // Another module reads the binding.
        if let ast::Decl::Var(declaration) = &export.decl {
            for declarator in &declaration.decls {
                self.escape_bound(&declarator.name);
            }
        }
        export.visit_children_with(self);
    }
}

#[cfg(test)]
#[path = "stdlib_reach_tests.rs"]
mod tests;
