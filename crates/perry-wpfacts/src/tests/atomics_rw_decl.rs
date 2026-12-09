//! ATOMICS-RW: `Atomics.load`, `store`, `add`, `sub`, `and`, `or`, `xor`,
//! `exchange`, `compareExchange`, `notify`, `isLockFree` and `waitAsync` are declared at
//! their bodies (perry-runtime `atomics.rs`, ECMA-262 25.4): the view is
//! checked without program code (an integer TypedArray, for notify an
//! Int32Array or BigInt64Array, else a TypeError); index, value, expected,
//! replacement and count are converted to numbers (ToIndex, ToIntegerOrInfinity,
//! ToBigInt: an object argument's `valueOf` / `toString` / `@@toPrimitive`
//! run); the read-modify-write functions write the element's bytes, no
//! program value is kept; the result is a number or a BigInt (isLockFree: a
//! boolean; waitAsync: a new object `{async, value}`, value a string or a
//! promise fulfilled with one). thread-stream's `Atomics.load(stream[kImpl].state, WRITE_INDEX)`
//! and lib/wait.js `Atomics.waitAsync(state, index, current, remaining)` were
//! opaque builtin calls whose throw was an unknown value.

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

/// thread-stream: the state Int32Array on a SharedArrayBuffer, read and
/// written through a field, the throw caught.
#[test]
fn atomics_read_modify_write_throw_no_unknown_value() {
    let stops = stop_blocks(
        "const state = new Int32Array(new SharedArrayBuffer(8));\n\
         class S { st: Int32Array; constructor(st: Int32Array) { this.st = st; } }\n\
         const s = new S(state);\n\
         function w(n: number): number { Atomics.store(s.st, 1, n); Atomics.add(s.st, 0, 1); Atomics.notify(s.st, 0); return Atomics.load(s.st, 1); }\n\
         try { console.log(w(3), Atomics.sub(state, 0, 1), Atomics.and(state, 0, 1), Atomics.or(state, 0, 1), Atomics.xor(state, 0, 1)); } catch (e) { console.log(e); }\n\
         try { console.log(Atomics.exchange(state, 0, 1), Atomics.compareExchange(state, 0, 1, 2), Atomics.isLockFree(4)); } catch (e) { console.log(e); }\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// An object index: its `valueOf` runs (the declared ToPrimitive), and what
/// it throws is what the call throws.
#[test]
fn atomics_load_runs_the_index_value_of() {
    let stops = stop_blocks(
        "const v = new Int32Array(new SharedArrayBuffer(8));\n\
         class I { n: number; constructor(n: number) { this.n = n; } valueOf(): number { if (this.n < 0) { throw new RangeError(\"neg\"); } return this.n; } }\n\
         try { console.log(Atomics.load(v, new I(1) as any)); } catch (e) { console.log((e as any).message); }\n\
         try { console.log(Atomics.store(v, 0, new I(-1) as any)); } catch (e) { console.log((e as any).message); }\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// thread-stream lib/wait.js: the waitAsync result (a new object; `async`
/// a boolean, `value` a string or a promise of one) and the promise reaction.
#[test]
fn atomics_wait_async_result_is_known() {
    let stops = stop_blocks(
        "const st = new Int32Array(new SharedArrayBuffer(8));\n\
         function check(done: (e: any, r: string) => void) {\n\
           const cur = Atomics.load(st, 0);\n\
           const result: any = Atomics.waitAsync(st, 0, cur, 10);\n\
           if (result.async) { result.value.then((res: string) => { done(null, res === \"ok\" ? \"ok\" : \"not-equal\"); }); } else { done(null, result.value); }\n\
         }\n\
         try { check((e: any, r: string) => { console.log(e, r); }); } catch (e) { console.log(e); }\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
