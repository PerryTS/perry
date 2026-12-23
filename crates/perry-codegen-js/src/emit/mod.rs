//! HIR → JavaScript emitter
//!
//! Recursively translates HIR statements and expressions into JavaScript source code.

use perry_hir::ir::*;
use perry_hir::types::{FuncId, GlobalId, LocalId};
use std::collections::{BTreeMap, BTreeSet};

/// App metadata baked into compile-time `perry/system` introspection APIs
/// (`getAppVersion`/`getAppBuildNumber`/`getBundleId`) when emitting JS.
///
/// Mirrors `perry_codegen::AppMetadata` — duplicated here so this crate
/// doesn't take a backend dep on perry-codegen.
#[derive(Debug, Clone)]
pub struct AppMetadata {
    pub version: String,
    pub build_number: i64,
    pub bundle_id: String,
}

impl Default for AppMetadata {
    fn default() -> Self {
        Self {
            version: "1.0.0".to_string(),
            build_number: 1,
            bundle_id: "com.perry.app".to_string(),
        }
    }
}

/// JavaScript code emitter that translates HIR to JavaScript.
pub struct JsEmitter {
    /// Output buffer
    output: String,
    /// Current indentation level
    indent: usize,
    /// Mapping from LocalId to generated variable name
    local_names: BTreeMap<LocalId, String>,
    /// Mapping from GlobalId to generated variable name
    global_names: BTreeMap<GlobalId, String>,
    /// Mapping from FuncId to generated function name
    func_names: BTreeMap<FuncId, String>,
    /// Set of variable names already used (to avoid collisions)
    used_names: BTreeSet<String>,
    /// Module name (for cross-module references)
    // #854: captured at construction for future cross-module reference
    // emission; not read back on the current single-module emit path.
    #[allow(dead_code)]
    module_name: String,
    /// Exported names from this module
    exported_names: BTreeSet<String>,
    /// Whether to mangle (obfuscate) variable and function names
    minify: bool,
    /// Counter for generating short mangled names
    mangle_counter: usize,
    /// Compiler-only temporary names, one frame per emitted JS activation.
    scoped_temps: Vec<BTreeMap<LocalId, (String, String)>>,
    dirty_scoped_temps: Vec<BTreeSet<LocalId>>,
    in_parameter_default: bool,
    parameter_temp_values: BTreeMap<LocalId, Expr>,
    /// App metadata baked into compile-time `perry/system` introspection APIs.
    app_metadata: AppMetadata,
    /// `RUNTIME_HELPERS` entries this module references, defined at its top.
    used_helpers: BTreeSet<&'static str>,
}

impl JsEmitter {
    pub fn new(module_name: &str, minify: bool) -> Self {
        Self::with_metadata(module_name, minify, AppMetadata::default())
    }

    pub fn with_metadata(module_name: &str, minify: bool, app_metadata: AppMetadata) -> Self {
        Self {
            output: String::with_capacity(8192),
            indent: 0,
            local_names: BTreeMap::new(),
            global_names: BTreeMap::new(),
            func_names: BTreeMap::new(),
            used_names: BTreeSet::new(),
            module_name: module_name.to_string(),
            exported_names: BTreeSet::new(),
            minify,
            mangle_counter: 0,
            scoped_temps: vec![BTreeMap::new()],
            dirty_scoped_temps: vec![BTreeSet::new()],
            in_parameter_default: false,
            parameter_temp_values: BTreeMap::new(),
            app_metadata,
            used_helpers: BTreeSet::new(),
        }
    }

    /// Emit a complete module and return the JavaScript source
    pub fn emit_module(mut self, module: &Module) -> String {
        // Collect exported names
        for export in &module.exports {
            if let Export::Named { local, exported } = export {
                self.exported_names.insert(exported.clone());
                let _ = local; // used below during function/class naming
            }
        }

        // Pre-register function names
        for func in &module.functions {
            let name = self.make_func_name(&func.name, func.id);
            self.func_names.insert(func.id, name);
        }
        for class in &module.classes {
            if let Some(ctor) = &class.constructor {
                self.func_names
                    .insert(ctor.id, format!("_ctor_{}", class.name));
            }
            for method in &class.methods {
                self.func_names
                    .insert(method.id, format!("{}_{}", class.name, method.name));
            }
            for method in &class.static_methods {
                self.func_names
                    .insert(method.id, format!("{}_static_{}", class.name, method.name));
            }
        }

        // Reserve fixed class/enum names against mangled and compiler-private locals.
        {
            for class in &module.classes {
                self.used_names.insert(class.name.clone());
            }
            for en in &module.enums {
                self.used_names.insert(en.name.clone());
            }
        }

        // Pre-register global names
        for global in &module.globals {
            let name = if self.minify && !self.exported_names.contains(&global.name) {
                self.next_mangled_name()
            } else {
                self.sanitize_name(&global.name)
            };
            self.used_names.insert(name.clone());
            self.global_names.insert(global.id, name);
        }

        // Emit enums
        for en in &module.enums {
            self.emit_enum(en);
        }

        // Emit global variable declarations
        for global in &module.globals {
            self.emit_global(global);
            self.clear_scoped_temps();
        }

        // Pre-register module-level init local names so functions can reference them
        // (functions are emitted before init statements, so without this,
        //  get_local_name falls back to _l{id} instead of the actual variable name)
        for stmt in &module.init {
            if let Stmt::Let { id, name, .. } = stmt {
                self.make_local_name(name, *id);
            }
        }

        // Emit classes
        for class in &module.classes {
            self.emit_class(class);
        }

        // Emit top-level functions
        for func in &module.functions {
            self.emit_function(func);
        }

        // Emit init statements (top-level code)
        for stmt in &module.init {
            self.emit_stmt(stmt);
            self.clear_scoped_temps();
        }

        self.finish_scoped_temp_scope(0, 0, false);
        let prelude: String = RUNTIME_HELPERS
            .iter()
            .filter(|(name, _)| self.used_helpers.contains(name))
            .map(|(_, source)| *source)
            .collect();
        self.output.insert_str(0, &prelude);

        // Emit exports object
        if !self.exported_names.is_empty() {
            // We'll handle exports via the return value of the IIFE wrapper in lib.rs
        }

        self.output
    }

    /// Declarations are inserted after emission, so nested functions collect
    /// their own names without a second HIR traversal or runtime closures.
    pub(super) fn begin_scoped_temp_scope(&mut self) -> (usize, usize, bool) {
        self.scoped_temps.push(BTreeMap::new());
        self.dirty_scoped_temps.push(BTreeSet::new());
        let previous = self.in_parameter_default;
        self.in_parameter_default = false;
        (self.output.len(), self.indent, previous)
    }

    pub(super) fn finish_scoped_temp_scope(
        &mut self,
        position: usize,
        indent: usize,
        previous_parameter_default: bool,
    ) {
        self.in_parameter_default = previous_parameter_default;
        let frame = self.scoped_temps.pop().expect("JS temporary scope");
        self.dirty_scoped_temps.pop().expect("JS temporary scope");
        if !frame.is_empty() {
            let names = frame
                .values()
                .flat_map(|(value, result)| [value.as_str(), result.as_str()])
                .collect::<Vec<_>>()
                .join(", ");
            self.output.insert_str(
                position,
                &format!("{}let {};\n", "  ".repeat(indent), names),
            );
        }
    }

    pub(super) fn scoped_temp_names(&mut self, id: LocalId) -> (String, String) {
        self.dirty_scoped_temps
            .last_mut()
            .expect("JS temporary scope")
            .insert(id);
        if let Some(names) = self.scoped_temps.last().and_then(|frame| frame.get(&id)) {
            return names.clone();
        }
        let value = self.make_local_name(&format!("__perry_scoped_value_{id}"), id);
        let mut result = format!("__perry_scoped_result_{id}");
        while self.used_names.contains(&result) {
            result.push('_');
        }
        self.used_names.insert(result.clone());
        let names = (value, result);
        self.scoped_temps
            .last_mut()
            .expect("JS temporary scope")
            .insert(id, names.clone());
        names
    }

    // Module initializers execute once. Release both their base and result
    // after the enclosing statement has consumed the expression's value.
    pub(super) fn clear_scoped_temps(&mut self) {
        let frame = self.scoped_temps.last().expect("JS temporary scope");
        let dirty = std::mem::take(
            self.dirty_scoped_temps
                .last_mut()
                .expect("JS temporary scope"),
        );
        let names = dirty
            .iter()
            .filter_map(|id| frame.get(id))
            .flat_map(|(value, result)| [value.clone(), result.clone()])
            .collect::<Vec<_>>();
        if !names.is_empty() {
            self.writeln(&format!("{} = undefined;", names.join(" = ")));
        }
    }

    /// Get the list of exported names for use by the IIFE wrapper
    pub fn get_exported_names(&self) -> &BTreeSet<String> {
        &self.exported_names
    }

    // --- Indentation helpers ---

    pub(super) fn write_indent(&mut self) {
        for _ in 0..self.indent {
            self.output.push_str("  ");
        }
    }

    pub(super) fn writeln(&mut self, s: &str) {
        self.write_indent();
        self.output.push_str(s);
        self.output.push('\n');
    }

    // --- Name generation ---

    pub(super) fn sanitize_name(&mut self, name: &str) -> String {
        let sanitized: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c == '$' {
                    c
                } else {
                    '_'
                }
            })
            .collect();

        // Avoid JS reserved words
        let result = match sanitized.as_str() {
            "abstract" | "arguments" | "await" | "boolean" | "break" | "byte" | "case"
            | "catch" | "char" | "class" | "const" | "continue" | "debugger" | "default"
            | "delete" | "do" | "double" | "else" | "enum" | "eval" | "export" | "extends"
            | "false" | "final" | "finally" | "float" | "for" | "function" | "goto" | "if"
            | "implements" | "import" | "in" | "instanceof" | "int" | "interface" | "let"
            | "long" | "native" | "new" | "null" | "package" | "private" | "protected"
            | "public" | "return" | "short" | "static" | "super" | "switch" | "synchronized"
            | "this" | "throw" | "throws" | "transient" | "true" | "try" | "typeof"
            | "undefined" | "var" | "void" | "volatile" | "while" | "with" | "yield" => {
                format!("_{}", sanitized)
            }
            _ => sanitized,
        };

        result
    }

    pub(super) fn make_local_name(&mut self, name: &str, id: LocalId) -> String {
        if let Some(existing) = self.local_names.get(&id) {
            return existing.clone();
        }
        let final_name = if self.minify && !self.exported_names.contains(name) {
            self.next_mangled_name()
        } else {
            let base = self.sanitize_name(name);
            if self.used_names.contains(&base) {
                // #854: the loop unconditionally overwrites `n` on the
                // first iteration, so the prior `base.clone()` was dead.
                let mut n;
                let mut counter = 2;
                loop {
                    n = format!("{}_{}", base, counter);
                    if !self.used_names.contains(&n) {
                        break;
                    }
                    counter += 1;
                }
                n
            } else {
                base
            }
        };
        self.used_names.insert(final_name.clone());
        self.local_names.insert(id, final_name.clone());
        final_name
    }

    /// A compiler-private name no user local or earlier temp of this module uses.
    pub(super) fn fresh_name(&mut self, base: &str) -> String {
        let mut name = base.to_string();
        let mut counter = 2;
        while self.used_names.contains(&name) {
            name = format!("{base}_{counter}");
            counter += 1;
        }
        self.used_names.insert(name.clone());
        name
    }

    pub(super) fn get_local_name(&self, id: LocalId) -> String {
        self.local_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("_l{}", id))
    }

    pub(super) fn get_global_name(&self, id: GlobalId) -> String {
        self.global_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("_g{}", id))
    }

    pub(super) fn get_func_name(&self, id: FuncId) -> String {
        self.func_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("_f{}", id))
    }

    pub(super) fn make_func_name(&mut self, name: &str, id: FuncId) -> String {
        if let Some(existing) = self.func_names.get(&id) {
            return existing.clone();
        }
        let final_name = if self.minify && !self.exported_names.contains(name) {
            self.next_mangled_name()
        } else {
            let base = self.sanitize_name(name);
            if self.used_names.contains(&base) {
                format!("{}_{}", base, id)
            } else {
                base
            }
        };
        self.used_names.insert(final_name.clone());
        final_name
    }

    /// Generate the next short mangled name, skipping collisions and reserved words.
    pub(super) fn next_mangled_name(&mut self) -> String {
        loop {
            let candidate = gen_short_name(self.mangle_counter);
            self.mangle_counter += 1;
            if !self.used_names.contains(&candidate) && !is_js_reserved(&candidate) {
                return candidate;
            }
        }
    }
}

// --- Submodules ---

mod calls;
mod decls;
mod exprs;
mod exprs_more;
mod helpers;
#[cfg(test)]
mod lowered_tests;
mod native;
#[cfg(test)]
mod scoped_temp_tests;
mod stmts;

// --- Internal re-exports for sibling modules (`use super::*;`) ---

pub(super) use helpers::{gen_short_name, is_js_reserved, is_valid_identifier, RUNTIME_HELPERS};
