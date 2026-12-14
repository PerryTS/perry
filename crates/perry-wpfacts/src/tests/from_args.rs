//! Rule R-FROM-ARGS: `Array.from(arguments)` of a strict function's own
//! `arguments` object is a fresh Array whose index `k` holds what the run's
//! `arguments[k]` holds (ECMA-262 23.1.2.1 step 5: the object's own
//! `@@iterator` is %Array.prototype.values%, 10.4.4.6 step 20; each value
//! is CreateDataPropertyOrThrow(A, k, ·)). The copy is index-exact as a rest
//! array is: a constant index reads its slot, and the function's own
//! `shift()` reads index 0. `PERRY_FACTS_FROMARGS=0` (`fromargs_off`) turns
//! it off: the copy holds every argument at every index and the precision
//! tests go red.
//!
//! Soundness: a sloppy function's mapped `arguments` (10.4.4.7) aliases its
//! parameters, so the rule does not apply there; a write through
//! `arguments`, a spread call, a call with fewer arguments, a replaced
//! `@@iterator` and an escape all reach the copy.

use super::*;

/// An ES module (`export {}`): strict code, unmapped `arguments`.
fn strict(src: &str) -> ProgramFacts {
    whole(&format!("export {{}};\n{src}"), "t.ts")
}

/// `.cts`: a sloppy script (mapped `arguments` in a simple parameter list).
fn sloppy(src: &str) -> ProgramFacts {
    whole(src, "t.cts")
}

/// Lower `src` the way the compiler does (as keys_own.rs): the
/// patched-builtins scan first, every direct namespace call as the pair
/// (MATHB1B R2), so the rule sees the HIR a compiled program has.
fn whole(src: &str, path: &str) -> ProgramFacts {
    let path = path.to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&module, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(&module, "t", &path);
    perry_hir::clear_patched_builtins();
    let hir = foreign_code(hir.expect("lowers"));
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.namespace_pairs = true;
    crate::compute(&[(path, &hir)], &cfg)
}

/// Whether the template holding field `key` escapes.
fn escapes(pf: &ProgramFacts, key: &str) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t."))
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no t.* template with field {key}\n{}", pf.dump_text()))
        .escape
        .is_some()
}

const HEAD: &str = "const unknown: any = new Function(process.argv[2])();
     class A { aa = 1; } class B { bb = 1; } class S { ss = 1; }
";

// Precision: each red with PERRY_FACTS_FROMARGS=0.

/// Each index keeps its argument.
#[test]
fn from_args_index_keeps_its_argument() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a = Array.from(arguments); unknown(a[1]); return a[0]; }}
         console.log(w(new A(), new B()));"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "aa"), "{}", pf.dump_text());
}

/// The function's own `shift()` reads index 0 only (nodemailer's `assign`:
/// `let target = args.shift() || {}`).
#[test]
fn from_args_shift_reads_index_zero() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a = Array.from(arguments); const t = a.shift(); unknown(t); return a; }}
         console.log(w(new A(), new B()));"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// Two calls: each run's copy holds its own call's arguments.
#[test]
fn from_args_each_run_holds_its_own_call() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ return Array.from(arguments)[0]; }}
         const p: any = w(new A()); const q: any = w(new B());
         unknown(q); console.log(p);"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "aa"), "{}", pf.dump_text());
}

/// `arguments` beside a rest parameter (the rung's `assign(..._a)`).
#[test]
fn from_args_beside_a_rest_parameter_keeps_positions() {
    let pf = strict(&format!(
        "{HEAD}function w(..._r: any[]): any {{ const a = Array.from(arguments); const t = a.shift(); unknown(t); return a; }}
         console.log(w(new A(), new B()));"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "bb"), "{}", pf.dump_text());
}

// Soundness: nothing the copy may hold is lost.

/// After a `shift` the elements move: index 0 is the old index 1.
#[test]
fn from_args_after_shift_index_zero_is_the_next_argument() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a = Array.from(arguments); a.shift(); unknown(a[0]); return 0; }}
         w(new A(), new B());"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// A call with fewer arguments than parameters: the copy is shorter, an
/// index past it reads `undefined`.
#[test]
fn from_args_with_fewer_arguments_reads_undefined() {
    let pf = strict(&format!(
        "{HEAD}function w(x: any, y: any): any {{ const a = Array.from(arguments); const v: any = a[1];
           if (v === undefined) {{ unknown(new S()); }} return a.length; }}
         console.log(w(new A()));"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// A spread call of a holey array: the hole is an `undefined` argument
/// (the spread iterates), the later elements keep their index.
#[test]
fn from_args_of_a_holey_spread_call() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a = Array.from(arguments);
           if (a[1] === undefined) {{ unknown(new S()); }} unknown(a[2]); return 0; }}
         const xs: any[] = [new A(), , new B()]; w(...xs);"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// A write through `arguments` before the copy reaches it.
#[test]
fn from_args_sees_a_write_through_arguments() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ arguments[0] = new S(); const a = Array.from(arguments); unknown(a[0]); return 0; }}
         w(new A());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// A computed-key write through `arguments` reaches every index.
#[test]
fn from_args_sees_a_computed_write_through_arguments() {
    let pf = strict(&format!(
        "{HEAD}function w(k: any): any {{ arguments[k] = new S(); const a = Array.from(arguments); unknown(a[1]); return 0; }}
         w(1, new A());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// Sloppy mapped `arguments` (10.4.4.7): a parameter write is read back
/// through `arguments[0]`, so through the copy too; the rule does not apply.
#[test]
fn from_args_of_mapped_arguments_sees_a_parameter_write() {
    let pf = sloppy(&format!(
        "{HEAD}function m(p: any): any {{ p = new S(); const a = Array.from(arguments); unknown(a[0]); return 0; }}
         m(new A());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// An own `@@iterator` written on `arguments`: `Array.from` runs it, so the
/// copy holds what it yields.
#[test]
fn from_args_with_a_replaced_iterator_holds_what_it_yields() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ (arguments as any)[Symbol.iterator] = function* () {{ yield new S(); }};
           const a = Array.from(arguments); unknown(a[0]); return 0; }}
         w(new A());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}

/// The copy handed to unknown code escapes every element.
#[test]
fn from_args_copy_handed_to_unknown_code_escapes() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ const a = Array.from(arguments); a.shift(); unknown(a); return 0; }}
         w(new A(), new B());"
    ));
    assert!(escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// nodemailer's `assign`: the target is `shift()`, the sources go to a
/// `forEach` callback (which writes onto them). The target holds what index
/// 0 held only (the callback's elements are every element, as for a rest
/// array: the front is not cut out of the rest).
#[test]
fn from_args_assign_target_is_the_first_argument() {
    let pf = strict(&format!(
        "{HEAD}function assign(): any {{ const args = Array.from(arguments); const target = args.shift() || {{}};
           args.forEach((s: any) => {{ s.seen = target; }}); unknown(target); return 0; }}
         assign(new A(), new B());"
    ));
    assert!(escapes(&pf, "aa"), "{}", pf.dump_text());
    assert!(!escapes(&pf, "bb"), "{}", pf.dump_text());
}

/// A run's write through its own `arguments` reaches what a callback reads
/// off that run's copy, in two runs.
#[test]
fn from_args_write_reaches_a_callback_in_each_run() {
    let pf = strict(&format!(
        "{HEAD}function w(): any {{ arguments[1] = new S(); const a = Array.from(arguments); a.shift();
           a.forEach((x: any) => unknown(x)); return 0; }}
         w(new A(), new B()); w(new B(), new A());"
    ));
    assert!(escapes(&pf, "ss"), "{}", pf.dump_text());
}
