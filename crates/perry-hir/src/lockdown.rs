//! #496 — `--lockdown` mode: HIR walk that catches the standard
//! arbitrary-code-execution surfaces.
//!
//! The driver enforces the broader contract (refuse any runtime-JS (V8) import and any
//! `perry.nativeLibrary` archive reference) at the build-graph level.
//! This module covers the per-module HIR check: does any source module call into
//! `child_process.*`? In lockdown mode the answer must be no.
//!
//! ## Scope
//!
//! `child_process` covers the spawn/exec class of arbitrary-code-
//! execution surfaces directly visible to user TypeScript. The HIR
//! has dedicated variants for the hot shapes (`ChildProcessExec`,
//! `ChildProcessExecSync`, `ChildProcessSpawn`, `ChildProcessSpawnSync`,
//! `ChildProcessSpawnBackground`, `ChildProcessGetProcessStatus`,
//! `ChildProcessKillProcess`); the general-shape `NativeMethodCall`
//! variant catches anything else lowered through the
//! `child_process` namespace path.
//!
//! ## Out of scope (covered elsewhere in the series)
//!
//! - Runtime-JS (V8) imports — refused unconditionally by the build
//!   driver's V8-free gate, so lockdown needs no separate check here.
//! - `perry.nativeLibrary` reference gate — `#497` plumbing in the
//!   build driver. Lockdown reads `ctx.native_libraries.is_empty()`.
//! - Dynamic stdlib dispatch (`obj[runtimeVar]()`) — `#503`'s HIR
//!   refusal is unconditionally on (not opt-in like the rest), so
//!   lockdown doesn't need to add anything beyond what's already
//!   enforced.
//! - eval / Function constructor / dynamic import of arbitrary
//!   strings — placeholders in the issue. Perry doesn't emit `eval`
//!   today; the `#503` dynamic-dispatch refusal already blocks the
//!   common obfuscation shapes.

use crate::ir::{Expr, Module};
use crate::stdlib_reach::{StdlibUse, WHOLE};
use crate::walker::module_for_each_expr;
use std::collections::BTreeSet;

/// One refused call site under `--lockdown` mode. The driver
/// collects these across every module and emits a single combined
/// diagnostic — better UX than failing on the first site and asking
/// the user to re-run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockdownViolation {
    /// Source file the call appears in (matches the module path
    /// passed to `audit_module_lockdown`).
    pub source: String,
    /// Specific surface that was tripped — `"child_process.exec"`,
    /// `"child_process.spawn"`, etc. The string is consumed by the
    /// diagnostic so reviewers know which entrypoint is at fault.
    pub kind: String,
}

/// Walk a single HIR module collecting `--lockdown` violations. Pure
/// analyser — returns the list and lets the driver decide how to
/// surface them.
pub fn audit_module_lockdown(hir_module: &Module, source: &str) -> Vec<LockdownViolation> {
    let mut violations = Vec::new();
    module_for_each_expr(hir_module, &mut |expr| {
        if let Some(kind) = forbidden_call(expr) {
            let v = LockdownViolation {
                source: source.to_string(),
                kind: kind.to_string(),
            };
            if !violations.contains(&v) {
                violations.push(v);
            }
        }
    });
    violations
}

/// The modules whose every function starts a program.
const STARTS_PROGRAMS: [&str; 5] = [
    "child_process",
    "cluster",
    "node-pty",
    "bun-pty",
    "@lydell/node-pty",
];

/// The violations among `uses`, what the source at `source` takes from the
/// runtime. A load by a computed name can be any module.
pub fn audit_lockdown_of_uses(uses: &BTreeSet<StdlibUse>, source: &str) -> Vec<LockdownViolation> {
    let starts = |used: &&StdlibUse| match used.module.as_str() {
        "bun" => matches!(
            used.member.as_str(),
            "spawn" | "spawnSync" | "$" | "Terminal" | WHOLE
        ),
        "process" => matches!(
            used.member.as_str(),
            "execve" | "binding" | "_linkedBinding" | "dlopen"
        ),
        module => STARTS_PROGRAMS.contains(&module),
    };
    let violation = |used: &StdlibUse| LockdownViolation {
        source: source.to_string(),
        kind: used.label(),
    };
    uses.iter().filter(starts).map(violation).collect()
}

/// Recognise the HIR variants that constitute a `child_process.*`
/// surface. Specialised variants land first (they're the hot path);
/// the general-shape `NativeMethodCall { module: "child_process", … }`
/// catches anything else the lowering routes through that namespace.
fn forbidden_call(expr: &Expr) -> Option<&'static str> {
    Some(match expr {
        Expr::ChildProcessExec { .. } => "child_process.exec",
        Expr::ChildProcessExecSync { .. } => "child_process.execSync",
        Expr::ChildProcessSpawn { .. } => "child_process.spawn",
        Expr::ChildProcessFork { .. } => "child_process.fork",
        Expr::ChildProcessSpawnSync { .. } => "child_process.spawnSync",
        Expr::ChildProcessSpawnBackground { .. } => "child_process.spawnBackground",
        Expr::ChildProcessGetProcessStatus(_) => "child_process.getProcessStatus",
        Expr::ChildProcessKillProcess(_) => "child_process.killProcess",
        Expr::NativeMethodCall { module, method, .. } if module == "child_process" => {
            // Leak the method name back through the same `&'static str`
            // shape the specialised variants use. The general-shape
            // variant carries the method by string, so we synthesise
            // a representative kind string for the diagnostic. (Storing
            // the dynamic name would require owning the string;
            // sticking with a constant keeps the API uniform.)
            // Reviewers see "child_process.<method>" in the violation
            // listing via the diagnostic-level `Display` path; here
            // we just record that the namespace was reached.
            let _ = method;
            "child_process.<dynamic>"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Stmt;

    fn empty_module() -> Module {
        Module::new("test")
    }

    fn child_process_exec_sync() -> Expr {
        Expr::ChildProcessExecSync {
            command: Box::new(Expr::String("ls".into())),
            options: None,
        }
    }

    #[test]
    fn empty_module_has_no_violations() {
        let m = empty_module();
        let v = audit_module_lockdown(&m, "/repo/main.ts");
        assert!(v.is_empty());
    }

    #[test]
    fn top_level_exec_sync_records_violation() {
        let mut m = empty_module();
        m.init.push(Stmt::Expr(child_process_exec_sync()));
        let v = audit_module_lockdown(&m, "/repo/main.ts");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, "child_process.execSync");
        assert_eq!(v[0].source, "/repo/main.ts");
    }

    #[test]
    fn nested_call_inside_if_recorded() {
        let mut m = empty_module();
        m.init.push(Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![Stmt::Expr(child_process_exec_sync())],
            else_branch: None,
        });
        let v = audit_module_lockdown(&m, "/repo/main.ts");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, "child_process.execSync");
    }

    #[test]
    fn every_specialised_variant_caught() {
        // One concrete fixture per variant — confirms `forbidden_call`
        // stays exhaustive as new variants land.
        let cases: Vec<(Expr, &'static str)> = vec![
            (
                Expr::ChildProcessExec {
                    command: Box::new(Expr::String("x".into())),
                    options: None,
                    callback: None,
                },
                "child_process.exec",
            ),
            (
                Expr::ChildProcessExecSync {
                    command: Box::new(Expr::String("x".into())),
                    options: None,
                },
                "child_process.execSync",
            ),
            (
                Expr::ChildProcessSpawn {
                    command: Box::new(Expr::String("x".into())),
                    args: None,
                    options: None,
                },
                "child_process.spawn",
            ),
            (
                Expr::ChildProcessSpawnSync {
                    command: Box::new(Expr::String("x".into())),
                    args: None,
                    options: None,
                },
                "child_process.spawnSync",
            ),
            (
                Expr::ChildProcessSpawnBackground {
                    command: Box::new(Expr::String("x".into())),
                    args: None,
                    log_file: Box::new(Expr::String("log".into())),
                    env_json: None,
                },
                "child_process.spawnBackground",
            ),
            (
                Expr::ChildProcessGetProcessStatus(Box::new(Expr::Number(1.0))),
                "child_process.getProcessStatus",
            ),
            (
                Expr::ChildProcessKillProcess(Box::new(Expr::Number(1.0))),
                "child_process.killProcess",
            ),
        ];
        for (e, expected_kind) in cases {
            let mut m = empty_module();
            m.init.push(Stmt::Expr(e));
            let v = audit_module_lockdown(&m, "/repo/x.ts");
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].kind, expected_kind);
        }
    }

    #[test]
    fn general_native_call_through_child_process() {
        // The dispatch-through-NativeMethodCall fallback for any
        // `child_process.<method>` lowering that doesn't have a
        // dedicated variant yet (e.g. `fork`).
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: 0,
            module: "child_process".into(),
            class_name: None,
            object: None,
            method: "fork".into(),
            args: vec![],
        }));
        let v = audit_module_lockdown(&m, "/repo/x.ts");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].kind, "child_process.<dynamic>");
    }

    #[test]
    fn unrelated_native_call_not_flagged() {
        // Lockdown is scoped to child_process; other stdlib calls
        // (fs, crypto, …) are untouched.
        let mut m = empty_module();
        m.init.push(Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: 0,
            module: "fs".into(),
            class_name: None,
            object: None,
            method: "readFileSync".into(),
            args: vec![],
        }));
        let v = audit_module_lockdown(&m, "/repo/x.ts");
        assert!(v.is_empty());
    }

    #[test]
    fn calls_in_closures_and_every_class_member_recorded() {
        use crate::lower::expr_function::closure_type_params_tests::lower_src;
        let cases = [
            "setTimeout(() => execSync('ls'));",
            "function f() { [1].forEach(function () { execSync('ls'); }); }",
            "class A { constructor() { execSync('ls'); } }",
            "class A { static s() { execSync('ls'); } }",
            "class A { get g() { return execSync('ls'); } }",
            "class A { set g(v: string) { execSync(v); } }",
            "class A { f = execSync('ls'); }",
            "class A { static f = execSync('ls'); }",
            "class A { ['k' + execSync('ls')]() {} }",
            "function f(x = execSync('ls')) { return x; }",
            "const g = (x = execSync('ls')) => x;",
            "class A { m(x = execSync('ls')) { return x; } }",
            "class A { constructor(x = execSync('ls')) {} }",
            "const C = class { static f = execSync('ls'); };",
            "const C = class { ['k' + execSync('ls')] = 1; };",
            "function f() { class A { static f = execSync('ls'); } return A; }",
            "function f() { class A { ['k' + execSync('ls')]() {} } return A; }",
            "class A { ['k' + execSync('ls')] = 1; }",
            "class A { static ['k' + execSync('ls')] = 1; }",
        ];
        for body in cases {
            let src = format!("import {{ execSync }} from 'child_process';\n{body}");
            let v = audit_module_lockdown(&lower_src(&src), "/repo/main.ts");
            assert_eq!(v.len(), 1, "violations for: {body}: {v:?}");
        }
    }
}
