//! `WasmModuleEmitter` struct definition, `StringPool`, and small accessors
//! (`new`, `intern_string`, `get_type_idx`).
//!
//! The huge `compile()` driver lives in `compile.rs`. Other helpers
//! (`compile_function`, `compile_class_method`, …) live in `function.rs`.

use super::*;
use std::cell::RefCell;

/// Interned string table and packed UTF-8 data buffer.
///
/// String ID `0` is always `""`, so empty-string defaults (e.g. unnamed
/// functions) can use `0` directly.
///
/// There is no lookup without interning: an id comes only from `intern`, so a
/// string the emitter uses is always its own entry, never a fallback id. Once
/// `compile()` lays out memory and the data section the pool is sealed, and
/// interning a new string after that panics instead of yielding an id that is
/// not in the module.
pub(super) struct StringPool {
    table: Vec<(String, u32, u32)>, // (content, offset, len)
    map: BTreeMap<String, u32>,     // content → string_id
    data: Vec<u8>,                  // packed string bytes
    sealed: bool,
}

impl StringPool {
    fn new() -> Self {
        let mut pool = Self {
            table: Vec::new(),
            map: BTreeMap::new(),
            data: Vec::new(),
            sealed: false,
        };
        let empty_id = pool.intern("");
        debug_assert_eq!(empty_id, 0);
        pool
    }

    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.map.get(s) {
            return id;
        }
        assert!(
            !self.sealed,
            "string {s:?} interned after the string table was laid out; intern it while compiling function bodies"
        );
        let id = self.table.len() as u32;
        let offset = self.data.len() as u32;
        let bytes = s.as_bytes();
        let len = bytes.len() as u32;
        self.data.extend_from_slice(bytes);
        self.table.push((s.to_string(), offset, len));
        self.map.insert(s.to_string(), id);
        id
    }

    /// Called when memory and the data section are laid out: no new string after this.
    pub(super) fn seal(&mut self) {
        self.sealed = true;
    }

    pub(super) fn entries(&self) -> &[(String, u32, u32)] {
        &self.table
    }

    pub(super) fn data(&self) -> &[u8] {
        &self.data
    }
}

pub(super) struct WasmModuleEmitter {
    /// Interned strings (behind `RefCell` so function-body emission can intern
    /// bridge names and compiler-generated strings on demand via `&self`).
    pub(super) strings: RefCell<StringPool>,
    /// Type section entries: (params, results)
    pub(super) types: Vec<(Vec<ValType>, Vec<ValType>)>,
    pub(super) type_map: BTreeMap<(Vec<ValType>, Vec<ValType>), u32>,
    /// Function index mapping: FuncId → wasm function index
    pub(super) func_map: BTreeMap<FuncId, u32>,
    /// Reverse table map: wasm function index → table index
    pub(super) func_to_table_idx: BTreeMap<u32, u32>,
    /// Import count (import functions come first in the index space)
    pub(super) num_imports: u32,
    /// Runtime import indices
    pub(super) rt: Option<RuntimeImports>,
    /// Global variable mapping: GlobalId → wasm global index
    pub(super) global_map: BTreeMap<GlobalId, u32>,
    pub(super) num_globals: u32,
    /// Module-level Let bindings promoted to WASM globals: (mod_idx, LocalId) → wasm global idx.
    /// Module-level `let`/`const` declarations live in module.init as Stmt::Let, but
    /// are accessed by functions in the same module via LocalGet. They need to be
    /// stored in WASM globals so cross-function references work, and so module-init
    /// LocalIds don't collide with other modules' identical LocalIds.
    pub(super) module_let_globals: BTreeMap<(usize, LocalId), u32>,
    /// The source name of each binding a `PreallocateTdzBoxes` names, as (mod_idx, LocalId),
    /// for the ReferenceError a read in its dead zone throws.
    pub(super) tdz_names: BTreeMap<(usize, LocalId), String>,
    /// Locals a closure captures and someone mutates, as (mod_idx, LocalId). Each
    /// holds a runtime cell, so the closures and the enclosing function share one
    /// value; a plain local would give every closure its own snapshot.
    pub(super) boxed_locals: std::collections::BTreeSet<(usize, LocalId)>,
    /// Current module index when compiling functions/methods, so LocalGet can resolve
    /// module-level Lets to the correct WASM global.
    pub(super) current_mod_idx: usize,
    /// Class constructor map: class_name → wasm function index
    pub(super) class_ctor_map: BTreeMap<String, u32>,
    /// Class method map: class_name → {method_name → wasm function index}
    pub(super) class_method_map: BTreeMap<String, BTreeMap<String, u32>>,
    /// Class static method map: class_name → {method_name → wasm function index}
    pub(super) class_static_map: BTreeMap<String, BTreeMap<String, u32>>,
    /// Class accessor map: class_name → (name, `accessor_code`, wasm function index)
    pub(super) class_accessor_map: BTreeMap<String, Vec<(String, f64, u32)>>,
    /// Computed member function: (class_name, function name) → wasm function index
    pub(super) class_computed_map: BTreeMap<(String, String), u32>,
    /// Function name → wasm function index (for cross-module ExternFuncRef resolution)
    pub(super) func_name_map: BTreeMap<String, u32>,
    /// FFI imports: (name, param_count, has_return) — registered as WASM imports under "ffi" namespace
    pub(super) ffi_imports: Vec<(String, usize, bool)>,
    /// Class parent map: child_class_name → parent_class_name
    pub(super) class_parent_map: BTreeMap<String, String>,
    /// Every class the modules declare, with or without a constructor. The async JS
    /// emitter needs it to tell a user class (built through `class_new`) from a host
    /// constructor such as `Map`.
    pub(super) user_classes: std::collections::BTreeSet<String>,
    /// The classes `declares_no_constructor` holds for: `new` forwards their
    /// arguments to a built-in parent's constructor.
    pub(super) implicit_ctor_classes: std::collections::BTreeSet<String>,
    /// Classes whose compiled constructor is synthesized from the parent's
    /// (`constructor_of`): its `super(...)` passes its parameters on as they are, a
    /// rest parameter already as one array.
    pub(super) forwarding_ctor_classes: std::collections::BTreeSet<String>,
    /// Each class's constructor parameters that hold its captures, by name and local id.
    pub(super) ctor_cap_params: BTreeMap<String, Vec<(String, u32)>>,
    /// Enum member values: (enum_name, member_name) → numeric value or string
    pub(super) enum_values: BTreeMap<(String, String), EnumResolvedValue>,
    /// Global index for NaN-safe temp storage (global.set/get may preserve NaN in Firefox)
    pub(super) nan_temp_global: u32,
    /// Async function names (compiled to JS, not WASM)
    pub(super) async_func_imports: Vec<(String, u32, usize)>, // (name, import_idx, param_count)
    /// Generated JS code for async functions
    pub(super) async_js_code: Vec<String>,
    /// The async body being emitted: boxed locals whose cell a `PreallocateBoxes`
    /// already created, so their `Let` fills it.
    pub(super) js_preallocated: std::cell::RefCell<std::collections::BTreeSet<LocalId>>,
    /// Per-module func_map snapshots: FuncRef(id) is only unique within a module,
    /// so each module needs its own FuncId→wasm_idx mapping.
    pub(super) module_func_maps: Vec<BTreeMap<FuncId, u32>>,
    /// The intrinsic prototype of each function's value, by wasm function index.
    pub(super) fn_proto_kinds: BTreeMap<u32, FnProtoKind>,
    /// The string id of each function's `name`, by wasm function index: a declaration,
    /// a closure, a class constructor or method.
    pub(super) fn_names: BTreeMap<u32, u32>,
    /// Each function's `length` (parameters before the first default or rest), by wasm
    /// function index, for the same functions as `fn_names`.
    pub(super) fn_lengths: BTreeMap<u32, u32>,
    /// The wasm global holding the `__FnInfo` record (name, length, prototype kind) of
    /// each function a closure or function value is made of, by wasm function index.
    /// The start function fills each once (`fn_info`); `closure_new` and
    /// `function_value` pass the record.
    pub(super) fn_info_globals: BTreeMap<u32, u32>,
    /// The declarations and closures `new` may call (`__FnInfo.constructible`): neither
    /// an arrow nor an async or generator function.
    pub(super) fn_constructors: std::collections::BTreeSet<u32>,
    /// Set of WASM function indices that return void (no return value).
    /// Used to push TAG_UNDEFINED after calling void functions via FuncRef.
    pub(super) void_funcs: std::collections::BTreeSet<u32>,
    /// WASM function index → expected parameter count.
    /// Used to pad missing arguments with TAG_UNDEFINED for optional params.
    pub(super) func_param_counts: BTreeMap<u32, usize>,
    /// WASM function index → the parameter slot of its rest parameter, counting
    /// `this` and captures. A direct call packs the arguments from that slot on into
    /// one array; the module exports the slot as `__wasm_rest_slot_<table_idx>` for
    /// the runtime, keyed by the function's `__indirect_function_table` slot so
    /// post-link optimizers that renumber or merge functions preserve packing.
    pub(super) rest_params: BTreeMap<u32, usize>,
    /// Issue #1071: cross-module imported VARIABLE resolution.
    /// Maps `(consumer_mod_idx, imported_local_name)` → WASM global index
    /// of the source module's `Stmt::Let` that backs the export. Pre-fix
    /// `Expr::ExternFuncRef { name }` for an imported `const`/`let` (rather
    /// than a function) fell through to a `TAG_UNDEFINED` constant because
    /// `func_name_map` only carries function names. With this map populated
    /// from each consumer's `Import` × source's `Export::Named` × source's
    /// module-let globals, the ExternFuncRef value path resolves to a
    /// `GlobalGet(gidx)` reading the live module-let slot, matching the
    /// LLVM target's `perry_fn_<src>__<name>()` getter path.
    pub(super) imported_var_globals: BTreeMap<(usize, String), u32>,
    /// Namespace-import member FUNCTIONS: `(consumer_module_idx, "W.fn")` →
    /// wasm function index. Companion to the dotted-key entries in
    /// `imported_var_globals`: `import * as W from "./mod"` followed by
    /// `W.fn(args)` resolves to a direct call (calls.rs), and `W.fn` as a
    /// value to a zero-capture closure (objects.rs) — the same two shapes a
    /// named import gets via ExternFuncRef.
    pub(super) imported_ns_funcs: BTreeMap<(usize, String), u32>,
    /// Named-import FUNCTIONS, per consumer: `(consumer_module_idx, local)`
    /// → wasm function index, resolved through re-export chains. Consulted
    /// BEFORE the whole-program `func_name_map`, whose bare-name keys
    /// collide the moment two modules define a same-named function (a local
    /// serializer helper `vec3(v): string` must not capture the math
    /// library's `vec3(x,y,z)` for every caller in the program).
    pub(super) imported_func_indices: BTreeMap<(usize, String), u32>,
    /// `import * as <local>` per consumer: `(consumer_module_idx, local)`.
    pub(super) namespace_imports: BTreeMap<(usize, String), NamespaceImport>,
}

impl WasmModuleEmitter {
    /// The kind argument of `closure_new` and `function_value`: the function's
    /// index in the runtime's `__fnKindProtos`.
    pub(super) fn fn_proto_code(&self, func_idx: u32) -> f64 {
        match self.fn_proto_kinds.get(&func_idx) {
            Some(FnProtoKind::Async) => 1.0,
            Some(FnProtoKind::Generator) => 2.0,
            Some(FnProtoKind::AsyncGenerator) => 3.0,
            Some(FnProtoKind::Function) | None => 0.0,
        }
    }
    pub(super) fn new() -> Self {
        Self {
            strings: RefCell::new(StringPool::new()),
            types: Vec::new(),
            type_map: BTreeMap::new(),
            func_map: BTreeMap::new(),
            func_to_table_idx: BTreeMap::new(),
            num_imports: 0,
            rt: None,
            global_map: BTreeMap::new(),
            num_globals: 0,
            module_let_globals: BTreeMap::new(),
            tdz_names: BTreeMap::new(),
            boxed_locals: Default::default(),
            current_mod_idx: 0,
            class_ctor_map: BTreeMap::new(),
            class_method_map: BTreeMap::new(),
            class_static_map: BTreeMap::new(),
            class_accessor_map: BTreeMap::new(),
            class_computed_map: BTreeMap::new(),
            func_name_map: BTreeMap::new(),
            ffi_imports: Vec::new(),
            class_parent_map: BTreeMap::new(),
            user_classes: std::collections::BTreeSet::new(),
            implicit_ctor_classes: std::collections::BTreeSet::new(),
            forwarding_ctor_classes: std::collections::BTreeSet::new(),
            ctor_cap_params: BTreeMap::new(),
            enum_values: BTreeMap::new(),
            nan_temp_global: 0, // set during compile()
            async_func_imports: Vec::new(),
            module_func_maps: Vec::new(),
            fn_proto_kinds: BTreeMap::new(),
            fn_names: BTreeMap::new(),
            fn_lengths: BTreeMap::new(),
            fn_info_globals: BTreeMap::new(),
            fn_constructors: std::collections::BTreeSet::new(),
            void_funcs: std::collections::BTreeSet::new(),
            func_param_counts: BTreeMap::new(),
            rest_params: BTreeMap::new(),
            async_js_code: Vec::new(),
            js_preallocated: Default::default(),
            imported_var_globals: BTreeMap::new(),
            imported_ns_funcs: BTreeMap::new(),
            imported_func_indices: BTreeMap::new(),
            namespace_imports: BTreeMap::new(),
        }
    }

    /// Intern a string literal on demand, returning its string ID.
    pub(super) fn intern_string(&self, s: &str) -> u32 {
        self.strings.borrow_mut().intern(s)
    }

    /// The table slot of `class_name`'s compiled constructor, or -1 without one.
    pub(super) fn class_ctor_slot(&self, class_name: &str) -> f64 {
        self.class_ctor_map
            .get(class_name)
            .and_then(|idx| self.func_to_table_idx.get(idx))
            .map_or(-1.0, |&slot| slot as f64)
    }

    /// Get or create a function type index for the given signature.
    pub(super) fn get_type_idx(&mut self, params: Vec<ValType>, results: Vec<ValType>) -> u32 {
        let key = (params.clone(), results.clone());
        if let Some(&idx) = self.type_map.get(&key) {
            return idx;
        }
        let idx = self.types.len() as u32;
        self.types.push((params, results));
        self.type_map.insert(key, idx);
        idx
    }
}

/// `class_set_accessor`'s last argument: bit 0 a setter, bit 1 static.
pub(super) fn accessor_code(is_setter: bool, is_static: bool) -> f64 {
    f64::from(u8::from(is_setter) | u8::from(is_static) << 1)
}

#[cfg(test)]
mod string_pool_tests {
    use super::StringPool;

    // A sealed pool still answers for a string it holds, and refuses a new one.
    #[test]
    #[should_panic(expected = "interned after the string table was laid out")]
    fn a_sealed_pool_refuses_a_new_string() {
        let mut pool = StringPool::new();
        let id = pool.intern("js_add");
        pool.seal();
        assert_eq!(pool.intern("js_add"), id);
        pool.intern("propagate_exception");
    }
}
