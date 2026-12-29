//! `LoweringContext` struct definition.
//!
//! Extracted from `lower/mod.rs` so the entry-point file stays under the
//! 2,000-LOC soft cap. The `impl LoweringContext { ... }` blocks live in
//! `lower/context.rs` (this file holds *only* the struct shape). All
//! field visibility stays `pub(crate)`; downstream code keeps reaching
//! the struct via `crate::lower::LoweringContext`.

use crate::types::{FuncId, GlobalId, LocalId, Type, TypeParam};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ClassAccessorNames;
use crate::ir::*;

/// Binding names whose class registration was created by the binding's own
/// class-expression initializer (see `LoweringContext::inferred_class_bindings`).
///
/// The name set alone cannot tell two same-named bindings apart. When a second
/// class expression infers an already-claimed name (the #5592 `__anon_dup_`
/// arm: `function a() { const K = class {…} }` next to `function b() { const
/// K = class {…} }`), `new K()` inside `b` resolved `K` to `a`'s class and
/// appended `a`'s capture ids, so `b`'s constructor ran against another
/// function's locals (#10489). Such CONTESTED names resolve per binding local:
/// a declaration records which class its local holds, and an unrecorded local
/// constructs its runtime value.
#[derive(Debug, Default)]
pub(crate) struct InferredClassBindings {
    names: HashSet<String>,
    contested: HashSet<String>,
    by_local: HashMap<LocalId, String>,
}

impl InferredClassBindings {
    pub(crate) fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub(crate) fn insert(&mut self, name: String) -> bool {
        self.names.insert(name)
    }

    pub(crate) fn remove(&mut self, name: &str) -> bool {
        self.names.remove(name)
    }

    /// Forget the class previously held by this particular lexical binding.
    pub(crate) fn remove_binding(&mut self, local: LocalId) {
        self.by_local.remove(&local);
    }

    /// A second class expression claimed `name` under a disambiguated key.
    pub(crate) fn mark_contested(&mut self, name: &str) {
        self.contested.insert(name.to_string());
    }

    /// The declaration of binding `local` evaluated the class registered as
    /// `class_key`.
    pub(crate) fn record_binding(&mut self, local: LocalId, class_key: String) {
        self.by_local.insert(local, class_key);
    }

    /// The registration key of the class the declaration of `local` evaluated.
    pub(crate) fn recorded_class(&self, local: LocalId) -> Option<&str> {
        self.by_local.get(&local).map(String::as_str)
    }

    /// The registration key of the class the in-scope local `local` (a binding
    /// named `name`) provably holds, or `None` when it must be treated as an
    /// arbitrary runtime value.
    pub(crate) fn class_key_for(&self, local: LocalId, name: &str) -> Option<&str> {
        if let Some(key) = self.recorded_class(local) {
            return Some(key);
        }
        (self.names.contains(name) && !self.contested.contains(name))
            .then(|| self.names.get(name).map(String::as_str))
            .flatten()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WithEnvFrame {
    pub(crate) local_id: LocalId,
    pub(crate) local_mark: usize,
}

/// Kind of a private class element, for the read/write legality checks that
/// `obj.#name` access performs (in addition to the brand check). The numeric
/// values are the wire codes passed to the `js_private_guard` runtime helper —
/// keep them in sync with `crates/perry-runtime/src/object/field_get_set.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrivKind {
    Field = 0,
    Method = 1,
    Get = 2,
    Set = 3,
    GetSet = 4,
}

/// One private element declared by a class: its kind and whether it is static.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PrivMember {
    pub(crate) kind: PrivKind,
    pub(crate) is_static: bool,
}

/// Private-name scope for one class body. `members` is keyed by the
/// `#name` string (with the leading `#`).
#[derive(Debug, Clone)]
pub(crate) struct PrivateScope {
    pub(crate) class_name: String,
    /// The declaring class's unique HIR id. Carried alongside `class_name`
    /// because the name alone is ambiguous: minified bundles reuse class names,
    /// and codegen's `class_ids` name→id map is last-writer-wins, so resolving a
    /// private member's declaring class by name can bind to the wrong same-named
    /// class and make the runtime brand check reject a legal `this.#x` access.
    pub(crate) class_id: u32,
    pub(crate) members: HashMap<String, PrivMember>,
}

/// A `function Mixin(B) { return class [Name] extends B { … } }` recorded by
/// `pre_scan_mixin_functions`, so a `const M = Mixin(Base)` call site can
/// synthesize a real class extending the concrete base.
#[derive(Debug, Clone)]
pub(crate) struct MixinFn {
    /// The returned class EXPRESSION's own name, if it has one (`return class
    /// Named extends B {}`). `None` for the anonymous form, whose `.name` is
    /// the empty string per spec — a directly-returned class expression gets
    /// no NamedEvaluation from the call site's binding.
    pub(crate) class_expr_name: Option<String>,
    /// The returned class's AST, copied verbatim; the call site rewrites its
    /// `extends` clause to the concrete base.
    pub(crate) class_ast: Box<swc_ecma_ast::Class>,
}

pub struct LoweringContext {
    /// Labels and source spans of the for-of loops currently being lowered.
    pub iterator_loop_labels: Vec<(u32, String)>,
    /// Enclosing break/continue targets of the statement being lowered; see
    /// `jump_targets.rs` (#12663).
    pub(crate) jump_frames: Vec<super::jump_targets::JumpFrame>,
    /// Counter for the synthetic labels of `jump_frames`.
    pub(crate) next_jump_label: u32,
    /// Counter for generating unique local IDs
    pub(crate) next_local_id: LocalId,
    /// User-visible declaration spans keyed by the `LocalId` allocated during
    /// lowering. Synthetic compiler locals intentionally have no entry.
    pub(crate) local_source_spans: HashMap<LocalId, LocalSourceSpan>,
    /// Bindings lowered out of a multi-declarator classic `for` head and into
    /// its loop-scoped prelude. Copied to `Module` for capture analysis.
    pub(crate) classic_for_lexical_bindings: HashSet<LocalId>,
    /// Counter for generating unique global IDs
    // #854: initialized in `new` but not yet read by the lowerer (globals are
    // allocated through a different path today). Kept for the ID-counter set.
    #[allow(dead_code)]
    pub(crate) next_global_id: GlobalId,
    /// Counter for generating unique function IDs
    pub(crate) next_func_id: FuncId,
    /// The program's class numbering, for this module's classes
    pub(crate) class_ids: crate::ModuleClassIds,
    /// Counter for generating unique enum IDs
    pub(crate) next_enum_id: EnumId,
    /// Counter for generating unique interface IDs
    pub(crate) next_interface_id: InterfaceId,
    /// Counter for generating unique type alias IDs
    pub(crate) next_type_alias_id: TypeAliasId,
    /// Deterministic per-module salt for tagged-template call-site cache keys.
    pub(crate) tagged_template_site_salt: u64,
    /// Counter for generating unique tagged-template call-site IDs.
    pub(crate) next_tagged_template_site_id: u32,
    /// Current scope's local variables: name -> (id, type), with an O(1)
    /// name→position index for innermost-binding resolution (#5267).
    pub(crate) locals: crate::lower::Locals,
    /// LocalIds that represent immutable bindings (`const`, imports, and
    /// other lexical bindings that must throw when assigned).
    pub(crate) immutable_locals: HashSet<LocalId>,
    /// Parameters that nothing in their function can rebind after entry
    /// (`lower::unrebound_params`). A read of one yields the value of any
    /// earlier read. Ids are unique per lowering, so the set is never pruned.
    pub(crate) unrebound_params: HashSet<LocalId>,
    /// Global variables: name -> (id, type)
    // #854: initialized in `new` but currently unread (globals tracked
    // elsewhere). Retained alongside `next_global_id` for the global table.
    pub(crate) globals: Vec<(String, GlobalId, Type)>,
    /// Functions: name -> id
    pub(crate) functions: Vec<(String, FuncId)>,
    /// Function parameter defaults: func_id -> (defaults, param_local_ids)
    /// Per-function param-default info used by the call-site padding pass:
    /// `(func_id, [Option<default> per param], [LocalId per param], Option<rest_param_index>, has_synthetic_arguments)`.
    /// The rest-param index (if any) is the position of `...rest`; the padding
    /// loop must stop before it because rest params get bundled at runtime
    /// from trailing positional args, not filled with `undefined`. Missing
    /// fixed params are padded with `undefined`; the callee body applies
    /// default expressions inside the function boundary.
    /// `has_synthetic_arguments` is true when the trailing rest param was
    /// inserted by `append_synthetic_arguments_param` because the body
    /// references the magic `arguments` identifier — in that case the call
    /// site must NOT pad missing fixed-param slots with `undefined`, because
    /// the codegen synth-args bundle path uses `args.len()` to size the
    /// runtime `arguments` array. Padding inflates `arguments.length` to
    /// the declared fixed-param count regardless of how many args the
    /// caller actually passed (issue #1069).
    pub(crate) func_defaults: Vec<(FuncId, Vec<Option<Expr>>, Vec<LocalId>, Option<usize>, bool)>,
    /// Classes: name -> id
    pub(crate) classes: Vec<(String, ClassId)>,
    /// Static members of classes: class_name -> (static_field_names, static_method_names)
    pub(crate) class_statics: Vec<(String, Vec<String>, Vec<String>)>,
    /// Instance field names per class: class_name -> list of DECLARED field names (from
    /// ClassProp and parameter properties, NOT inferred from constructor body `this.x = ...`).
    /// Used by the "infer fields from ctor body" pass to skip fields inherited from parents,
    /// avoiding the creation of shadow fields that cause later index shift bugs after
    /// inheritance resolution in codegen.
    pub(crate) class_field_names: HashMap<String, Vec<String>>,
    /// Issue #665 (sixth pass): per-class set of getter and setter property names.
    /// Used by the "infer fields from ctor body `this.x = ...`" pass to avoid
    /// mis-categorising a setter assignment as an own data field — the
    /// rate-limiter-flexible `set points(v)` / `this.points = opts.points`
    /// shape, where the bare-`this` field-detection block in
    /// `lower_class_decl` would otherwise allocate an `Object.keys`-visible
    /// `points` slot that shadows the inherited getter at runtime.
    /// Populated alongside `register_class_field_names`; looked up via
    /// `lookup_class_accessor_names` and walked across the parent chain when
    /// processing a subclass's ctor body.
    pub(crate) class_accessor_names: HashMap<String, ClassAccessorNames>,
    /// Issue #10487: own+inherited instance METHOD names per class (mirrors
    /// `class_accessor_names`). Used by the "infer fields from ctor body
    /// `this.x = ...`" pass to avoid mis-categorising an assignment that
    /// overrides an INHERITED method (`this.close = () => …` where `close`
    /// is declared on a parent class) as a new own data field — that
    /// allocated an inline slot shadowing the inherited method from the
    /// moment `super()` returns, so `this.close` read `undefined` until the
    /// assignment ran (undici MockPool/MockClient's `this.close.bind(this)`
    /// threw "Bind must be called on a function" for the same reason).
    /// Own-class methods were already excluded (#665-adjacent zod fix);
    /// this extends the exclusion across the `extends` chain.
    pub(crate) class_method_names: HashMap<String, Vec<String>>,
    /// Issue #562: class name → `(module, class)` tuple from
    /// `native_extends`. Populated when lowering each class, consumed by
    /// `destructuring.rs` to register `let x = new SubclassOfStream()`
    /// locals under the parent stream module so subsequent
    /// `x.pipeTo(...)` / `x.getWriter()` etc. dispatch through the
    /// streams arms in `lower_call.rs`.
    pub(crate) class_native_extends: Vec<(String, String, String)>,
    /// Issue #302 (v0.5.388): instance field types per class so the
    /// for-of arm can detect `for (const [k, v] of this.someMap)` —
    /// the iterable is an `ast::Expr::Member { obj: This, prop: "someMap" }`,
    /// not an `ast::Expr::Ident`, so the existing `lookup_local_type`
    /// path doesn't apply. Parallel to `class_field_names` but stores
    /// `(field_name, declared_type)` pairs. Populated by
    /// `register_class_field_types` next to `register_class_field_names`.
    pub(crate) class_field_types: HashMap<String, Vec<(String, Type)>>,
    /// Field types of classes other modules declare (the second module walk's
    /// program-wide map, shared, never copied). A class this module registers
    /// in `class_field_types` / `class_field_names` wins over it.
    pub(crate) imported_class_fields: Option<crate::ImportedClassFields>,
    /// Accessor names of classes other modules declare, shared like
    /// `imported_class_fields`; `class_accessor_names` wins over it.
    pub(crate) imported_class_accessors: Option<crate::ImportedClassAccessors>,
    pub(crate) asked_classes: crate::class_accessors::AskedClasses,
    /// Enums: name -> (id, members with values)
    pub(crate) enums: Vec<(String, EnumId, Vec<(String, EnumValue)>)>,
    /// Enums declared inside a FUNCTION BODY, awaiting attachment to the
    /// module. `lower_body_stmt` has no `&mut Module`, but codegen resolves
    /// `Expr::EnumMember` against `Module::enums` — so body-local enums are
    /// parked here and drained in `lower_module_full` once every function has
    /// been lowered. Registration in `enums` above is what makes the *name*
    /// resolve; this is what makes it survive to codegen.
    pub(crate) pending_body_enums: Vec<Enum>,
    /// Interfaces: name -> id
    pub(crate) interfaces: Vec<(String, InterfaceId)>,
    /// Type aliases: name -> (id, type_params, aliased_type)
    pub(crate) type_aliases: Vec<(String, TypeAliasId, Vec<TypeParam>, Type)>,
    /// Type names imported from `perry/native`: local name -> the canonical
    /// compiler marker (`u32` -> `PerryU32`, `pod` -> `PerryPod`, ...).
    ///
    /// Native modules do not have source HIR declarations, so type-only
    /// imports are otherwise erased before type extraction. Keeping this
    /// small alias table lets the public module spellings reuse the existing
    /// native-representation and POD pipeline without teaching every
    /// downstream pass a second vocabulary.
    pub(crate) native_profile_type_aliases: HashMap<String, String>,
    /// Issue #179 typed-parse: interface name → field names in AST
    /// source order. Populated alongside `interfaces` during
    /// `lower_interface_decl`. `ObjectType::properties` is a HashMap
    /// that loses source order; this side table preserves it so
    /// `JSON.parse<Item[]>` codegen can emit a shape hint whose order
    /// matches typical `JSON.stringify` output (source order ≈
    /// insertion order ≈ what we see on the wire). Lost order would
    /// still be correct, just not fast-path friendly.
    pub(crate) interface_source_keys: std::collections::HashMap<String, Vec<String>>,
    /// Issue #179 typed-parse: interface name → resolved `ObjectType`.
    /// `resolve_typed_parse_ty` uses this so `JSON.parse<Item[]>`
    /// lowers to `Array<Object{fields}>` instead of `Array<Named("Item")>`.
    /// Without this, codegen sees only `Named` and can't extract the
    /// shape, so the specialized parse path never fires.
    pub(crate) interface_object_types: std::collections::HashMap<String, crate::types::ObjectType>,
    /// Imported functions: local_name -> original_name (the exported name in the source module)
    pub(crate) imported_functions: Vec<(String, String)>,
    /// Built-in named imports: local_name -> (module_name, exported_name).
    /// Kept separate from `imported_functions`, whose identity mapping is part
    /// of cross-module codegen symbol disambiguation.
    pub(crate) builtin_named_imports: Vec<(String, String, String)>,
    /// Native module imports: local_name -> (module_name, method_name)
    /// For namespace imports (import * as x), method_name is None
    /// For named imports (import { v4 as uuid }), method_name is Some("v4")
    pub(crate) native_modules: Vec<(String, String, Option<String>)>,
    /// Source binding of object-valued named imports; call dispatch can use a
    /// submodule alias while value reads must preserve the original export.
    pub(crate) native_import_value_origins: std::collections::HashMap<String, (String, String)>,
    /// #10623: `const { Key } = require("<resolvable native module>")`
    /// destructured bindings, keyed by the LOCAL binding name -> the
    /// destructured export KEY (identity for the common unaliased case).
    /// Recorded unconditionally, even inside a CJS-wrapped module where
    /// `register_destructured_stream_ctors` deliberately skips the full
    /// `native_modules` alias registration (#8342: the wrapper's synthetic
    /// `require(...)` returns a real runtime value there, so the static
    /// native-namespace fast path is not safe to use for ordinary property
    /// reads/calls). Class-heritage resolution (`class_decl.rs`) is a
    /// narrower consumer: it only needs "was this identifier bound FROM a
    /// require() of a real native module", to avoid treating `class X
    /// extends AsyncResource {}` as user-shadowed merely because the CJS
    /// wrapper makes every top-level `const` a genuine local. Not itself a
    /// module/value resolution table — do not use it for anything requiring
    /// runtime-accurate native-module semantics.
    pub(crate) require_destructured_native_locals: HashMap<String, String>,
    /// R-CLASS-REF-NEW: the import source of a compiled CommonJS module's
    /// static edge record (`import { __perry_cjs_record as __perry_cjs_rec_N }
    /// from S`, keyed by `__perry_cjs_rec_N`) and of a default import from a
    /// JS module (keyed by its local): what the `require` syntax of a wrapped
    /// module names. Lowering state only; no fact reads it.
    pub(crate) cjs_import_sources: HashMap<String, String>,
    /// R-CLASS-REF-NEW: a const bound from a static require edge: `const { K:
    /// x } = __perry_require_static_N()` gives `x -> (S, Some(K))`, `const ns
    /// = __perry_require_static_N()` gives `ns -> (S, None)`.
    pub(crate) cjs_required_locals: HashMap<LocalId, (String, Option<String>)>,
    /// Built-in module aliases from require(): local_name -> module_name (e.g., "myFs" -> "fs")
    pub(crate) builtin_module_aliases: Vec<(String, String)>,
    /// Stack of type parameter scopes (for nested generics)
    pub(crate) type_param_scopes: Vec<HashSet<String>>,
    /// Stack of type parameter CONSTRAINTS, paired with `type_param_scopes`.
    /// `type_param_constraints[i]` maps type-parameter name → its declared
    /// upper-bound constraint (`<T extends string>` → `String`). Used to
    /// resolve a `Named(T)`/`TypeVar(T)` reference to the *runtime* type
    /// the value must satisfy, so callers and the body see e.g.
    /// `Type::String` instead of `Type::Named("T")`.
    ///
    /// Why this matters at lowering (not codegen): perry monomorphizes
    /// `FuncRef`-targeted generic calls (issue #321 scaffolding) but does
    /// NOT monomorphize closures/arrow functions and does NOT monomorphize
    /// generic functions reached through a function-typed local. The
    /// emitted body of such a function therefore lowers `self[0]` (for
    /// `<T extends string>(self: T)`) with no string-typing on `self`,
    /// and codegen falls through to `js_object_get_index_polymorphic`
    /// which reads a `StringHeader*` as `ArrayHeader*` and returns the
    /// header bytes as a subnormal f64 — surfacing as the `1.5E-323oo`
    /// pattern in effect's `Str.capitalize`/`Capitalize<T>` utilities.
    /// Resolving the constraint at the `TsTypeRef` site for `T` makes the
    /// param type `String` everywhere downstream, so the IndexGet/Member
    /// fast paths fire.
    pub(crate) type_param_constraints: Vec<HashMap<String, Type>>,
    /// Native class instances: local_name -> (module_name, class_name)
    /// Tracks variables that hold instances of native module classes (e.g., EventEmitter)
    pub(crate) native_instances: Vec<(String, String, String)>,
    /// True while lowering code governed by ECMAScript strict mode.
    pub(crate) current_strict: bool,
    /// #1483: type-only perry/ui widget import aliases — local_name ->
    /// canonical widget name. `import { type Canvas as CanvasType }` records
    /// `CanvasType -> Canvas` so a `canvas: CanvasType` parameter can be
    /// tagged as a perry/ui native instance (handle-based method dispatch),
    /// exactly like a `canvas: Canvas` param or a `const canvas = Canvas(...)`
    /// local. Type-only native specifiers are otherwise dropped at import.
    pub(crate) ui_widget_type_aliases: HashMap<String, String>,
    /// A named import from a node-core module whose name is not a *value* export
    /// of that module, or a name a bundled shim's manifest lacks.
    ///
    /// The overwhelmingly common cause is a TYPE name in a mixed import:
    /// `import { createCipheriv, BinaryLike } from "crypto"` — `BinaryLike` is a
    /// TS type, not a runtime export. tsc, esbuild, and Bun all erase such a
    /// specifier (it is never referenced in a value position); only Node's
    /// non-type-directed `--experimental-strip-types` rejects it, and it demands
    /// an explicit `import type`. Rejecting it at import time made every such
    /// file fail to compile.
    ///
    /// So the specifier is neither bound nor rejected here — it is recorded, and
    /// the error is raised from `lower_ident_expr` if (and only if) the local is
    /// actually referenced as a VALUE. Type annotations are erased before
    /// expression lowering, so reaching that point proves a genuine bad import
    /// (`import { nope } from "crypto"; nope()`), which still gets the original
    /// `U006` diagnostic and still diverges-from-Node-safely.
    pub(crate) deferred_unknown_native_imports: HashMap<String, DeferredNamedImport>,
    /// Current class being lowered (for arrow function `this` capture)
    pub(crate) current_class: Option<String>,
    /// Function-scope depth at which `current_class`'s lexical inner binding
    /// was introduced. A method parameter/local at a greater depth shadows the
    /// class's own name; an outer local at the same or a shallower depth does
    /// not. Kept alongside `current_class_inner_name` so `new C()` can apply
    /// JavaScript's nearest-binding rule while a class body is lowered.
    pub(crate) current_class_scope_depth: Option<usize>,
    /// Source-level inner name of the class currently being lowered — the
    /// binding visible *inside* the class body (`class C {...}` -> `C`,
    /// `const K = class Named {...}` -> `Named`). Unlike `current_class`
    /// (which for a class expression may be a synthetic dedup key), this is
    /// the identifier the user writes. Assigning to it inside the body is a
    /// `const`-binding violation and must throw a TypeError.
    pub(crate) current_class_inner_name: Option<String>,
    /// Set by a class-EXPRESSION caller to the source ident of the class
    /// about to be lowered, so `lower_class_from_ast` can record the inner
    /// binding name (the synthetic dedup key it receives is not the
    /// user-visible name). Consumed (taken) at the start of lowering.
    pub(crate) pending_class_inner_name: Option<String>,
    /// Inner-name bindings of the classes lexically enclosing the class being
    /// lowered, outermost first: (inner name, class key, scope depth). A
    /// nested class's heritage and body still see an enclosing class's own
    /// name, exactly like any other binding of that enclosing class scope.
    pub(crate) enclosing_class_inner_names: Vec<(String, String, Option<usize>)>,
    /// A class, or a function by its id -> the classes whose bodies it is written
    /// in: see `class_tdz::apply_local`.
    pub(crate) class_bodies: HashMap<String, Vec<String>>,
    /// Active lexical self-bindings for named class expressions that can be
    /// evaluated more than once. The source name is deliberately separate
    /// from the compiler-private local so the binding remains visible only
    /// while lowering that ClassBody, while nested classes can still capture
    /// an outer class expression's evaluated value.
    pub(crate) class_expr_self_bindings: Vec<(String, usize, LocalId)>,
    /// #11157: set by the function-body class-DECLARATION arm right before it
    /// calls `lower_class_decl`, and consumed there. When the declaration is
    /// already known to take the per-evaluation `ClassExprFresh` path (dynamic
    /// heritage or private elements), `lower_class_decl` then registers a
    /// `class_expr_self_bindings` entry for the class name — exactly what a
    /// named class expression gets — so the members' own references to the
    /// class resolve to this evaluation instead of the shared template.
    pub(crate) class_decl_self_binding_wanted: bool,
    /// #11157: the compiler-private self-binding local `lower_class_decl`
    /// registered for the declaration it just lowered (see above), handed
    /// back to the declaration arm so it can become the `ClassExprFresh`
    /// evaluation owner.
    pub(crate) class_decl_self_binding: Option<LocalId>,
    /// Declarations whose source-name local holds the current class value,
    /// whether by per-evaluation creation or reassignment.
    pub(crate) per_evaluation_class_decls: HashSet<String>,
    /// #11759 (c′): locals that hold an evaluation of a class declaration
    /// whose later evaluations are fresh (the declaration's binding and its
    /// members' self-binding) → (template, its declared static field names).
    /// `new C()` and `C.<static>` through such a local test whether it holds
    /// the first evaluation and then take the static form.
    pub(crate) shared_first_class_bindings: HashMap<LocalId, (String, Vec<String>)>,
    /// #11759 (c′): declarations whose parent is a shared-first declaration of
    /// the same body, resolved statically to its template → the parent's
    /// binding (`ClassExprFresh::evaluated_parent`).
    pub(crate) evaluated_parent_bindings: HashMap<String, LocalId>,
    /// #11759 (c′): template → the declaration's own binding, for a
    /// shared-first declaration. The template-keyed capture snapshot
    /// (`RegisterClassCaptures`, read when the shared class is constructed by
    /// value) belongs to the first evaluation only; later evaluations carry
    /// their own capture arrays.
    pub(crate) shared_first_decl_locals: HashMap<String, LocalId>,
    /// #11142: the active `class_expr_self_bindings` entries that belong to
    /// per-evaluation class DECLARATIONS. `new C()` and `x instanceof C` in
    /// such a body construct and test against the evaluation too.
    pub(crate) class_decl_self_binding_ids: Vec<LocalId>,
    /// True while lowering a static class member body.
    pub(crate) current_class_member_is_static: bool,
    /// Lexical stack of private-name scopes — one entry per enclosing class
    /// body, innermost last. Each access of `obj.#name` resolves `#name` to
    /// the nearest enclosing class that DECLARES it, yielding the declaring
    /// class (for the brand check) and the member kind (for the
    /// read-on-setter-only / write-on-method etc. TypeError checks). This is
    /// kept on the context (not derived from `current_class`) so it survives
    /// nested plain-function / arrow lowering — a private name referenced from
    /// an inner function still lexically resolves to its declaring class.
    pub(crate) private_scopes: Vec<PrivateScope>,
    /// Home-object local for object-literal methods while their bodies are
    /// lowered. Used to preserve `super` in object methods.
    pub(crate) object_super_home_stack: Vec<LocalId>,
    /// The bindings of enclosing methods that hold the evaluation of their
    /// class, for the private names a nested class reads, each with the length
    /// of `private_scopes` in that method.
    pub(crate) private_brand_stack: Vec<(LocalId, usize)>,
    /// Extern function types: name -> (param_types, return_type)
    /// Stores type information for declare function statements (FFI)
    pub(crate) extern_func_types: Vec<(String, Vec<Type>, Type)>,
    /// Real absolute source file path. Compile-time I/O and diagnostics use
    /// this; values baked into the program use [`Self::baked_source_path`].
    pub(crate) source_file_path: String,
    /// #6812 (w16): span.lo of empty object literals whose builder width the
    /// pre-lowering scan proved (`builder_fold::empty_builder_width_hints`)
    /// → final width. Consumed by `lower_object`'s empty-literal branch to
    /// set `Class::alloc_width_hint` on the per-site anon-shape class.
    pub(crate) empty_site_width_hints: std::collections::HashMap<u32, u32>,
    /// Variables that hold closures or other values needing cross-module export globals
    /// (arrow functions, object literals, call expressions, arrays, new expressions)
    // #854: initialized in `new` but not yet read on this lowering path.
    #[allow(dead_code)]
    pub(crate) exportable_object_vars: HashSet<String>,
    /// Functions created during expression lowering (e.g., object literal methods)
    /// These are flushed to the module after the enclosing statement is lowered.
    pub(crate) pending_functions: Vec<Function>,
    /// Issue #2076: display-name overrides keyed by FuncId. Populated for
    /// named function expressions (own ident) and object-literal methods
    /// (static property key); flushed into `Module.closure_display_names`
    /// alongside `pending_functions`.
    pub(crate) closure_display_names: HashMap<FuncId, String>,
    /// #5592: class `.name` overrides keyed by ClassId. Populated when a
    /// class expression's HIR registration key is uniquified away from its
    /// JS name (two anonymous class expressions on the same binding); flushed
    /// into `Module.class_display_names`. See that field's docs.
    pub(crate) class_display_names: HashMap<ClassId, String>,
    /// Per-generator count of leading parameter-prologue statements (default
    /// guards + destructuring binding stmts) prepended to the body. Flushed
    /// into `Module.gen_param_prologue_len`; the generator transform uses it to
    /// run param binding synchronously at call time. See that field's docs.
    pub(crate) gen_param_prologue_len: HashMap<FuncId, usize>,
    /// Test262 assignment name inference: when lowering `lhs = rhs`, a bare
    /// identifier lhs can provide the `NamedEvaluation` name for an anonymous
    /// function/class rhs. This slot is set only while lowering that rhs.
    /// The function or class it names takes it, so nothing inside is named.
    pub(crate) assignment_inferred_name: Option<String>,
    /// The class about to be lowered is a destructuring or parameter default.
    /// It takes the target's name, but the target may hold another value, so
    /// the name must not resolve to this class. The class takes the flag.
    pub(crate) class_is_default: bool,
    /// The NamedEvaluation name of the value an expression-bodied arrow
    /// returns: set by a lowering that wraps a named position in an arrow.
    pub(crate) arrow_result_name: Option<String>,
    /// Binding names whose class registration was created BY the binding's
    /// own class-expression init (`const E2 = class extends Event {}` — the
    /// anonymous expression claimed the inferred binding name as its
    /// registration key, and `var K = class Inner {}` registers under the
    /// bind name too). At a `new <name>()` site, such a name's local provably
    /// holds that same class, so the static construct path (with its exact
    /// builtin-parent handling) is correct; any OTHER in-scope local shadows
    /// whatever same-named class exists and must construct dynamically. Names
    /// claimed by more than one class expression resolve by binding identity
    /// instead (see [`InferredClassBindings::class_key_for`]).
    pub(crate) inferred_class_bindings: InferredClassBindings,
    /// #11134: registration keys of function-body class EXPRESSIONS that lower
    /// to `ClassExprFresh`. Each evaluation owns its own `.prototype` object, so
    /// `C.prototype.m = v` must be an ordinary write to THAT object, never a
    /// `RegisterPrototypeMethod` into the template-keyed side table (which
    /// every evaluation of the template shares).
    pub(crate) fresh_evaluation_classes: HashSet<String>,
    /// #4101: original source text keyed by FuncId, captured by slicing the
    /// module source against each function's AST span at lowering time.
    /// Flushed into `Module.closure_source_text` alongside `pending_functions`.
    pub(crate) non_constructor_funcs: std::collections::HashSet<FuncId>,
    pub(crate) native_source_module: String,
    pub(crate) native_function_kinds: HashMap<FuncId, u32>,
    pub(crate) native_function_sources: HashMap<FuncId, crate::ir::NativeFunctionSource>,
    pub(crate) closure_source_text: HashMap<FuncId, crate::ir::FunctionSourceMetadata>,
    /// #9413: original source text keyed by ClassId, captured by slicing the
    /// module source against each class's AST span at lowering time. Flushed
    /// into `Module.class_source_text`. See that field's docs.
    pub(crate) class_source_text: HashMap<ClassId, crate::ir::SourceText>,
    /// Functions that return native module instances: func_name -> (module_name, class_name)
    /// Tracks user-defined functions whose return type annotation is a native module type
    /// (e.g., initializePool(): mysql.Pool -> ("mysql2/promise", "Pool"))
    pub(crate) func_return_native_instances: Vec<(String, String, String)>,
    /// Classes created during expression lowering (e.g., class expressions in `new (class extends X {})()`)
    /// These are flushed to the module after the enclosing statement is lowered.
    pub(crate) pending_classes: Vec<Class>,
    /// Function return types: func_name -> return_type
    /// Tracks return types of user-defined functions for call-site type inference
    pub(crate) func_return_types: Vec<(String, Type)>,
    /// Resolved types from external type checker (TypeScript): byte_position -> Type
    /// Populated before lowering when --type-check is enabled
    pub resolved_types: Option<std::collections::HashMap<u32, Type>>,
    /// Module-level variable names pre-registered in the forward-declaration pass.
    /// Used to avoid duplicate define_local calls when the actual declaration is lowered.
    pub(crate) pre_registered_module_vars: HashSet<String>,
    /// Module-level enums bound to their runtime object (`enum_value_binding`):
    /// a later declaration of the same name merges into that local.
    pub(crate) enum_object_locals: HashMap<String, LocalId>,
    /// Every local that is an enum's own binding, which tells it from a
    /// parameter or local of the same name (`LoweringContext::enum_in_scope`).
    pub(crate) enum_locals: HashSet<LocalId>,
    /// Implicit enum-member lexical scope and the start of nested local bindings.
    pub(crate) enum_initializer_scope: Option<(String, usize)>,
    /// Subset of `pre_registered_module_vars` that came from syntactic `var`
    /// declarations. Sloppy assignments before a later `var` need an early
    /// backing slot; `let`/`const` should not use that path.
    pub(crate) pre_registered_module_var_decls: HashSet<String>,
    /// Persistent names introduced by Script-level `var` declarations.
    /// Unlike `pre_registered_module_var_decls`, entries are not consumed when
    /// the declaration is lowered: constant global eval needs to know that an
    /// eval `var` reuses an existing non-configurable global binding rather
    /// than creating a fresh configurable one (#5903).
    pub(crate) script_var_decl_names: HashSet<String>,
    /// LocalIds that are defined at module top level (outside any function or
    /// block). Closure `captures` referencing these IDs are filtered out at
    /// lowering time because codegen loads module-level bindings from their
    /// global data slot inside the closure body — passing them via the
    /// capture-slot would race with self-referential `const f = () => f(...)`
    /// and double-book state shared between sibling closures.
    pub(crate) module_level_ids: HashSet<LocalId>,
    /// Sloppy assignments to unresolvable identifiers create properties on
    /// the global object. We model the subset Perry can compile by minting a
    /// module-level LocalId plus a synthetic top-level `var` slot after module
    /// lowering, so closures and later top-level reads share storage.
    pub(crate) sloppy_implicit_globals: Vec<(String, LocalId)>,
    pub(crate) sloppy_implicit_global_ids: HashSet<LocalId>,
    /// Current function/closure nesting depth (`enter_scope` bumps this,
    /// `exit_scope` decrements). 0 == still at module top level.
    pub(crate) scope_depth: usize,
    /// Stack of local-vector marks for active function/closure/catch scopes.
    /// Function-body var prebinding uses the top mark to distinguish
    /// parameters/current-scope locals from outer captures with the same name.
    pub(crate) scope_local_marks: Vec<usize>,
    /// #wall5: per-scope marks into `module_shadow_stack`, pushed in
    /// `enter_scope` and popped in `exit_scope` to restore native-module
    /// shadowing when a scope that re-bound a module name exits.
    pub(crate) scope_module_shadow_marks: Vec<usize>,
    /// Block scope nesting counter (for bare `{}`, `if`, loops, try/finally).
    /// A local only counts as module-level when both `scope_depth == 0` and
    /// `inside_block_scope == 0`; `const captured = i` inside a top-level for
    /// loop must still be per-iteration box, not a shared global slot.
    pub(crate) inside_block_scope: usize,
    /// A part of a module-level loop that no block scope covers is being
    /// lowered: the condition of a `while`, a `do` loop.
    pub(crate) in_module_loop: bool,
    /// The names each namespace's blocks export, by qualified namespace name
    /// (`Outer.Inner`). A block reaches another block's exports as
    /// properties of the shared namespace object.
    pub(crate) namespace_exports: HashMap<String, BTreeSet<String>>,
    /// The locals that bind a namespace object of their own (not a class,
    /// function or enum the namespace merges into).
    pub(crate) namespace_locals: HashSet<LocalId>,
    /// Module-level native instances that survive scope exits.
    /// Used for variables assigned from native calls inside functions (e.g., `mongoClient = await MongoClient.connect(uri)`).
    ///
    /// NAME-keyed and module-wide, so it is no longer authoritative for the
    /// bare-assignment form: see `local_id_native_instances`, which supersedes
    /// it whenever the assignment target resolves to a binding (#9847). This
    /// stays the fallback for a target that resolves to no local at all.
    pub(crate) module_native_instances: Vec<(String, String, String)>,
    /// #9847: the RESOLVED bindings that hold a native instance produced by a
    /// bare assignment (`O = cp.spawn(...)`), so "this binding is a
    /// `child_process` handle" stops meaning "something in this module spells
    /// it this way".
    ///
    /// `module_native_instances` alone tagged the NAME for the whole module and
    /// was never truncated, so one `O = cp.spawn(...)` in a bundled helper made
    /// every other `O` in a 13 MB single-module bundle a
    /// `child_process::Instance` — including a `for (let {segment: O} of …)`
    /// binding holding a grapheme string, whose `O.codePointAt(0)` then lowered
    /// as `NativeMethodCall{module:"child_process", class_name:Some("Instance")}`
    /// and only worked because native-instance dispatch falls through to a
    /// generic path on a string receiver. Same defect class as #7775's
    /// `proxy_locals` → `proxy_local_ids`, and keyed the same way: a different
    /// binding has a different `LocalId`, so a stale entry can never be reached
    /// through a homonym, and no scope-exit truncation is needed.
    pub(crate) local_id_native_instances: HashMap<LocalId, (String, String)>,
    /// Whether this module uses fetch() — requires perry-stdlib
    pub(crate) uses_fetch: bool,
    /// Issue #76 — set when any `WebAssembly.*` HIR variant is lowered.
    pub(crate) uses_webassembly: bool,
    /// `@tool` methods lowered so far (perry/tools).
    pub(crate) tools: Vec<ToolDecl>,
    /// #4950: local binding name of a default import from the npm `react`
    /// package (`import React from 'react'`). When set, JSX lowers to
    /// `<local>.createElement(type, props)` so REACT controls when function
    /// components run (the reconciler installs the hooks dispatcher first).
    /// Perry's native `js_jsx` adapter calls function components EAGERLY
    /// (SSR-to-HTML semantics, hono-style) — under a real React renderer
    /// (ink, react-three-fiber, …) that ran `<Text>`'s `useContext` outside
    /// any render and threw React's "Invalid hook call" / null-dispatcher
    /// TypeError.
    pub(crate) react_default_import_local: Option<String>,
    /// #1723 — one-shot flag set by an enclosing `ns[dynamicKey].staticMember`
    /// access to tell the *immediately-nested* computed-member lowering to skip
    /// the #503 dynamic-stdlib-dispatch refusal. The dynamic index there only
    /// selects a stdlib SUB-namespace (e.g. `path.win32` / `path.posix`) and the
    /// actual member is a source-visible static name, so it is auditable — not
    /// the `ns[runtimeVar]()` obfuscation #503 targets. The guard consumes
    /// (clears) it on read so a dynamic key *inside the index* (`ns[fs[evil]]`)
    /// is still refused.
    pub(crate) suppress_stdlib_dispatch_guard_once: bool,
    /// #3896: set while lowering the *callee* of a call expression. A namespace
    /// read of an absent Node-core member (`ns.foo`) is an ordinary property
    /// miss → `undefined` (matching Node), but `ns.foo()` must still reject via
    /// the #463 gate. The expr_member read-gate consults this flag to relax only
    /// value reads, not call callees. Captured-and-cleared at the top of
    /// `lower_member_inner` so it scopes to the immediate callee member only.
    pub(crate) lowering_call_callee: bool,
    /// Compatibility escape hatch for legacy member/global lowering. Bare
    /// unresolvable identifiers throw ReferenceError, but member receivers are
    /// still allowed to use the existing GlobalGet sentinel path.
    pub(crate) unresolved_ident_as_global: bool,
    /// #6726 — one-shot flag set when `lower_new` re-dispatches a
    /// `new globalThis.<Builtin>(...)` through a synthesized bare-identifier
    /// `new <Builtin>(...)`. `globalThis.Set` refers UNAMBIGUOUSLY to the
    /// intrinsic, so the recursive call must construct the built-in even when a
    /// lexical `class Set {}` / `const Set = …` shadows the bare name. Consumed
    /// (cleared) at the top of `lower_new` so it scopes to that single
    /// re-dispatched callee and never leaks into argument lowering.
    pub(crate) global_intrinsic_new_once: bool,
    /// The right-hand side of the destructuring assignment whose value is used
    /// that is being lowered. Its statement form reads a parameter instead
    /// (`expr_assign::assignment_iife`), and takes this to name the source.
    pub(crate) used_assignment_source: Option<crate::destructuring::AssignmentSource>,
    /// Active `with` object environment records. Each frame points at the
    /// synthetic local that stores the object value and the locals length when
    /// the frame was entered, so declarations inside the block/function can
    /// continue to lexically shadow the object environment.
    pub(crate) with_env_stack: Vec<WithEnvFrame>,
    /// One entry per function body being lowered: its dynamic eval scope
    /// object and the locals mark of its own bindings, or `(LocalId::MAX, _)`
    /// when it has none (`lower::dynamic_eval`).
    pub(crate) dynamic_eval_scopes: Vec<(LocalId, usize)>,
    /// Set by arrow lowering for its block body: an arrow shares the
    /// enclosing function's variable scope.
    pub(crate) lowering_arrow_body: bool,
    pub(crate) var_hoisted_ids: HashSet<LocalId>,
    /// Bindings that a closure in a parameter list reads: a `var` of the body
    /// with the same name does not share them.
    pub(crate) closure_read_params: HashSet<LocalId>,
    /// LocalIds of lexical let/const bindings that are forward-referenced
    /// (read before their declaration, directly or via a closure) in the
    /// current function/module body. These get a TDZ-seeded box via
    /// Stmt::PreallocateTdzBoxes so a read-before-declaration throws a spec
    /// ReferenceError. A subset of var_hoisted_ids restricted to lexical
    /// (non-var) bindings. Populated by pre_register_forward_captured_lets
    /// and drained when the body's prealloc set is assembled.
    pub(crate) tdz_forward_ids: HashSet<LocalId>,
    /// The ones a `switch` case declares and a later case names: code of the
    /// same function can run without the declaration having run.
    pub(crate) switch_case_tdz_ids: HashSet<LocalId>,
    /// Offsets of the declared identifiers `block::early_reach` found, and the
    /// `tdz_forward_ids` they belong to: a closure can store into one of these
    /// before its declaration runs.
    pub(crate) early_reached_decls: HashSet<u32>,
    pub(crate) early_store_ids: HashSet<LocalId>,
    /// #11826: ids of the module-level `let`/`const` bindings (pre-registered
    /// before the main pass). `module_tdz` gives them their dead zone.
    pub(crate) module_lexical_ids: HashSet<LocalId>,
    /// #11826: for each class a top-level statement defined directly, the
    /// `module.init` length when that statement began. A class absent here
    /// (one defined inside a function body or expression) counts as defined
    /// at the start.
    pub(crate) class_def_positions: HashMap<String, usize>,
    /// The visible placeholders of `lower::dead_zone`.
    pub(crate) dead_bindings: Vec<super::dead_zone::DeadBinding>,
    /// What each active `enter_scope` hid; `None` for a scope that runs in
    /// place.
    pub(crate) dead_binding_saves: Vec<Option<Vec<super::dead_zone::DeadBinding>>>,
    /// The next `enter_scope` is for code that runs where it stands (a catch
    /// clause, a synthesized immediately called arrow), so it keeps the
    /// placeholders visible.
    pub(crate) next_scope_runs_in_place: bool,
    /// Names bound by an enclosing `catch (e)` parameter that is currently in
    /// scope (a stack, innermost last). Annex B B.3.4: a `var e = init;` whose
    /// name collides with a live catch parameter assigns to that *catch
    /// parameter* binding, not the function-scoped hoisted `var` — so the outer
    /// `var e` keeps its pre-catch value (test262 `annexB/language/statements/
    /// try/catch-redeclared-var-statement`). `lower_var_decl_with_destructuring`
    /// consults this to target the shadowing catch binding via `lookup_local`
    /// instead of reusing the hoisted id. Pushed/popped around the catch body.
    pub(crate) catch_param_scopes: Vec<HashSet<String>>,
    /// Annex B B.3.3 (#5297): for the function/program scope currently being
    /// lowered, maps each name declared by a *block-nested* `function f(){}`
    /// (legacy sloppy-mode block-level function declaration) to the enclosing-
    /// scope `var`-style binding it must also write at its declaration point.
    /// `lower_nested_fn_decl` consults this (only when `inside_block_scope > 0`
    /// and the enclosing scope is sloppy) to keep the block-local binding
    /// independent of the hoisted outer `var`, then assigns the closure into the
    /// outer slot. Saved/restored across nested function bodies.
    pub(crate) annexb_block_fn_var_ids: HashMap<String, LocalId>,
    /// Annex B (#5297): names of ALL block-nested function declarations in the
    /// scope currently being lowered (superset of `annexb_block_fn_var_ids`
    /// keys — includes those whose legacy `var` is suppressed by a parameter or
    /// lexical conflict). Every block-level function declaration is block-scoped,
    /// so `lower_nested_fn_decl` gives one a fresh block-local instead of
    /// reusing an enclosing same-named binding (e.g. a parameter). Saved/restored
    /// across nested function bodies alongside `annexb_block_fn_var_ids`.
    pub(crate) annexb_block_fn_names_all: HashSet<String>,
    /// Block-entry function bindings, keyed by declaration span and name.
    /// Scoped by the block hoisting pass; declaration lowering reuses these
    /// identities so earlier reads and Annex B's later outer copy agree.
    pub(crate) block_fn_decl_bindings: HashMap<(u32, String), LocalId>,
    /// #4973: top-of-function-body `let`/`const` Ident bindings pre-registered
    /// by the function-body hoist pass so hoisted sibling FUNCTIONS that
    /// reference them before their lexical position bind the (boxed) local
    /// instead of falling through to a global read (the classic Node test
    /// shape: `function t() { server.close(); }` … `const server = …`).
    /// Keyed by the declarator-ident span (`span.lo.0`) so ONLY the exact
    /// declarator reuses the id at its Let site — a shadowing `const` in an
    /// inner block still lowers a fresh binding.
    pub(crate) lexical_forward_decls: HashMap<u32, LocalId>,
    /// Ids in `lexical_forward_decls` that were pre-registered for a NESTED
    /// block scope (not the function-body top level) by
    /// `pre_register_forward_captured_lets`. These are lexical bindings, so
    /// unlike top-level pre-registrations they must NOT be name-visible for
    /// the whole body: `lower_block_stmt_scoped` / the switch-case lowering re-bind
    /// them into `ctx.locals` exactly when their block scope is entered, and
    /// `pop_block_scope` drops them at block exit (overriding the
    /// `var_hoisted_ids` keep that would otherwise leak them into the
    /// enclosing scope). Without this, a same-named `let` in a sibling block
    /// was skipped (deduped by name) and any post-block reference of the name
    /// resolved to the block's box instead of the outer binding.
    /// Their TDZ cells are also allocated at block entry, rather than function
    /// entry, to preserve per-entry binding identity and the TDZ in loops.
    pub(crate) nested_forward_scope_ids: HashSet<LocalId>,
    /// The class bindings `forward_class_bindings` pre-registered whose
    /// declaration has not been lowered yet (`take_forward_class_binding`
    /// removes one), each with the function that owns it (`current_fn_scope`
    /// when it was registered) and its source name. A class member lowered in
    /// that function while the binding is pending cannot capture it (the
    /// binding is in its dead zone, and a class snapshots its captures);
    /// `with_pending_forward_class_bindings_hidden` takes these out of name
    /// resolution for the member's lowering.
    pub(crate) pending_forward_class_bindings: HashMap<LocalId, (u32, String)>,
    /// Identity of the function or closure whose body is being lowered. 0 is
    /// the module top level. `enter_scope` gives every function-like scope a
    /// fresh id and `exit_scope` restores the enclosing one; a catch clause
    /// (`enter_catch_scope`) is a scope of the function it sits in, so it
    /// keeps that function's id although it bumps `scope_depth`.
    pub(crate) current_fn_scope: u32,
    /// The next id `enter_scope` hands out.
    pub(crate) next_fn_scope: u32,
    /// The enclosing `current_fn_scope` of every active `enter_scope`.
    pub(crate) fn_scope_saves: Vec<u32>,
    /// Shadow index: function name -> index in `functions` Vec (last entry for shadowing)
    pub(crate) functions_index: HashMap<String, usize>,
    /// Shadow index: class name -> index in `classes` Vec
    pub(crate) classes_index: HashMap<String, usize>,
    /// Shadow index: local import name -> index in `imported_functions` Vec
    pub(crate) imported_functions_index: HashMap<String, usize>,
    /// Shadow index: local alias name -> index in `builtin_module_aliases` Vec
    pub(crate) builtin_module_aliases_index: HashMap<String, usize>,
    /// Perf index for `native_instances` (which is scope-stack-like: pushed on
    /// scope entry, truncated on scope exit). Maps name -> STACK of indices into
    /// the `native_instances` Vec, innermost (last) on top. `lookup_native_instance`
    /// reads the top index for O(1) last-match-wins resolution (mirrors the old
    /// reverse scan's shadowing); on `truncate(mark)` every index >= mark is
    /// popped off each name's stack (and empty stacks removed), so an inner
    /// binding stops shadowing the moment its scope pops. See
    /// `register_native_instance` / `truncate_native_instances`.
    pub(crate) native_instances_index: HashMap<String, Vec<usize>>,
    /// Perf index for `module_native_instances` (module-level, push-only, never
    /// truncated). Scanned in reverse (last-match-wins) by
    /// `lookup_native_instance`'s fallback arm, so the index stores the LAST
    /// pushed index per name (overwritten on every push). O(1) lookup.
    pub(crate) module_native_instances_index: HashMap<String, usize>,
    /// Perf index for `func_return_native_instances` (push-only, never
    /// truncated). The old lookup scanned FORWARD (first-match-wins), so the
    /// index keeps the FIRST pushed index per name (`entry().or_insert`).
    pub(crate) func_return_native_instances_index: HashMap<String, usize>,
    /// Param names a pre-scan registered as native instances for the callback
    /// it is ABOUT to lower (e.g. the `res` of a request handler tagged
    /// `("http","ServerResponse")`). The callback's own param
    /// binding then calls `shadow_native_instance_if_present(param)` to tombstone
    /// stale leaked native tags — but here the tag is the FRESH, intended one,
    /// so that shadow would wrongly erase it (the dead-channel bug). One-shot per name: `shadow_native_instance_if_present` consumes the
    /// entry and skips the tombstone exactly once.
    ///
    /// Each entry is anchored to the CALLBACK's param `scope_depth` (one below
    /// the caller scope the pre-scan runs in); the consume matches at exactly
    /// that depth and `exit_scope` drops entries deeper than the surviving depth.
    /// So a protection whose expected consumer never fires (an unusual callback
    /// shape, or a binding path that doesn't route through
    /// `shadow_native_instance_if_present`) is cleared when the callback scope
    /// exits and cannot leak into the caller scope to wrongly skip a later,
    /// unrelated same-named binding's tombstone.
    pub(crate) prescan_protected_native_params: std::collections::HashMap<String, usize>,
    /// Perf index for `native_modules` (push-only, never truncated). The old
    /// `lookup_native_module` scanned FORWARD (first-match-wins), so the index
    /// keeps the FIRST pushed index per name (`entry().or_insert`).
    pub(crate) native_modules_index: HashMap<String, usize>,
    /// #wall5: scope-stack of native-module names currently SHADOWED by a local
    /// binding (param / `const`) of the same name. `lookup_native_module`
    /// returns `None` for shadowed names so a local `url`/`util`/etc. resolves
    /// as a value, not the node module. Pushed at param/var-decl sites, truncated
    /// at scope exit (parallel to `native_instances` scoping).
    pub(crate) module_shadow_stack: Vec<String>,
    /// Perf index for `class_statics` (push-only, never truncated). The old
    /// `has_static_method`/`has_static_field` scanned FORWARD (first-match-wins),
    /// so the index keeps the FIRST pushed index per class name.
    pub(crate) class_statics_index: HashMap<String, usize>,
    /// Local names bound to a `path` sub-namespace (`const w = path.win32`).
    /// Maps the local name -> (root identifier name, sub "win32"|"posix").
    /// Resolution of the root identifier to the `path` module is deferred to
    /// call-lowering time because imports aren't registered yet during the
    /// pre-scan that populates this; see `try_path_subnamespace`. #1750.
    pub(crate) subns_path_aliases: HashMap<String, (String, String)>,
    /// Local names whose value is a `WeakRef` instance (so `x.deref()` routes to
    /// `Expr::WeakRefDeref`). Pragmatic tracking — populated when lowering
    /// `let/const x = new WeakRef(...)`. Cleared on scope exit.
    pub(crate) weakref_locals: HashSet<String>,
    /// Local names whose value is a `FinalizationRegistry` instance (so
    /// `x.register(...)` / `x.unregister(...)` route to the dedicated HIR variants).
    pub(crate) finreg_locals: HashSet<String>,
    /// Local names bound by a wildcard namespace import (`import * as X from
    /// "mod"`). These are module namespaces, NOT classes — so `X.member(args)`
    /// must resolve+call the namespace member, never lower to a
    /// `StaticMethodCall`. The uppercase-imported-identifier class heuristic in
    /// `expr_call::static_and_instance` consults this set to skip namespaces
    /// (an uppercase `import * as Effect` would otherwise be mistaken for a
    /// class and the member call would return the function uncalled). Named /
    /// default imports of actual classes (`import { MongoClient }`) are NOT in
    /// this set and keep the static-method path.
    pub(crate) namespace_import_locals: HashSet<String>,
    /// Locals of `import * as ns` from a native module: their members are ESM
    /// export cells, which a write to the module's default object leaves as is.
    pub(crate) native_namespace_imports: HashSet<String>,
    /// Local names a source-module import binds as types only (`import type
    /// { X }`, `import { type X }`). They bind no value, so
    /// `lookup_imported_func` does not answer for them; code that asks what a
    /// receiver's annotation names must consult this set too.
    pub(crate) type_only_import_names: HashSet<String>,
    /// Names whose `export default` exports a type (`type_only_names::find`).
    pub(crate) type_only_names: HashSet<String>,
    /// Names of the module that are only namespaces of types
    /// (`type_only_names::find`): an export of one exports nothing.
    pub(crate) type_only_namespaces: HashSet<String>,
    /// Local names the module's `import` declarations bind to a value, native
    /// modules included; see `LoweringContext::import_is_shadowed`.
    pub(crate) import_declaration_names: HashSet<String>,
    /// #5432: locals initialized from a member-call `.fetch(...)` — the
    /// Fetch-API / WinterCG convention every server framework exposes (Hono
    /// `app.fetch`, itty-router, Cloudflare Workers handlers) returns a native
    /// fetch `Response` whose `.headers` is a Headers handle. This set is
    /// consulted ONLY by the `is_fetch_headers` guard in
    /// `array_only_methods.rs` so `res.headers.forEach(cb)` /
    /// `res.headers.entries()` bail the static array-method fold and route
    /// through the Headers FFI instead of dispatching `js_array_forEach` on a
    /// handle id (a SIGSEGV). It deliberately does NOT use
    /// `register_native_instance`, which would hijack EVERY method/property
    /// access on the local (e.g. a Bookshelf/Backbone `repo.fetch()` returning
    /// a real array would then mis-route `.map`/`.forEach`). The narrow scope —
    /// only `<name>.headers.<method>()` is affected — keeps the false-positive
    /// surface to nil.
    pub(crate) fetch_call_response_locals: HashSet<String>,
    /// Maps a namespace-import local (`import * as z from "src"`) to its source
    /// module. Used so a later bare `export { z }` re-export of that local routes
    /// to `Export::NamespaceReExport` (equivalent to `export * as z from "src"`)
    /// rather than `Export::Named`, which would resolve `z` to a bare function
    /// symbol in the importer and drop every namespace member. Closes the zod
    /// `import { z }` breakage (zod's index does `import * as z; export { z }`).
    pub(crate) namespace_import_sources: std::collections::HashMap<String, String>,
    /// Names bound to a `function*` somewhere in the module: a hint that a call
    /// may return a generator. Another binding of the same name may be any
    /// function, so a use must hold for every return value.
    pub(crate) generator_func_names: HashSet<String>,
    /// The `function*` declarations, `true` for an `async` one. A call of such
    /// a `FuncRef` does return a generator.
    pub(crate) generator_func_ids: HashMap<FuncId, bool>,
    /// Names of nested `function*` declarations that can be read before their
    /// own position: by an EARLIER sibling statement in the same enclosing
    /// function/IIFE body, or by another (hoisted) function declaration of it
    /// wherever that one stands. Such a generator cannot use the top-level-Function
    /// hoist path — its `FuncRef` name binding is only registered while lowering
    /// its own declaration, too late for the earlier reference, which would fall
    /// through to a `globalThis` read (`ReferenceError: <name> is not defined`).
    /// Populated by the Phase-1 pre-pass in `lower_fn_body_block_stmt` /
    /// `lower_fn_expr_anon`; consumed in `lower_body_stmt`'s FnDecl arm to route
    /// the generator through the closure path instead.
    pub(crate) nested_generator_forward_referenced: HashSet<String>,
    /// Classes that define `*[Symbol.iterator]()`. Maps class name →
    /// `FuncId` of the synthesized top-level generator function that
    /// takes `this` as its first parameter. Consumed by `for...of` to
    /// dispatch through the iterator protocol via a direct FuncRef call.
    pub(crate) iterator_func_for_class: std::collections::HashMap<String, crate::types::FuncId>,
    /// Bare NAMES the module-wide pre-scan saw bound to `new Proxy(...)`.
    /// Scope-blind by construction, so this is no longer authoritative — it is
    /// the fallback arm of `LoweringContext::is_proxy_local`, consulted only for
    /// a receiver that resolves to no local at all. See `proxy_local_ids`.
    pub(crate) proxy_locals: HashSet<String>,
    /// #7775: the RESOLVED bindings that actually hold a proxy. Recorded when a
    /// declarator's lowered initializer is `Expr::ProxyNew` (and for the
    /// `Proxy.revocable` destructuring form), so "this binding is a proxy" stops
    /// meaning "something in this file spells it this way".
    ///
    /// `proxy_locals` alone rewrote property reads/writes and `in` checks to
    /// proxy operations on any receiver sharing the spelling, in any function.
    /// `js_proxy_get` on a non-proxy answers `undefined`, so the wrong answer
    /// was silent — a plain `const a = { v: 42 }; a.v` read `undefined` merely
    /// because some never-called function elsewhere also named a proxy `a`.
    pub(crate) proxy_local_ids: HashSet<LocalId>,
    /// Locals whose initializer is `new Map(..)`, with the `Map` type it
    /// names. No type of the local (see `for_head::new_map_type`): only a
    /// loop, which asks the value itself, reads it.
    pub(crate) new_map_locals: HashMap<LocalId, Type>,
    /// The same for instance fields, by class and field name.
    pub(crate) new_map_fields: HashMap<(String, String), Type>,
    /// The head bindings of the loops over a typed `Map` or `Set`, with the
    /// type its annotation gives each, and the locals that hold the items
    /// (`collection_items`).
    pub(crate) collection_items: BTreeMap<LocalId, Type>,
    /// #809: locals whose initializer is an object literal or
    /// `Object.create(...)` — i.e. provably a plain object, never a Date.
    /// Consulted by `static_receiver_class` so `obj.toJSON()` /
    /// `obj.toString()` / `obj.valueOf()` etc. don't get rewritten to the
    /// Date intrinsics (which would read the object pointer's bits as a
    /// timestamp and print `1970-01-01T00:00:00.000Z`).
    pub(crate) plain_object_locals: HashSet<String>,
    pub(crate) proxy_revoke_locals: HashMap<String, String>,
    /// Alias map for class expressions: `const MyClass = class { ... }`
    /// binds the local `MyClass` to the synthetic class name created
    /// by `lower_class_from_ast`. The `new MyClass(...)` lowering looks
    /// up this map to resolve the alias to the real (synthetic) class
    /// name, so the New expression points at a real HIR class.
    pub(crate) class_expr_aliases: HashMap<String, String>,
    /// Mixin functions: `function withName<T>(B: Constructor<T>) { return class extends B { ... } }`.
    /// Maps mixin name → (param_name, class-expression's own name, captured
    /// class AST). The class-expression name is `None` for the common
    /// anonymous `return class extends B {…}` form and drives the synthesized
    /// class's user-visible `.name` (issue #5952). Stub field added to satisfy
    /// in-tree references; full mixin support is a separate workstream.
    pub(crate) mixin_funcs: HashMap<String, MixinFn>,
    /// Set to the class name when lowering inside a class constructor body.
    /// Used to resolve `new.target` to a placeholder object whose `.name`
    /// returns the class name. None outside any constructor.
    pub(crate) in_constructor_class: Option<String>,
    /// True while lowering inside a class declaration/expression whose
    /// heritage clause is present (`class C extends ... {}`). Combined with
    /// `in_constructor_class` to decide whether a direct `eval` body may
    /// contain `super()` (spec: PerformEval early errors). Saved/restored
    /// alongside `current_class` at both class lowering entry points.
    pub(crate) current_class_is_derived: bool,
    /// True while lowering a class field initializer expression. A direct
    /// `eval` body containing `arguments` in this context is a SyntaxError at
    /// the eval call (field initializers have no arguments object). Set in
    /// `lower_class_prop` / `lower_private_prop`.
    pub(crate) in_class_field_init: bool,
    /// Issue #562 — set to the parent class identifier (e.g. `"WritableStream"`,
    /// `"ReadableStream"`, `"TransformStream"`, or any ident from `class X
    /// extends Y`) when lowering inside a class declaration. Used by the
    /// `super({...})` pre-scan in `expr_call.rs` to register the
    /// `start`/`pull`/`transform`/`flush` callback's controller param as
    /// a `readable_stream` native instance — same shape the
    /// `new TransformStream({...})` pre-scan in `expr_new.rs` does.
    /// Saved/restored across nested class declarations.
    pub(crate) current_class_super_ident: Option<String>,
    /// Phase 3 anon-class registry for closed-shape object literals: shape key
    /// (canonical field-name + type-tag joined) -> synthetic class name. Lets
    /// identical-shape literals within the same module share one synthesized
    /// class — shared class_id, shared keys_array global, shared direct-GEP
    /// field layout. Dedup is per-module only; cross-module dedup would need
    /// a stable hash and is deferred.
    pub(crate) anon_shape_classes: HashMap<String, String>,
    /// Reverse of `anon_shape_classes`: synthetic `__AnonShape_*` class name ->
    /// its field names in source-declared order. A closed-shape object literal
    /// lowers to `New { class_name, args }` with the KEYS stripped into the
    /// shape class, so a call-site that needs to inspect a config object's keys
    /// (e.g. recognizing a bundled mysql2 `createPool(config)` by its option
    /// names) recovers them here.
    pub(crate) anon_shape_fields: HashMap<String, Vec<String>>,
    /// `const x = { … }` bindings whose initializer lowered to a closed-shape
    /// record class (`__AnonShape_*`), mapped to that class name. Membership
    /// is a proof that every property of `x` is a DATA field: `is_closed_shape`
    /// rejects getters and setters, so reading one is side-effect free. The
    /// loop-invariant property hoist needs exactly that guarantee, and cannot
    /// get it from the binding's TYPE — a getter-bearing literal infers as
    /// `Any`, but an *annotated* structural object type can still be backed by
    /// an accessor.
    pub(crate) closed_shape_literal_locals: HashMap<LocalId, String>,
    /// Set while lowering a directly exported binding/default expression.
    /// Eligible method literals consume this flag and retain the seeded IIFE
    /// representation needed to publish an exact cross-module own-method
    /// capability. Ordinary local method literals keep the direct-object path.
    pub(crate) prefer_exported_method_shape_seed: bool,
    /// Class DECLARATION names at the top level of the function body
    /// currently being lowered. JS resolves a method-body reference to a
    /// sibling class declared LATER in the same function at call time
    /// (vendored zod: `ZodType.optional()` calls `ZodOptional.create(...)`
    /// with ZodOptional declared hundreds of lines below) — without this
    /// set the Ident lowered to the unknown-global sentinel and the member
    /// call dispatched into `Object.create`. Scoped save/restore in
    /// `lower_fn_body_block_stmt`.
    pub(crate) forward_class_names: std::collections::HashSet<String>,
    /// For each name in `forward_class_names`, the `scope_depth` at which the
    /// `class <name>` declaration was registered. A bare-ident reference may
    /// only resolve to the class (shadowing an outer-scope local of the same
    /// name) when the class lexically encloses the reference — i.e. it was
    /// declared at a scope depth no greater than the reference's. Without this,
    /// a class in a SIBLING function factory (its name lingering in the
    /// inherited `forward_class_names` set) wrongly shadowed a legitimate
    /// captured local of the same name (Next.js app-page-turbo: a route-render
    /// closure's captured params local `ej` resolved to the `class ej`
    /// =`NextURL` reference, which then flowed into a WeakMap key and threw
    /// "Invalid value used as weak map key").
    pub(crate) forward_class_decl_depth: std::collections::HashMap<String, usize>,
    /// Scope-local class-name aliases disambiguating distinct same-named classes
    /// across nested function/factory scopes within ONE module (class refs are
    /// name-keyed: `Expr::New { class_name }` / `ClassRef(name)`). When a body
    /// declares `class X` while an outer/prior `class X` is already registered,
    /// the body's X is renamed `X$<n>` and `X -> X$<n>` recorded so every
    /// reference in that body binds to the lexically-correct class.
    ///
    /// The value is `(registration key, offset of the declared identifier)`.
    /// #9466: the offset gives one alias per DECLARATION. With one per NAME, a
    /// nested body's `class X` would take the enclosing body's key, and the
    /// two classes would share one ClassId. It also keys
    /// `lexical_forward_decls`, which holds the declaration's forward cell.
    ///
    /// Bracketed at every scope that can declare a class: the function-body
    /// Phase-1.5 scans in `lower_fn_body_block_stmt` / `lower_fn_expr`
    /// (whole-map snapshot + restore), and `enter_class_rename_scope` /
    /// `exit_class_rename_scope` for `{ … }`-shaped block scopes.
    pub(crate) class_renames: std::collections::HashMap<String, (String, u32)>,
    /// Monotonic suffix source for `class_renames` unique names.
    pub(crate) next_class_rename_id: u32,
    /// Class declarations whose name is also used outside of their scope
    /// (`class_names_outside`).
    pub(crate) class_decls_named_outside: std::collections::HashSet<u32>,
    /// Names of TOP-LEVEL `class X { … }` declarations in the module being
    /// lowered (populated by the module pre-pass). A NAMED class EXPRESSION
    /// nested in a function body — e.g. minimatch's `defaults()` returns
    /// `Object.assign(m, { Minimatch: class Minimatch extends orig.Minimatch
    /// {…} })` — whose name collides with one of these must NOT reuse the
    /// top-level class's ClassId / module-scope registration: per JS spec a
    /// class-expression's name binds only inside its own body. Reusing the id
    /// silently overwrote the real exported class with the (nearly empty)
    /// nested expression, so `new Minimatch(...)` produced a body-less
    /// instance (every field/method undefined). This set lets
    /// `lower_class_from_ast` detect that collision and allocate a fresh,
    /// uniquely-named class instead.
    pub(crate) module_class_decl_names: std::collections::HashSet<String>,
    /// #8882: names of `class X { … }` DECLARATIONS anywhere in the module,
    /// at any nesting depth (populated by `pre_scan_class_decl_names`).
    /// Consulted by `lower_new`'s unresolved-constructor guard: a name that
    /// is declared as a class somewhere in the module — typically inside a
    /// function body lowered later, such as the CJS wrap's IIFE — keeps the
    /// late-bound by-name construction instead of a compile-time
    /// `ReferenceError`. Unlike `module_class_decl_names` this is NOT limited
    /// to top level and is never used for ClassId (re)allocation.
    pub(crate) class_decl_names_any_depth: std::collections::HashSet<String>,
    /// Every name under which the module class table may hold a class of the
    /// program: declarations, class expressions by their own or inferred name,
    /// and imports from other files (`pre_scan_class_decl_names`). A native
    /// parent with one of these names is evaluated (`native_parent_is_displaced`).
    pub(crate) program_class_names: std::collections::HashSet<String>,
    /// Counter for generating anon-class names (`__AnonShape_N`).
    // #854: initialized in `new` but unread — anon-shape classes are now named
    // by content-addressed FNV hash (see `synthesize_anon_shape_class`), not by
    // this counter. Kept for the struct's field set.
    #[allow(dead_code)]
    pub(crate) next_anon_shape_id: u32,
    /// Phase 4.1: method return types registry keyed by (class_name,
    /// method_name). Populated as methods are lowered so call-site inference
    /// (`infer_call_return_type`'s Member arm) can resolve `obj.method()` to
    /// the method's declared or inferred return type when `obj`'s type is
    /// `Type::Named(class_name)`. Mirrors `func_return_types` but for the
    /// method-dispatch path.
    pub(crate) class_method_return_types: Vec<(String, String, Type)>,
    /// Issue #212: classes nested inside a function whose method bodies
    /// reference enclosing-scope locals. `lower_class_decl` adds hidden
    /// `__perry_cap_<id>` fields, prepends `let id = this.__perry_cap_<id>`
    /// to each capturing instance method, extends the constructor with one
    /// synthesized param per captured id, and registers the captured ids
    /// here so the `Expr::New { class_name }` lowering can append
    /// `LocalGet(id)` for each captured id at every construction site.
    pub(crate) class_captures: Vec<(String, Vec<LocalId>)>,
    /// Spans of the class definitions evaluated at most once
    /// (`lower::run_once`), computed once per module before lowering.
    pub(crate) run_once_class_spans: HashSet<(u32, u32)>,
    /// Spans of functions referenced only as `new` callees (`pre_scan::construct_only`).
    pub(crate) construct_only_fn_spans: HashSet<(u32, u32)>,
    /// Where a CommonJS file reads its top-level `this`
    /// (`lower::top_level_receiver`).
    pub(crate) cjs_this_reads: HashSet<u32>,
    /// Enum IIFEs whose object is fresh (`lower::enum_image`), keyed by the
    /// call's span, computed once per module before lowering.
    pub(crate) enum_image_sites: HashMap<(u32, u32), super::enum_image::EnumImagePlan>,
    /// Classes whose captures live in the class environment
    /// (`Expr::ClassEnvGet`/`ClassEnvSet`) rather than on instances.
    pub(crate) class_env_classes: HashSet<String>,
    /// The subset of `class_env_classes` whose environment read is guarded
    /// by the receiver's evaluation (`ClassEnvGet::guarded`).
    pub(crate) class_env_guarded: HashSet<String>,
    /// Set by `lower_class_expr` for a class expression lowered inside a
    /// function body (it evaluates to a fresh class object per evaluation);
    /// consumed by the next `lower_class_from_ast`.
    pub(crate) pending_fresh_class_expr: bool,
    /// Set by `lower_class_expr` with `pending_fresh_class_expr`: the local
    /// that holds this evaluation's class object, which `this` in a static
    /// field initializer reads (ClassDefinitionEvaluation: the class being
    /// defined is this evaluation, not the shared template). Consumed by the
    /// next `lower_class_from_ast`.
    pub(crate) pending_class_static_this: Option<LocalId>,
    /// #6604/#6654: capturing class EXPRESSIONS lowered while the CURRENT
    /// function body is being lowered —
    /// `(per_evaluation_owner_local, captured_outer_ids)`,
    /// pushed by `lower_class_expr` (skipped at module top, where
    /// `filter_module_level_captures` already strips module-level ids). The
    /// #6037/#6052 end-of-body capture-refresh machinery scans `ast::Decl::Class`
    /// DECLARATION statements; this list adds capturing class expressions such as
    /// `var Comparator = class _Comparator { … }` (semver's shape in every bundled class
    /// file), so a captured var assigned AFTER the class
    /// (`var parseOptions = require_parse_options()` at file bottom) gets a refresh.
    /// Both body twins (`lower_fn_body_block_stmt` and `lower_fn_expr`) mark
    /// this list's length at entry and drain their own suffix at body end;
    /// every other body-lowering path must truncate back to its entry mark so
    /// entries (whose ids are only meaningful in THEIR OWN function scope)
    /// never leak into an enclosing body's refresh statements.
    /// The third element is the template class whose members read the
    /// captures; the fourth names it again when it keeps its captures in
    /// the class environment, so the refresh rewrites that too.
    pub(crate) body_class_expr_captures: Vec<(LocalId, Vec<LocalId>, String, Option<String>, u32)>,
    /// Issue #740: `let_name → class_name` for `let/const/var <name> = <ClassRef>`
    /// initializers. Lets `Expr::New { class_name }` (where `class_name` is
    /// the source-level identifier of an alias binding) resolve to the
    /// underlying class so its `class_captures` (if any) get appended as
    /// ctor args at the `new` site. Mirrors codegen's `local_class_aliases`,
    /// but built at HIR-lowering time so the captured-arg LocalGets land in
    /// the HIR (where codegen consumes them) rather than being patched in
    /// after lowering.
    pub(crate) let_class_aliases: Vec<(String, String)>,
    /// Names in `let_class_aliases` whose class is the global intrinsic read
    /// off `globalThis` (`const NativeHeaders = globalThis.Headers`,
    /// `const { Headers: H } = globalThis`) rather than a class declared in
    /// the program. A same-named user binding (`class Headers {}` in the same
    /// scope) shadows the bare name but not the alias's value.
    pub(crate) global_class_aliases: HashSet<String>,
    /// LocalIds known to hold the global object (`globalThis`). This lets
    /// value-read recognisers treat `const g = globalThis; g.Response` like
    /// `globalThis.Response` without relying on source-level names.
    pub(crate) global_this_aliases: HashSet<LocalId>,
    /// Issue #838: locals whose initializer is `<ClassName>.prototype`.
    /// Lets the assignment lowering recognise `proto.method = fn` as a
    /// prototype-method assignment on the underlying class (rather than
    /// a write to a regular object). dayjs's minified shape is
    /// `var m = M.prototype; m.parse = function(){…}; m.init = function(){…};`
    /// — every subsequent assignment through the alias has to route to
    /// the class's prototype-method registry, otherwise the methods
    /// land in an orphaned object literal and instance reads fall back
    /// to undefined.
    pub(crate) prototype_aliases: HashMap<LocalId, String>,
    /// Issue #838 followup (b): parallel to `prototype_aliases`, but
    /// keyed by FuncId for the function-declaration variant. dayjs's
    /// minified `function M(){…}; var m = M.prototype; m.parse = …`
    /// path stores `m → fn_id` here so the assignment recogniser in
    /// `lower/expr_assign.rs` can route to
    /// `Expr::RegisterFunctionPrototypeMethod` (synthetic class id
    /// allocated at runtime against the closure's bits) instead of
    /// dropping the assignment as a no-op PropertySet.
    pub(crate) prototype_function_aliases: HashMap<LocalId, FuncId>,
    /// Issue #838 followup (b): set of locals whose initialiser is a
    /// `Closure` or `FuncRef` — i.e. local-scope bindings that hold a
    /// callable value at runtime. Babel's class-from-function emit
    /// pattern (and dayjs's minified bundle) puts the inner constructor
    /// as a nested `function M(){}` which the HIR lowers to a
    /// `Let { name: "M", init: Some(Closure{…}) }`. Subsequent
    /// `M.prototype.x = fn` or `var m = M.prototype; m.x = fn` patterns
    /// resolve `M` as a `LocalGet(M_id)` — this set is the test that
    /// gate the function-classic prototype-method route.
    pub(crate) function_valued_locals: HashSet<LocalId>,
    /// Issue #838 followup (b): parallel to `prototype_aliases` /
    /// `prototype_function_aliases`, but for the local-scope shape
    /// (`var m = M.prototype` where `M` is a `Let M = Closure{…}`).
    /// Stores `m_id → M_id` so the assignment recogniser can emit
    /// `RegisterFunctionPrototypeMethod { func: LocalGet(M_id), … }`
    /// — codegen then dispatches through the same singleton-closure
    /// path the matching `new M(args)` site uses.
    pub(crate) prototype_function_locals: HashMap<LocalId, LocalId>,
    /// Issue #886: locals whose initializer is `Object.<staticMethod>`
    /// (e.g. `const __defProp = Object.defineProperty;`). esbuild's
    /// CJS-bundle prelude aliases the static method to a short local
    /// and calls it indirectly (`__defProp(target, name, descriptor)`).
    /// Pre-fix the indirect call fell through to a generic
    /// `LocalGet(__defProp)(...)` dispatch where the captured value
    /// resolves to undefined (the recogniser only fires on the literal
    /// `Object.<method>` AST shape at the call site) and throws
    /// `TypeError: value is not a function`. Stores `id → "defineProperty"`
    /// etc. so the call lowering can synthesize the matching dedicated
    /// HIR variant when the callee is `LocalGet(id)`. Only populated
    /// for methods that already have a dedicated recogniser arm — see
    /// `lower/expr_call.rs` for the dispatch list.
    pub(crate) object_static_method_aliases: HashMap<LocalId, String>,
    /// Same alias-call repair for selected `Array.<staticMethod>` captures.
    /// Test262's descriptor helper stores `Array.isArray` in a local and calls
    /// that alias; Perry's direct-call intrinsic already works, but the value
    /// read currently lowers to a non-callable sentinel.
    pub(crate) array_static_method_aliases: HashMap<LocalId, String>,
    /// Issue #444: true when this module is the user-supplied entry file.
    /// Drives `import.meta.main` — Node 24+ / Bun semantics where the entry
    /// module reports `true` and every imported module reports `false`. Set
    /// by `lower_module_with_class_id_types_seed_and_entry`; default false.
    pub(crate) is_entry_module: bool,
    /// Names installed on globalThis by the selected platform before module
    /// initialization, plus names the source declares ambiently
    /// (`declare const/let/var`, #10363). They still use the by-name runtime
    /// lookup; this set only prevents unknown-identifier diagnostics after
    /// lexical resolution.
    pub(crate) platform_globals: HashSet<String>,
    /// #5833: true once lowering has produced at least one `Expr::GlobalThisExpr`
    /// from a top-level `this` (global-script mode, `PERRY_GLOBAL_SCRIPT_THIS`).
    /// `Module::references_global_this` gates codegen's reflection of
    /// top-level `function`/`var` declarations onto the global object, but it
    /// was computed by a plain substring scan for the literal token
    /// `globalThis` in the module source — a program that reads the global
    /// object only through top-level `this` (as Test262's `verifyProperty(this,
    /// ...)` idiom does) never contains that literal, so the reflection
    /// silently never ran. OR'd into `references_global_this` once lowering
    /// finishes (test262 `language/global-code/decl-func.js`,
    /// `language/global-code/decl-var.js`).
    pub(crate) saw_global_this_expr: bool,
    /// Only written class declarations need a mutable outer binding.
    pub(crate) assigned_bindings: super::module_assigned_bindings::AssignedBindings,
    /// Strictness inherited from the module/script directive prologue or from
    /// ECMAScript module syntax. Function lowering consults this before
    /// deciding whether its `arguments` object should be mapped.
    pub(crate) module_strict: bool,
    /// #13558: this module's source has the ES-module goal (ESM format or
    /// `import`/`export` syntax — `module_strict::module_has_module_goal`).
    /// Module top-level `this` is `undefined` when this holds, and the CommonJS
    /// `module.exports` stand-in (`Expr::ModuleTopThis`) otherwise. Kept
    /// separate from `module_strict` because a `"use strict"` CommonJS file is
    /// strict yet still has CommonJS top-level `this`.
    pub(crate) module_goal_is_module: bool,
    /// This code runs in a CommonJS module, whose function has the parameters
    /// `__dirname` and `__filename`. Not in a `new Function` body, which sees
    /// the global scope only.
    pub(crate) commonjs_locals: bool,
    pub(crate) native_syntactic_module: bool,
    pub(crate) browser_code_type: Option<crate::BrowserCodeType>,
    pub(crate) native_completion_locals: HashMap<String, LocalId>,
    /// Stack of strict-mode state for currently lowered function/arrow bodies.
    /// Nested ordinary functions inherit strictness from strict parents, while
    /// a body-level `"use strict"` directive pushes strictness for children.
    pub(crate) strict_mode_stack: Vec<bool>,
    /// Issue #668: true when this module was reached via an npm-package import
    /// (file lives under a `node_modules/` segment in either the canonical or
    /// the un-canonical resolution path). External libraries are exempt from
    /// the user-facing `require(literal)` compile error in `lower_call.rs`,
    /// preserving the legacy fall-through behavior — packages like
    /// `@perryts/redis` deliberately use `require(literal)` to defer
    /// cycle-breaking imports inside method bodies that may never execute.
    pub(crate) is_external_module: bool,
    /// `useDefineForClassFields: false` governs this module: instance fields
    /// are constructor-store reservations and initializers are assignments
    /// in the constructor (`lower_decl::class_field_assign`).
    pub(crate) assign_class_fields: bool,
    /// The file starts with `"use native"`.
    pub(crate) is_native_file: bool,
    /// Depth of nested `try { ... }` bodies currently being lowered.
    /// Optional platform modules in Electron-style code commonly use
    /// `try { var x = require("native-addon") } catch {}`. Let those sites
    /// lower to the existing runtime failure path so the catch block can
    /// observe the failure instead of rejecting the whole user source at
    /// compile time. Outside try blocks, `require(literal)` still hard-errors.
    pub(crate) optional_require_try_depth: u32,
    /// #8465: `const require = createRequire(import.meta.url)` (node:module's
    /// own ESM idiom, including an aliased import of `createRequire`) binds
    /// the REAL module-scoped CommonJS require — for builtin specifiers it
    /// returns exactly the native namespace. Set when that declaration is
    /// seen so `require_is_shadowed_by_local` does not treat the binding as
    /// shadowing the require intrinsic; the CJS wrap's synthetic
    /// `function require(...)` (a real function with a body) still shadows
    /// via `lookup_func`. Module-wide and scope-blind like `proxy_locals`.
    pub(crate) require_local_is_create_require: bool,
    /// One module-owned loader shared by first-class import.meta.require reads.
    /// With the offset of the first read, which creates it.
    pub(crate) import_meta_require_local: Option<(LocalId, u32)>,
    /// The module's one `import.meta` object, for bare `import.meta` uses.
    /// With the offset of the first use, which creates it.
    pub(crate) import_meta_object_local: Option<(LocalId, u32)>,
    /// Pre-scanned constant environment for `new Function` / `Function(...)`
    /// argument resolution (single-assignment module vars, `toString`-bearing
    /// object literals, counters). Built once per module in
    /// `lower_module_full`; consumed by `const_fold_fn`.
    pub(crate) fn_ctor_env: super::fn_ctor_env::FnCtorEnv,
    /// Direct subclasses of hidden dynamic-function constructors whose
    /// construction can use the existing AOT CreateDynamicFunction fold.
    /// The boolean is true for an implicit argument-forwarding constructor
    /// and false for the exact `constructor() { super(); }` form.
    pub(crate) dynamic_function_subclasses:
        HashMap<String, (super::fn_ctor_env::DynFnCtorKind, bool)>,
    /// Current recursion depth of `lower_expr` (#5259). Incremented on entry,
    /// decremented on exit. Once it exceeds either the broad
    /// `MAX_EXPR_LOWER_DEPTH` ceiling or the lower stack-heavy chain ceiling,
    /// lowering bails with a clean "nested too deeply" diagnostic instead of
    /// letting pathologically-nested expressions overflow the native stack and
    /// SIGABRT.
    pub(crate) expr_lower_depth: u32,
    /// Perf: a single-slot memo of an already-lowered member receiver, keyed by
    /// its source span `(lo, hi)`. Set by the chained-native-method dispatch
    /// helper (`try_static_method_and_instance`) just before it returns
    /// `Err(args)` after lowering `member.obj` to inspect it; consumed once by
    /// `lower_member_inner` when the `lower_call_inner` fall-through tail
    /// re-lowers the same member callee. Without it, a long native-fluent
    /// method chain (`K.name(..).description(..).option(..)…` — commander/minified
    /// CLI builders) re-lowers the entire receiver prefix at every chain level
    /// (the helper lowers it, finds the inner result is not a `NativeMethodCall`,
    /// discards it, and the tail lowers it again — compounding to exponential
    /// blowup). The memo lets the tail reuse the helper's lowering, so each
    /// receiver subtree is lowered exactly once. Lowering a receiver is
    /// idempotent w.r.t. the value produced (the fluent-success path already
    /// reuses the same lowered receiver), so reusing it is semantics-preserving.
    pub(crate) prelowered_member_receiver: Option<((u32, u32), Expr)>,
    /// True when the eval call site is lexically inside a non-arrow function
    /// (ordinary `function` declaration/expression, method, constructor, getter,
    /// setter, or static block). Used by `check_direct_eval_super_private` to
    /// enforce the spec rule: `new.target` in a direct eval body is only legal
    /// when the eval is contained in function code that is NOT an ArrowFunction
    /// (ES2025 §15.2.1.1, early error for `new.target` in eval). ArrowFunction
    /// bodies and module/script top-level both leave this false.
    pub(crate) in_nonarrow_fn: bool,
}

// Issue #10487: own+inherited instance method names per class (mirrors
// `class_accessor_names`'s register/lookup pair in context.rs). Split into
// its own `impl` block here rather than in context.rs, which sits at the
// file-size cap.
impl LoweringContext {
    pub(crate) fn register_class_method_names(&mut self, class_name: String, names: Vec<String>) {
        self.class_method_names.insert(class_name, names);
    }

    pub(crate) fn lookup_class_method_names(&self, class_name: &str) -> Option<&[String]> {
        self.class_method_names
            .get(class_name)
            .map(|n| n.as_slice())
    }
}

/// A named native import bound to nothing, diagnosed at its first value use.
#[derive(Clone)]
pub(crate) enum DeferredNamedImport {
    /// A node-core module has no value export by this name: `U006`, as Node.
    MissingExport {
        imported: String,
        raw_source: String,
        span: swc_common::Span,
    },
    /// A bundled shim's manifest lacks it: the #463 gate of the member form
    /// `module.imported`, so both spellings report the same.
    Unimplemented { module: String, imported: String },
}
