//! AST to HIR lowering — extracted from `lower/mod.rs` (issue #1101).
//!
//! Pure mechanical split: no logic changes. Helpers keep their original
//! visibility and are re-exported from `lower/mod.rs` so the existing
//! `expr_*` submodules and the rest of the crate keep compiling unchanged.

use crate::types::{FuncId, LocalId, Type, TypeParam};
use std::collections::{HashMap, HashSet};

use super::*;
use crate::ir::*;

/// #7177: the per-module salt must be CHECKOUT-INVARIANT.
///
/// Hashing the canonical ABSOLUTE source path would make the same source compile to
/// different names and objects per directory.
///
/// The module NAME is the right key. It is already what every other emitted
/// symbol is prefixed with (`perry_fn_<mod>__…`, `perry_global_<mod>__…`), so
/// it is already reproducible by construction, and it keeps the property the
/// salt exists for: it carries directory components, so `a/util.ts` and
/// `b/util.ts` are `a_util_ts` and `b_util_ts` — distinct salts, and
/// cross-module capture chains stay isolated. Same module ⇒
/// same salt ⇒ same-module inheritance keeps sharing parent stashes.
pub(crate) fn stable_module_salt(module_identity: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in module_identity.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h & 0xFFFF_FFFF
}

#[path = "context/construct.rs"]
mod construct;

impl LoweringContext {
    /// The module path to bake into the program (`__dirname`, `import.meta.*`,
    /// the runtime `require` base, stack-frame labels, runtime error text):
    /// `source_file_path`, rebased by the installed `--source-root` remap.
    pub(crate) fn baked_source_path(&self) -> std::borrow::Cow<'_, str> {
        crate::source_remap::baked_path(&self.source_file_path)
    }

    pub(crate) fn fresh_local(&mut self) -> LocalId {
        let id = self.next_local_id;
        self.next_local_id += 1;
        id
    }

    /// Push a private-name scope for a class body (innermost last). Built by
    /// pre-scanning the class members. See `private_scopes`.
    pub(crate) fn push_private_scope(&mut self, scope: PrivateScope) {
        self.private_scopes.push(scope);
    }

    pub(crate) fn pop_private_scope(&mut self) {
        self.private_scopes.pop();
    }

    /// Resolve a private name (`#name`, with the leading `#`) to its declaring
    /// class and member kind by walking the private-scope stack innermost
    /// outward — matching the lexical resolution rule for private names. A
    /// nested class that redeclares the same name shadows the outer one.
    pub(crate) fn resolve_private(&self, field_name: &str) -> Option<(String, u32, PrivMember)> {
        for scope in self.private_scopes.iter().rev() {
            if let Some(m) = scope.members.get(field_name) {
                return Some((scope.class_name.clone(), scope.class_id, *m));
            }
        }
        None
    }

    pub(crate) fn mark_local_immutable(&mut self, id: LocalId) {
        self.immutable_locals.insert(id);
    }

    /// The bindings of a loop head `left`: a `const` head is immutable in the
    /// body, whatever its pattern.
    pub(crate) fn mark_head_immutable(
        &mut self,
        left: &swc_ecma_ast::ForHead,
        bindings: &[(String, LocalId)],
    ) {
        if matches!(left, swc_ecma_ast::ForHead::VarDecl(decl)
            if decl.kind == swc_ecma_ast::VarDeclKind::Const)
        {
            self.immutable_locals
                .extend(bindings.iter().map(|(_, id)| *id));
        }
    }

    /// `id` is the cell of a `let` or `const` that code before its declaration
    /// can reach: seeded with the dead-zone sentinel, and a `const` from the
    /// start, so a closure lowered before the declaration cannot assign it.
    pub(crate) fn mark_forward_lexical(
        &mut self,
        id: LocalId,
        kind: swc_ecma_ast::VarDeclKind,
        span_lo: u32,
    ) {
        self.var_hoisted_ids.insert(id);
        self.tdz_forward_ids.insert(id);
        if self.early_reached_decls.contains(&span_lo) {
            self.early_store_ids.insert(id);
        }
        if kind == swc_ecma_ast::VarDeclKind::Const {
            self.mark_local_immutable(id);
        }
    }

    /// `value` as a store into `name`'s local `id` receives it: behind a
    /// dead-zone check when the store can run before the declaration. Code of
    /// the function that owns the binding stands after the declaration, except
    /// in a `switch` that entered at a later case.
    pub(crate) fn guard_store(
        &self,
        id: LocalId,
        name: &str,
        value: Expr,
        byte_offset: u32,
    ) -> Expr {
        let early = self.switch_case_tdz_ids.contains(&id)
            || (self.early_store_ids.contains(&id)
                && self.lookup_local_in_current_scope(name) != Some(id));
        if early {
            crate::tdz_check::check_then(id, name, value, byte_offset)
        } else {
            value
        }
    }

    /// `access`, what a call or a `new` through `name`'s local `id` lowers to
    /// when the builtin the local holds is known, behind the read of the local
    /// it leaves out: the callee is read before the arguments are evaluated
    /// (ECMA-262 13.3.6.1, 13.3.5.1.1), and throws in its dead zone. Only a
    /// read that can run before the declaration is kept, as in
    /// [`Self::guard_store`]; `module_tdz` drops the checks of a module-level
    /// binding from the functions that cannot.
    pub(crate) fn guard_builtin_alias(
        &self,
        id: LocalId,
        name: &str,
        access: Expr,
        byte_offset: u32,
    ) -> Expr {
        let nested = self.lookup_local_in_current_scope(name) != Some(id);
        let read = if self.switch_case_tdz_ids.contains(&id)
            || (nested && self.early_store_ids.contains(&id))
        {
            Expr::LocalGet(id)
        } else if nested && self.module_lexical_ids.contains(&id) {
            crate::tdz_check::check(id, name, byte_offset)
        } else {
            return access;
        };
        Expr::Sequence(vec![read, access])
    }

    pub(crate) fn is_local_immutable(&self, id: LocalId) -> bool {
        self.immutable_locals.contains(&id)
    }

    pub(crate) fn fresh_func(&mut self) -> FuncId {
        let id = self.next_func_id;
        self.next_func_id += 1;
        id
    }

    pub(crate) fn current_strict_mode(&self) -> bool {
        self.strict_mode_stack
            .last()
            .copied()
            .unwrap_or(self.module_strict)
    }

    pub(crate) fn enter_strict_mode(&mut self, strict: bool) {
        self.strict_mode_stack.push(strict);
    }

    pub(crate) fn exit_strict_mode(&mut self) {
        self.strict_mode_stack.pop();
    }

    /// Run `lower` as class code: all parts of a class are strict (11.2.2),
    /// its field initializers and computed names too.
    pub(crate) fn in_class_code<T>(&mut self, lower: impl FnOnce(&mut Self) -> T) -> T {
        let outer_strict = std::mem::replace(&mut self.current_strict, true);
        self.enter_strict_mode(true);
        let lowered = lower(self);
        self.exit_strict_mode();
        self.current_strict = outer_strict;
        lowered
    }

    /// If `ast_arg` is a bare `Boolean`, `Number`, or `String` identifier, wrap the
    /// already-lowered callback `cb` in a synthetic closure that calls the corresponding
    /// coerce expression.  Otherwise return `cb` unchanged.  This is needed because
    /// built-in constructors aren't first-class closure objects in Perry's runtime.
    pub(crate) fn maybe_wrap_builtin_callback(
        &mut self,
        cb: Expr,
        ast_arg: &swc_ecma_ast::ExprOrSpread,
    ) -> Expr {
        if let swc_ecma_ast::Expr::Ident(ident) = ast_arg.expr.as_ref() {
            let builtin = ident.sym.as_ref();
            if matches!(builtin, "Boolean" | "Number" | "String") {
                let func_id = self.fresh_func();
                let param_id = self.fresh_local();
                let coerce_body = match builtin {
                    "Boolean" => Expr::BooleanCoerce(Box::new(Expr::LocalGet(param_id))),
                    "Number" => Expr::NumberCoerce(Box::new(Expr::LocalGet(param_id))),
                    "String" => Expr::StringCoerce(Box::new(Expr::LocalGet(param_id))),
                    _ => unreachable!(),
                };
                return Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: ident.span.lo.0,
                    func_id,
                    params: vec![Param {
                        byte_offset: ident.span.lo.0,
                        id: param_id,
                        name: "__x".to_string(),
                        ty: Type::Any,
                        default: None,
                        decorators: Vec::new(),
                        is_rest: false,
                        optional: false,
                        arguments_object: None,
                    }],
                    return_type: Type::Any,
                    body: vec![Stmt::Return(Some(coerce_body), ident.span.lo.0)],
                    captures: vec![],
                    mutable_captures: vec![],
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: false,
                    is_async: false,
                    is_generator: false,
                    is_strict: self.current_strict,
                };
            }
        }
        cb
    }

    /// The id of a new class registered as `name`. A name spelled with a
    /// number of its own takes one under the name without the number.
    pub(crate) fn fresh_class(&mut self, name: &str) -> ClassId {
        self.class_ids.fresh(name)
    }

    pub(crate) fn fresh_enum(&mut self) -> EnumId {
        let id = self.next_enum_id;
        self.next_enum_id += 1;
        id
    }

    /// The class `name` denotes here: the one this scope declares when it is
    /// registered under a scope-local key (`class_renames`), else the one
    /// registered as `name`.
    pub(crate) fn lookup_class(&self, name: &str) -> Option<ClassId> {
        self.class_rename(name)
            .and_then(|(key, _)| self.classes_index.get(key))
            .or_else(|| self.classes_index.get(name))
            .map(|&idx| self.classes[idx].1)
    }

    /// `name` is a module-level class or function declaration whose binding
    /// some code assigns (13.15.2). Its value lives in a mutable module local
    /// seeded with the declaration, and an export of the name is an export of
    /// that binding (16.2.1.6.3 ResolveExport, 9.1.1.5.1 GetBindingValue):
    /// importers read the local, never the declaration.
    pub(crate) fn declaration_binding_is_written(&self, name: &str) -> bool {
        self.assigned_bindings.module.contains(name)
            && (self.module_class_decl_names.contains(name) || self.lookup_func(name).is_some())
    }

    /// A renamed class normally resolves statically. A per-evaluation or
    /// reassigned declaration instead binds its value under the source name.
    pub(crate) fn heritage_ident_is_lexical_local(&self, name: &str) -> bool {
        if self.locals.lookup(name).is_none() {
            // A module class can also be accessed through its lexical slot
            // from a closure lowered before the declaration.
            return self.assigned_bindings.module.contains(name)
                && self.module_class_decl_names.contains(name)
                && self.class_rename(name).is_none();
        }
        self.class_rename(name).is_none()
            || self
                .per_evaluation_class_decls
                .contains(&self.resolve_class_name(name))
    }

    /// The `class_renames` entry in force for `name`. A class body's entry for the
    /// class's own name ends where a nearer local takes the name
    /// (`class C { m() { const C = Other; class D extends C {} } }`).
    fn class_rename(&self, name: &str) -> Option<&(String, u32)> {
        self.class_renames.get(name).filter(|(key, _)| {
            self.nearest_class_inner_binding(name)
                .is_none_or(|(class, shadowed)| !shadowed || class != Some(key.as_str()))
        })
    }

    /// Apply any active scope-local class-name alias (see `class_renames`).
    /// Identity for non-aliased names, so non-colliding classes are unaffected.
    pub(crate) fn resolve_class_name(&self, name: &str) -> String {
        self.class_rename(name)
            .map(|(registration_key, _)| registration_key.clone())
            .unwrap_or_else(|| name.to_string())
    }

    /// Mint a scope-local rename for `class X` when an outer/prior `class X` is
    /// already registered (a distinct class that the name-keyed dedup would
    /// otherwise skip). Returns `Some(displaced entry)` when it minted — so the
    /// caller can restore exactly what it replaced — and `None` when no rename
    /// was needed.
    ///
    /// #9466: the "already renamed" guard is per DECLARATION, not per name: `class_renames`
    /// inherits every enclosing body's aliases, so a name-keyed guard would register a
    /// NESTED body's class under the OUTER body's key.
    /// Keying on the declared identifier's offset gives one alias per
    /// scope, so a scope scanned twice (a function body: Phase-1.5, then `lower_block_stmt_scoped`)
    /// mints exactly once — while letting each nested scope mint its own.
    pub(crate) fn mint_class_rename(
        &mut self,
        ident: &swc_ecma_ast::Ident,
    ) -> Option<Option<(String, u32)>> {
        let (name, declaration) = (ident.sym.as_str(), ident.span.lo.0);
        // A class that shadows a global built-in constructor (`function f() {
        // class MessageChannel {} }`) is scope-local too: registered under its
        // plain name, it captured every `new MessageChannel()` of the module,
        // the global ones outside its scope included.
        // A class that shadows an import binding (`import { Y } from "./d";
        // function g() { class Y {} }`) is the same case: the imported class
        // is known to codegen by its binding name, so a scoped class kept
        // under that plain name took the import's constructor, fields and
        // methods (and the import took the scoped class's layout).
        // A use of the name outside of the class's scope found the class too.
        if self.lookup_class(name).is_none()
            && !self.class_decls_named_outside.contains(&declaration)
            && !self.names_import(name)
            && !super::expr_new_builtins::is_reified_global_builtin_constructor(name)
        {
            return None;
        }
        if self
            .class_renames
            .get(name)
            .is_some_and(|(_, at)| *at == declaration)
        {
            return None;
        }
        let unique = format!("{}${}", name, self.next_class_rename_id);
        self.next_class_rename_id += 1;
        Some(
            self.class_renames
                .insert(name.to_string(), (unique, declaration)),
        )
    }

    /// Single-name entry point for the function-body Phase-1.5 class scans,
    /// which snapshot and restore the whole `class_renames` map themselves.
    pub(crate) fn maybe_rename_colliding_class(&mut self, ident: &swc_ecma_ast::Ident) {
        let _ = self.mint_class_rename(ident);
    }

    /// Does the local `name` hold the renamed class `name` denotes here, whose
    /// declaration an earlier closure forward-captured and is not lowered yet?
    /// That cell keeps the source name, and reading it early throws.
    pub(crate) fn renamed_class_has_forward_cell(&self, name: &str) -> bool {
        self.class_renames
            .get(name)
            .is_some_and(|(_, declaration)| {
                let cell = self.lexical_forward_decls.get(declaration).copied();
                cell.is_some() && cell == self.lookup_local(name)
            })
    }

    /// Is `name` a user-declared `interface`? Interfaces are not classes, so
    /// `lookup_class` returns `None` for them — but an interface-typed value is
    /// still the object's own type, whose methods must dispatch to its own
    /// members, never to an Array/builtin fast-path intrinsic. Used by the
    /// array-only-method fold to recognize interface receivers (follow-up to
    /// #5139, which covered only `any`-typed receivers).
    pub(crate) fn is_interface_type(&self, name: &str) -> bool {
        self.interfaces.iter().any(|(n, _)| n == name)
    }

    /// Issue #562: look up the `(module, class)` tuple from a class's
    /// `native_extends` clause (e.g. `class X extends WritableStream` →
    /// `Some(("writable_stream", "WritableStream"))`). Used by
    /// `destructuring.rs`'s `let x = new SubclassOfStream()` arm to
    /// route the local through the parent stream module's dispatch
    /// table.
    pub(crate) fn lookup_class_native_extends(&self, name: &str) -> Option<(&str, &str)> {
        self.class_native_extends
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, m, c)| (m.as_str(), c.as_str()))
    }

    /// Companion setter — populated when `lower_class_decl` /
    /// `lower_class_from_ast` sees a class with `native_extends` set.
    pub(crate) fn register_class_native_extends(
        &mut self,
        class_name: String,
        module: String,
        class: String,
    ) {
        if let Some(entry) = self
            .class_native_extends
            .iter_mut()
            .find(|(n, _, _)| *n == class_name)
        {
            entry.1 = module;
            entry.2 = class;
        } else {
            self.class_native_extends.push((class_name, module, class));
        }
    }

    /// Register declared instance field names for a class. Used by subclasses to skip
    /// re-declaring inherited fields when inferring from ctor body `this.x = ...` assignments.
    pub(crate) fn register_class_field_names(
        &mut self,
        class_name: String,
        field_names: Vec<String>,
    ) {
        self.class_field_names.insert(class_name, field_names);
    }

    /// Look up the list of instance field names declared on a class (NOT including inherited).
    pub(crate) fn lookup_class_field_names(&self, class_name: &str) -> Option<ClassFieldNames<'_>> {
        if let Some(fields) = self.class_field_names.get(class_name) {
            return Some(ClassFieldNames::Registered(fields));
        }
        self.asked_classes.note(class_name);
        self.imported_class_fields
            .as_ref()?
            .get(class_name)
            .map(|fields| ClassFieldNames::Imported(fields))
    }

    /// Issue #665: register getter and setter property names for a class.
    /// Mirrors `register_class_field_names`; consumed by the ctor-body
    /// field-detection pass to skip names that are accessors. Stored as the
    /// own+inherited union so a child lookup sees the full chain in one hop.
    pub(crate) fn register_class_accessor_names(
        &mut self,
        class_name: String,
        accessor_names: crate::ClassAccessorNames,
    ) {
        self.class_accessor_names.insert(class_name, accessor_names);
    }

    /// Look up the accessor property names for a class. Includes inherited
    /// accessors (mirroring `class_field_names`'s own+inherited union), so
    /// callers do not need to walk the parent chain themselves.
    pub(crate) fn lookup_class_accessor_names(
        &self,
        class_name: &str,
    ) -> Option<&crate::ClassAccessorNames> {
        if let Some(accessors) = self.class_accessor_names.get(class_name) {
            return Some(accessors);
        }
        self.asked_classes.note(class_name);
        self.imported_class_accessors.as_ref()?.get(class_name)
    }

    /// Issue #302: register declared field types for a class (parallel to
    /// `register_class_field_names`). Lets the for-of lowerer recognize
    /// `for (const [k, v] of this.someMap)` patterns that hit class instance
    /// fields rather than local variables.
    pub(crate) fn register_class_field_types(
        &mut self,
        class_name: String,
        field_types: Vec<(String, Type)>,
    ) {
        self.class_field_types.insert(class_name, field_types);
    }

    /// Pre-seed `class_field_types` (and `class_field_names`) with cross-module
    /// class info collected from already-lowered dependencies. Lets
    /// `infer_type_from_expr` resolve `someLocal.field` where `someLocal`'s
    /// declared type is a class defined in another module. Without this,
    /// `for (const x of changeset.removes)` (where `changeset:
    /// ComponentChangeset` from another module, `removes: Set<...>`) silently
    /// iterates 0 times because the iterable's static type is unknown and the
    /// SetValues wrap is skipped. See ECS demo-simple repro / #412.
    ///
    /// Only inserts entries that aren't already registered locally — the
    /// current module's own classes always win.
    pub fn seed_imported_class_fields(&mut self, seeds: &crate::ImportedClassFields) {
        self.imported_class_fields = Some(std::sync::Arc::clone(seeds));
    }

    /// Pre-seed class accessor names with cross-module class info collected
    /// from already-lowered dependencies. This lets constructor-field
    /// inference avoid creating data slots for inherited imported accessors.
    pub fn seed_imported_class_accessors(&mut self, seeds: &crate::ImportedClassAccessors) {
        self.imported_class_accessors = Some(std::sync::Arc::clone(seeds));
    }

    /// Issue #302: look up the declared type of a single instance field on a
    /// class. Returns `None` if the class isn't registered or the field
    /// name doesn't appear in the class's declared field list.
    pub(crate) fn lookup_class_field_type(
        &self,
        class_name: &str,
        field_name: &str,
    ) -> Option<&Type> {
        let fields = match self.class_field_types.get(class_name) {
            Some(fields) => fields,
            None => {
                self.asked_classes.note(class_name);
                self.imported_class_fields.as_ref()?.get(class_name)?
            }
        };
        fields
            .iter()
            .find(|(name, _)| name == field_name)
            .map(|(_, ty)| ty)
    }

    /// Issue #212: register the outer-scope LocalIds that a nested class
    /// captures. `lower_class_decl` calls this after extending the
    /// constructor; `Expr::New { class_name }` lowering looks it up and
    /// appends `LocalGet(id)` per captured id at every construction site.
    pub(crate) fn register_class_captures(&mut self, class_name: String, captures: Vec<LocalId>) {
        if let Some(entry) = self
            .class_captures
            .iter_mut()
            .find(|(n, _)| *n == class_name)
        {
            entry.1 = captures;
        } else {
            self.class_captures.push((class_name, captures));
        }
    }

    /// Look up the captured outer-scope LocalIds for a class. Returns `None`
    /// for plain (non-capturing) classes.
    /// Record that `class_name` keeps its captures in the class environment.
    pub(crate) fn register_class_env(&mut self, class_name: String) {
        self.class_env_classes.insert(class_name);
    }

    /// Whether `class_name`'s environment reads are guarded by evaluation.
    pub(crate) fn is_class_env_guarded(&self, class_name: &str) -> bool {
        self.class_env_guarded.contains(class_name)
    }

    /// Whether `class_name` keeps its captures in the class environment.
    pub(crate) fn is_class_env(&self, class_name: &str) -> bool {
        self.class_env_classes.contains(class_name)
    }

    /// Whether the class node spanning `span` is evaluated at most once.
    pub(crate) fn class_definition_runs_once(&self, span: swc_common::Span) -> bool {
        !(span.lo.0 == 0 && span.hi.0 == 0)
            && self.run_once_class_spans.contains(&(span.lo.0, span.hi.0))
    }

    pub(crate) fn lookup_class_captures(&self, class_name: &str) -> Option<&[LocalId]> {
        self.class_captures
            .iter()
            .find(|(n, _)| n == class_name)
            .map(|(_, c)| c.as_slice())
    }

    /// Issue #740: register a `let/const/var <let_name> = <ClassRef>` alias
    /// so `Expr::New { class_name: <let_name> }` can resolve to the
    /// underlying class for capture-forwarding purposes.
    pub(crate) fn register_let_class_alias(&mut self, let_name: String, class_name: String) {
        self.global_class_aliases.remove(&let_name);
        if let Some(entry) = self
            .let_class_aliases
            .iter_mut()
            .find(|(n, _)| *n == let_name)
        {
            entry.1 = class_name;
        } else {
            self.let_class_aliases.push((let_name, class_name));
        }
    }

    /// Register an alias whose value is the global intrinsic `class_name` read
    /// off `globalThis` (see `global_class_aliases`).
    pub(crate) fn register_global_class_alias(&mut self, let_name: String, class_name: String) {
        self.register_let_class_alias(let_name.clone(), class_name);
        self.global_class_aliases.insert(let_name);
    }

    pub(crate) fn is_global_class_alias(&self, name: &str) -> bool {
        self.global_class_aliases.contains(name)
    }

    /// Look up the underlying class name for a let/const/var alias. Walks
    /// the alias chain (`const B = A; const C = B` → C resolves to A's
    /// underlying class) up to a small depth to avoid runaway loops.
    pub(crate) fn resolve_class_alias(&self, name: &str) -> Option<String> {
        let mut cur = name.to_string();
        for _ in 0..8 {
            let next = self
                .let_class_aliases
                .iter()
                .find(|(n, _)| n == &cur)
                .map(|(_, c)| c.clone());
            match next {
                Some(n) if n != cur => cur = n,
                _ => break,
            }
        }
        if cur != name { Some(cur) } else { None }
    }

    pub(crate) fn register_class_statics(
        &mut self,
        class_name: String,
        static_fields: Vec<String>,
        static_methods: Vec<String>,
    ) {
        // Forward-scan (first-match-wins): index keeps the FIRST entry per name.
        let idx = self.class_statics.len();
        self.class_statics_index
            .entry(class_name.clone())
            .or_insert(idx);
        self.class_statics
            .push((class_name, static_fields, static_methods));
    }

    pub(crate) fn has_static_field(&self, class_name: &str, field_name: &str) -> bool {
        self.class_statics_index
            .get(class_name)
            .map(|&idx| self.class_statics[idx].1.iter().any(|f| f == field_name))
            .unwrap_or(false)
    }

    /// The class whose lexical inner-name binding `name` resolves to: the
    /// innermost class (current, then enclosing) whose own name is `name`,
    /// unless a local declared inside that class scope shadows it.
    pub(crate) fn resolve_class_inner_binding(&self, name: &str) -> Option<String> {
        self.nearest_class_inner_binding(name)
            .filter(|(_, shadowed)| !shadowed)
            .and_then(|(class, _)| class.map(str::to_string))
    }

    /// The registration key of the innermost class whose own name is `name`, and
    /// whether a local declared inside that class shadows the name here.
    fn nearest_class_inner_binding(&self, name: &str) -> Option<(Option<&str>, bool)> {
        let current = (
            self.current_class_inner_name.as_deref(),
            self.current_class.as_deref(),
            self.current_class_scope_depth,
        );
        let enclosing = self
            .enclosing_class_inner_names
            .iter()
            .rev()
            .map(|(inner, class, depth)| (Some(inner.as_str()), Some(class.as_str()), *depth));
        let (_, class, class_depth) = std::iter::once(current)
            .chain(enclosing)
            .find(|(inner, _, _)| *inner == Some(name))?;
        let shadowed_by_nearer_local = self
            .local_decl_scope_depth(name)
            .zip(class_depth)
            .is_some_and(|(local_depth, class_depth)| local_depth > class_depth);
        Some((class, shadowed_by_nearer_local))
    }

    /// Enter a class scope: the class being lowered so far (if it has an inner
    /// name) becomes an enclosing binding. Returns the stack length to restore.
    pub(crate) fn push_enclosing_class_inner_name(
        &mut self,
        inner: Option<&String>,
        class: Option<&String>,
        depth: Option<usize>,
    ) -> usize {
        let len = self.enclosing_class_inner_names.len();
        if let (Some(inner), Some(class)) = (inner, class) {
            self.enclosing_class_inner_names
                .push((inner.clone(), class.clone(), depth));
        }
        if let Some(entered) = self.current_class.clone() {
            self.note_in_class_bodies(&entered);
        }
        len
    }

    /// Notes `member`, a class or the id of a function that becomes one of the
    /// module, as written in the body of each class whose own name it can see.
    pub(crate) fn note_in_class_bodies(&mut self, member: &str) {
        let enclosing = self.enclosing_class_inner_names.iter();
        let current = self.current_class_inner_name.as_ref();
        let current = current.and(self.current_class.as_ref());
        let classes = enclosing.map(|(_, class, _)| class).chain(current);
        let classes: Vec<String> = classes.cloned().collect();
        if !classes.is_empty() {
            self.class_bodies.insert(member.to_string(), classes);
        }
    }

    /// The compiler-private self-binding local `name` resolves to while a
    /// per-evaluation class body is lowered (innermost first), unless a nearer
    /// local shadows it.
    pub(crate) fn resolve_class_self_binding(&self, name: &str) -> Option<LocalId> {
        let (_, binding_depth, binding_id) = self
            .class_expr_self_bindings
            .iter()
            .rev()
            .find(|(binding_name, _, _)| binding_name == name)?;
        let shadowed_by_nearer_local = self
            .local_decl_scope_depth(name)
            .is_some_and(|local_depth| local_depth > *binding_depth);
        (!shadowed_by_nearer_local).then_some(*binding_id)
    }

    /// #11157: may `<ident>.<static>` be lowered to a template-keyed
    /// `StaticFieldSet` / `StaticFieldGet`? Not when `ident` is a per-evaluation class's
    /// self-binding, and not for a class declaration lowered per evaluation at
    /// all: that class's statics are own properties of each evaluated class
    /// object, which is what every read of the binding sees. Nor when `ident` is
    /// a local not known to hold the class: the binding of a class expression
    /// is in its dead zone while the class's body runs its static elements.
    pub(crate) fn static_field_access_targets_template(
        &self,
        ident: &str,
        resolved_class: &str,
    ) -> bool {
        let holds_class = self.lookup_local(ident).is_none_or(|local| {
            self.inferred_class_bindings.class_key_for(local, ident) == Some(resolved_class)
        });
        holds_class
            && self.resolve_class_self_binding(ident).is_none()
            && !self.per_evaluation_class_decls.contains(resolved_class)
    }

    pub(crate) fn has_static_method(&self, class_name: &str, method_name: &str) -> bool {
        self.class_statics_index
            .get(class_name)
            .map(|&idx| self.class_statics[idx].2.iter().any(|m| m == method_name))
            .unwrap_or(false)
    }

    pub(crate) fn define_enum(
        &mut self,
        name: String,
        id: EnumId,
        members: Vec<(String, EnumValue)>,
    ) {
        self.enums.push((name, id, members));
    }

    /// Add the members of a later declaration of the enum `name` that it
    /// does not hold yet.
    pub(crate) fn extend_enum(&mut self, name: &str, members: Vec<(String, EnumValue)>) {
        if let Some((_, _, existing)) = self.enums.iter_mut().find(|(n, _, _)| n == name) {
            for (member, value) in members {
                if !existing.iter().any(|(m, _)| *m == member) {
                    existing.push((member, value));
                }
            }
        }
    }

    pub(crate) fn lookup_enum(&self, name: &str) -> Option<(EnumId, &[(String, EnumValue)])> {
        self.enums
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, id, members)| (*id, members.as_slice()))
    }

    /// The enum a reference to `name` reads. The enum table is flat: a nearer
    /// parameter or local hides the enum, and once a block's enum leaves scope
    /// with its local, an import of the same name is the binding again.
    /// `perry/ui` enums are themselves imports.
    pub(crate) fn enum_in_scope(&self, name: &str) -> Option<(EnumId, &[(String, EnumValue)])> {
        let found = self.lookup_enum(name)?;
        let is_the_binding = match self.lookup_local(name) {
            Some(id) => self.enum_locals.contains(&id),
            None => {
                !self.import_declaration_names.contains(name)
                    || matches!(self.lookup_native_module(name), Some(("perry/ui", _)))
            }
        };
        is_the_binding.then_some(found)
    }

    pub(crate) fn lookup_enum_member(
        &self,
        enum_name: &str,
        member_name: &str,
    ) -> Option<&EnumValue> {
        self.enums
            .iter()
            .find(|(n, _, _)| n == enum_name)
            .and_then(|(_, _, members)| {
                members
                    .iter()
                    .find(|(m, _)| m == member_name)
                    .map(|(_, v)| v)
            })
    }

    pub(crate) fn define_local(&mut self, name: String, ty: Type) -> LocalId {
        let id = self.fresh_local();
        // Tag as module-level only when declared outside any function AND any
        // block. `scope_depth == 0` keeps us at module top, `inside_block_scope
        // == 0` keeps us out of `{}`/if/while/for bodies (so per-iteration
        // `const captured = i` inside a top-level for loop stays per-iteration).
        if self.scope_depth == 0 && self.inside_block_scope == 0 {
            self.module_level_ids.insert(id);
        }
        self.locals.push((name, id, ty));
        id
    }

    /// The binding a `var` declaration of `name` names: ONE binding of the
    /// enclosing function (or script/module), whatever block, loop head or
    /// pattern the declarator stands in (ECMA-262 VarDeclaredNames; 10.2.11
    /// FunctionDeclarationInstantiation, 16.1.7 GlobalDeclarationInstantiation).
    /// The var pre-pass of the body (`predefine_var_bindings_in_function_body`,
    /// the module/script var pass) has already made that binding and put it in
    /// `var_hoisted_ids`; the innermost such binding of `name` is it, because
    /// between a declarator and its function only a catch parameter can shadow
    /// a `var` (anything else is an early error), and a catch parameter is not
    /// a hoisted binding. Only a body lowered without the pre-pass gets the
    /// binding made here. `ty` is the declarator's type, recorded on the
    /// binding as every `var` declarator does.
    pub(crate) fn var_binding(&mut self, name: &str, ty: Type) -> LocalId {
        let found = self
            .locals
            .iter_named(name)
            .find(|(_, (_, lid, _))| self.var_hoisted_ids.contains(lid))
            .map(|(pos, (_, lid, _))| (pos, *lid));
        if let Some((pos, id)) = found {
            *self.locals.type_mut_at(pos) = ty;
            return id;
        }
        let id = self.define_local(name.to_string(), ty);
        self.var_hoisted_ids.insert(id);
        id
    }

    /// The binding a `var` declarator of `name` WRITES when it runs (its
    /// initializer, or each iteration of a `for (var x in/of ...)` head):
    /// PutValue of the name resolved in the running lexical environment
    /// (14.3.2.1, 14.7.5.7). That is the function's `var` binding
    /// ([`Self::var_binding`]), except inside `catch (name)`, whose block may
    /// redeclare its simple parameter with `var` (Annex B.3.4): there the
    /// write goes to the catch parameter and the `var` binding keeps its value.
    pub(crate) fn var_declarator_target(&mut self, name: &str, ty: Type) -> LocalId {
        if self
            .catch_param_scopes
            .iter()
            .any(|scope| scope.contains(name))
            && let Some(id) = self.lookup_local(name)
            && !self.var_hoisted_ids.contains(&id)
        {
            return id;
        }
        self.var_binding(name, ty)
    }

    /// The binding a loop-head declarator (`for (<kind> name in/of ...)`,
    /// `for (<kind> name = ...; ...)`) binds: for `var` the function's one
    /// `var` binding the head writes ([`Self::var_declarator_target`]), for
    /// `let`/`const` a fresh binding of the loop.
    pub(crate) fn define_head_binding(
        &mut self,
        is_var: bool,
        name: &str,
        ty: Type,
        span: swc_common::Span,
    ) -> LocalId {
        if is_var {
            let id = self.var_declarator_target(name, ty);
            self.record_local_source_span(id, span);
            id
        } else {
            self.define_local_spanned(name.to_string(), ty, span)
        }
    }

    /// Define a user-visible local and retain its source declaration span for
    /// diagnostics and optimization reports.
    pub(crate) fn define_local_spanned(
        &mut self,
        name: String,
        ty: Type,
        span: swc_common::Span,
    ) -> LocalId {
        let id = self.define_local(name, ty);
        self.record_local_source_span(id, span);
        id
    }

    /// Attach a declaration span to an already-created local. This covers
    /// forward/hoisted registrations whose `LocalId` is allocated before the
    /// declaration itself is lowered.
    pub(crate) fn record_local_source_span(&mut self, id: LocalId, span: swc_common::Span) {
        if span.lo.0 == 0 || span.hi.0 <= span.lo.0 {
            return;
        }
        self.local_source_spans
            .entry(id)
            .or_insert(LocalSourceSpan {
                start: span.lo.0,
                end: span.hi.0,
            });
    }

    pub(crate) fn define_sloppy_implicit_global(&mut self, name: String) -> LocalId {
        if let Some((_, id, _)) = self
            .locals
            .iter()
            .rev()
            .find(|(n, id, _)| n == &name && self.sloppy_implicit_global_ids.contains(id))
        {
            return *id;
        }
        let id = self.fresh_local();
        self.module_level_ids.insert(id);
        self.sloppy_implicit_global_ids.insert(id);
        self.sloppy_implicit_globals.push((name.clone(), id));
        self.locals.push((name, id, Type::Any));
        id
    }

    /// Drop module-level LocalIds from a closure's `captures` list. Module-
    /// level variables are loaded directly from their global data slot inside
    /// the closure body (see `closures.rs` auto-loading pass), so passing them
    /// through the capture-slot mechanism races with the not-yet-assigned
    /// binding for `const f = () => f(...)` and stomps on state shared between
    /// sibling closures.
    pub(crate) fn filter_module_level_captures(&self, captures: Vec<LocalId>) -> Vec<LocalId> {
        captures
            .into_iter()
            .filter(|id| !self.module_level_ids.contains(id))
            .collect()
    }

    pub(crate) fn lookup_local(&self, name: &str) -> Option<LocalId> {
        self.locals.lookup(name)
    }

    /// Record that `id` holds a proxy. Called from the declarator lowering once
    /// the binding has a resolved `LocalId` and its initializer has lowered to
    /// `Expr::ProxyNew` (#7775).
    pub(crate) fn register_proxy_local(&mut self, id: LocalId) {
        self.proxy_local_ids.insert(id);
    }

    /// Record that `id` is initialized with `new Map(..)`, if `init` is one.
    pub(crate) fn note_new_map_local(&mut self, id: LocalId, init: Option<&swc_ecma_ast::Expr>) {
        if let Some(ty) = init.and_then(|e| super::for_head::new_map_type(self, e)) {
            self.new_map_locals.insert(id, ty);
        }
    }

    /// Is a bare `name` at THIS point in the lowering a proxy receiver?
    ///
    /// #7775: the answer is keyed on the resolved binding, not the spelling.
    /// `proxy_locals` is a module-wide, scope-blind name set — a `new Proxy`
    /// bound to `a` in one function made every other function's `a.prop` lower
    /// to `js_proxy_get`, which answers `undefined` on a non-proxy. Whenever the
    /// receiver resolves to a local we consult `proxy_local_ids` instead, so a
    /// same-named non-proxy binding is simply a different binding.
    ///
    /// KNOWN HOLE, stated plainly: a receiver that resolves to NO local (a bare
    /// global, or a module-level binding referenced from a function body lowered
    /// before that binding was pre-registered) still falls back to the name set,
    /// and is still scope-blind. That arm is kept because dropping it would
    /// regress genuine proxies reached through those paths.
    pub(crate) fn is_proxy_local(&self, name: &str) -> bool {
        match self.lookup_local(name) {
            Some(id) => self.proxy_local_ids.contains(&id),
            None => self.proxy_locals.contains(name),
        }
    }

    /// Like `lookup_local`, but only searches locals defined in the CURRENT
    /// function scope (at or after the most recent `enter_scope` mark). Used by
    /// function-declaration hoisting so a nested `function a` SHADOWS an
    /// outer-scope binding of the same name (fresh local + box) instead of
    /// reusing the outer local's box — which, when the outer binding is a
    /// closure-captured variable (a webpack chunk's `function a` require
    /// captured by an inner IIFE, with `function a` error-formatters in nested
    /// module factories), let the nested declaration overwrite the captured
    /// box at runtime.
    pub(crate) fn lookup_local_in_current_scope(&self, name: &str) -> Option<LocalId> {
        let scope_start = self.scope_local_marks.last().copied().unwrap_or(0);
        self.locals[scope_start..]
            .iter()
            .rev()
            .find(|(n, _, _)| n == name)
            .map(|(_, id, _)| *id)
    }

    pub(crate) fn lookup_local_index(&self, name: &str) -> Option<usize> {
        self.locals.lookup_index(name)
    }

    /// The function-scope depth at which the nearest local binding of `name`
    /// was declared, or `None` if there is no such binding. A binding's depth
    /// is the number of `enter_scope` (function/closure-boundary) marks that
    /// precede-or-equal its position in the locals stack — i.e. how deeply
    /// nested the function it lives in is. Used to resolve a bare-ident
    /// reference between a same-named `class` and a captured outer local by JS
    /// nearest-binding rules: the binding at the GREATER depth (nearer the
    /// reference) wins.
    pub(crate) fn local_decl_scope_depth(&self, name: &str) -> Option<usize> {
        let pos = self.lookup_local_index(name)?;
        let depth = self
            .scope_local_marks
            .iter()
            .filter(|&&mark| mark <= pos)
            .count();
        Some(depth)
    }

    /// Does a `class <name>` declared in (or lexically enclosing) the body
    /// being lowered SHADOW every same-named local binding currently visible?
    ///
    /// This is the JS nearest-binding rule for the three-way race between a
    /// class declaration, an outer-scope local of the same name, and a
    /// sibling-scope class whose name lingers in the inherited
    /// `forward_class_names` set:
    ///
    ///   * a local declared in the CURRENT scope (a param/`var`/`let` next to
    ///     the reference) always wins — the class cannot be nearer than that;
    ///   * otherwise the binding at the GREATER scope depth wins, so a class
    ///     declared inside a nested factory beats a module-scope `var` of the
    ///     same name, while a module-scope class loses to a factory-local.
    ///
    /// Single source of truth for the ident-read arm (`arm_ident.rs`) and the
    /// `new <Ident>` arm (`expr_new.rs`): they must agree, or the read resolves to the class
    /// while `new` reroutes through the outer local's slot (#8040).
    pub(crate) fn forward_class_shadows_local(&self, name: &str) -> bool {
        if !self.forward_class_names.contains(name) {
            return false;
        }
        if self.lookup_local_in_current_scope(name).is_some() {
            return false;
        }
        match (
            self.local_decl_scope_depth(name),
            self.forward_class_decl_depth.get(name).copied(),
        ) {
            (None, _) => true,       // no local at all: the class wins
            (Some(_), None) => true, // depth unknown: keep prior behavior
            (Some(local_depth), Some(class_depth)) => class_depth > local_depth,
        }
    }

    /// #5216: drop the most-recently-bound local named `name` (if any), e.g. a
    /// module-var the top-level pre-scan registered for `const ns =
    /// require("<native>")`. After this, a bare read of `name` resolves to its
    /// native-module / builtin-alias registration instead of an
    /// always-`undefined` `LocalGet`, matching how `import * as ns` (which
    /// never creates a local) behaves. Returns the removed `LocalId`.
    pub(crate) fn remove_local_binding(&mut self, name: &str) -> Option<LocalId> {
        let idx = self.lookup_local_index(name)?;
        let (_, id, _) = self.locals.remove(idx);
        self.pre_registered_module_vars.remove(name);
        self.pre_registered_module_var_decls.remove(name);
        Some(id)
    }

    pub(crate) fn push_with_env(&mut self, local_id: LocalId) {
        let local_mark = self.locals.len();
        self.with_env_stack.push(WithEnvFrame {
            local_id,
            local_mark,
        });
    }

    /// A frame whose own bindings start at `local_mark` (a function scope).
    pub(crate) fn push_with_env_at(&mut self, local_id: LocalId, local_mark: usize) {
        self.with_env_stack.push(WithEnvFrame {
            local_id,
            local_mark,
        });
    }

    pub(crate) fn pop_with_env(&mut self) {
        self.with_env_stack.pop();
    }

    pub(crate) fn active_with_envs_for_ident(&self, name: &str) -> Vec<LocalId> {
        // A sloppy implicit global is pushed where the assignment was lowered,
        // but it is a global binding: the object environments still come first
        // for it.
        let nearest_local_index = self.lookup_local_index(name).filter(|_| {
            !self
                .lookup_local(name)
                .is_some_and(|id| self.sloppy_implicit_global_ids.contains(&id))
        });
        let mut envs = Vec::new();
        for frame in self.with_env_stack.iter().rev() {
            if nearest_local_index.is_some_and(|idx| idx >= frame.local_mark) {
                break;
            }
            envs.push(frame.local_id);
        }
        envs
    }

    pub(crate) fn shadows_unqualified_global(&self, name: &str) -> bool {
        self.lookup_local(name).is_some()
            || self.lookup_func(name).is_some()
            || self.imported_functions_index.contains_key(name)
            || self.class_rename(name).is_some()
            || self.lookup_class(name).is_some()
    }

    /// Is the local `local` typed as the builtin class `class`? A type holds
    /// only a name, and a class, import or function that binds the name in the
    /// program is what the name means.
    pub(crate) fn local_is_builtin_instance(&self, local: &str, class: &str) -> bool {
        matches!(self.lookup_local_type(local), Some(Type::Named(name)) if name == class)
            && !self.shadows_unqualified_global(class)
    }

    pub(crate) fn lookup_local_type(&self, name: &str) -> Option<&Type> {
        self.locals.lookup_type(name)
    }

    pub(crate) fn lookup_local_type_by_id(&self, id: LocalId) -> Option<&Type> {
        self.locals.lookup_type_by_id(id)
    }

    pub(crate) fn lookup_func(&self, name: &str) -> Option<FuncId> {
        self.functions_index
            .get(name)
            .map(|&idx| self.functions[idx].1)
    }

    pub(crate) fn register_func(&mut self, name: String, id: FuncId) {
        let idx = self.functions.len();
        self.functions_index.insert(name.clone(), idx);
        self.functions.push((name, id));
    }

    pub(crate) fn register_class(&mut self, name: String, id: ClassId) {
        let idx = self.classes.len();
        self.classes_index.insert(name.clone(), idx);
        self.classes.push((name, id));
    }

    /// Phase 3: synthesize (or retrieve) an anon class for a closed-shape object
    /// literal. `field_shapes` is parallel to the literal's source-declared
    /// properties — source order is preserved so the anon class's field layout
    /// matches JS evaluation order. Returns the synthetic class name.
    ///
    /// The synthesized class has fields with `init: None`. Each literal's
    /// values are stored via per-literal `PropertySet` statements emitted
    /// after the allocation at the Object-arm call site (wrapped in an
    /// `Expr::Sequence`). This preserves the per-literal values under
    /// shape-deduplication — earlier versions put the init values on the
    /// class itself, which meant dedup'd classes silently kept only the
    /// FIRST literal's values (every subsequent `{name:"b",…}` saw the
    /// original `{name:"a",…}` inits — broke `arr.map(x => x.name)` into
    /// `[a, a, a, a]`).
    pub(crate) fn synthesize_anon_shape_class(
        &mut self,
        field_shapes: &[(String, Type)],
        byte_offset: u32,
    ) -> String {
        // Canonical shape key: each field as `name:tag` joined by ',' in source
        // order. Different declaration orders -> different classes (preserves
        // JS eval order). Type tag is a coarse primitive fingerprint so two
        // literals with identical names but Number vs String fields don't
        // share a misleading class.
        fn tag(ty: &Type) -> &'static str {
            match ty {
                Type::Number => "n",
                Type::Int32 => "i",
                Type::String => "s",
                Type::Boolean => "b",
                Type::BigInt => "B",
                Type::Null => "N",
                Type::Void => "v",
                Type::Array(_) => "a",
                Type::Object(_) => "o",
                Type::Function(_) => "f",
                Type::Named(_) => "c",
                Type::Promise(_) => "p",
                _ => "?",
            }
        }
        let mut shape_key = String::new();
        for (name, ty) in field_shapes {
            shape_key.push_str(name);
            shape_key.push(':');
            shape_key.push_str(tag(ty));
            shape_key.push(',');
        }
        self.mint_anon_shape_class(shape_key, field_shapes, 0, byte_offset)
    }

    /// #6812 (w16): mint a UNIQUE per-source-site 0-field anon-shape class
    /// for an EMPTY object literal (`{}`). Unlike
    /// [`Self::synthesize_anon_shape_class`], the dedup key is the SITE
    /// (source path + byte offset), not the field shape — every `{}`
    /// occurrence gets its own class_id. That gives builder-pattern objects
    /// a learnable identity: the runtime's learned inline sizing
    /// (`note_learned_inline_fields` / `learned_inline_field_count`, keyed
    /// by class_id) can attribute overflow growth to this site and
    /// right-size later allocations so all fields land inline, and the
    /// static-key write PIC's `class_id != 0` gate admits the objects. An
    /// empty literal that never grows allocates exactly as before (learned
    /// width 0 keeps the INLINE_SLOT_FLOOR minimum).
    /// `width_hint` (#6812 w16): compile-time proven builder width — see
    /// [`crate::Class::alloc_width_hint`]. 0 = rely on runtime learning only.
    pub(crate) fn synthesize_empty_site_class(
        &mut self,
        byte_offset: u32,
        width_hint: u32,
    ) -> String {
        let site_key = format!("@empty-site:{}:{}", self.baked_source_path(), byte_offset);
        self.mint_anon_shape_class(site_key, &[], width_hint, byte_offset)
    }

    fn mint_anon_shape_class(
        &mut self,
        shape_key: String,
        field_shapes: &[(String, Type)],
        alloc_width_hint: u32,
        // Source offset of the construct that mints the class; its
        // synthesized constructor stands there.
        byte_offset: u32,
    ) -> String {
        // Field names in source order, so a call-site can recover a config
        // object's keys after the literal is lowered to `New { class_name }`.
        let field_names: Vec<String> = field_shapes.iter().map(|(name, _)| name.clone()).collect();

        if let Some(existing) = self.anon_shape_classes.get(&shape_key) {
            self.anon_shape_fields
                .entry(existing.clone())
                .or_insert(field_names);
            return existing.clone();
        }

        // Content-addressed name: FNV-1a hash of the canonical shape_key.
        // Same shape across different modules produces the same name, so
        // cross-module method inlining (which copies a body verbatim into
        // a sibling module) doesn't accidentally bind to a same-named but
        // different-shaped class in the destination.
        //
        // The pre-fix scheme (`__AnonShape_<per-module-counter>`) collided
        // when two modules each minted a class for their own first
        // closed-shape literal — both got `__AnonShape_0` for unrelated
        // shapes, and the inliner's body-rewrite resolved the cross-module
        // reference to the destination's local `__AnonShape_0`. Symptom:
        // a 4-field command literal in `CommandBuffer.set` round-tripped
        // as a 2-field component literal `{ x, y }`, silently dropping
        // `entityId` / `componentType` and producing 0 entities post-sync.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in shape_key.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let class_name = format!("__AnonShape_{:016x}", h);
        let class_id = self.fresh_class(&class_name);

        // Fields have `init: None` — each literal's values are passed as
        // positional constructor args, so the class stays shape-only (no
        // per-literal state). See the method doc comment for why this
        // matters under shape-deduplication.
        let fields: Vec<ClassField> = field_shapes
            .iter()
            .map(|(name, ty)| ClassField {
                byte_offset,
                origin: crate::ClassFieldOrigin::Definition,
                name: name.clone(),
                key_expr: None,
                ty: ty.clone(),
                init: None,
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            })
            .collect();

        // Synthesize a constructor `(f1, f2, ...) => { this.f1 = f1; this.f2 = f2; ... }`.
        // `Expr::New { args }` at call sites passes each literal's values
        // in field-declaration order; the constructor body assigns them.
        // PropertySet's direct-GEP path fires because `this` resolves to
        // the anon class via the usual class_stack/this_stack dance in
        // lower_call.rs::lower_new.
        let mut ctor_params: Vec<Param> = Vec::with_capacity(field_shapes.len());
        let mut ctor_body: Vec<Stmt> = Vec::with_capacity(field_shapes.len());
        for (name, ty) in field_shapes {
            let param_id = self.fresh_local();
            ctor_params.push(Param {
                byte_offset,
                id: param_id,
                name: name.clone(),
                ty: ty.clone(),
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            });
            ctor_body.push(Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: name.clone(),
                value: Box::new(Expr::LocalGet(param_id)),
                byte_offset,
                byte_end: 0,
            }));
        }
        let constructor = Function {
            byte_offset,
            id: self.fresh_func(),
            name: "constructor".to_string(),
            type_params: Vec::new(),
            params: ctor_params,
            return_type: Type::Void,
            body: ctor_body,
            is_async: false,
            is_generator: false,
            is_strict: true,
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
        };

        // Register in the name->id index so lookup_class finds it, and push to
        // pending_classes so it flushes into module.classes after the enclosing
        // statement finishes lowering (same pattern as anonymous class
        // expressions — see `ast::Expr::Class` arm in lower_expr).
        self.register_class(class_name.clone(), class_id);
        self.pending_classes.push(Class {
            id: class_id,
            name: class_name.clone(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields,
            constructor: Some(constructor),
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            aliases: Vec::new(),
            // Synthetic anon-shape class; no static fields, so static-init
            // timing is irrelevant.
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint,
            specialized_from: None,
        });

        self.anon_shape_classes
            .insert(shape_key, class_name.clone());
        self.anon_shape_fields
            .insert(class_name.clone(), field_names);
        class_name
    }

    /// The class of `__perry_declared_keys(k1, k2, ...)` (null prototype) or
    /// `__perry_declared_keys_object(...)` (`%Object.prototype%`): no
    /// constructor, one `ClassFieldOrigin::Declared` field per key in the
    /// given order ([`crate::Class::is_declared_keys_record`]).
    /// Content-addressed like the anon-shape classes, so equal key lists
    /// share one name.
    pub(crate) fn synthesize_declared_keys_class(
        &mut self,
        keys: &[String],
        null_proto: bool,
        byte_offset: u32,
    ) -> String {
        let shape_key = format!("@declared-keys:{null_proto}:{}", keys.join("\u{0}"));
        if let Some(existing) = self.anon_shape_classes.get(&shape_key) {
            return existing.clone();
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for b in shape_key.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        let prefix = if null_proto {
            crate::DECLARED_KEYS_CLASS_PREFIX
        } else {
            crate::DECLARED_KEYS_OBJECT_CLASS_PREFIX
        };
        let class_name = format!("{prefix}{h:016x}");
        let class_id = self.fresh_class(&class_name);
        let fields: Vec<ClassField> = keys
            .iter()
            .map(|name| ClassField {
                byte_offset,
                origin: crate::ClassFieldOrigin::Declared,
                name: name.clone(),
                key_expr: None,
                ty: Type::Any,
                init: None,
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            })
            .collect();
        self.register_class(class_name.clone(), class_id);
        self.pending_classes.push(Class {
            id: class_id,
            name: class_name.clone(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields,
            constructor: None,
            methods: Vec::new(),
            getters: Vec::new(),
            setters: Vec::new(),
            static_accessor_names: Vec::new(),
            static_accessor_fn_ids: Vec::new(),
            static_fields: Vec::new(),
            static_methods: Vec::new(),
            computed_members: Vec::new(),
            decorators: Vec::new(),
            is_exported: false,
            aliases: Vec::new(),
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
        });
        self.anon_shape_classes
            .insert(shape_key, class_name.clone());
        class_name
    }

    pub(crate) fn lookup_func_name(&self, func_id: FuncId) -> Option<&str> {
        self.functions
            .iter()
            .find(|(_, id)| *id == func_id)
            .map(|(name, _)| name.as_str())
    }

    pub(crate) fn record_func_defaults(&mut self, func: FuncId, params: &[Param]) {
        self.func_defaults.push(FuncDefaults {
            func,
            defaults: params.iter().map(|p| p.default.clone()).collect(),
            rest_idx: params.iter().position(|p| p.is_rest),
            has_synthetic_arguments: params.last().is_some_and(|p| p.arguments_object.is_some()),
        });
    }

    pub(crate) fn lookup_func_defaults(&self, func_id: FuncId) -> Option<&FuncDefaults> {
        self.func_defaults.iter().find(|f| f.func == func_id)
    }

    /// True when `name` reads the global `WebSocket` (Perry's native client,
    /// served by perry-ext-ws): not an import binding, not a local and not a
    /// class in scope. npm `ws` compiles from source, so an imported or
    /// `require`d `WebSocket` is that package's JS class and must not be
    /// tagged as the native client.
    pub(crate) fn names_global_websocket(&self, name: &str) -> bool {
        name == "WebSocket"
            && !self.imported_functions_index.contains_key(name)
            && self.lookup_local(name).is_none()
            && self.lookup_class(name).is_none()
    }

    pub(crate) fn lookup_imported_func(&self, name: &str) -> Option<&str> {
        self.imported_functions_index
            .get(name)
            .filter(|_| !self.import_is_shadowed(name))
            .map(|&idx| self.imported_functions[idx].1.as_str())
    }

    pub(crate) fn register_imported_func(&mut self, local_name: String, original_name: String) {
        if let Some(&idx) = self.imported_functions_index.get(&local_name) {
            self.imported_functions[idx].1 = original_name;
            return;
        }
        let idx = self.imported_functions.len();
        self.imported_functions_index
            .insert(local_name.clone(), idx);
        self.imported_functions.push((local_name, original_name));
    }

    pub(crate) fn register_builtin_named_import(
        &mut self,
        local_name: String,
        module_name: String,
        exported_name: String,
    ) {
        self.builtin_named_imports
            .push((local_name, module_name, exported_name));
    }

    pub(crate) fn lookup_builtin_named_import(&self, name: &str) -> Option<(&str, &str)> {
        self.builtin_named_imports
            .iter()
            .find(|(local, _, _)| local == name)
            .filter(|_| !self.import_is_shadowed(name))
            .map(|(_, module, exported)| (module.as_str(), exported.as_str()))
    }

    /// Every overload of `name` adds its types to the first one's, which are
    /// those a call is lowered by.
    pub(crate) fn register_extern_func_types(
        &mut self,
        name: String,
        param_types: Vec<Type>,
        return_type: Type,
    ) {
        if let Some((_, first, _)) = self.extern_func_types.iter_mut().find(|f| f.0 == name) {
            for (at, first) in first.iter_mut().enumerate() {
                let other = param_types.get(at).cloned().unwrap_or(Type::Void);
                if *first != other {
                    *first = Type::Union(vec![first.clone(), other]);
                }
            }
        }
        self.extern_func_types
            .push((name, param_types, return_type));
    }

    pub(crate) fn lookup_extern_func_types(&self, name: &str) -> Option<(&Vec<Type>, &Type)> {
        self.extern_func_types
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, params, ret)| (params, ret))
    }

    /// Stable per-module salt for class-capture field names (see
    /// `crate::cap_fields`). Reuses the tagged-template site salt — a stable
    /// hash of the module's source path.
    pub(crate) fn cap_salt(&self) -> u64 {
        self.tagged_template_site_salt
    }

    pub(crate) fn register_native_module(
        &mut self,
        local_name: String,
        module_name: String,
        method_name: Option<String>,
    ) {
        // Forward-scan (first-match-wins) semantics: only record the FIRST
        // index for a name so lookups match the old `.iter().find()`.
        let idx = self.native_modules.len();
        self.native_modules_index
            .entry(local_name.clone())
            .or_insert(idx);
        self.native_modules
            .push((local_name, module_name, method_name));
    }

    /// `name` is bound by an import (or a native `require`) somewhere in the
    /// module, whether or not a nearer binding hides it here. A class that
    /// takes such a name needs its own registration key: codegen and the class
    /// table know the import by that name.
    pub(crate) fn names_import(&self, name: &str) -> bool {
        self.import_declaration_names.contains(name)
            || self.imported_functions_index.contains_key(name)
            || self.native_modules_index.contains_key(name)
    }

    /// A declaration nearer than the module scope hides the import `name`. An
    /// `import` binds at module scope, where redeclaring it is an early error,
    /// so any class, function or local in scope is the nearer one. A `require`
    /// binding has its own scope, which `module_shadow_stack` tracks.
    fn import_is_shadowed(&self, name: &str) -> bool {
        self.import_declaration_names.contains(name)
            && (self.class_rename(name).is_some()
                || self.resolve_class_inner_binding(name).is_some()
                || self.lookup_func(name).is_some()
                || self.lookup_local(name).is_some())
    }

    pub(crate) fn lookup_native_module(&self, name: &str) -> Option<(&str, Option<&str>)> {
        // #wall5: a local binding (function parameter / `const`) named the same
        // as a registered native module (`url`, `util`, `path`, …) SHADOWS that
        // module within its scope — `native_modules_index` is module-global and
        // first-match-wins, so without this a nested `function(url){ url.push() }`
        // (a local array) or undici's own `util` object would route `url.push` /
        // `util.isStream` through the node-module dispatch and the
        // unimplemented-API gate fires (Next.js app-page-turbo: 88× `url.push`,
        // 84× `util.destroy`, the `url.o` render throw). Mirrors the scope-aware
        // `native_instances` shadowing (shadow_native_instance / truncate).
        if self.module_shadow_stack.iter().any(|n| n == name) {
            return None;
        }
        let index = self.native_modules_index.get(name);
        let visible = index.filter(|_| !self.import_is_shadowed(name));
        visible.map(|&idx| {
            let (_, m, method) = &self.native_modules[idx];
            (m.as_str(), method.as_ref().map(|s| s.as_str()))
        })
    }

    /// The `node:crypto` constructor `name` was imported as, when its instances
    /// are native handles whose members resolve at run time. Tagging one as a
    /// typed native instance sends its calls to table rows that do not exist.
    pub(crate) fn crypto_handle_constructor(&self, name: &str) -> Option<&str> {
        match self.lookup_native_module(name) {
            Some(("crypto" | "node:crypto", Some(export)))
                if perry_dispatch::native_callable_exports::CRYPTO_HANDLE_CONSTRUCTORS
                    .contains(&export) =>
            {
                Some(export)
            }
            _ => None,
        }
    }

    pub(crate) fn register_native_profile_type_alias(
        &mut self,
        local_name: String,
        imported_name: &str,
    ) {
        let canonical = match imported_name {
            "i8" => "PerryI8",
            "i16" => "PerryI16",
            "u8" | "byte" => "PerryU8",
            "u16" => "PerryU16",
            "u32" => "PerryU32",
            "u64" => "PerryBigU64",
            "usize" => "PerryUSize",
            "isize" => "PerryISize",
            "i32" => "PerryI32",
            "i64" => "PerryBigI64",
            "f32" => "PerryF32",
            "f64" => "PerryF64",
            "pod" => "PerryPod",
            "PodView" => "PerryPodView",
            "NativeArena" => "NativeArena",
            _ => return,
        };
        self.native_profile_type_aliases
            .insert(local_name, canonical.to_string());
    }

    pub(crate) fn resolve_native_profile_type_alias(&self, name: &str) -> Option<&str> {
        self.native_profile_type_aliases
            .get(name)
            .map(String::as_str)
    }

    /// #wall5: shadow a native-module name for the current scope IF it is a
    /// registered module (so a local/param of that name resolves as a value, not
    /// the module). No-op for non-module names. Restore with
    /// `truncate_module_shadow` at scope exit. Parallel to
    /// `shadow_native_instance_if_present`.
    pub(crate) fn shadow_native_module_if_present(&mut self, name: &str) {
        // `import_is_shadowed` resolves an `import` against the live scopes.
        if self.native_modules_index.contains_key(name)
            && !self.import_declaration_names.contains(name)
        {
            self.module_shadow_stack.push(name.to_string());
        }
    }

    pub(crate) fn register_builtin_module_alias(
        &mut self,
        local_name: String,
        module_name: String,
    ) {
        let idx = self.builtin_module_aliases.len();
        self.builtin_module_aliases_index
            .insert(local_name.clone(), idx);
        self.builtin_module_aliases.push((local_name, module_name));
    }

    pub(crate) fn lookup_builtin_module_alias(&self, name: &str) -> Option<&str> {
        self.builtin_module_aliases_index
            .get(name)
            .filter(|_| !self.import_is_shadowed(name))
            .map(|&idx| self.builtin_module_aliases[idx].1.as_str())
    }

    /// Does `name` denote `module` as a builtin namespace at this point?
    ///
    /// Canonical names such as `fs` and `path` are accepted for the historical
    /// implicit-namespace lowering when no ordinary binding shadows them. Imports
    /// may use any registered alias; the native-module shadow stack records
    /// when an inner local masks one of those aliases.
    ///
    /// #11336: a binding imported from a *source* module shadows the canonical
    /// name too. `import * as crypto from "./utils"` — or CommonJS
    /// `const crypto = require('./utils')`, which the CJS wrap hoists to an
    /// import — is not a local, so the implicit arm used to claim it, and
    /// `crypto.sha256(buf)` lowered to Perry's hex-digest intrinsic instead of
    /// calling the module's own `sha256`. node-postgres names its WebCrypto
    /// helper module exactly that, which broke every scram-sha-256 login.
    /// Native imports never register an imported function (they register an
    /// alias, checked above), so this only ever removes a false match.
    pub(crate) fn is_builtin_module_namespace(&self, name: &str, module: &str) -> bool {
        let alias_matches = self.lookup_builtin_module_alias(name) == Some(module)
            && !self.module_shadow_stack.iter().any(|shadow| shadow == name);
        alias_matches || (name == module && !self.shadows_unqualified_global(name))
    }

    /// #1750: record `const w = <root>.win32` / `.posix` so that later
    /// `w.<method>(...)` calls dispatch like `path.<sub>.<method>(...)`. The
    /// root identifier is stored unresolved (imports aren't processed yet at
    /// pre-scan time); the `path` check happens when the call is lowered.
    pub(crate) fn register_subns_path_alias(&mut self, local: String, root: String, sub: String) {
        self.subns_path_aliases.insert(local, (root, sub));
    }

    /// Look up a local recorded by `register_subns_path_alias`, returning
    /// `(root_identifier_name, sub_namespace)`.
    pub(crate) fn lookup_subns_path_alias(&self, name: &str) -> Option<(&str, &str)> {
        self.subns_path_aliases
            .get(name)
            .map(|(root, sub)| (root.as_str(), sub.as_str()))
    }

    /// Register `local_name` as a native instance of `module_name`/`class_name`.
    /// Returns `false` (a no-op) when the package is a `perry.compilePackages`
    /// override (#5137) — callers that gate a side effect on successful
    /// registration (e.g. `protect_native_param`) must check this.
    pub(crate) fn register_native_instance(
        &mut self,
        local_name: String,
        module_name: String,
        class_name: String,
    ) -> bool {
        #[cfg(feature = "native-frontend-host")]
        if super::native_host::constructor_name(&module_name)
            || super::native_host::constructor_name(&class_name)
        {
            return false;
        }

        if crate::is_bs3_owner(&module_name) {
            return false;
        }
        nativeinst_registry_diag("register", &local_name, &module_name, &class_name);
        // #5137: if the user opted this package into `perry.compilePackages`,
        // its real npm source is being compiled and the binding resolves to
        // the compiled-from-source class. Registering a native instance here
        // would re-route the instance's fluent methods (`new Command()` →
        // `.name()`/`.option()`/`.parse()`) to the `js_commander_*` native
        // shim that was deliberately kept off the import path — so the call
        // emits an FFI reference the source-compile build never links (or, in
        // a shimless build, returns `undefined`). Back off so the source class
        // is used. `is_native_module` already makes the same back-off for the
        // import-resolution side (#665).
        if is_compile_package_override(&module_name) {
            return false;
        }
        // An EventEmitter is an ordinary object whose methods live on
        // `EventEmitter.prototype` (#10508): calls on it are ordinary method
        // calls, never native-table rows. The binding still hides an outer
        // native instance of the same name.
        if module_name == "events" {
            if self.lookup_native_instance(&local_name).is_some() {
                self.shadow_native_instance(local_name);
            }
            return false;
        }
        // Push the new index onto this name's shadow stack (innermost last).
        let idx = self.native_instances.len();
        self.native_instances_index
            .entry(local_name.clone())
            .or_default()
            .push(idx);
        self.native_instances
            .push((local_name, module_name, class_name));
        true
    }

    /// Shadow any prior native-instance tag for `local_name` by pushing a
    /// tombstone (empty module). `native_instances` is module-global and
    /// last-match-wins, so without this a fresh binding of a name that an
    /// unrelated `new FormData()`/`new Response()`/etc. earlier registered
    /// (e.g. a minified bundle reusing the local `i`) would inherit the stale
    /// native tag — routing a plain `i.exports` read through FormData's native
    /// method dispatch (→ 0) instead of an ordinary property read. A real
    /// native binding re-registers AFTER this tombstone, so last-match-wins
    /// keeps the correct tag. (Next.js app-page-turbo `require` fix.)
    pub(crate) fn shadow_native_instance(&mut self, local_name: String) {
        self.native_instances
            .push((local_name, String::new(), String::new()));
    }

    /// Tombstone a stale native-instance tag for `name` ONLY if one is currently
    /// live, so a fresh binding (var-decl OR function parameter) of that name
    /// shadows it. A function PARAMETER named the same as a leaked native
    /// instance (e.g. a minified `function(e){…}` whose `e` collides with an
    /// earlier `e = new Response()` in another factory) must NOT route
    /// `e.<method>` through the stale native dispatch — that folds named reads to
    /// 0 (the same class as the Fragment `i.exports` wall, but for params: in
    /// the Next.js app-page bundle superstruct's `enums(e){ e.map(…).join() }`
    /// saw `e.map`/`e.length`/`e.constructor` all read 0 while `e[0]` and
    /// `Array.prototype.map.call(e)` worked → `(number).join is not a function`).
    pub(crate) fn shadow_native_instance_if_present(&mut self, name: &str) {
        // A pre-scan registered this exact param name as a native instance for
        // the callback now being lowered (e.g. `res` for a request handler).
        // That tag is the FRESH, intended one — the
        // param IS the native instance — so its own param binding must NOT
        // tombstone it. One-shot: consume the protection so a later, unrelated
        // param of the same name still shadows a genuinely stale tag.
        // Consume only when this binding is at the depth the pre-scan anchored
        // the protection to (the callback's own param scope). A same-named
        // binding at any other depth must NOT consume it; `exit_scope` drops a
        // never-consumed entry when the callback scope unwinds.
        if self.prescan_protected_native_params.get(name).copied() == Some(self.scope_depth) {
            self.prescan_protected_native_params.remove(name);
            return;
        }
        if self.lookup_native_instance(name).is_some() {
            self.shadow_native_instance(name.to_string());
        }
    }

    /// Mark `name` as a pre-scan-designated native-instance param so the very
    /// next `shadow_native_instance_if_present(name)` (the callback's own param
    /// binding) skips tombstoning it. The pre-scan runs in the CALLER's scope,
    /// one level above the callback, so anchor to `scope_depth + 1` (the
    /// callback's param scope): the consume matches at exactly that depth, and a
    /// never-consumed entry is dropped when the callback scope exits — it can't
    /// linger into the caller scope and shadow a later, unrelated same-named
    /// binding. See `prescan_protected_native_params`.
    pub(crate) fn protect_native_param(&mut self, name: String) {
        self.prescan_protected_native_params
            .insert(name, self.scope_depth + 1);
    }

    /// Truncate `native_instances` back to `mark`, keeping the
    /// `native_instances_index` shadow stacks in sync: every recorded index
    /// `>= mark` is popped (these belong to bindings whose scope is exiting),
    /// re-exposing any earlier (outer-scope) binding of the same name. Empty
    /// stacks are removed to keep the map small. Use this instead of calling
    /// `native_instances.truncate(..)` directly.
    pub(crate) fn truncate_native_instances(&mut self, mark: usize) {
        if self.native_instances.len() <= mark {
            return;
        }
        self.native_instances.truncate(mark);
        // Drop indices >= mark from each name's shadow stack, re-exposing any
        // earlier (outer-scope) binding. The map is keyed by distinct
        // native-instance names (bounded, not proportional to class count), so
        // this stays cheap.
        self.native_instances_index.retain(|_, stack| {
            while stack.last().is_some_and(|&i| i >= mark) {
                stack.pop();
            }
            !stack.is_empty()
        });
    }

    /// #1483: resolve a parameter's declared type name to a perry/ui widget
    /// class that uses handle-based instance dispatch (Canvas, State, ...).
    /// Returns the canonical widget name (e.g. "Canvas") when `type_name`
    /// refers to a perry/ui widget — whether via its value-import name
    /// (`canvas: Canvas`) or a type-only import alias (`type Canvas as
    /// CanvasType` → `canvas: CanvasType`). Returns `None` otherwise, so a
    /// user class that merely shares a name with a widget isn't mis-tagged
    /// (resolution requires an actual perry/ui import).
    pub(crate) fn resolve_perry_ui_widget_type(&self, type_name: &str) -> Option<String> {
        // Value import: `import { Canvas } from "perry/ui"`.
        if let Some(("perry/ui", Some(widget))) = self.lookup_native_module(type_name)
            && perry_ui_handle_widget(widget)
        {
            return Some(widget.to_string());
        }
        // Type-only import, possibly aliased: `import { type Canvas as CanvasType }`.
        self.ui_widget_type_aliases.get(type_name).cloned()
    }

    pub(crate) fn lookup_native_instance(&self, name: &str) -> Option<(&str, &str)> {
        fn exposes_plain_object_fields(module: &str, class: &str) -> bool {
            // `node:module`'s CommonJS Module constructor returns an ordinary
            // heap object with data fields (`id`, `path`, `exports`, ...).
            // Rewriting those reads as native receiver methods makes them
            // miss the object's actual properties.
            matches!((module, class), ("module", "Module") | ("repl", _))
        }

        // Tombstone shadowing (see `shadow_native_instance`): if the most
        // recent `native_instances` entry for `name` is a tombstone (empty
        // module), this binding deliberately shadows any older native tag of
        // the same name — resolve to no native instance so the read/call
        // lowers as an ordinary property access.
        if let Some((_, module, _)) = self
            .native_instances
            .iter()
            .rev()
            .find(|(n, _, _)| n == name)
            && module.is_empty()
        {
            return None;
        }

        // Issue #1132 — walk the scoped instances back-to-front so a
        // later (inner-scope) registration shadows an earlier
        // (outer-scope) one with the same name. `native_instances` is
        // a push-only Vec ordered by registration; an inner arrow
        // callback that re-binds a name already tagged by an outer
        // callback (the classic `createServer((req, res) => httpGet(…,
        // (res) => …))` shape) pushes its tag AFTER the outer one, so
        // last-match-wins is the correct lexical-shadowing direction.
        // (Pre-fix this was `.iter().find()` — first-match — so the
        // inner `res` always resolved to the outer `("http",
        // "ServerResponse")` tag and `res.on('data')` misrouted
        // through ServerResponse dispatch instead of IncomingMessage.)
        //
        // Indexed (#5271): `native_instances_index[name]` is the shadow stack
        // of indices for this name, innermost (last) on top — so the top index
        // is exactly the entry the old `.rev().find()` would have selected.
        // The `exposes_plain_object_fields` filter is then applied to THAT
        // entry only (matching `.find().filter()`, which never falls through to
        // an earlier match when the top one is filtered out).
        self.native_instances_index
            .get(name)
            .and_then(|stack| stack.last())
            .map(|&idx| &self.native_instances[idx])
            // `node:repl` constructors allocate real heap objects/errors with
            // bound methods; routing them through handle-dispatch native
            // getters turns ordinary fields like `Recoverable.err` into
            // zero-arg FFI calls.
            .filter(|(_, module, class)| !exposes_plain_object_fields(module, class))
            .map(|(_, module, class)| (module.as_str(), class.as_str()))
            .or_else(|| {
                // #9847/#9858: assignment-derived native tags use the
                // RESOLVED binding, not the spelling. Consulted before the
                // name-keyed module-wide table below, so a same-named binding
                // in another function is simply a different binding and cannot
                // inherit the tag. A different binding has a different
                // `LocalId`, so no scope-exit truncation is needed here.
                //
                // This arm sits on the miss path of every identifier property
                // access, so short-circuit the common module that has no
                // bare-assignment native handle at all before touching the
                // locals index.
                if self.local_id_native_instances.is_empty() {
                    return None;
                }
                let id = self.lookup_local(name)?;
                self.local_id_native_instances
                    .get(&id)
                    .filter(|(module, class)| !exposes_plain_object_fields(module, class))
                    .map(|(module, class)| (module.as_str(), class.as_str()))
            })
            .or_else(|| {
                // Check module-level instances (survive scope exits).
                // Same last-match-wins rule for consistency — the index stores
                // the LAST pushed entry per name.
                //
                // #9847 KNOWN HOLE, stated plainly (the same one #7775 left for
                // proxies): a receiver that resolves to NO local — a bare
                // global, or a module-level binding referenced from a function
                // body lowered before that binding was pre-registered — is
                // still answered by spelling alone. That arm is kept because
                // dropping it would regress the genuine cross-function handles
                // that reach the lowering only through a name.
                self.module_native_instances_index
                    .get(name)
                    .map(|&idx| &self.module_native_instances[idx])
                    .filter(|(_, module, class)| !exposes_plain_object_fields(module, class))
                    .map(|(_, module, class)| (module.as_str(), class.as_str()))
            })
    }

    pub(crate) fn lookup_func_return_native_instance(
        &self,
        func_name: &str,
    ) -> Option<(&str, &str)> {
        // Forward-scan (first-match-wins): index keeps the FIRST pushed entry.
        self.func_return_native_instances_index
            .get(func_name)
            .map(|&idx| {
                let (_, module, class) = &self.func_return_native_instances[idx];
                (module.as_str(), class.as_str())
            })
    }

    /// Push a function-return native instance (push-only, never truncated) and
    /// update its perf index. `lookup_func_return_native_instance` scanned
    /// FORWARD (first-match-wins), so the index keeps the FIRST pushed entry.
    pub(crate) fn push_func_return_native_instance(&mut self, entry: (String, String, String)) {
        let idx = self.func_return_native_instances.len();
        self.func_return_native_instances_index
            .entry(entry.0.clone())
            .or_insert(idx);
        self.func_return_native_instances.push(entry);
    }

    /// Push a module-level native instance (module-scoped, never truncated)
    /// and update its perf index. `lookup_native_instance`'s fallback arm
    /// scans these in reverse (last-match-wins), so the index stores the LAST
    /// pushed entry per name (overwrite).
    pub(crate) fn push_module_native_instance(&mut self, entry: (String, String, String)) {
        nativeinst_registry_diag("push_module", &entry.0, &entry.1, &entry.2);
        let idx = self.module_native_instances.len();
        self.module_native_instances_index
            .insert(entry.0.clone(), idx);
        self.module_native_instances.push(entry);
    }

    /// #9847: tag the RESOLVED binding `id` as holding a native instance.
    ///
    /// Used by native-instance assignment paths in place of name-keyed
    /// module-wide registration: in a
    /// minified single-module bundle a single native handle poisoned every
    /// homonym in the program. Keyed on the `LocalId` the target resolves to,
    /// this keeps the cross-function reach the module-wide table was there to
    /// provide (a module-level `let client;` assigned inside `init()` and read
    /// inside `handler()` resolves to the SAME id in both) while making a
    /// same-named binding in another scope a different binding.
    pub(crate) fn register_local_id_native_instance(
        &mut self,
        id: LocalId,
        module_name: String,
        class_name: String,
    ) {
        self.local_id_native_instances
            .insert(id, (module_name, class_name));
    }
}

impl LoweringContext {
    pub(crate) fn register_func_return_type(&mut self, name: String, ty: Type) {
        self.func_return_types.push((name, ty));
    }

    pub(crate) fn lookup_func_return_type(&self, name: &str) -> Option<&Type> {
        self.func_return_types
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, ty)| ty)
    }

    /// Phase 4.1: register a method's return type so call-site inference can
    /// resolve `obj.method()` when `obj: Type::Named(class_name)`. Called
    /// from `lower_class_from_ast` right after each method's Function is
    /// built, so both declared annotations and Phase 4-expansion body
    /// inferences flow through. Extends-chain traversal happens at lookup
    /// time via `lookup_class_method_return_type`.
    pub(crate) fn register_class_method_return_type(
        &mut self,
        class_name: String,
        method_name: String,
        ty: Type,
    ) {
        self.class_method_return_types
            .push((class_name, method_name, ty));
    }

    /// Phase 4.1: lookup the return type of `class_name.method_name`.
    /// Does NOT walk the extends chain today — that needs the parent class
    /// name accessible from the context, which the current registry doesn't
    /// track. Callers handle inheritance externally if needed. Reverse
    /// iteration so the latest registration wins for shadowing (mirrors
    /// `lookup_func_return_type`).
    pub(crate) fn lookup_class_method_return_type(
        &self,
        class_name: &str,
        method_name: &str,
    ) -> Option<&Type> {
        self.class_method_return_types
            .iter()
            .rev()
            .find(|(c, m, _)| c == class_name && m == method_name)
            .map(|(_, _, ty)| ty)
    }

    pub(crate) fn enter_scope(&mut self) -> (usize, usize, usize) {
        // Function/closure boundary: new locals are no longer module-level.
        let hidden = if std::mem::take(&mut self.next_scope_runs_in_place) {
            None
        } else {
            Some(self.hide_dead_bindings_in_function())
        };
        self.dead_binding_saves.push(hidden);
        let local_mark = self.locals.len();
        self.scope_depth += 1;
        self.fn_scope_saves.push(self.current_fn_scope);
        self.current_fn_scope = self.next_fn_scope;
        self.next_fn_scope += 1;
        self.scope_local_marks.push(local_mark);
        // #wall5: parallel mark for the native-module shadow stack, restored in
        // exit_scope (kept off the returned tuple to avoid churning its callers).
        self.scope_module_shadow_marks
            .push(self.module_shadow_stack.len());
        (
            local_mark,
            self.native_instances.len(),
            self.functions.len(),
        )
    }

    /// `enter_scope` for a catch clause: a scope of the function it sits in
    /// rather than a function of its own, so the function identity
    /// (`current_fn_scope`) stays the enclosing function's.
    pub(crate) fn enter_catch_scope(&mut self) -> (usize, usize, usize) {
        self.next_scope_runs_in_place = true;
        let mark = self.enter_scope();
        if let Some(&enclosing) = self.fn_scope_saves.last() {
            self.current_fn_scope = enclosing;
        }
        mark
    }

    pub(crate) fn exit_scope(&mut self, mark: (usize, usize, usize)) {
        debug_assert!(self.scope_depth > 0, "exit_scope called at module depth");
        if let Some(enclosing) = self.fn_scope_saves.pop() {
            self.current_fn_scope = enclosing;
        }
        self.scope_depth = self.scope_depth.saturating_sub(1);
        // Drop any pre-scan param protections registered in a scope deeper than
        // the one we just returned to — their expected consumer (the callback's
        // param binding) never fired, so they must not linger and skip a later
        // same-named binding's tombstone.
        self.prescan_protected_native_params
            .retain(|_, depth| *depth <= self.scope_depth);
        self.scope_local_marks.pop();
        // #wall5: restore native-module shadowing for this scope.
        if let Some(m) = self.scope_module_shadow_marks.pop() {
            self.module_shadow_stack.truncate(m);
        }
        if self.locals.len() > mark.0 {
            let mut kept: Vec<(String, LocalId, Type)> = Vec::new();
            for entry in self.locals.drain_from(mark.0) {
                if self.sloppy_implicit_global_ids.contains(&entry.1) {
                    kept.push(entry);
                }
            }
            self.locals.extend(kept);
        }
        self.truncate_native_instances(mark.1);
        self.truncate_functions(mark.2);
        if let Some(Some(hidden)) = self.dead_binding_saves.pop() {
            self.restore_dead_bindings(hidden);
        }
    }

    /// Drop function registrations made after `mark`, restoring any earlier
    /// same-named entries they shadowed (scope exit, namespace body end).
    pub(crate) fn truncate_functions(&mut self, mark: usize) {
        for i in mark..self.functions.len() {
            let name = &self.functions[i].0;
            // Find if there's an earlier entry with the same name
            let mut earlier_idx = None;
            for j in (0..mark).rev() {
                if self.functions[j].0 == *name {
                    earlier_idx = Some(j);
                    break;
                }
            }
            if let Some(j) = earlier_idx {
                self.functions_index.insert(name.clone(), j);
            } else {
                self.functions_index.remove(name);
            }
        }
        self.functions.truncate(mark);
    }

    /// Whether the code being lowered runs at most once: module code outside
    /// every function, class, block and loop. `false` says nothing.
    pub(crate) fn runs_once(&self) -> bool {
        self.scope_depth == 0
            && self.inside_block_scope == 0
            && self.current_class_scope_depth.is_none()
            && !self.in_module_loop
    }

    /// Enter a nested block scope for `{ ... }`, `if`/`else`, loop body, etc.
    /// Unlike `enter_scope` (function boundaries), this is designed for
    /// block-scoped `let`/`const`: `pop_block_scope` removes inner `let`/`const`
    /// bindings while preserving `var`-hoisted ones so they remain visible in
    /// the enclosing function scope.
    pub(crate) fn push_block_scope(&mut self) -> (usize, usize) {
        self.inside_block_scope += 1;
        (self.locals.len(), self.functions.len())
    }

    /// Exit a nested block scope introduced by `push_block_scope`. Inner
    /// `let`/`const` bindings are removed but any `var`-declared locals
    /// (tracked via `var_hoisted_ids`) are retained, since `var` is
    /// function-scoped in JS.
    pub(crate) fn pop_block_scope(&mut self, mark: (usize, usize)) {
        debug_assert!(
            self.inside_block_scope > 0,
            "pop_block_scope without matching push"
        );
        self.inside_block_scope = self.inside_block_scope.saturating_sub(1);
        let (locals_mark, functions_mark) = mark;

        // Preserve var-hoisted locals: move any hoisted entries defined after
        // the mark to the position just past the mark, then drop the rest.
        // Sloppy implicit globals (`undeclared = v` inside the block) are
        // module-scoped bindings too — keep them visible after the block.
        // Nested-scope forward-captured `let`/`const` pre-registrations are in
        // `var_hoisted_ids` only for box-at-entry allocation; they are lexical
        // bindings, so their block-entry rebinding must die with the block.
        if self.locals.len() > locals_mark {
            let mut kept: Vec<(String, LocalId, Type)> = Vec::new();
            for entry in self.locals.drain_from(locals_mark) {
                if (self.var_hoisted_ids.contains(&entry.1)
                    && !self.nested_forward_scope_ids.contains(&entry.1))
                    || self.sloppy_implicit_global_ids.contains(&entry.1)
                {
                    kept.push(entry);
                }
            }
            self.locals.extend(kept);
        }

        // Function declarations inside a block are block-scoped in ES6+.
        // Same pattern as exit_scope: remove/restore function index entries.
        for i in functions_mark..self.functions.len() {
            let name = &self.functions[i].0;
            let mut earlier_idx = None;
            for j in (0..functions_mark).rev() {
                if self.functions[j].0 == *name {
                    earlier_idx = Some(j);
                    break;
                }
            }
            if let Some(j) = earlier_idx {
                self.functions_index.insert(name.clone(), j);
            } else {
                self.functions_index.remove(name);
            }
        }
        self.functions.truncate(functions_mark);
    }
}

/// perry/ui named imports that return an opaque widget handle and dispatch
/// instance methods through `NativeMethodCall` (handle-based dispatch). The
/// set mirrors the local-init registration in `module_decl.rs`; keep the two
/// in sync. Used to tag widget-typed function parameters (#1483).
pub(crate) fn perry_ui_handle_widget(name: &str) -> bool {
    matches!(
        name,
        "Widget"
            | "Canvas"
            | "State"
            | "Sheet"
            | "Toolbar"
            | "Window"
            | "LazyVStack"
            | "NavigationStack"
            | "Picker"
            | "WheelPicker"
            | "RadioGroup"
            | "Table"
            | "TabBar"
    )
}

/// True when a named `perry/ui` function returns an opaque handle that can
/// dispatch receiver methods through `PERRY_UI_INSTANCE_TABLE`.
///
/// Keep factory classification tied to the shared dispatch table rather than
/// maintaining another constructor allowlist in HIR. `VStack`, `HStack`,
/// `Button`, `ForEach`, and `WebView` are the only exceptions: their overloaded,
/// callback-driven, or option-bag argument shapes have dedicated native-codegen
/// branches, so they intentionally have no generic dispatch-table rows.
pub(crate) fn perry_ui_factory_returns_handle(name: &str) -> bool {
    matches!(name, "VStack" | "HStack" | "Button" | "ForEach" | "WebView")
        || perry_dispatch::perry_ui_lookup(name)
            .is_some_and(|row| row.ret == perry_dispatch::ReturnKind::Widget)
}

/// #9847: report every native-instance tag as it is created.
///
/// `register_native_instance` and `push_module_native_instance` are the only
/// two entry points through which a native-instance tag can come into
/// existence, so a diagnostic on *them* cannot miss a tag the way one on
/// guessed construction sites can — which is the whole reason this exists.
///
/// What it prints, one line per registration:
///
/// ```text
/// [nativeinst] REGISTER push_module name="O" -> child_process::Instance
/// ```
///
/// The tag table is keyed by identifier TEXT with module-wide scope, so on a
/// minified single-module bundle the same short name is routinely claimed by
/// several unrelated native classes and every method call on any local with
/// that name is lowered as a native-instance call of whichever won. This
/// report is what makes that visible: on `cli_2.1.112.js` it prints 795 lines
/// whose most-registered identifiers are `Y`(71), `z`(65), `K`(65), `_`(65),
/// `A`(54), `O`(52), `w`(37), `q`(35) — every one a single letter.
///
/// Enable with `PERRY_NATIVEINST_DIAG=1`. Off, this is one relaxed atomic load
/// per registration and nothing else.
pub(crate) fn nativeinst_registry_diag(kind: &str, name: &str, module: &str, class: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(
        || matches!(std::env::var("PERRY_NATIVEINST_DIAG"), Ok(v) if !v.is_empty() && v != "0"),
    );
    if on {
        eprintln!("[nativeinst] REGISTER {kind} name={name:?} -> {module}::{class}");
    }
}

/// A class's declared instance field names: the list this module registered,
/// or the names of an imported class's field types (in their order).
#[derive(Clone, Copy)]
pub(crate) enum ClassFieldNames<'a> {
    Registered(&'a [String]),
    Imported(&'a [(String, Type)]),
}

impl<'a> ClassFieldNames<'a> {
    pub(crate) fn to_vec(self) -> Vec<String> {
        self.into_iter().cloned().collect()
    }
}

impl<'a> IntoIterator for ClassFieldNames<'a> {
    type Item = &'a String;
    type IntoIter = ClassFieldNamesIter<'a>;
    fn into_iter(self) -> ClassFieldNamesIter<'a> {
        match self {
            ClassFieldNames::Registered(names) => ClassFieldNamesIter::Registered(names.iter()),
            ClassFieldNames::Imported(fields) => ClassFieldNamesIter::Imported(fields.iter()),
        }
    }
}

pub(crate) enum ClassFieldNamesIter<'a> {
    Registered(std::slice::Iter<'a, String>),
    Imported(std::slice::Iter<'a, (String, Type)>),
}

impl<'a> Iterator for ClassFieldNamesIter<'a> {
    type Item = &'a String;
    fn next(&mut self) -> Option<&'a String> {
        match self {
            ClassFieldNamesIter::Registered(names) => names.next(),
            ClassFieldNamesIter::Imported(fields) => fields.next().map(|(name, _)| name),
        }
    }
}
