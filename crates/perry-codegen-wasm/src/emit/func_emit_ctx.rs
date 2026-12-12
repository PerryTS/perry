//! `FuncEmitCtx`: context for emitting a single function body. The associated
//! emit methods (`emit_stmt`, `emit_expr`, `emit_bitwise_binary`, …) live in
//! the various sibling files (`stmt.rs`, `expr/`, `binary.rs`, …).
//!
//! Pure code-movement from `mod.rs`.

use super::*;

#[derive(Clone, Copy)]
pub(super) struct FinallyTarget {
    pub(super) depth: u32,
    pub(super) id: usize,
}

/// Context for emitting a single function body
pub(super) struct FuncEmitCtx<'a> {
    pub(super) emitter: &'a WasmModuleEmitter,
    /// Compiler-only lexical binding stack; emitted storage is WASM locals.
    pub(super) scoped_temp_ids: Vec<LocalId>,
    /// Boxed locals whose cell a `PreallocateBoxes` already created; their `Let` fills it.
    pub(super) preallocated: std::collections::BTreeSet<LocalId>,
    pub(super) local_map: &'a BTreeMap<LocalId, u32>,
    /// Block nesting depth for break/continue
    pub(super) break_depth: Vec<u32>,
    pub(super) loop_depth: Vec<u32>,
    pub(super) block_depth: u32,
    /// Stack of (label, break_depth, continue_depth) for labeled break/continue.
    /// When `Labeled { label, body }` is a loop, this ties the label to the loop's blocks.
    pub(super) label_stack: Vec<(String, u32, u32)>,
    /// Pending label to attach to the next loop encountered.
    pub(super) pending_label: Option<String>,
    /// Set while a Set/Map cursor loop is emitted inside its releasing `finally`.
    pub(super) cursor_loop_wrapped: bool,
    /// Current class name (set when compiling class methods/constructors)
    pub(super) current_class: Option<String>,
    /// The local holding `this`: local 0 in a class constructor, method or
    /// accessor, or an arrow's captured `this`.
    pub(super) this_local: Option<u32>,
    /// The class of a static method or static block, which is its `this`.
    pub(super) static_class: Option<String>,
    /// The local a static method that reads `this` loads it into on entry.
    pub(super) static_this_local: Option<u32>,
    /// Index of a temp i64 local
    pub(super) temp_local: u32,
    /// Completion kind while transferring to a shared finalizer.
    pub(super) temp_local_i32: u32,
    /// Index of a second temp i64 local for emit_store_arg
    pub(super) temp_store_local: u32,
    /// Index of a third temp i64 local for values that must survive calls to
    /// emit_store_arg (which may overwrite temp_store_local).
    pub(super) temp_result_local: u32,
    /// Current frame size for emit_store_arg address computation
    pub(super) current_frame_size: u32,
    /// Stack of saved frame sizes for nested frame support
    pub(super) frame_stack: Vec<u32>,
    /// Catch targets: absolute block depth and outstanding bridge-frame bytes.
    pub(super) exception_handlers: Vec<(u32, u32, Option<FinallyTarget>)>,
    pub(super) returns_value: bool,
    /// Whether the enclosing function or module init executes in strict mode.
    pub(super) is_strict: bool,
    /// Set while emitting the compiler's own capture reads, which a dead zone does not stop.
    pub(super) tdz_suppressed: bool,
    pub(super) finalizer_jumps: Vec<Vec<u32>>,
}

impl<'a> FuncEmitCtx<'a> {
    pub(super) fn new(
        emitter: &'a WasmModuleEmitter,
        local_map: &'a BTreeMap<LocalId, u32>,
        temp_local: u32,
        temp_local_i32: u32,
        is_strict: bool,
    ) -> Self {
        Self {
            emitter,
            local_map,
            scoped_temp_ids: Vec::new(),
            preallocated: Default::default(),
            break_depth: Vec::new(),
            loop_depth: Vec::new(),
            block_depth: 0,
            label_stack: Vec::new(),
            pending_label: None,
            cursor_loop_wrapped: false,
            current_class: None,
            this_local: None,
            static_class: None,
            static_this_local: None,
            temp_local,
            temp_local_i32,
            temp_store_local: temp_local + 1,
            temp_result_local: temp_local + 2,
            current_frame_size: 0,
            frame_stack: Vec::new(),
            exception_handlers: Vec::new(),
            returns_value: true,
            is_strict,
            tdz_suppressed: false,
            finalizer_jumps: Vec::new(),
        }
    }
}
