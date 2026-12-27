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

pub(super) fn debug(body: &str) -> NativeModule {
    let module = native_module(&super::lower_tests::hir(body));
    let source = SourceFile {
        module: &module,
        symbol: Box::new(str::to_string),
        imports: vec![None; module.imports.len()],
        place: Some(Box::new(|at| format!("a.ts:{at}"))),
    };
    lower_program(&[source], None, 4).unwrap_or_else(|(_, error)| panic!("{body}\n{error}"))
}

#[test]
fn an_atomic_access_is_checked_as_a_plain_one() {
    let body = "export function f(a: Uint32Array, i: number, x: number): number {
          Atomics.store(a, i, x)
          return Atomics.add(a, i, 1) + Atomics.compareExchange(a, i, x, 2)
        }";
    let release = super::lower_tests::text(body);
    assert!(
        !release.contains("Index(") && !release.contains("CheckMemory"),
        "{release}"
    );
    let text = format!("{:?}", debug(body).functions);
    for part in ["Atomic(", "Index(", "CheckMemory"] {
        assert_eq!(text.matches(part).count(), 3, "{part}: {text}");
    }
    // Each check is a part of the address the access uses.
    for access in text.split("Atomic(").skip(1) {
        let address = access.split("CheckMemory").next().unwrap_or_default();
        assert!(address.contains("Index("), "{text}");
    }
}

#[test]
fn a_debug_build_knows_where_a_thread_started_and_where_it_is_joined() {
    let body = "import { thread, join } from \"@perryts/native\"
        class Job { n: u32 = 0 }
        function work(job: Job): void { job.n = 1 }
        export function f(job: Job): void {
          const t = thread(work, job)
          join(t)
        }";
    // The arguments of the one call of this kind.
    let arguments = |text: &str, call: &str| -> String {
        assert_eq!(text.matches(call).count(), 1, "{call} in {text}");
        let after = text.split(call).nth(1).expect("the call");
        after.split(']').next().expect("arguments").to_string()
    };
    let release = super::lower_tests::text(body);
    for call in ["Call(StartThread(", "Call(JoinThread, "] {
        let arguments = arguments(&release, call);
        assert!(!arguments.contains("Int(I32, "), "{arguments}");
    }
    let module = debug(body);
    let text = format!("{:?}", module.functions);
    let sites = module.sites.expect("the sites of a debug build");
    // The place of the call comes last, as for memory.
    let site = |call: &str| -> &str {
        let arguments = arguments(&text, call);
        let number = arguments.rsplit("Int(I32, ").next().expect("a site");
        let number: usize = number.trim_end_matches(')').parse().expect(&arguments);
        &sites[number - 1]
    };
    let (started, joined) = (site("Call(StartThread("), site("Call(JoinThread, "));
    assert!(started.starts_with("a.ts:") && joined.starts_with("a.ts:"));
    assert_ne!(started, joined);
}
