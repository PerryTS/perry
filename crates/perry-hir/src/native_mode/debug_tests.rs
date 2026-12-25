//! What a debug build checks.

use super::ir::NativeModule;
use super::{lower_program, native_module, SourceFile};

#[test]
fn only_a_debug_build_checks() {
    let body = "class A { x: u32 = 0 }
        export function f(n: u32, x: number): u32 {
          using a = alloc(u32, n)
          const o = new A()
          o.x = x
          return a[x] + o.x
        }";
    let checks = ["CheckMemory", "Require", "Fits(", "Index("];
    let release = super::lower_tests::text(body);
    assert!(
        !checks.iter().any(|check| release.contains(check)),
        "{release}"
    );
    let module = debug(body);
    let text = format!("{:?}", module.functions);
    assert!(checks.iter().all(|check| text.contains(check)), "{text}");
    assert!(
        !text.contains("New(") && !text.contains("Allocate,"),
        "{text}"
    );
    let sites = module.sites.expect("the sites of a debug build");
    assert!(
        sites.iter().all(|site| site.starts_with("a.ts:")),
        "{sites:?}"
    );
}

#[test]
fn a_debug_build_accepts_what_a_release_build_does() {
    debug(
        "const A: u64 = 5n
         export function f(a: u64, b: u64, c: u64, x: i64): u64 {
           const d: u64 = a * b
           const e: u64 = a * b - b * c
           const g: u64 = A * A * A * d
           let h: u64 = 1n
           for (let i = 0; i < 9; i++) h = h * 1099511628211n + 1n
           h++
           return h + e + g + BigInt.asUintN(64, a * b * c * x)
         }",
    );
}

fn debug(body: &str) -> NativeModule {
    let module = native_module(&super::lower_tests::hir(body));
    let source = SourceFile {
        module: &module,
        symbol: Box::new(str::to_string),
        imports: vec![None; module.imports.len()],
        place: Some(Box::new(|at| format!("a.ts:{at}"))),
    };
    lower_program(&[source], None).unwrap_or_else(|(_, error)| panic!("{body}\n{error}"))
}
