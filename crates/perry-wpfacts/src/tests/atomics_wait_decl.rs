//! CASCADE16 rule ATOMWAIT: `Atomics.wait(view, index, expected, timeout)`
//! is declared at its body (perry-runtime `atomics.rs`): the view is checked
//! without program code, index / expected / timeout are converted to numbers
//! (an object argument's `valueOf` / `toString` / `@@toPrimitive` run), the
//! result is a string. atomic-sleep's `Atomics.wait(nil, 0, 0, Number(ms))`
//! was the opaque builtin call whose throw was an unknown value.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// atomic-sleep: a wait on a shared Int32Array, its throw caught.
#[test]
fn atomics_wait_throws_no_unknown_value() {
    let stops = stop_blocks(
        "const nil = new Int32Array(new SharedArrayBuffer(4));\n\
         function sleep(ms: number) { Atomics.wait(nil, 0, 0, Number(ms)); }\n\
         try { sleep(1); } catch (e) { console.log(e); }\n\
         console.log(Atomics.wait(nil, 0, 1, 0));\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// An object timeout: its `valueOf` runs (the declared ToPrimitive), and
/// what it throws is what the call throws.
#[test]
fn atomics_wait_runs_the_timeout_value_of() {
    let stops = stop_blocks(
        "const v = new Int32Array(new SharedArrayBuffer(8));\n\
         class T { n: number; constructor(n: number) { this.n = n; } valueOf(): number { if (this.n < 0) { throw new RangeError(\"neg\"); } return this.n; } }\n\
         try { console.log(Atomics.wait(v, 1, 0, new T(0) as any)); } catch (e) { console.log((e as any).message); }\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
