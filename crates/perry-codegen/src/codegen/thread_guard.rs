//! File-level variables under perry/thread agents: the run-time guards.
//!
//! A file-level binding (or a class static field) is one process-wide slot. A
//! worker that stores into it hands the main thread a pointer into the
//! worker's heap; a worker that loads a heap value out of it holds a pointer
//! into the main thread's. `perry`'s `thread_reach` refuses both at compile
//! time where the call is resolved; everything else is refused here, by a
//! named TypeError on the worker.
//!
//! Every generated load and store goes through `LlBlock::push_inst`, which asks
//! the module's [`ThreadGuards`] about the slot it names. So a lowering cannot
//! forget the guard, and a module without guards emits nothing. A store is
//! guarded before it happens, a load on the very word the code goes on to use.
//!
//! In a program that also starts Workers a file-level slot is a thread-local, and
//! so is, in every program with thread agents, the slot of a variable that a class
//! captured and of a namespace object. A worker starts with copies there
//! (`perry-runtime/src/thread/agent_slots.rs`), and its load refuses only the
//! word that stands for a value it was not given.
//!
//! The guard is a small module-local body inlined before statepoints: is the
//! word a heap value (loads), is the current agent
//! (`perry-runtime/src/agent.rs`) a worker, and only then a cold call that
//! throws. It never collects, so it is no safepoint for the code around it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::function::LlFunction;
use crate::module::LlModule;
use crate::types::{DOUBLE, I1, I32, I64, PTR, VOID};

/// Prefix of the guard bodies.
pub(crate) const PREFIX: &str = "perry_thread_guard_";
const WRITE: &str = "perry_thread_guard_write";
const READ: &str = "perry_thread_guard_read";
const READ_OBJECT: &str = "perry_thread_guard_read_object";
const READ_COPY: &str = "perry_thread_guard_read_copy";
const AGENT: &str = "PERRY_CURRENT_AGENT";

/// What a load of a slot must refuse on a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadGuard {
    /// Nothing: a proven immediate, a SharedArrayBuffer, or a String/BigInt no
    /// code reassigns.
    Free,
    /// Every heap value.
    Heap,
    /// Objects. Class static fields: a String/BigInt there has no transfer
    /// plan (`global_transfer`), and most are constants.
    Object,
    /// The word of a value the worker was not given (`agent_slots`).
    Copy,
}

#[derive(Clone, Debug)]
pub(crate) struct SlotGuard {
    read: ReadGuard,
    /// May a worker store into its instance of the slot?
    own: bool,
    /// The string constant with the variable's name, and its length.
    name: String,
    len: usize,
}

/// The guarded slots of one module by symbol (with `@`). Compile-time data.
pub(crate) type ThreadGuards = Rc<RefCell<HashMap<String, SlotGuard>>>;

/// Guards apply where perry/thread agents exist and the target has threads.
pub(crate) fn enabled(thread_agents: bool, triple: &str) -> bool {
    thread_agents && !triple.starts_with("wasm32")
}

impl SlotGuard {
    pub(crate) fn new(llmod: &mut LlModule, what: &str, read: ReadGuard, own: bool) -> Self {
        let (name, len) = llmod.add_string_constant(what);
        Self {
            read,
            own,
            name,
            len,
        }
    }

    pub(crate) fn before_store(
        &self,
    ) -> Option<(&'static str, Vec<(crate::types::LlvmType, String)>)> {
        (!self.own).then(|| (WRITE, self.name_args()))
    }

    pub(crate) fn after_load(
        &self,
        value: &str,
    ) -> Option<(&'static str, Vec<(crate::types::LlvmType, String)>)> {
        let guard = match self.read {
            ReadGuard::Free => return None,
            ReadGuard::Heap => READ,
            ReadGuard::Object => READ_OBJECT,
            ReadGuard::Copy => READ_COPY,
        };
        let mut args = vec![(DOUBLE, value.to_string())];
        args.extend(self.name_args());
        Some((guard, args))
    }

    fn name_args(&self) -> Vec<(crate::types::LlvmType, String)> {
        vec![
            (PTR, format!("@{}", self.name)),
            (I32, self.len.to_string()),
        ]
    }
}

/// Define the guard bodies and turn the guards on for every function `llmod`
/// defines from here on. `executable`: thread-locals are at a fixed offset from
/// the thread pointer (`agent_ptr::program_tls_is_local_exec`).
pub(crate) fn install(llmod: &mut LlModule, executable: bool) {
    llmod.declare_function("js_thread_global_write_refused", VOID, &[PTR, I32]);
    llmod.declare_function("js_thread_global_read_refused", VOID, &[DOUBLE, PTR, I32]);
    if executable {
        llmod.add_external_tls_global(AGENT, I64, "initialexec");
    } else {
        llmod.declare_function("perry_current_agent", I64, &[]);
    }
    for (name, tags) in [
        (WRITE, &[][..]),
        (READ, &["32765", "32767"][..]),
        (READ_OBJECT, &["32765"][..]),
    ] {
        llmod.add_outlined_helper(body(name, tags, executable));
    }
    llmod.add_outlined_helper(copy_body());
    llmod.enable_thread_guards();
}

/// `tags`: the high 16 bits of the heap values to refuse (POINTER, STRING and
/// BIGINT); empty for a store.
fn body(name: &str, tags: &[&str], executable: bool) -> LlFunction {
    let mut params = vec![(PTR, "%name".to_string()), (I32, "%len".to_string())];
    if !tags.is_empty() {
        params.insert(0, (DOUBLE, "%value".to_string()));
    }
    let mut f = LlFunction::new(name, VOID, params);
    f.linkage = "linkonce_odr".into();
    f.pre_statepoint_inline = true;
    let b = f.create_block("entry");
    if !tags.is_empty() {
        let bits = b.bitcast_double_to_i64("%value");
        let tag = b.lshr(I64, &bits, "48");
        let mut heap = b.icmp_eq(I64, &tag, tags[0]);
        for other in &tags[1..] {
            let is = b.icmp_eq(I64, &tag, other);
            heap = b.or(I1, &heap, &is);
        }
        if tags.len() > 1 {
            let other = crate::expr::nanbox_inline::emit_is_growing_string_or_bigint(b, &bits);
            heap = b.or(I1, &heap, &other);
        }
        b.cond_br(&heap, "agent.1", "pass.3");
    } else {
        b.br("agent.1");
    }
    let b = f.create_block("agent");
    let agent = if executable {
        b.load(I64, &format!("@{AGENT}"))
    } else {
        b.call_gc_leaf(I64, "perry_current_agent", &[])
    };
    let worker = b.icmp_ne(I64, &agent, "0");
    b.cond_br(&worker, "refuse.2", "pass.3");
    let b = f.create_cold_block("refuse");
    let (callee, value) = if tags.is_empty() {
        ("js_thread_global_write_refused", "")
    } else {
        ("js_thread_global_read_refused", "double %value, ")
    };
    b.emit_raw(format!(
        "call void @{callee}({value}ptr %name, i32 %len) cold \"gc-leaf-function\""
    ));
    b.br("pass.3");
    f.create_block("pass").ret_void();
    f
}

fn copy_body() -> LlFunction {
    let params = vec![
        (DOUBLE, "%value".to_string()),
        (PTR, "%name".to_string()),
        (I32, "%len".to_string()),
    ];
    let mut f = LlFunction::new(READ_COPY, VOID, params);
    f.linkage = "linkonce_odr".into();
    f.pre_statepoint_inline = true;
    let b = f.create_block("entry");
    let bits = b.bitcast_double_to_i64("%value");
    let other = b.icmp_eq(I64, &bits, &perry_abi::TAG_OTHER_AGENT.to_string());
    b.cond_br(&other, "refuse.1", "pass.2");
    let b = f.create_cold_block("refuse");
    b.emit_raw(
        "call void @js_thread_global_read_refused(double %value, ptr %name, i32 %len) cold \
         \"gc-leaf-function\"",
    );
    b.br("pass.2");
    f.create_block("pass").ret_void();
    f
}

/// A slot of which every agent has its own (`LlModule::agent_slots`).
#[derive(Clone, Debug)]
pub(crate) struct AgentSlot {
    pub(crate) symbol: String,
    /// The class whose captured variable `index` it holds, or 0. Index -1 is
    /// the class's state, which stands before its other slots; -2 with no
    /// symbol says that the class captures.
    pub(crate) class_id: u32,
    pub(crate) index: i32,
}

/// The function that lists `prefix`'s slots.
pub(crate) fn walker(prefix: &str) -> String {
    format!("__perry_thread_slots_{prefix}")
}

/// The function a launch hands to the runtime: every module's walker.
pub(crate) fn program_walker(owner: &str) -> String {
    format!("__perry_thread_program_slots_{owner}")
}

/// Define `prefix`'s walker: one `js_thread_agent_slot` per slot.
pub(crate) fn emit_walker(llmod: &mut LlModule, prefix: &str) {
    let slots = std::mem::take(&mut llmod.agent_slots);
    llmod.declare_function("js_thread_agent_slot", VOID, &[PTR, I32, I32]);
    let f = llmod.define_function(walker(prefix), VOID, vec![]);
    let b = f.create_block("entry");
    for slot in &slots {
        let address = match slot.symbol.as_str() {
            "" => "null".to_string(),
            symbol => format!("@{symbol}"),
        };
        b.call_void(
            "js_thread_agent_slot",
            &[
                (PTR, &address),
                (I32, &slot.class_id.to_string()),
                (I32, &slot.index.to_string()),
            ],
        );
    }
    b.ret_void();
}

/// Define `owner`'s [`program_walker`] over `prefixes`.
pub(crate) fn emit_program_walker(llmod: &mut LlModule, owner: &str, prefixes: &[String]) {
    for prefix in prefixes.iter().filter(|prefix| *prefix != owner) {
        llmod.declare_function(&walker(prefix), VOID, &[]);
    }
    let f = llmod.define_function(program_walker(owner), VOID, vec![]);
    let b = f.create_block("entry");
    for prefix in prefixes {
        b.call_void(&walker(prefix), &[]);
    }
    b.ret_void();
}
