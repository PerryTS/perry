//! Top-level HIR declarations: Enum, Interface, TypeAlias, Import, Export,
//! Class, ClassField, Global, Decorator, Function, Param. Re-exported from
//! `super`.

use super::*;
use crate::types::{FuncId, GlobalId, LocalId, Type, TypeParam};
use std::borrow::Cow;

/// An enum definition
#[derive(Debug, Clone)]
pub struct Enum {
    pub id: EnumId,
    pub name: String,
    pub members: Vec<EnumMember>,
    pub is_exported: bool,
}

/// An enum member
#[derive(Debug, Clone)]
pub struct EnumMember {
    pub name: String,
    pub value: EnumValue,
}

/// Value of an enum member
#[derive(Debug, Clone)]
pub enum EnumValue {
    /// Numeric value (auto-incremented or explicit)
    Number(f64),
    /// String value
    String(String),
    /// Computed at the declaration site; reads use the enum runtime object.
    Computed,
}

/// An interface definition
#[derive(Debug, Clone)]
pub struct Interface {
    pub id: InterfaceId,
    pub name: String,
    /// Generic type parameters (e.g., T, K in interface<T, K>)
    pub type_params: Vec<TypeParam>,
    /// Extended interfaces
    pub extends: Vec<Type>,
    /// Property signatures
    pub properties: Vec<InterfaceProperty>,
    /// Method signatures
    pub methods: Vec<InterfaceMethod>,
    pub is_exported: bool,
}

/// A property in an interface
#[derive(Debug, Clone)]
pub struct InterfaceProperty {
    pub name: String,
    pub ty: Type,
    pub optional: bool,
    pub readonly: bool,
}

/// A method signature in an interface
#[derive(Debug, Clone)]
pub struct InterfaceMethod {
    pub name: String,
    /// Method's own type parameters (separate from interface's)
    pub type_params: Vec<TypeParam>,
    pub params: Vec<(String, Type, bool)>, // name, type, optional
    pub return_type: Type,
}

/// A type alias definition
#[derive(Debug, Clone)]
pub struct TypeAlias {
    pub id: TypeAliasId,
    pub name: String,
    /// Generic type parameters
    pub type_params: Vec<TypeParam>,
    /// The aliased type
    pub ty: Type,
    pub is_exported: bool,
}

/// An import declaration
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    /// Source module path (e.g., "./utils" or "fs")
    pub source: String,
    /// Import specifiers
    pub specifiers: Vec<ImportSpecifier>,
    /// True if this imports from a native stdlib module (mysql2, pg, etc.)
    pub is_native: bool,
    /// The kind of module (native compiled, native Rust, or V8 interpreted)
    pub module_kind: ModuleKind,
    /// Resolved absolute path to the module file (if available)
    pub resolved_path: Option<String>,
    /// True if the WHOLE import is type-only (`import type * as X`,
    /// `import type { Foo } from "..."`). Type-only imports are erased at
    /// runtime — they MUST NOT participate in module init order
    /// (refs #680). Pre-tracking they were treated like value imports,
    /// creating phantom init-order edges that flipped real cycles in the
    /// topological sort. Per-specifier type-only (`import { type Foo,
    /// bar }`) is still tracked because the same declaration also has
    /// value specifiers — only the whole-decl flag is runtime-meaningless.
    pub type_only: bool,
    /// True when a syntactically value-shaped declaration contains only
    /// per-specifier type imports (`import { type Foo, type Bar }`). Perry
    /// still collects the source module so its producer-authored type/class
    /// metadata remains available, but the edge creates no runtime binding or
    /// module-initialization dependency.
    pub runtime_erased: bool,
    /// Issue #100: synthesized from a dynamic `import()` call whose path
    /// const-folded to this source. Dynamic edges enter the import graph
    /// but do NOT pin the target as eager — if no static edge reaches it
    /// the target is `Deferred`. `specifiers` is empty for these.
    pub is_dynamic: bool,
    /// Static `import defer` binds a namespace without evaluating its module.
    pub is_deferred: bool,
    /// Issue #1672: this source is the target of at least one dynamic
    /// `import()` site in the module, but the edge could NOT be a
    /// dedicated `is_dynamic` synthetic edge because a *static* import of
    /// the same source already exists (the fold in `collect_modules`
    /// keeps the static edge for binding materialization + init order).
    /// The static edge therefore stays `is_dynamic = false`, and this
    /// flag is set on it so the driver still registers the source in the
    /// dynamic-import dispatch map (`dynamic_import_path_to_prefix`) and
    /// marks the target module as a namespace-emitting dynamic target.
    /// Always `false` on `is_dynamic` synthetic edges (those are already
    /// dynamic targets by virtue of `is_dynamic`).
    pub is_dynamic_target: bool,
    /// Next.js lazy-require: this `import _req_N from 'S'` was synthesized by
    /// the CJS→ESM wrap from a `require('S')` whose every call site is inside a
    /// FUNCTION body (never module top-level). Node loads such a module lazily
    /// — only when the enclosing function runs — so it must NOT pin the target
    /// eager. Like `is_dynamic`, the target still enters the compile graph but
    /// is left `Deferred` unless some other (top-level) edge reaches it; the
    /// require shim triggers the target's `__init` on first `require()` call.
    pub is_deferred_require: bool,
    /// Issue #5257: this import was synthesized by the CJS→ESM wrap from a
    /// `require('S')` — i.e. `import _req_N from 'S'` (or an adopted alias /
    /// `_lazyreq_N`). Under CommonJS, `require('S')` returns the module's
    /// *exports object* (its namespace), so a default-import shape here must
    /// NOT be held to Node's static-ESM "does not provide an export named
    /// 'default'" rule when the target is a named-only / CJS module: the
    /// default-export gate skips these and codegen routes the local through
    /// the namespace machinery (member reads resolve per-export, a whole-value
    /// read materializes the exports object). Genuine user `import X from
    /// 'pkg'` (this flag `false`) still errors like Node.
    pub is_adopted_require: bool,
}

impl Import {
    /// Runtime-native named bindings have value getters rather than compiled
    /// function bodies. Node submodules share that rule even when they have
    /// no native Rust module entry of their own.
    pub fn has_native_value_bindings(&self) -> bool {
        !self.type_only
            && !self.runtime_erased
            && (self.is_native
                || (!super::is_bare_prefix_only_builtin(&self.source)
                    && super::is_node_builtin_module(
                        self.source.strip_prefix("node:").unwrap_or(&self.source),
                    )))
    }
}

/// Import specifier
#[derive(Debug, Clone, PartialEq)]
pub enum ImportSpecifier {
    /// Named import: import { foo, bar as baz } from "..."
    Named { imported: String, local: String },
    /// Default import: import foo from "..."
    Default { local: String },
    /// Namespace import: import * as foo from "..."
    Namespace { local: String },
}

/// An export declaration
#[derive(Debug, Clone, PartialEq)]
pub enum Export {
    /// Named export: export { foo, bar as baz }
    Named { local: String, exported: String },
    /// Re-export: export { foo } from "..."
    ReExport {
        source: String,
        imported: String,
        exported: String,
    },
    /// Export all: export * from "..."
    ExportAll { source: String },
    /// Namespace re-export: export * as Foo from "..."
    ///
    /// `name` is the local namespace alias the consumer sees as a Named
    /// import. The source module's full export surface is reachable via
    /// `<name>.<member>`, mirroring `import * as <name> from "..."` on
    /// the consumer side. Closes #310 (without this variant, SWC's
    /// `ExportSpecifier::Namespace` was silently dropped by the
    /// `ExportNamed` lowering's `if let Named` filter, so the re-exported
    /// file never entered the module graph and every `<name>.<member>`
    /// access lowered to 0).
    NamespaceReExport { source: String, name: String },
}

/// An export TypeScript erases: a name the module exports only for the type
/// checker (a type re-export, an ambient declaration). It binds nothing at run
/// time, so no `Export` carries it and codegen never sees it, but a TypeScript
/// importer may name it in an `import` that tsc then elides. The compile
/// driver reads these to tell such a name from an export that does not exist.
#[derive(Debug, Clone)]
pub enum TypeExport {
    /// `export type { a as name }`, `export { type name }`, `export declare
    /// const name` / `function name` / `namespace name`, `export import name =
    /// ...`, `export type * as name from "m"`, and `default` for `export
    /// default interface`.
    Name { exported: String },
    /// `export type { imported as exported } from "source"` (or the
    /// per-specifier `type` form).
    From {
        source: String,
        imported: String,
        exported: String,
    },
    /// `export = value`: the module's named exports are members of a value
    /// only the type checker knows.
    Assignment,
}

/// A module augmentation in this module: `declare module "source" { ... }`.
/// TypeScript merges the names its body declares into the exports of the
/// module `source` resolves to from here, for the type checker only. Like
/// `TypeExport` it binds nothing at run time; the compile driver's
/// import-to-export check reads it, so an import of an augmented name from
/// that module is not a missing export.
#[derive(Debug, Clone)]
pub struct TypeAugmentation {
    pub source: String,
    pub names: Vec<String>,
}

/// A class definition
#[derive(Debug, Clone)]
pub struct Class {
    pub id: ClassId,
    pub name: String,
    /// Generic type parameters (e.g., T, K, V in class<T, K, V>)
    pub type_params: Vec<TypeParam>,
    /// Parent class (for inheritance)
    pub extends: Option<ClassId>,
    /// Parent class name (for inheritance from imported classes where ClassId may not be known)
    pub extends_name: Option<String>,
    /// Native parent class (module_name, class_name) - e.g., ("events", "EventEmitter")
    pub native_extends: Option<(String, String)>,
    /// Issue #711: `class X extends fn(...)` / `class X extends Y.method(...)` —
    /// when the super-class expression is anything other than `Ident` or
    /// `Member` (i.e., not statically resolvable to a known class), we capture
    /// the lowered expression here. Codegen emits a runtime call
    /// `js_register_class_parent_dynamic(child_cid, eval(extends_expr))` at
    /// the source-order position of the class declaration so the parent edge
    /// in `CLASS_REGISTRY` is wired before the first instance is created.
    /// `extends` and `extends_name` are both `None` for these classes (the
    /// parent class_id is only known at runtime).
    pub extends_expr: Option<Box<Expr>>,
    /// #5437: the parent name resolves to an in-scope LEXICAL LOCAL that shadows
    /// a same-named native/built-in/module-global parent (`const Error = class
    /// {…}; class X extends Error {}`). When set, `super()` codegen must use the
    /// dynamic `extends_expr` value (the local) and MUST NOT take any built-in
    /// special-case path keyed on the parent NAME (Error/Request/Response/Event/
    /// CustomEvent/stream family) — that would run the built-in initializer
    /// instead of the lexical local's constructor.
    pub heritage_lexically_shadowed: bool,
    /// Instance fields
    pub fields: Vec<ClassField>,
    /// Constructor (if any)
    pub constructor: Option<Function>,
    /// Instance methods
    pub methods: Vec<Function>,
    /// Instance getter methods (property_name -> function that returns the value)
    pub getters: Vec<(String, Function)>,
    /// Instance setter methods (property_name -> function that takes the value)
    pub setters: Vec<(String, Function)>,
    /// Property names of accessors that are `static` (`static get x()` /
    /// `static set x(v)`). The accessor functions themselves live in `getters`
    /// / `setters` alongside instance accessors (so every IR pass — async
    /// lowering, finally-inline, generator id-scan, inlining — processes their
    /// bodies uniformly); codegen consults this set to register them on the
    /// class constructor (`CLASS_STATIC_ACCESSORS`) rather than the instance
    /// vtable, since a static accessor is an own property of `C`, not of
    /// `C.prototype`/instances.
    pub static_accessor_names: Vec<String>,
    /// Function ids of the accessor entries in `getters` / `setters` that are
    /// `static`. `static_accessor_names` alone cannot disambiguate a name that
    /// is BOTH a static and an instance accessor (`static get 0(){} get 0(){}`)
    /// — the by-name check classified the instance entry as static too, so both
    /// emitted under the same `perry_static_…__get_0` symbol (LLVM "invalid
    /// redefinition"). Keying the static/instance split on the accessor
    /// function's unique id is unambiguous. Preserved across monomorphization
    /// (specialize.rs copies `f.id` verbatim).
    pub static_accessor_fn_ids: Vec<FuncId>,
    /// Static fields
    pub static_fields: Vec<ClassField>,
    /// Static methods
    pub static_methods: Vec<Function>,
    /// Computed-key methods/accessors, preserved in source order so
    /// declaration-time key side effects fire in the same order as JS.
    pub computed_members: Vec<ClassComputedMember>,
    /// Legacy TypeScript decorators applied to the class.
    pub decorators: Vec<Decorator>,
    /// Whether this class is exported from the module
    pub is_exported: bool,
    /// Self-binding aliases for class-expression bindings:
    /// `var X = class _X { ... new _X() ... }` records `_X` here so codegen
    /// can look it up as the same class. Refs #486.
    pub aliases: Vec<String>,
    /// Whether this class was declared/expressed INSIDE a function body (not at
    /// module top level), even though HIR hoists it into `module.classes`. A
    /// nested class's static-field initializers must run when the enclosing
    /// function evaluates the class — NOT at module init. Running a nested
    /// class's side-effectful static initializer (e.g. `static #a = new Self()`)
    /// eagerly at module init both mistimes it and can crash before any user
    /// code (Next.js wall 54: NextResponse's `static #a = this.EMPTY = new z()`
    /// inside a turbopack factory threw at module init). Codegen
    /// (`init_static_fields_*`) skips module-init static init for these.
    pub is_nested: bool,
    /// R9BIRTH6: the `module.init` index the declaration evaluates at
    /// (ECMA-262 15.7.14 ClassDefinitionEvaluation runs at the statement's
    /// position; before it the binding is in its TDZ, 14.3.1), for a
    /// top-level class declaration: the statements its evaluation emits
    /// (parent registration, computed names, static elements) start there.
    /// `None` for nested classes, class expressions and synthetic classes.
    pub decl_stmt: Option<u32>,
    /// #6812 (w16): minimum inline slot count to allocate for instances,
    /// beyond `fields.len()`. Set only on per-site empty-literal anon-shape
    /// classes when the lowering can prove the builder's final width (e.g. a
    /// `{}` declarator followed by a constant-bounded single-write build
    /// loop), so even the FIRST instance allocates every field inline
    /// instead of spilling to the overflow side-table and permanently
    /// poisoning whole-loop clone eligibility for arrays built at that
    /// site. Pure capacity: does not add fields, keys, or enumeration
    /// entries. 0 = no hint.
    pub alloc_width_hint: u32,
    /// #7575: the GENERIC class this one was monomorphized from, when it is a
    /// specialization. `class Gen<T> {}` + `new Gen<number>()` produces a second
    /// class named `Gen$num` (`monomorph::mangle::generate_specialized_name`)
    /// carrying its own class id, and the instance is stamped with THAT id —
    /// while `x instanceof Gen` resolves the RHS to the generic's id, which no
    /// longer appears anywhere in the instance's chain.
    ///
    /// The runtime learns the edge from here (`js_register_class_generic_origin`)
    /// and consults it during the `instanceof` chain walk ONLY. It deliberately
    /// is not folded into `extends`/`extends_name`: the runtime parent chain also
    /// resolves `super()`, static-method lookup and vtable dispatch, so splicing
    /// the generic in as a parent would re-run the wrong constructor.
    pub specialized_from: Option<String>,
}

/// Name prefix of the classes [`Class::is_declared_keys_record`] admits:
/// a null prototype (`require.cache`) ...
pub const DECLARED_KEYS_CLASS_PREFIX: &str = "__PerryDeclaredKeys_";
/// ... or `%Object.prototype%` (a module's `exports`).
pub const DECLARED_KEYS_OBJECT_CLASS_PREFIX: &str = "__PerryDeclaredKeysObject_";

/// A CommonJS-wrapped module's record binding (`export let
/// __perry_cjs_record`): the channel a literal `require` of the module reads
/// (design CJS_LINK §2.1). It is compiler plumbing, never a member of the
/// module's namespace object. The name alone does not tell: ask
/// `Module::is_cjs_record_export`.
pub const CJS_RECORD_EXPORT: &str = "__perry_cjs_record";

pub fn is_cjs_record_export(name: &str) -> bool {
    name == CJS_RECORD_EXPORT
}

/// The node module whose export the native parent tagged `tag` in
/// `Class::native_extends` is. The stream classes carry the name of their
/// runtime family there; every other tag is the module's name.
pub fn native_parent_holder(tag: &str) -> &str {
    match tag {
        "node_stream" => "stream",
        "readable_stream" | "writable_stream" | "transform_stream" => "stream/web",
        module => module,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebStreamBase {
    Readable,
    Writable,
    Transform,
}

impl Class {
    pub fn web_stream_base(&self) -> Option<WebStreamBase> {
        match self.native_extends.as_ref()?.0.as_str() {
            "readable_stream" => Some(WebStreamBase::Readable),
            "writable_stream" => Some(WebStreamBase::Writable),
            "transform_stream" => Some(WebStreamBase::Transform),
            _ => None,
        }
    }

    /// The class has heritage and no constructor of its own: it runs the
    /// default derived constructor `constructor(...a) { super(...a) }`, and
    /// its field initializers are the registered `<class>_default_fields`
    /// body. A `new` of such a class may be constructed through the class
    /// value as written (`new` of a specialization constructs the class it
    /// was specialized from; codegen `super_constructor::new`).
    pub fn is_default_derived(&self) -> bool {
        self.constructor.is_none()
            && (self.extends_name.is_some()
                || self.extends_expr.is_some()
                || self.extends.is_some()
                || self.native_extends.is_some())
    }

    /// Accessor `f` of `getters` / `setters` is `static`: an own property of
    /// the class constructor, not of its prototype (`static_accessor_fn_ids`).
    pub fn is_static_accessor(&self, f: &Function) -> bool {
        self.static_accessor_fn_ids.contains(&f.id)
    }

    /// The getters on the prototype: `getters` less the static ones. An
    /// instance's [[Get]] / [[Set]] meets these; a static accessor is a key
    /// of the class object, another object (15.7.14 step 27-28).
    pub fn proto_getters(&self) -> impl Iterator<Item = &(String, Function)> {
        self.getters
            .iter()
            .filter(|(_, f)| !self.is_static_accessor(f))
    }

    /// The setters on the prototype (`proto_getters`).
    pub fn proto_setters(&self) -> impl Iterator<Item = &(String, Function)> {
        self.setters
            .iter()
            .filter(|(_, f)| !self.is_static_accessor(f))
    }

    /// Some member's key is evaluated by ClassDefinitionEvaluation: the one
    /// question "does this class have keys the compiler cannot name". A member
    /// keyed by a known symbol is an ordinary member and does not count.
    pub fn has_evaluated_members(&self) -> bool {
        self.computed_members
            .iter()
            .any(ClassComputedMember::is_evaluated)
    }

    /// Some instance getter or setter has an evaluated key: the only member
    /// that can intercept a `this.x` read or store by a name the compiler
    /// does not see (an evaluated-key method is a writable data property, so
    /// an own field shadows it and an add over it defines an own property).
    pub fn has_evaluated_accessor(&self) -> bool {
        self.computed_members.iter().any(|m| {
            m.is_evaluated() && !m.is_static && !matches!(m.kind, ClassComputedMemberKind::Method)
        })
    }

    /// The class `__perry_declared_keys(k1, k2, ...)` births: an object with
    /// a null prototype whose keys are exactly the declared ones, each absent
    /// until stored (`ClassFieldOrigin::Declared`). It has no constructor and
    /// no members, so a birth runs no code.
    pub fn is_declared_keys_record(&self) -> bool {
        (self.name.starts_with(DECLARED_KEYS_CLASS_PREFIX)
            || self.name.starts_with(DECLARED_KEYS_OBJECT_CLASS_PREFIX))
            && self.constructor.is_none()
            && self.extends.is_none()
            && self.extends_name.is_none()
            && self.extends_expr.is_none()
            && self.native_extends.is_none()
            && self.methods.is_empty()
            && self.getters.is_empty()
            && self.setters.is_empty()
            && self.static_fields.is_empty()
            && self.static_methods.is_empty()
            && self.computed_members.is_empty()
            && self.decorators.is_empty()
            && self.fields.iter().all(|f| {
                f.origin == ClassFieldOrigin::Declared
                    && f.init.is_none()
                    && f.key_expr.is_none()
                    && !f.is_private
                    && f.decorators.is_empty()
            })
    }

    /// A declared-keys record born with a null prototype (otherwise
    /// `%Object.prototype%`).
    pub fn declared_keys_null_proto(&self) -> bool {
        self.is_declared_keys_record() && !self.name.starts_with(DECLARED_KEYS_OBJECT_CLASS_PREFIX)
    }

    /// The own keys of a literal class ([`Class::is_literal_shape`]) when each
    /// has a fixed slot at its place in the literal ([`literal_layout_key`],
    /// no key twice), else `None`. The compiler's layout of such a literal and
    /// the whole-program facts about it both follow this one rule.
    pub fn literal_layout_keys(&self) -> Option<Vec<&str>> {
        let mut keys: Vec<&str> = Vec::with_capacity(self.fields.len());
        let mut seen = std::collections::HashSet::with_capacity(self.fields.len());
        for field in &self.fields {
            if !literal_layout_key(&field.name) || !seen.insert(field.name.as_str()) {
                return None;
            }
            keys.push(&field.name);
        }
        Some(keys)
    }

    /// The shape-only class synthesized for a closed object literal. Check the
    /// complete constructor rather than trusting its name: data materialization
    /// may bypass this body only when it does exactly these positional stores.
    pub fn is_literal_shape(&self) -> bool {
        if !self.name.starts_with("__AnonShape_")
            || self.extends.is_some()
            || self.extends_name.is_some()
            || self.extends_expr.is_some()
            || self.native_extends.is_some()
            || !self.methods.is_empty()
            || !self.getters.is_empty()
            || !self.setters.is_empty()
            || !self.static_fields.is_empty()
            || !self.static_methods.is_empty()
            || !self.computed_members.is_empty()
            || !self.decorators.is_empty()
            || self.alloc_width_hint != 0
        {
            return false;
        }
        let Some(ctor) = &self.constructor else {
            return false;
        };
        ctor.is_strict
            && !ctor.is_async
            && !ctor.is_generator
            && ctor.captures.is_empty()
            && ctor.decorators.is_empty()
            && ctor.params.len() == self.fields.len()
            && ctor.body.len() == self.fields.len()
            && self
                .fields
                .iter()
                .zip(&ctor.params)
                .zip(&ctor.body)
                .all(|((field, param), stmt)| {
                    field.init.is_none()
                        && field.key_expr.is_none()
                        && !field.is_private
                        && field.decorators.is_empty()
                        && param.default.is_none()
                        && !param.is_rest
                        && param.arguments_object.is_none()
                        && param.decorators.is_empty()
                        && matches!(stmt,
                            Stmt::Expr(Expr::PropertySet { object, property, value, .. })
                            if matches!(object.as_ref(), Expr::This)
                                && property == &field.name
                                && matches!(value.as_ref(), Expr::LocalGet(id) if *id == param.id)
                        )
                })
    }

    /// True for the metadata-only stub `compile_module` synthesizes for a class
    /// IMPORTED from another module (`perry-codegen/src/codegen/mod.rs`, "Build
    /// a stub Class with the minimum fields the codegen needs").
    ///
    /// A stub is a NAME TABLE, not a class: it carries member names so the
    /// importing module can resolve dispatch symbols, and carries no bodies, no
    /// field initializers and no constructor. Everything a construction
    /// actually *does* — field initializers, private-field adds, the private
    /// brand — is baked into the defining module's standalone
    /// `<prefix>__<class>_constructor` instead (`codegen/method.rs`,
    /// `is_constructor_method`), precisely because the stub has none of it.
    ///
    /// `id == 0` is the marker: the driver hands out class ids from 1
    /// (`run_pipeline.rs`: "Start at 1, 0 is reserved for \"no parent\"") and
    /// every local class takes its id from `LoweringContext::fresh_class`, so
    /// the stub built at `codegen/mod.rs` ("id: 0, // imported — no local
    /// ClassId") is the only `Class` in a module's class table with id 0.
    pub fn is_imported_stub(&self) -> bool {
        self.id == 0
    }

    /// Whether construction installs any instance-private element.
    pub fn has_private_instance_elements(&self) -> bool {
        self.fields.iter().any(|field| field.is_private)
            || self
                .methods
                .iter()
                .any(|method| method.name.starts_with('#'))
            || self.getters.iter().any(|(name, _)| name.starts_with('#'))
            || self.setters.iter().any(|(name, _)| name.starts_with('#'))
    }

    /// Whether construction installs the shared brand used by private
    /// instance methods and accessors. Private fields carry their own
    /// presence and duplicate-initialization check.
    pub fn has_private_instance_brand(&self) -> bool {
        self.methods
            .iter()
            .any(|method| method.name.starts_with('#'))
            || self.getters.iter().any(|(name, _)| name.starts_with('#'))
            || self.setters.iter().any(|(name, _)| name.starts_with('#'))
    }

    /// Whether evaluating this class creates any private names whose brands
    /// must be distinct from every other evaluation of the same HIR template.
    pub fn has_private_elements(&self) -> bool {
        self.has_private_instance_elements()
            || self.static_fields.iter().any(|field| field.is_private)
            || self
                .static_methods
                .iter()
                .any(|method| method.name.starts_with('#'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassComputedMemberKind {
    Method,
    Getter,
    Setter,
}

#[derive(Debug, Clone)]
pub struct ClassComputedMember {
    pub key_expr: Expr,
    pub function: Function,
    pub is_static: bool,
    pub kind: ClassComputedMemberKind,
    /// Zero-based position in the source ClassBody. Computed field and member
    /// names share this ordering during ClassDefinitionEvaluation.
    pub source_order: usize,
    /// This entry registers a plain-named ClassBody member in source order
    /// (it follows an evaluated computed key), keyed by its own name
    /// (`key_expr` is that name). The member is still its declaration: a
    /// static method's own function object runs the declaration's body.
    pub names_declaration: bool,
}

impl ClassComputedMember {
    /// The member's key when it is known at compile time ([`Expr::known_symbol`]).
    /// The key expression IS the key's identity, so a known member is named
    /// by it exactly as a string member is named by its text. String and
    /// number literal keys never reach here: the lowering names those members.
    pub fn known_symbol(&self) -> Option<Cow<'_, str>> {
        self.key_expr.known_symbol()
    }

    /// The key is evaluated by ClassDefinitionEvaluation (not known here).
    pub fn is_evaluated(&self) -> bool {
        self.known_symbol().is_none()
    }

    /// The name of the ClassBody static method this entry registers in
    /// source order (`names_declaration`): that declaration (the class's
    /// `static_methods` entry) is the method, with its one body and one
    /// `JsFunctionInfo`.
    pub fn declared_static_method(&self) -> Option<&str> {
        match (&self.key_expr, self.kind) {
            (Expr::String(name), ClassComputedMemberKind::Method)
                if self.names_declaration && self.is_static =>
            {
                Some(name.as_str())
            }
            _ => None,
        }
    }
}

/// A class field
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassFieldOrigin {
    Definition,
    ConstructorStore,
    /// A key the compiler knows exactly but whose presence is dynamic: a
    /// family key that holds the hole, and so is absent, until a store adds
    /// it. Never written at birth, never a constructor argument, and not
    /// limited by the late-key budget. Only [`Class::is_declared_keys_record`]
    /// classes carry it.
    Declared,
    /// A compiler capture field, synthesized by `synthesize_class_captures`.
    /// It is defined at birth like [`ClassFieldOrigin::Definition`] (see
    /// [`ClassFieldOrigin::is_definition`]); this origin is the one place that
    /// says "compiler capture field": no reader looks at the name.
    Capture,
    /// In an imported class's stub only: a private or computed-key field of
    /// the class, at its place among the named ones. It says that
    /// construction makes an entry there; the defining module's constructor
    /// makes it, never the importer.
    ImportedEntry,
}

impl ClassFieldOrigin {
    /// The field defines its property at birth (a source definition or a
    /// compiler capture field).
    pub fn is_definition(self) -> bool {
        matches!(
            self,
            ClassFieldOrigin::Definition | ClassFieldOrigin::Capture
        )
    }

    /// The field is a compiler capture field.
    pub fn is_capture(self) -> bool {
        matches!(self, ClassFieldOrigin::Capture)
    }

    /// The field defines no property at birth (a reservation the
    /// constructor or a later store fills).
    pub fn is_reservation(self) -> bool {
        matches!(
            self,
            ClassFieldOrigin::ConstructorStore | ClassFieldOrigin::Declared
        )
    }
}

#[derive(Debug, Clone)]
pub struct ClassField {
    /// Reservation facts never define a property before its constructor store.
    pub origin: ClassFieldOrigin,
    pub name: String,
    /// When `Some`, this field's key is the lowered expression evaluated once
    /// during ClassDefinitionEvaluation (e.g. `[Symbol.for("k")]` or
    /// `[Parent.Symbol.X]`). `name` identifies the hidden class slot holding
    /// the resolved PropertyKey; construction reuses that stored key.
    pub key_expr: Option<Expr>,
    pub ty: Type,
    pub init: Option<Expr>,
    pub is_private: bool,
    pub is_readonly: bool,
    /// Legacy TypeScript decorators applied to this property.
    pub decorators: Vec<Decorator>,
    /// Source offset of the field's declaration (0: built by the compiler
    /// with no source member).
    pub byte_offset: u32,
}

impl ClassField {
    /// Can this field's computed key be a string? Then it can define any
    /// named member; a key known to be a symbol never does.
    pub fn may_define_any_name(&self) -> bool {
        self.key_expr
            .as_ref()
            .is_some_and(|key| key.known_symbol().is_none())
    }
}

/// A global variable
#[derive(Debug, Clone)]
pub struct Global {
    pub id: GlobalId,
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub init: Option<Expr>,
}

/// A decorator applied to a method or class
#[derive(Debug, Clone)]
pub struct Decorator {
    /// The decorator function name (e.g., "log" for @log)
    pub name: String,
    /// Arguments if this is a decorator factory call (e.g., @log("prefix") -> args = ["prefix"])
    pub args: Vec<Expr>,
    /// True for decorator factories (`@dec(...)`), false for bare decorators (`@dec`).
    pub is_factory: bool,
    /// True for `@Reflect.metadata(key, value)`, which Perry lowers directly.
    pub is_reflect_metadata: bool,
    /// Source byte offset (`span.lo.0`) of the `@decorator` construct.
    pub byte_offset: u32,
}

/// A function definition
#[derive(Debug, Clone)]
pub struct Function {
    pub id: FuncId,
    /// Source byte offset (`span.lo.0`) of the function construct (the
    /// declaration, method, accessor or function expression); a synthesized
    /// function takes the offset of the construct it is made for. Excluded
    /// from stable-hashing, like `Expr::Call::byte_offset`.
    pub byte_offset: u32,
    pub name: String,
    /// Generic type parameters (e.g., T, K in function<T, K>)
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: Type,
    pub body: Vec<Stmt>,
    pub is_async: bool,
    pub is_generator: bool,
    pub is_strict: bool,
    /// Every reference to this function is the callee of a `new` expression
    /// (see `lower/pre_scan/construct_only.rs`): its sloppy `this` is always a
    /// fresh object, never the global object. False when not proven.
    pub construct_only: bool,
    pub is_exported: bool,
    /// Captured variables (for closures)
    pub captures: Vec<LocalId>,
    /// Decorators applied to this function/method
    pub decorators: Vec<Decorator>,
    /// Issue #256: true if this function was originally a plain async function
    /// that the async_to_generator pre-pass rewrote into a generator. The
    /// generator state-machine transform reads this flag and wraps the
    /// resulting iterator in an async-step driver so the function returns
    /// a Promise that respects spec microtask ordering.
    pub was_plain_async: bool,
    /// True if `perry_transform::unroll_static_loops` expanded any
    /// static-trip-count `for` loops in this function's body. Codegen
    /// reads this flag to decide whether to skip the manual `<4 x i32>`
    /// channel-vector reduction (which fights LLVM's freedom to choose
    /// vectorization shape across the unrolled body — the canonical
    /// case is image_convolution's 5×5 blur kernel where post-unroll
    /// `KERNEL[ky+2][kx+2]` constant-folds to integer literals and
    /// LLVM picks a better mul-by-shift shape than the pre-committed
    /// vector form). Default `false`. Pre-existing functions with no
    /// unrollable loops keep the manual SIMD path active for their
    /// (still-vectorizable) bodies.
    pub was_unrolled: bool,
}

/// A function parameter
#[derive(Debug, Clone)]
pub struct ArgumentsObjectMeta {
    /// Whether the containing function body is strict.
    pub strict: bool,
    /// Whether the containing function has a simple parameter list.
    pub simple_parameters: bool,
    /// Sloppy mapped arguments bind numeric indices to these parameter locals.
    pub mapped_parameter_ids: Vec<(u32, LocalId)>,
    /// Whether `arguments.callee` is the restricted throwing accessor.
    pub restricted_callee: bool,
}

/// Name prefixes of the hidden binding a destructuring parameter (`[a, b]`,
/// `{ a }`) is lowered to; the pattern itself becomes extraction statements
/// of the body. One definition for the producer (`get_pat_name`) and
/// [`Param::is_pattern`].
pub const ARRAY_PATTERN_PARAM_PREFIX: &str = "__arr_destruct_";
pub const OBJECT_PATTERN_PARAM_PREFIX: &str = "__obj_destruct_";

/// A function parameter
#[derive(Debug, Clone)]
pub struct Param {
    pub id: LocalId,
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
    /// Legacy TypeScript decorators applied to this parameter.
    pub decorators: Vec<Decorator>,
    /// True if this is a rest parameter (...args)
    pub is_rest: bool,
    /// True for `x?: T`. TypeScript erases the marker, so the `undefined` in
    /// `default` is no initializer of the source and does not end `length`.
    pub optional: bool,
    /// Metadata for the hidden raw-arguments binding used to materialize the
    /// ECMAScript `arguments` object in the callee prologue.
    pub arguments_object: Option<ArgumentsObjectMeta>,
    /// Source byte offset of the parameter's own span (its pattern, default
    /// and rest marker). Excluded from stable-hashing, like `Function::byte_offset`.
    pub byte_offset: u32,
}

impl Param {
    /// Whether this is the hidden binding of a destructuring parameter
    /// rather than a plain identifier parameter.
    pub fn is_pattern(&self) -> bool {
        self.name.starts_with(ARRAY_PATTERN_PARAM_PREFIX)
            || self.name.starts_with(OBJECT_PATTERN_PARAM_PREFIX)
    }
}

/// A function's `length` (ECMA-262 ExpectedArgumentCount): its parameters
/// before the first one with an initializer or the rest. The `arguments`
/// binding and a class's capture parameters are not parameters of the source.
pub fn expected_argument_count(params: &[Param]) -> u32 {
    params
        .iter()
        .take_while(|p| {
            (p.default.is_none() || p.optional)
                && !p.is_rest
                && p.arguments_object.is_none()
                && !crate::cap_fields::is_cap_field_name(&p.name)
        })
        .count() as u32
}

/// Longest key a static layout names. A longer literal is an atom too, but its
/// key has no fixed slot.
pub const ATOM_MAX_BYTES: usize = 64;

/// Whether a static layout can name `key`.
pub fn key_is_atom(key: &str) -> bool {
    !key.is_empty() && key.len() <= ATOM_MAX_BYTES
}

/// Whether an object literal's data key may have a fixed slot. A literal with
/// any other birth key has no compiler-owned layout: a delete on it moves the
/// later keys down, so no fact may claim a slot that outlives a delete. Every
/// name an own data property can have is treated alike (`constructor` too: it
/// is an ordinary own key of a literal); `__proto__` is no data key of the
/// literal syntax.
pub fn literal_layout_key(key: &str) -> bool {
    key_is_atom(key) && key != "__proto__"
}
