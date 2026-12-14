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
//! - `process` itself as a value: `NativeModuleRef("process")` anywhere but
//!   the receiver of a static key that is not a stdio key (a computed key, an
//!   escape, `Object.keys(process)` or a spread materialize the namespace,
//!   whose `stdin` / `stdout` / `stderr` are the streams);
//! - `globalThis.process` / `globalThis["process"]`.
//!
//! The dynamic half (dynamic code, `getBuiltinModule`, the global object as a
//! value, native addons) and the modules that hand out stdio streams (tty,
//! readline, repl, child_process, the node-pty family) are the program-level
//! answer the compiler adds (`optimized_libs::links_process_stdio`).
use std::collections::BTreeSet;

use crate::{Expr, Module, Stmt};

const STDIO_KEYS: [&str; 3] = ["stdin", "stdout", "stderr"];

fn is_process_ref(expr: &Expr) -> bool {
    matches!(expr, Expr::NativeModuleRef(m) if m == "process" || m == "node:process")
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
            {
                if property == "write" && matches!(object.as_ref(), Expr::ProcessStdout) {
                    permitted.insert(addr(object));
                }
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
            Expr::PropertyGet {
                object, property, ..
            } => property == "process" && matches!(object.as_ref(), Expr::GlobalThisExpr),
            Expr::IndexGet { object, index, .. } => {
                matches!(object.as_ref(), Expr::GlobalThisExpr)
                    && matches!(index.as_ref(), Expr::String(k) if k == "process")
            }
            _ => false,
        };
    });
    reached
}

#[cfg(test)]
#[path = "stdio_reach_tests.rs"]
mod tests;
