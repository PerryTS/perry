//! A proof made in front of a loop, in the IR of loops that do and do not
//! keep it (`loop_carried::enter`).
use crate::{CompileOptions, compile_module};

fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "carried.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "carried", "carried.ts").unwrap();
    let opts: CompileOptions = crate::expr::class_field_barrier_tests::ir_opts();
    String::from_utf8(compile_module(&hir, opts).expect("module compiles")).expect("UTF-8")
}

/// Whether the read of `a[i]` in `loop_` trusts a proof about `i`, or tests
/// the key it is given (as any value, or as an integer against the length). `a` is a `Buffer` of 16 bytes and `i` starts at 1.
fn proven(loop_: &str) -> bool {
    let ir = ir(&format!(
        "export function walk(): number {{ const a = Buffer.alloc(16, 7); let m = 0, n = 0, i = 1; {loop_} return m; }}\nwalk();"
    ));
    let at = ir
        .match_indices("\ndefine ")
        .map(|(at, _)| at + 1)
        .find(|&at| {
            ir[at..]
                .lines()
                .next()
                .is_some_and(|l| l.contains("__walk"))
        })
        .unwrap_or_else(|| panic!("no definition of walk:\n{ir}"));
    let walk = &ir[at..at + ir[at..].find("\n}\n").expect("the end of walk")];
    let trusted = walk.contains("@js_native_access_bounds_failed(");
    let tested =
        walk.contains("@js_dyn_index_get(") || walk.contains("@js_uint8array_index_get_value(");
    assert!(trusted != tested, "one kind of read:\n{walk}");
    trusted
}

const READ: &str = "if (a[i] === undefined) m++; if (++n > 9) break;";

/// Every write in the loop keeps the counter a non-negative integer.
#[test]
fn a_whole_step_keeps_the_proof() {
    for step in [
        "i++;",
        "i += 1;",
        "i += 3;",
        "i = 2 * i + 1;",
        "if (n & 1) i += 2; else i++;",
    ] {
        let source = format!("while (i <= 5) {{ {READ} {step} }}");
        assert!(proven(&source), "{source}");
    }
}

/// A write that can make the counter fractional or negative ends the proof
/// for the whole body, wherever the write is.
#[test]
fn any_other_step_ends_the_proof() {
    for step in [
        "i += 0.5;",
        "i -= 3;",
        "i--;",
        "i = i * -2;",
        "if (n & 1) i += 0.25; else i++;",
        "if (n & 1) { i += 0.5; continue; } i++;",
        "for (let j = 0; j < 2; j++) i -= 2;",
        "try { i++; } finally { i += 0.5; }",
        "i = half; half += 1.5;",
    ] {
        let source = format!("let half = 1; while (i <= 5) {{ {READ} {step} }}");
        assert!(!proven(&source), "{source}");
    }
}

/// A test in front of the loop holds for the first iteration only.
#[test]
fn a_guard_in_front_of_a_loop_ends_at_a_step() {
    for step in ["i += 7;", "i--;", "i += 0.5;"] {
        let source = format!(
            "if (i >= 0 && i < a.length) {{ while (n < 7) {{ if (a[i] === undefined) m++; {step} if (++n > 6) break; }} }}"
        );
        assert!(!proven(&source), "{source}");
    }
}

/// One branch only, or a loop that may not run, does not make the counter
/// whole for the code behind it. A statement that always runs does.
#[test]
fn a_branch_does_not_start_the_proof() {
    let walk = format!("while (i <= 5) {{ {READ} i++; }}");
    for before in [
        "i = 0.5; if (n === 0) i = 1;",
        "i = -5; if (n === 0) { i = 1; } else { i = -2.5; }",
        "i = -5; n === 0 && (i = 1);",
        "i = -5; const q = n === 0 ? (i = 1) : 2; m += q;",
        "i = -5; switch (n) { case 0: i = 1; }",
        "i = -5; for (let j = n; j < 2; j++) i = 1;",
        "i = -5; try { m++; i = 1; } catch { m--; }",
    ] {
        let source = format!("{before} {walk}");
        assert!(!proven(&source), "{source}");
    }
    for before in ["i = 2;", "i = -5; i = 2;", "if (n === 0) i = 2;"] {
        let source = format!("{before} {walk}");
        assert!(proven(&source), "{source}");
    }
}

/// `const k = i` keeps the range `i` had then, whatever `i` becomes.
#[test]
fn a_constant_copy_does_not_follow_the_counter() {
    let copy = |then: &str| {
        format!(
            "while (i <= 100) {{ const k = i; {then} while (i <= 5) {{ if (a[k] === undefined) m++; break; }} if (++n > 9) break; i++; }}"
        )
    };
    assert!(!proven(&copy("i = 0;")));
    let within = "while (i <= 9) { const k = i; i = 0; if (a[k] === undefined) m++; if (++n > 9) break; i++; }";
    assert!(proven(within), "{within}");
}

/// A list left in the middle, by `break` or a throw, leaves the counter as it
/// was there, not as it is at the end of the list.
#[test]
fn a_list_left_early_does_not_keep_the_proof() {
    let walk = format!("while (i <= 5) {{ {READ} i++; }}");
    for before in [
        "try { i = 0.5; m += n; i = 1; } catch { m--; }",
        "try { m++; } catch { i = 0.5; m++; i = 1; }",
        "try { m++; } finally { try { i = -2; m += n; i = 1; } catch { m--; } }",
        "switch (n) { case 0: i = 0.5; if (m === 0) break; i = 1; }",
        "o: { i = -3; if (m === 0) break o; i = 1; }",
        "o: { m++; { i = -3; if (m === 0) break o; i = 1; } }",
        "o: for (const v of [1, 2]) { i = 0.5; if (v > n) break o; i = 1; }",
    ] {
        let source = format!("{before} {walk}");
        assert!(!proven(&source), "{source}");
    }
    for before in [
        "try { m += n; } catch { m--; }",
        "o: { i = 2; if (m === 0) break o; i++; }",
        "switch (n) { case 0: i++; if (m === 0) break; i = 1; }",
    ] {
        let source = format!("{before} {walk}");
        assert!(proven(&source), "{source}");
    }
}

/// `i >= 0` in the condition says nothing about `i` between a decrement and
/// the next test, where another local can take its value.
#[test]
fn a_counter_kept_by_its_test_proves_nothing_about_another() {
    let read = "if (a[j] === undefined) m++; if (++n > 9) break;";
    for source in [
        format!("let j = 0; while (i >= 0 && j < 5) {{ {read} i--; j = i; if (i < 0) i = 2; }}"),
        format!(
            "let j = 0; while (i >= 0 && j < 5) {{ {read} i--; const k = i; j = k; if (i < 0) i = 2; }}"
        ),
        format!(
            "let j = 0; while (i >= 0) {{ i--; j = i; if (i < 0) i = 2; let q = 0; while (j <= 5) {{ {read} if (q++ > 1) break; j++; }} }}"
        ),
        format!(
            "let j = 0; while (i >= 0 && j < a.length) {{ {read} i--; j = i; if (i < 0) i = 2; }}"
        ),
        "do { if (a[i] === undefined) m++; if (++n > 9) break; } while (i >= 0 && (i -= 2) < 5);"
            .to_string(),
    ] {
        assert!(!proven(&source), "{source}");
    }
}

/// A `continue` in a branch leaves the loop at its test, with the counter
/// below 0 and not at what the end of the body set it to.
#[test]
fn a_loop_left_at_its_test_does_not_keep_the_proof() {
    let source = format!(
        "while (i >= 0) {{ if (n++ < 3) {{ i--; continue; }} i = 2; }} while (i <= 5) {{ {READ} i++; }}"
    );
    assert!(!proven(&source), "{source}");
}
