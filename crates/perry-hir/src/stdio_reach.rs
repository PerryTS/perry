//! K-B1 R-STDIO-VALUE-REACH: can the program hold a stdio stream as a value?
//!
//! `process.stdout` / `process.stderr` / `process.stdin` are stream objects
//! (the legacy `Stream` family, `EventEmitter`, the tty prototypes). A program
//! that never holds one needs none of that code: its `process.stdout.write(...)`
//! is the builtin `write` on fd 1 (R-STDOUT-WRITE-UNBORN: an unborn stream has
//! no own key and its prototype is never born, so the read is the builtin).
//!
//! This scan answers the static half from the lowered module's shape. A stdio
//! stream is reached by
//!
//! - `Expr::ProcessStdout/Stderr/Stdin` in any position but the two whose
//!   lowering reads no stream: the receiver of a direct `.write(...)` call on
//!   stdout (the unborn write site) and a `process.stdout.on(..)` whose value
//!   is discarded (an expression statement);
//! - every stdin operation node (on / removeListener / lifecycle /
//!   setRawMode) and a `process.stdout.on(..)` whose value is used;
//! - `process` itself as a value (`NativeModuleRef("process")` or the bare
//!   global read `PropertyGet { GlobalGet(0), "process" }`) anywhere but
//!   the receiver of a static key that is not a stdio key (a computed key, an
//!   escape, `Object.keys(process)` or a spread materialize the namespace,
//!   whose `stdin` / `stdout` / `stderr` are the streams);
//!   (`globalThis.process` / `global.process` are `process` too);
//! - `globalThis["process"]` read by a computed key;
//! - a function called with the one argument `"process"`: a loader
//!   (`createRequire(..)`, `import.meta.require`) gives the namespace, and the
//!   lowered call does not tell a loader from another function;
//! - `_stdout` / `_stderr` read by name, or a string of that text anywhere,
//!   which can be the key of a computed read: on the console they are the
//!   streams.
//!
//! The dynamic half (dynamic code, `getBuiltinModule`, a loader called with a
//! computed name, the global object as a value, native addons) and the modules that hand out stdio streams (tty,
//! readline, repl, child_process, the node-pty family) are the program-level
//! answer the compiler adds (`optimized_libs::links_process_stdio`).
use std::collections::BTreeSet;

use crate::{Expr, Module, Stmt};

const STDIO_KEYS: [&str; 3] = ["stdin", "stdout", "stderr"];

/// The global object read by name: `globalThis` / `global` (the by-name
/// global read `PropertyGet { GlobalGet(0), .. }`, or `GlobalThisExpr`).
fn is_global_object(expr: &Expr) -> bool {
    match expr {
        Expr::GlobalThisExpr => true,
        Expr::PropertyGet {
            object, property, ..
        } => {
            matches!(object.as_ref(), Expr::GlobalGet(0))
                && (property == "globalThis" || property == "global")
        }
        _ => false,
    }
}

/// `process` itself: the native module ref, the bare global `process` read
/// by name (`PropertyGet { GlobalGet(0), "process" }`, how an unshadowed
/// `process` used as a value lowers), or `globalThis.process` /
/// `global.process`.
fn is_process_ref(expr: &Expr) -> bool {
    match expr {
        Expr::NativeModuleRef(m) => m == "process" || m == "node:process",
        Expr::PropertyGet {
            object, property, ..
        } => {
            property == "process"
                && (matches!(object.as_ref(), Expr::GlobalGet(0)) || is_global_object(object))
        }
        _ => false,
    }
}

/// Whether `module` can hold a stdio stream as a value (the static half).
pub fn reaches_stdio_value(module: &Module) -> bool {
    let addr = |e: &Expr| e as *const Expr as usize;
    // Pass 1: the nodes in a position that reads no stream.
    let mut permitted = BTreeSet::new();
    crate::for_each_module_expr(module, &mut |expr| match expr {
        Expr::Call { callee, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
                && property == "write"
                && matches!(object.as_ref(), Expr::ProcessStdout)
            {
                permitted.insert(addr(object));
            }
        }
        Expr::PropertyGet {
            object, property, ..
        } if is_process_ref(object) && !STDIO_KEYS.contains(&property.as_str()) => {
            permitted.insert(addr(object));
        }
        _ => {}
    });
    crate::tdz_check::for_each_module_stmt_list(module, &mut |stmts| {
        for stmt in stmts {
            if let Stmt::Expr(expr @ Expr::ProcessStdoutOn { .. }) = stmt {
                permitted.insert(addr(expr));
            }
        }
    });
    // Pass 2: any other stdio node.
    let mut reached = false;
    crate::for_each_module_expr(module, &mut |expr| {
        if reached || permitted.contains(&addr(expr)) {
            return;
        }
        reached = match expr {
            Expr::ProcessStdout
            | Expr::ProcessStderr
            | Expr::ProcessStdin
            | Expr::ProcessStdoutOn { .. }
            | Expr::ProcessStdinOn { .. }
            | Expr::ProcessStdinRemoveListener { .. }
            | Expr::ProcessStdinLifecycle(_)
            | Expr::ProcessStdinSetRawMode(_) => true,
            e if is_process_ref(e) => true,
            Expr::PropertyGet { property: key, .. } | Expr::String(key) => {
                matches!(key.as_str(), "_stdout" | "_stderr")
            }
            Expr::IndexGet { object, index, .. } => {
                is_global_object(object)
                    && matches!(index.as_ref(), Expr::String(k) if k == "process")
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                !matches!(callee.as_ref(), Expr::PropertyGet { .. })
                    && matches!(args.as_slice(), [Expr::String(name)]
                        if name == "process" || name == "node:process")
            }
            _ => false,
        };
    });
    reached
}

#[cfg(test)]
#[path = "stdio_reach_tests.rs"]
mod tests;
