//! The symbols of a module's closures.
//!
//! A closure is named by the source around it: the callable it stands in, its
//! own name there, and its place among the closures of the same name in that
//! callable. A closure without a name takes its place among the unnamed ones.
//! So an edit in one callable leaves the symbols of the others alone, and with
//! them the text of every body that mentions them.
//!
//! [`ModuleNames`] is a function of the module alone. The exporter's facts,
//! the birth prepass and the lowering each build it from the same HIR and get
//! the same symbols; everything below them is handed the one they built.
//!
//! # The spelling is injective
//!
//! `perry_closure_<module>__<path>`, where a path is a sequence of tokens:
//!
//! | token | spelling |
//! |---|---|
//! | function of the module | `.f.` and the name |
//! | source name | `encode_identifier`: alphanumerics, `_`, and `.uHH` for any other byte |
//! | named closure in what precedes | `..` and the name |
//! | unnamed closure in what precedes | `.a<place>` |
//! | place among equal names, after the first | `.o<place>` |
//! | class member | `.c.` and the class, then `.<kind>.` and the member's name |
//! | piece of a split body | `.r.` and the name of the body |
//! | hash that stands for a long path | `.h<hex>` |
//!
//! Every token but a source name starts with a `.` that no `u` follows, and a
//! source name holds a `.` only before `u`. A path therefore reads back in one
//! way, whatever the names contain. It starts with a `.`, which no module
//! prefix holds, so the closures of two modules stay apart as well: `x__f` of
//! module `m` and `f` of module `m__x`. Equal names cannot meet either: their
//! places differ. What is left is a collision of the hash, which
//! [`ModuleNames::check`] turns into a failed build.

use std::collections::HashMap;
use std::fmt::Write;

use perry_hir::{Expr, Function, Module, Stmt};

use crate::symbol_names::encode_identifier;

/// A path above this many bytes is replaced by its hash. Longer ones come from
/// nesting and from generated property names; every body, clone and site of the
/// closure repeats the path.
const MAX_PATH: usize = 160;

/// The parameter of the function HIR wraps around the construction of an
/// object literal. The literal's own binding names it.
const OBJECT_LITERAL_PARAM: &str = "__perry_obj_iife";

/// A module's symbol prefix and the symbols of its closures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModuleNames {
    prefix: String,
    closures: HashMap<u32, String>,
}

/// The prefix, for every name that is made of the prefix and a source name.
impl std::ops::Deref for ModuleNames {
    type Target = str;

    fn deref(&self) -> &str {
        &self.prefix
    }
}

impl std::fmt::Display for ModuleNames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.prefix)
    }
}

impl ModuleNames {
    /// The names of a module that has no closures.
    pub(crate) fn of_prefix(prefix: String) -> Self {
        Self {
            prefix,
            closures: HashMap::new(),
        }
    }

    pub(crate) fn of(hir: &Module) -> Self {
        let mut paths = Paths {
            display: &hir.closure_display_names,
            named: HashMap::new(),
            scopes: HashMap::new(),
        };
        // The order of `perry_hir::emitted_closures`: a closure copied to
        // several places is named by the first.
        let mut owners = Scope::default();
        for f in &hir.functions {
            let owner = match f
                .name
                .split_once(crate::codegen::split_regions::REGION_MARK)
            {
                _ if crate::codegen::entry_outline::is_entry_chunk(f) => String::new(),
                // The pieces cut from one body share a scope: the number of a
                // piece counts in the module.
                Some((origin, _)) => format!(".r.{}", encode_identifier(origin)),
                None => owners.place(format!(".f.{}", encode_identifier(function_name(hir, f)))),
            };
            paths.stmts(&bounded(owner), &f.body);
        }
        for c in &hir.classes {
            let class = owners.place(format!(".c.{}", encode_identifier(&c.name)));
            let mut members = Scope::default();
            let mut member = |kind: &str, name: &str| {
                let name = encode_identifier(name);
                bounded(members.place(format!("{class}.{kind}.{name}")))
            };
            for m in &c.methods {
                paths.stmts(&member("m", &m.name), &m.body);
            }
            for (name, f) in &c.getters {
                paths.stmts(&member("g", name), &f.body);
            }
            for (name, f) in &c.setters {
                paths.stmts(&member("s", name), &f.body);
            }
            for m in &c.static_methods {
                paths.stmts(&member("t", &m.name), &m.body);
            }
            for m in &c.computed_members {
                paths.stmts(&member("k", ""), &m.function.body);
            }
            if let Some(f) = &c.constructor {
                paths.stmts(&member("n", ""), &f.body);
            }
            for (kind, fields) in [("f", &c.fields), ("d", &c.static_fields)] {
                for field in fields {
                    if let Some(init) = &field.init {
                        paths.expr(&member(kind, &field.name), None, init);
                    }
                }
            }
        }
        paths.stmts("", &hir.init);

        let prefix = crate::codegen::helpers::sanitize(&hir.name);
        let closures = paths
            .named
            .into_iter()
            .map(|(id, path)| (id, crate::symbol_names::closure(&prefix, &path)))
            .collect();
        Self { prefix, closures }
    }

    /// The symbol of closure `id`'s body.
    ///
    /// A module mentions ids it defines no closure for (a name recorded for a
    /// function that was replaced, a body under test). Those keep the id, in a
    /// spelling no path has.
    pub(crate) fn closure(&self, id: impl std::borrow::Borrow<u32>) -> String {
        let id = id.borrow();
        match self.closures.get(id) {
            Some(symbol) => symbol.clone(),
            None => crate::symbol_names::closure(&self.prefix, &format!(".x{id}")),
        }
    }

    /// Two closures under one symbol would be one body with the captures of
    /// the other: refuse to build that.
    pub(crate) fn check(&self) -> anyhow::Result<()> {
        let mut symbols: HashMap<&str, u32> = HashMap::with_capacity(self.closures.len());
        for (&id, symbol) in &self.closures {
            if let Some(other) = symbols.insert(symbol, id) {
                anyhow::bail!("closures {other} and {id} got the same symbol {symbol}");
            }
        }
        Ok(())
    }
}

/// The name of a module function, without the id lowering appended to make the
/// name of a lifted object method unique.
fn function_name<'a>(hir: &'a Module, f: &'a Function) -> &'a str {
    match hir.closure_display_names.get(&f.id) {
        Some(name) => name,
        None => f
            .name
            .strip_suffix(&f.id.to_string())
            .and_then(|name| name.strip_suffix('_'))
            .unwrap_or(&f.name),
    }
}

/// `path`, or a hash of it where it is long.
fn bounded(path: String) -> String {
    use sha2::Digest;
    if path.len() <= MAX_PATH {
        return path;
    }
    let mut out = String::from(".h");
    for byte in &sha2::Sha256::digest(path.as_bytes())[..16] {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

/// A name the compiler made for a temporary. Its number counts in the module,
/// so it is not a name to call a closure by.
fn generated(name: &str) -> bool {
    name.is_empty() || name.starts_with("__") && name.ends_with(|c: char| c.is_ascii_digit())
}

/// How often each name was given out in one callable.
#[derive(Default)]
struct Scope {
    names: HashMap<String, u32>,
    unnamed: u32,
}

impl Scope {
    /// `name`, with its place among equal names unless it is the first.
    fn place(&mut self, name: String) -> String {
        let count = self.names.entry(name.clone()).or_insert(0);
        let place = *count;
        *count += 1;
        if place == 0 {
            name
        } else {
            format!("{name}.o{place}")
        }
    }

    fn closure(&mut self, name: Option<&str>) -> String {
        match name {
            Some(name) => format!("..{}", self.place(encode_identifier(name))),
            None => {
                self.unnamed += 1;
                format!(".a{}", self.unnamed - 1)
            }
        }
    }
}

struct Paths<'a> {
    display: &'a HashMap<u32, String>,
    /// The path of every closure met so far.
    named: HashMap<u32, String>,
    /// By the path of the callable. A copy of a closure continues the scope of
    /// the original.
    scopes: HashMap<String, Scope>,
}

impl Paths<'_> {
    fn stmts(&mut self, owner: &str, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(owner, stmt);
        }
    }

    fn stmt(&mut self, owner: &str, stmt: &Stmt) {
        match stmt {
            Stmt::Let {
                name,
                init: Some(init),
                ..
            } => self.expr(owner, Some(name), init),
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => self.expr(owner, None, e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(owner, None, condition);
                self.stmts(owner, then_branch);
                self.stmts(owner, else_branch.as_deref().unwrap_or_default());
            }
            Stmt::While { condition, body } => {
                self.expr(owner, None, condition);
                self.stmts(owner, body);
            }
            Stmt::DoWhile { body, condition } => {
                self.stmts(owner, body);
                self.expr(owner, None, condition);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.stmt(owner, init);
                }
                for e in condition.iter().chain(update) {
                    self.expr(owner, None, e);
                }
                self.stmts(owner, body);
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(owner, None, discriminant);
                for case in cases {
                    if let Some(test) = &case.test {
                        self.expr(owner, None, test);
                    }
                    self.stmts(owner, &case.body);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(owner, body);
                if let Some(catch) = catch {
                    self.stmts(owner, &catch.body);
                }
                self.stmts(owner, finally.as_deref().unwrap_or_default());
            }
            Stmt::Labeled { body, .. } => self.stmt(owner, body),
            _ => {}
        }
    }

    /// Name the closures in `e`; `binding` is the variable that takes its value.
    fn expr(&mut self, owner: &str, binding: Option<&str>, e: &Expr) {
        if let Expr::Closure { func_id, body, .. } = e {
            let path = match self.named.get(func_id) {
                Some(path) => path.clone(),
                None => {
                    let name = self.display.get(func_id).map(String::as_str).or(binding);
                    let name = name.filter(|name| !generated(name));
                    let scope = self.scopes.entry(owner.to_string()).or_default();
                    let path = bounded(format!("{owner}{}", scope.closure(name)));
                    self.named.insert(*func_id, path.clone());
                    path
                }
            };
            self.stmts(&path, body);
        }
        let literal = match e {
            Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => Some(&**callee),
            _ => None,
        };
        perry_hir::walker::walk_expr_children(e, &mut |child| {
            let builds_literal = literal.is_some_and(|callee| std::ptr::eq(callee, child))
                && matches!(child, Expr::Closure { params, .. }
                    if params.first().is_some_and(|p| p.name == OBJECT_LITERAL_PARAM));
            self.expr(owner, binding.filter(|_| builds_literal), child);
        });
    }
}

#[cfg(test)]
#[path = "module_names_tests.rs"]
mod tests;
