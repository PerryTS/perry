//! The inline append does not depend on where the receiver's binding lives:
//! only the write-back of a replaced head does.

use crate::{compile_module, CompileOptions};

fn module_ir(source: &str) -> String {
    let source = source.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&source, "push.ts", &mut cache).unwrap();
            let m = perry_hir::lower_module(&parsed.module, "push", "push.ts").unwrap();
            let opts = CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            };
            String::from_utf8(compile_module(&m, opts).unwrap()).unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_push_through_any_binding_takes_the_inline_store() {
    for (what, source) in [
        (
            "a module variable a closure also pushes to",
            "const g: number[] = []; const add = (v: number): number => g.push(v); \
             export function f(n: number): number { return g.push(1) + add(n); }",
        ),
        (
            "a captured variable",
            "export function f(): (v: number) => number { const l: number[] = []; \
             return (v: number): number => l.push(v); }",
        ),
        (
            "a captured variable that is reassigned",
            "export function f(): (v: number) => number { let l: number[] = []; \
             return (v: number): number => { if (v < 0) l = []; return l.push(v); }; }",
        ),
    ] {
        let ir = module_ir(source);
        assert!(ir.contains("\napush.inbounds"), "{what}:\n{ir}");
    }
}

/// An argument that may rebind the receiver keeps the inline store; only the
/// head's write-back is conditional.
#[test]
fn a_spec_ordered_push_takes_the_inline_store() {
    let ir = module_ir(
        "let g: { x: number }[] = []; export function reset(): void { g = []; } \
         export function f(make: () => { x: number }): void { g.push(make()); }",
    );
    assert!(ir.contains("\napush.inbounds"), "{ir}");
    let branches: Vec<&str> = ir
        .lines()
        .filter(|line| line.contains(" label %apush.spec.writeback"))
        .collect();
    assert!(!branches.is_empty(), "{ir}");
    for branch in branches {
        assert!(branch.trim_start().starts_with("br i1 %"), "{branch}\n{ir}");
    }
}
