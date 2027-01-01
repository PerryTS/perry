//! `Module` HIR struct + constructor. Re-exported from `super`.

use super::*;
use crate::types::{FuncId, Type};

/// Original CommonJS syntax, retained before wrapping erases binding kinds
/// and export assignments. Only a closed export with one top-level class
/// assignment can identify a layout parent. This is compile-time input;
/// runtime class/parent/prototype checks still decide layout adoption.
#[derive(Debug, Clone, Default)]
pub struct ClassFamilySyntax {
    /// Class declarations at original-source run-once positions. A CommonJS
    /// module's body additionally needs whole-program factory non-reentry.
    pub run_once_classes: std::collections::BTreeSet<String>,
    /// Original-source uses that can expose a loader/cache or global code.
    /// Generated CommonJS scaffolding is deliberately outside this census.
    pub module_capability_uses: u32,
    /// Direct descriptor reads included above, eligible for an own-property
    /// provenance proof on lowered HIR before transformations.
    pub descriptor_capability_uses: u32,
    /// The original source names the cache of the CommonJS loader, so it can
    /// remove a module, and the next `require` evaluates that one again.
    pub names_module_cache: bool,

    /// Child class name -> (literal require specifier, named export).
    pub parents: std::collections::BTreeMap<String, (String, String)>,
    /// Named export -> locally declared class (one top-level assignment).
    pub exports: std::collections::BTreeMap<String, String>,
    /// (None for this module's exports, otherwise a literal require
    /// specifier, key). An empty key means the namespace escaped or was
    /// replaced/computed-written and no key is closed.
    pub writes: Vec<(Option<String>, String)>,
}

/// The program's CommonJS closed-world fact (design CJS_LINK §2.5): no
/// dynamic code, and every module's original-source census is clear. One
/// definition for the wrapper's escape forms (`cjs_link`), codegen's
/// run-once classes and wpfacts' run-once factory. A module without a census
/// (compiler-synthesized source) is not known closed.
pub fn program_is_cjs_closed<'a>(modules: impl IntoIterator<Item = &'a Module>) -> bool {
    !crate::has_deferred_dynamic_code_sites()
        && modules.into_iter().all(|m| {
            m.class_family_syntax
                .as_ref()
                .is_some_and(|s| s.module_capability_uses == 0)
        })
}

/// One ModuleRequest: a specifier and the phase it is imported in. The same
/// specifier in both phases is two requests.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleRequest {
    pub specifier: String,
    /// Requested by `import defer`.
    pub deferred: bool,
}

/// Source range of a user-visible local binding.
///
/// Offsets use SWC's 1-based `BytePos` coordinates. Keeping this metadata in a
/// side table lets optimization reports resolve a `LocalId` without making
/// source locations part of every HIR statement or expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalSourceSpan {
    /// Inclusive start byte position.
    pub start: u32,
    /// Exclusive end byte position.
    pub end: u32,
}

/// Retained source text plus the function-kind bit needed by runtime
/// reflection. The latter distinguishes ordinary non-strict functions from
/// methods and other callable forms that share the same closure layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSourceMetadata {
    /// SWC source positions, diagnostic only; absent for generated text.
    pub source_span: Option<(u32, u32)>,
    pub text: SourceText,
    pub is_non_strict_ordinary: bool,
}

/// Facts captured from the original parsed module before source specialization.
/// Counters describe authored syntax, including unreachable dynamic imports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeModuleFacts {
    /// Original AST goal facts, before any extension policy or explicit browser goal.
    pub original_syntax_flags: u32,
    pub flags: u32,
    pub requests: u32,
    pub exports: u32,
    pub dynamic: u32,
}

/// Explicit browser parser/evaluation goal. Never inferred from URL or extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BrowserCodeType {
    Script = 1,
    Module = 2,
}

/// A complete HIR module (corresponds to one TypeScript file)
#[derive(Debug, Clone)]
pub struct Module {
    /// Set for a file that starts with `"use native"`: the variables it
    /// declares with a type.
    pub native_mode: Option<crate::native_mode::DeclaredVariables>,
    /// Optional compiler-owned image interval (start, exclusive limit, actual used end).
    /// Installed after transforms and hashed because it changes immutable output metadata.
    pub native_class_image: Option<(u32, u32, u32)>,
    /// Original syntax/context facts for native package admission.
    pub native_module_facts: Option<NativeModuleFacts>,
    pub browser_code_type: Option<BrowserCodeType>,
    pub native_script_completion_local: Option<crate::types::LocalId>,
    /// Authenticated original source + exact transform lineage, keyed by current FuncId.
    pub native_function_sources: std::collections::HashMap<FuncId, NativeFunctionSource>,
    /// AST callable kind remains available even without retained source.
    pub native_function_kinds: std::collections::HashMap<FuncId, u32>,
    /// Module name/path
    pub name: String,
    pub class_family_syntax: Option<ClassFamilySyntax>,
    /// Imports from other modules
    pub imports: Vec<Import>,
    /// Exports from this module
    pub exports: Vec<Export>,
    /// Class definitions
    pub classes: Vec<Class>,
    /// Interface definitions
    pub interfaces: Vec<Interface>,
    /// Type alias definitions
    pub type_aliases: Vec<TypeAlias>,
    /// Enum definitions
    pub enums: Vec<Enum>,
    /// Global variable declarations
    pub globals: Vec<Global>,
    /// Function definitions
    pub functions: Vec<Function>,
    /// #5579: names + FuncIds of bare top-level `function` declarations, in
    /// source order. For a *Script* (a non-ESM entry program), these become
    /// own properties of the global object per GlobalDeclarationInstantiation,
    /// so `Object.prototype.hasOwnProperty.call(globalThis, name)` is true.
    /// ESM modules (imports/exports/top-level await) do NOT reflect, and neither does a
    /// plain `.ts` entry (a module under Node, #11591): the list
    /// is filled only under the global-script opt-in `PERRY_GLOBAL_SCRIPT_THIS`.
    /// Codegen
    /// consumes this in the entry-module branch to emit the `globalThis[name]
    /// = <fn>` stores. Only `hir.functions` carries nested closures and
    /// object-literal methods too, which must NOT be reflected — hence this
    /// dedicated list populated only at the top-level statement site.
    pub script_global_functions: Vec<(String, FuncId)>,
    /// #5579: true iff this module's source references the `globalThis`
    /// identifier. Codegen reflects `script_global_functions` onto the global
    /// object only when this holds — otherwise the reflection is unobservable
    /// (no code reads the global object's function properties) and would only
    /// add dynamic-property-helper calls to module init for pure programs. Set
    /// at lowering from the installed module source.
    pub references_global_this: bool,
    /// Script-level `var` bindings and Annex B block-nested top-level function
    /// declarations that need an early `undefined`-valued, non-configurable
    /// global property. GlobalDeclarationInstantiation's
    /// `CreateGlobalVarBinding` runs before any top-level statement executes;
    /// later value mirrors must update this property without creating it with
    /// the ordinary assignment attributes. Excludes names covered by a
    /// same-named bare top-level function declaration, whose entry value is
    /// emitted separately through `script_global_functions`.
    pub annexb_global_undefined_names: Vec<String>,
    /// #9423: true iff this module's top-level code is STRICT.
    ///
    /// An ES module is strict with no directive prologue (ES2024 SS11.2.2), and a
    /// Script is strict when it opens with a `"use strict"` directive. Lowering
    /// already computes exactly this as `LoweringContext::module_strict` and
    /// feeds it to `current_strict`, so every HIR node that carries its own
    /// `strict` flag (`PutValueSet`, `PropertyUpdate`, `IndexUpdate`) is right.
    ///
    /// This field exists because CODEGEN cannot see that. Module init is lowered
    /// as a synthetic function, and codegen's `FnCtx::is_strict_fn` was hardcoded
    /// `false` for it -- so the lanes that read the CONTEXT's strictness rather
    /// than a flag on the node (`Expr::IndexSet` via `expr/dispatch.rs`,
    /// `delete`) saw sloppy at module top level: a rejected
    /// `for (frozenArray[0] of ...)` silently no-opped. Both entry sites and
    /// every outlined chunk now read this field.
    ///
    /// Module top-level `this` is NOT governed by this flag: that is a
    /// module-goal decision made in `lower_expr`'s `This` arm. An ES module
    /// lowers it to `Expr::Undefined` (#13558); otherwise it is
    /// `Expr::ModuleTopThis` (the CJS `module.exports` stand-in), or
    /// `Expr::GlobalThisExpr` under the `PERRY_GLOBAL_SCRIPT_THIS` opt-in. A
    /// `"use strict"` CommonJS file is strict and still has CommonJS
    /// top-level `this`.
    pub init_is_strict: bool,
    /// Top-level statements to execute
    pub init: Vec<Stmt>,
    /// Lexical bindings from multi-declarator classic `for` heads.
    ///
    /// HIR has one `For::init` statement slot, so these declarations are
    /// emitted immediately before the loop. Codegen still needs to recognize
    /// them as per-iteration bindings when deciding whether a closure capture
    /// is a snapshot or a shared box.
    pub classic_for_lexical_bindings: std::collections::HashSet<crate::types::LocalId>,
    /// The module-level `let` / `const` bindings (the lowering's
    /// `module_lexical_ids`, the ones `module_tdz` gives a dead zone). Every
    /// other module-level `Stmt::Let` of `init` is a `var`, a hoisted `var`
    /// placeholder or a synthetic binding (`export default <expr>`): such a
    /// binding holds `undefined` until its declarator runs, where a lexical
    /// one throws (ECMA-262 9.1.1.1.1, 16.2.1.5.3).
    pub module_lexical_ids: std::collections::HashSet<crate::types::LocalId>,
    /// Exported native module instances: (export_name, module_name, class_name)
    /// This tracks variables like `export const pool = new Pool(...)` from pg
    pub exported_native_instances: Vec<(String, String, String)>,
    /// Exported functions that return native module instances: (func_name, module_name, class_name)
    /// e.g., `export function getPool(): Pool` -> ("getPool", "mysql2/promise", "Pool")
    pub exported_func_return_native_instances: Vec<(String, String, String)>,
    /// Exported object literals: export_name
    /// This tracks variables like `export const config = { ... }`
    pub exported_objects: Vec<String>,
    /// Exported functions that need globals for cross-module value passing
    /// This tracks functions like `export function foo() { ... }` or `export async function bar() { ... }`
    /// that may be imported and used as values (not just called) by other modules
    pub exported_functions: Vec<(String, FuncId)>,
    /// Widget extension declarations (perry/widget)
    pub widgets: Vec<WidgetDecl>,
    /// `@tool` methods (perry/tools)
    pub tools: Vec<ToolDecl>,
    /// Whether this module uses fetch() — requires perry-stdlib for js_fetch_with_options
    pub uses_fetch: bool,
    /// Whether this module references `WebAssembly.*` (issue #76). Drives
    /// auto-link of `libperry_wasm_host.a` so users don't have to remember
    /// `--enable-wasm-runtime` when they actually use the API.
    pub uses_webassembly: bool,
    /// External FFI function declarations (name, param_types, return_type)
    /// Populated from `declare function` statements with no body.
    pub extern_funcs: Vec<(String, Vec<Type>, Type)>,
    /// Set to `true` by `perry_transform::unroll_static_loops` when any
    /// for-loop in `init` got unrolled. Mirrors `Function::was_unrolled`
    /// for top-level statements (which don't belong to a Function).
    /// Image_convolution puts its blur kernel directly at module init,
    /// not inside a function, so the codegen-side channel-vector SIMD
    /// gate consults this flag for module.init lowering.
    pub init_was_unrolled: bool,
    /// Issue #100: true iff this module's top-level `init` contains an
    /// `await` expression OUTSIDE any function/closure body. Drives the
    /// deferred-import dispatch to chain the init promise rather than
    /// returning a pre-resolved namespace.
    pub has_top_level_await: bool,
    /// Source offset (`span.lo.0`) of the module construct itself. The
    /// resumable top-level-await body stands here. Excluded from stable-hashing.
    pub byte_offset: u32,
    /// Resumable module body; its lexical bindings remain module globals.
    pub async_init_function: Option<crate::types::FuncId>,
    /// Issue #100: eager vs deferred init. Modules reachable from the
    /// entry over only static-import edges init at program start (Eager).
    /// Modules only reachable through dynamic `import()` init lazily on
    /// the first dispatch (Deferred). Populated during `collect_modules`
    /// after the import graph is fully built.
    pub init_kind: ModuleInitKind,
    /// Issue #1021: closure func_ids whose body has been rewritten by
    /// `transform_async_to_generator` from a plain async closure into a
    /// generator + async-step driver. `compile_closure` consults this set
    /// to decide whether the closure body is already a state machine
    /// returning a Promise (no busy-wait pump needed). Populated by the
    /// transform pass; consumed by codegen.
    pub async_step_closures: std::collections::HashSet<crate::types::FuncId>,
    /// Issue #2076: display name overrides for `fn.name`/`console.log`.
    /// Populated at lowering for two cases the binding-name registration
    /// path can't see:
    ///   • named function expressions (`const x = function f(){}` → `"f"`)
    ///   • object-literal shorthand/method properties (`{m(){}}` → `"m"`)
    /// Keyed by the closure/function's HIR FuncId; consumed by codegen
    /// when emitting `js_register_function_name_static` calls.
    pub closure_display_names: std::collections::HashMap<crate::types::FuncId, String>,
    /// #5592: user-visible `.name` overrides for classes whose HIR
    /// registration key differs from their JS name. The only producer
    /// today is a second anonymous class expression assigned to a binding
    /// already claimed by an earlier one (`C = class {}; C = class {}`):
    /// both infer the name `"C"`, so the second is registered under a
    /// uniquified key to get its own ClassId, and its true `.name` (`"C"`)
    /// is recorded here. Keyed by ClassId; consumed by codegen when
    /// emitting `js_register_class_name`.
    pub class_display_names: std::collections::HashMap<crate::ClassId, String>,
    /// Ordinary methods/accessors have [[Call]] but no [[Construct]].
    pub non_constructor_funcs: std::collections::HashSet<crate::types::FuncId>,
    /// #4101: original source text for each user function, keyed by HIR
    /// FuncId. Populated at lowering by slicing the module source against the
    /// AST span of every function declaration / expression / arrow. Consumed
    /// by codegen to emit `js_register_function_source_static` so `fn.toString()`
    /// (and `Function.prototype.toString.call(fn)`) reconstruct the source
    /// instead of returning the generic `"[object Object]"`.
    pub closure_source_text:
        std::collections::HashMap<crate::types::FuncId, FunctionSourceMetadata>,
    /// #9413: original source text for each user class, keyed by ClassId.
    /// Populated at lowering by slicing the module source against the class's
    /// AST span (SWC anchors `Class::span` at the `class` keyword and ends it
    /// at the closing brace, so the slice is exactly what
    /// `Function.prototype.toString` must return). Consumed by codegen to emit
    /// `js_register_class_source{,_static}`, so `String(C)` / `C.toString()` /
    /// `` `${C}` `` reconstruct the class source instead of the
    /// `function C() { [native code] }` placeholder.
    pub class_source_text: std::collections::HashMap<crate::ClassId, SourceText>,
    /// #3664: func_ids of `async function*` declarations and `async function*(){}`
    /// expressions. The generator transform clears `is_async`/`is_generator`
    /// before codegen, erasing the async-vs-sync distinction (both lower to a
    /// `{next,return,throw}` wrapper). This set preserves it so codegen can
    /// register async-generator closures in the runtime's dedicated async-
    /// generator registry, which drives `%AsyncGeneratorFunction%` / `%Async
    /// Generator%` intrinsic resolution. Populated by `transform_generators`.
    pub async_generator_funcs: std::collections::HashSet<crate::types::FuncId>,
    /// Source declaration spans for user-visible locals, keyed by `LocalId`.
    ///
    /// This is observational metadata for diagnostics and optimization
    /// reports. It deliberately does not participate in the stable HIR hash:
    /// moving a declaration without changing its HIR must not invalidate an
    /// otherwise reusable object file.
    pub local_source_spans: std::collections::HashMap<crate::types::LocalId, LocalSourceSpan>,
    /// Locals that can hold values of more than one class: the passes that
    /// route calls by the class of an initializer leave them alone.
    pub mixed_class_locals: std::collections::HashSet<crate::types::LocalId>,
    /// Number of leading parameter-prologue statements (default-param guards +
    /// destructuring binding stmts) in each generator / async-generator
    /// function body, keyed by func_id. Per spec, generator parameter binding
    /// (FunctionDeclarationInstantiation) runs *synchronously* when the
    /// generator function is called — before the generator object is created —
    /// so an iterator/RequireObjectCoercible/TDZ error during param binding
    /// throws at call time. Lowering prepends the prologue to the body; the
    /// generator transform reads this count to lift the prologue back into the
    /// outer wrapper (run-at-call) instead of state 0 of `.next()`. Absent /
    /// zero means no prologue (the common case — fully inert). Populated by
    /// lowering (`lower_fn_decl` / `lower_fn_expr`).
    pub gen_param_prologue_len: std::collections::HashMap<crate::types::FuncId, usize>,
    /// ESM [[RequestedModules]]: one request for every static `import` and
    /// `export ... from` declaration, in source order. Module evaluation
    /// visits dependencies in this order across imports AND re-exports
    /// (`export * from "./a"` above `import * as b from "./b"` evaluates `a`
    /// first); `topo_sort_non_entry_modules` follows it.
    pub requested_modules: Vec<ModuleRequest>,
    /// Local names of TypeScript named/default imports that a top-level
    /// declaration of this module repeats. Each is the early
    /// `SyntaxError: Identifier 'x' has already been declared` only if the
    /// export it resolves to has a value meaning: a specifier naming an
    /// interface or type alias binds nothing (tsc elides it) and the local
    /// declaration merges with it. The compile driver decides them once
    /// imports resolve; every other redeclaration is rejected by lowering.
    pub locally_redeclared_imports: Vec<String>,
    /// The exports TypeScript erases (`TypeExport`), in source order. Only
    /// the driver's import-to-export check reads them.
    pub type_exports: Vec<super::decl::TypeExport>,
    /// The module augmentations this module declares (`TypeAugmentation`),
    /// in source order. Only the driver's import-to-export check reads them.
    pub type_augmentations: Vec<super::decl::TypeAugmentation>,
    /// Locals of this module backed by another module's global
    /// (`crate::imported_globals`).
    pub imported_globals: Vec<crate::imported_globals::ImportedGlobal>,
}

impl Module {
    /// The function declarations this module exports as a mutable binding,
    /// as `(module local, function)`: the bindings that hold their function
    /// before any module of the program is evaluated.
    ///
    /// 16.2.1.7.3.1 InitializeEnvironment instantiates every function
    /// declaration of a module and initializes its binding at link time
    /// (step 24.a.iii), so a cycle partner evaluated first already reads the
    /// function. An unassigned declaration is exported as the function itself
    /// and needs no storage; an assigned one is exported as its module local,
    /// whose hoisting seed is the `Let` this recognizes. No other statement of
    /// a module has the shape: a module-level function name cannot be declared
    /// a second time (16.2.1.1), so a `Let` of that name initialized with that
    /// function is the declaration.
    pub fn link_time_function_bindings(&self) -> Vec<(crate::types::LocalId, FuncId)> {
        self.link_time_function_bindings_in(&self.init)
    }

    /// [`Self::link_time_function_bindings`] over `entry`, the top-level
    /// statements of the module where they are not `self.init` itself.
    pub fn link_time_function_bindings_in<'a>(
        &self,
        entry: impl IntoIterator<Item = &'a Stmt>,
    ) -> Vec<(crate::types::LocalId, FuncId)> {
        let mut bindings = Vec::new();
        for stmt in entry {
            let Stmt::Let {
                lexical: false,
                mutable: true,
                id,
                name,
                init: Some(Expr::FuncRef(func)),
                ..
            } = stmt
            else {
                continue;
            };
            let declares = self
                .functions
                .iter()
                .any(|f| f.id == *func && f.name == *name && !f.is_exported);
            let exported = self
                .exports
                .iter()
                .any(|e| matches!(e, Export::Named { local, .. } if local == name));
            if declares && exported && !bindings.iter().any(|(seen, _)| seen == id) {
                bindings.push((*id, *func));
            }
        }
        bindings
    }

    /// Whether exported `name` is only an erased TypeScript declaration (an
    /// interface or type alias, or the local of a type-only import:
    /// `import type { X }`, or a declaration of only `type` specifiers) and
    /// no JavaScript binding of this module. tsc erases `export { X }` of a
    /// type-only import as it erases `export type`.
    ///
    /// Interfaces and type aliases stay in `exports` so cross-module type
    /// resolution can follow re-export chains; a declaration-merged name that
    /// also has a value binding is a value. It is the one predicate for "this
    /// export is no runtime export": the facts (no value, no namespace key)
    /// and codegen read it as the namespace builders do.
    pub fn is_type_only_export_binding(&self, name: &str) -> bool {
        self.erased_names().any(|erased| erased == name)
            && !self.value_names().any(|value| value == name)
    }

    /// Every name [`Self::is_type_only_export_binding`] holds of.
    pub fn type_only_export_bindings(&self) -> std::collections::HashSet<&str> {
        let values: std::collections::HashSet<&str> = self.value_names().collect();
        self.erased_names()
            .filter(|name| !values.contains(name))
            .collect()
    }

    /// The names of interfaces, type aliases and type-only imports.
    fn erased_names(&self) -> impl Iterator<Item = &str> {
        let imports = self.imports.iter();
        let locals = imports
            .filter(|import| import.type_only || import.runtime_erased)
            .flat_map(|import| &import.specifiers)
            .map(|specifier| match specifier {
                ImportSpecifier::Named { local, .. }
                | ImportSpecifier::Default { local }
                | ImportSpecifier::Namespace { local } => local.as_str(),
            });
        let interfaces = self.interfaces.iter().map(|i| i.name.as_str());
        let aliases = self.type_aliases.iter().map(|alias| alias.name.as_str());
        interfaces.chain(aliases).chain(locals)
    }

    /// The names an erased declaration of the same name does not take away.
    fn value_names(&self) -> impl Iterator<Item = &str> {
        let functions = self.functions.iter().map(|f| f.name.as_str());
        let exported = self
            .exported_functions
            .iter()
            .map(|(name, _)| name.as_str());
        let objects = self.exported_objects.iter().map(String::as_str);
        let classes = self.classes.iter().map(|c| c.name.as_str());
        let enums = self.enums.iter().map(|e| e.name.as_str());
        let globals = self.globals.iter().map(|g| g.name.as_str());
        functions
            .chain(exported)
            .chain(objects)
            .chain(classes)
            .chain(enums)
            .chain(globals)
    }

    /// The declared function an export publishes under another name
    /// (`export const addRef = add`, `export { add as a2 }`): `exported_functions`
    /// records the alias with the function's id.
    pub fn function_alias_origin(&self, exported: &str) -> Option<&String> {
        let (_, id) = self
            .exported_functions
            .iter()
            .find(|(name, _)| name == exported)?;
        self.functions
            .iter()
            .find(|f| f.id == *id && f.name != exported)
            .map(|f| &f.name)
    }

    /// The exported declaration an importer of `exported` reads under another
    /// name: a renamed class or an aliased declared function.
    pub fn declared_export_origin<'a>(
        &'a self,
        local: &'a String,
        exported: &str,
    ) -> Option<&'a String> {
        // An origin whose name publicly exports something else is not reachable
        // by that name.
        let taken = |name: &str| {
            self.exports.iter().any(|export| {
                matches!(export, Export::Named { local, exported }
                    if exported == name && local != name)
            })
        };
        let origin = self
            .function_alias_origin(exported)
            .filter(|name| !taken(name))
            .unwrap_or(local);
        let declared = self
            .classes
            .iter()
            .any(|c| c.name == *local && c.is_exported)
            || self
                .functions
                .iter()
                .any(|f| f.name == *origin && f.is_exported);
        (origin != exported && declared).then_some(origin)
    }

    pub fn new(name: impl Into<String>) -> Self {
        Self {
            native_class_image: None,
            native_module_facts: None,
            native_mode: None,
            browser_code_type: None,
            native_script_completion_local: None,
            native_function_sources: std::collections::HashMap::new(),
            native_function_kinds: std::collections::HashMap::new(),
            name: name.into(),
            imports: Vec::new(),
            exports: Vec::new(),
            class_family_syntax: None,
            classes: Vec::new(),
            interfaces: Vec::new(),
            type_aliases: Vec::new(),
            enums: Vec::new(),
            globals: Vec::new(),
            functions: Vec::new(),
            script_global_functions: Vec::new(),
            references_global_this: false,
            annexb_global_undefined_names: Vec::new(),
            init_is_strict: false,
            init: Vec::new(),
            classic_for_lexical_bindings: std::collections::HashSet::new(),
            module_lexical_ids: std::collections::HashSet::new(),
            exported_native_instances: Vec::new(),
            exported_func_return_native_instances: Vec::new(),
            exported_objects: Vec::new(),
            exported_functions: Vec::new(),
            widgets: Vec::new(),
            tools: Vec::new(),
            uses_fetch: false,
            uses_webassembly: false,
            extern_funcs: Vec::new(),
            init_was_unrolled: false,
            has_top_level_await: false,
            byte_offset: 0,
            async_init_function: None,
            init_kind: ModuleInitKind::Eager,
            async_step_closures: std::collections::HashSet::new(),
            closure_display_names: std::collections::HashMap::new(),
            class_display_names: std::collections::HashMap::new(),
            non_constructor_funcs: Default::default(),
            closure_source_text: std::collections::HashMap::new(),
            class_source_text: std::collections::HashMap::new(),
            async_generator_funcs: std::collections::HashSet::new(),
            local_source_spans: std::collections::HashMap::new(),
            mixed_class_locals: std::collections::HashSet::new(),
            gen_param_prologue_len: std::collections::HashMap::new(),
            requested_modules: Vec::new(),
            locally_redeclared_imports: Vec::new(),
            type_exports: Vec::new(),
            type_augmentations: Vec::new(),
            imported_globals: Vec::new(),
        }
    }

    /// Is the export `name` of this module the record binding the
    /// CJS-to-ESM wrap gave it ([`super::CJS_RECORD_EXPORT`])? An importer
    /// binds it, but it is no export of the CommonJS module: neither the
    /// module's namespace object nor an `export *` of the module has it
    /// (ECMA-262 10.4.6, 16.2.1.6.2). A module the driver did not wrap may
    /// export the same name as any other.
    pub fn is_cjs_record_export(&self, name: &str) -> bool {
        super::is_cjs_record_export(name) && self.is_commonjs_wrap()
    }

    /// True for a CommonJS file the driver rewrote into an ES module (the
    /// CJS-to-ESM wrap): it imports the compiler-owned
    /// `createRequire` preamble (with the sloppy or strict alias). Its body runs
    /// inside `const _cjs = (function(){…})()`, and what it exports are
    /// properties of `module.exports`, not bindings of its own.
    pub fn is_commonjs_wrap(&self) -> bool {
        // Closed wrappers discard their loader import. The support record
        // import remains the CommonJS identity (and preserves nextTick order).
        self.imports.iter().any(|import| {
            import.source == "perry:cjs"
                && import.specifiers.iter().any(|specifier| {
                    matches!(specifier, crate::ir::ImportSpecifier::Named { imported, local }
                    if imported == "cache" && local == "__perry_cjs_cache")
                })
        }) || self.imports.iter().any(|import| {
            import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source)
                == "module"
                && import.specifiers.iter().any(|specifier| {
                    matches!(specifier, crate::ir::ImportSpecifier::Named { imported, local }
                        if imported == "createRequire" && matches!(local.as_str(),
                            "__perry_cjs_create_require" | "__perry_cjs_strict_require"))
                })
        })
    }
}

#[cfg(test)]
#[path = "function_alias_origin_tests.rs"]
mod function_alias_origin_tests;
