//! R-SUM-GUARD: a module binding bounded by a test `x + e OP c` in a
//! function body of its module (the stream-base guard of a deflate window),
//! up to the first step that may run other code, and across an `if` whose
//! arm ends with a write of the binding.

use super::int_ranges::ranges;

const W: i64 = 32768;
const LIMIT: i64 = 0x7fff_ffff - W;

fn program(start: &str) -> String {
    format!(
        "const W = 32768;\n\
         const table = new Int32Array(64);\n\
         let next = W + 1;\n\
         let base = W + 1;\n\
         function touch(): void {{ table[0] = 1; }}\n\
         function start(n: number): number {{\n{start}\n}}\n\
         let s = 0;\n\
         for (let i = 0; i < 9; i++) s += start(new Uint8Array(100 + i).length);\n\
         console.log(s, base, next);\n"
    )
}

#[test]
fn the_guarded_base_is_bounded_by_the_guard() {
    let r = ranges(&program(
        "if (next + n > 0x7fffffff - W) { table.fill(0); next = W + 1; }\n\
         base = next;\n\
         next += n + W;\n\
         return base;",
    ));
    assert_eq!(r["base"], Some((W + 1, LIMIT)), "base");
    // `n` is a length: at most 2^32 - 1.
    assert_eq!(r["next"], Some((W + 1, LIMIT + 0xffff_ffff + W)), "next");
}

#[test]
fn an_early_exit_guard_bounds_the_reads_after_it() {
    let r = ranges(&program(
        "if (next + n > 0x7fffffff - W) return -1;\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
    ));
    assert_eq!(r["got"], Some((W + 1, LIMIT)), "got");
}

#[test]
fn a_call_between_the_guard_and_the_read_ends_the_bound() {
    for body in [
        // After an early exit.
        "if (next + n > 0x7fffffff - W) return -1;\n\
         touch();\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
        // After the `if` that resets.
        "if (next + n > 0x7fffffff - W) { next = W + 1; }\n\
         touch();\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
        // The arm runs code after its write.
        "if (next + n > 0x7fffffff - W) { next = W + 1; touch(); }\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
        // The arm's write is not a statement of its own list.
        "if (next + n > 0x7fffffff - W) { if (n > 3) { next = 7; touch(); } next = next + 0; }\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
        // An `else` arm that runs code.
        "if (next + n > 0x7fffffff - W) { next = W + 1; } else { touch(); }\n\
         const got = next;\n\
         base = got;\n\
         next += n + W;\n\
         return base;",
    ] {
        let r = ranges(&program(body));
        let got = r["got"];
        assert!(
            got.is_none_or(|(_, hi)| hi >= crate::model::range::BIG),
            "{body}: {got:?}"
        );
    }
}

#[test]
fn a_sum_that_may_round_bounds_nothing() {
    let r = ranges(
        "let huge = 9007199254740000;\n\
         function f(n: number): number {\n\
           if (huge + n > 9007199254740992) return -1;\n\
           const got = huge;\n\
           huge += n;\n\
           return got;\n\
         }\n\
         console.log(f(new Uint8Array(5).length));\n",
    );
    let got = r["got"];
    assert!(got.is_none_or(|(_, hi)| hi >= 9007199254740992), "{got:?}");
}
