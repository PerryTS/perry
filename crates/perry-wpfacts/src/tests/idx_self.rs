//! Rule R-IDX-SELF (`solve/idx_self.rs`): `a[i] = f(a[i])` over a rest
//! array keeps its positions apart. (three.js `nodeProxy`:
//! `(...params) => new NodeClass(...nodeArray(params))` with
//! `for (i ..) array[i] = nodeObject(array[i])` gave every constructor
//! parameter every argument.) `A` escapes iff it reaches the constructor
//! parameter whose `leak` is called.

use super::*;

fn whole_with(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let path = "t.cts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(|s| s.to_string()),
        ..Default::default()
    };
    crate::compute(&[(path, &hir)], &cfg)
}

fn escapes(pf: &ProgramFacts) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.cts"))
        .find(|t| t.fields.iter().any(|f| f.key == "a"))
        .unwrap_or_else(|| panic!("no template with field a\n{}", pf.dump_text()))
        .escape
        .is_some()
}

const HEAD: &str = "const unknown: any = new Function(process.argv[2])();
     class A { a = 1; leak() { unknown[1] = this; } }
     class S { s = 1; leak() {} }
     class N { n: any; constructor(v: any) { this.n = v; } leak() {} }
     let cur: any = null;
     const holder: any = { arr: null };
     const wrap = (v: any) => typeof v === 'number' ? new N(v) : v;
     class P { constructor(x: any, y: any) { if (y) y.leak(); } }
";

const MK: &str = "function mk(...params: any[]) { return new P(...mapIn(params)); }";

/// `top` at the top level, `pre` before and `stmt` in the loop over
/// `array`, `mk` the maker of the array, then `call`.
fn run_full(
    top: &str,
    pre: &str,
    stmt: &str,
    mk: &str,
    call: &str,
    sabotage: Option<&str>,
) -> bool {
    let src = format!(
        "{HEAD}
     {top}
     function mapIn(array: any) {{ const len = array.length; {pre}
       for (let i = 0; i < len; i++) {{ {stmt} }}
       return array; }}
     {mk}
     {call}"
    );
    escapes(&whole_with(&src, sabotage))
}

/// `mk(first, second)` with `stmt` as the body of the loop over `array`.
fn run_with(pre: &str, stmt: &str, call: &str, sabotage: Option<&str>) -> bool {
    run_full("", pre, stmt, MK, call, sabotage)
}

const SELF: &str = "array[i] = wrap(array[i]);";
const FIRST: &str = "mk(new A(), new S()); mk(new A(), 7);";
const SECOND: &str = "mk(new S(), new A());";

#[test]
fn positions_stay_apart() {
    assert!(!run_with("", SELF, FIRST, None));
}

#[test]
fn control_second_position_reaches_the_parameter() {
    assert!(run_with("", SELF, SECOND, None));
}

#[test]
fn sabotage_idxself_reads_the_next_slot() {
    assert!(run_with("", SELF, FIRST, Some("idxself")));
}

#[test]
fn early_continue_and_break_stay_apart() {
    let stmt = "if (array[i] === null) continue; if (i > 5) break; array[i] = wrap(array[i]);";
    assert!(!run_with("", stmt, FIRST, None));
}

#[test]
fn callee_storing_into_the_array_is_seen() {
    // wrap2 writes each value to index 1 of the same array.
    let pre = "cur = array; const wrap2 = (v: any) => { cur[1] = v; return v; };";
    assert!(run_with(pre, "array[i] = wrap2(array[i]);", FIRST, None));
}

#[test]
fn callee_holding_the_array_and_writing_later_is_seen() {
    let pre = "holder.arr = array; const wrap3 = (v: any) => { holder.arr[holder.arr.length - 1] = v; return v; };";
    assert!(run_with(pre, "array[i] = wrap3(array[i]);", FIRST, None));
}

#[test]
fn index_changed_in_the_right_side_merges() {
    assert!(run_with(
        "",
        "array[i] = wrap(array[i++]); i--;",
        FIRST,
        None
    ));
}

#[test]
fn index_written_by_a_closure_merges() {
    let stmt = "const bump = () => { i = 0; }; array[i] = wrap(array[i]); if (len > 99) bump();";
    assert!(run_with("", stmt, FIRST, None));
}

#[test]
fn array_captured_by_a_closure_merges() {
    let pre = "const size = () => array.length;";
    assert!(run_with(
        pre,
        "array[i] = wrap(array[i]); if (len > 99) size();",
        FIRST,
        None
    ));
}

#[test]
fn two_arrays_merge() {
    let pre = "const other = array.slice().reverse();";
    assert!(run_with(pre, "array[i] = wrap(other[i]);", FIRST, None));
}

#[test]
fn other_index_merges() {
    let stmt = "for (let k = 0; k < len; k++) { array[i] = wrap(array[k]); }";
    assert!(run_with("", stmt, FIRST, None));
}

#[test]
fn nested_loops_on_the_same_array_with_the_same_index_stay_apart() {
    let stmt = "for (let k = 0; k < 2; k++) { array[i] = wrap(array[i]); }";
    assert!(!run_with("", stmt, FIRST, None));
}

#[test]
fn length_written_in_the_loop_merges() {
    // The stored length moves no element here, and the model does not know.
    let stmt = "array.length = len; array[i] = wrap(array[i]);";
    assert!(run_with("", stmt, FIRST, None));
}

#[test]
fn array_reached_through_a_field_merges() {
    let pre = "holder.arr = array;";
    assert!(run_with(
        pre,
        "holder.arr[i] = wrap(holder.arr[i]);",
        FIRST,
        None
    ));
}

#[test]
fn getter_on_an_index_merges() {
    let pre =
        "Object.defineProperty(array, 1, { get() { return cur; }, set(v: any) { cur = v; } });";
    assert!(run_with(pre, SELF, FIRST, None));
}

#[test]
fn reversed_elements_merge() {
    assert!(run_with("array.reverse();", SELF, FIRST, None));
}

// (a) The result of the call per slot: what the callee returns for the
// value of one index reaches that index only, whatever runs the callee.

const TO_A: &str = "const toA = (v: any) => typeof v === 'number' ? new A() : v;";
const TO_A_FN: &str = "function toA(v: any) { return typeof v === 'number' ? new A() : v; }";
const TO_A_STMT: &str = "array[i] = toA(array[i]);";

#[test]
fn result_of_an_arrow_reaches_its_slot() {
    assert!(run_full(TO_A, "", TO_A_STMT, MK, "mk(new S(), 7);", None));
    assert!(!run_full(TO_A, "", TO_A_STMT, MK, "mk(7, new S());", None));
}

#[test]
fn result_of_a_declared_function_reaches_its_slot() {
    assert!(run_full(
        TO_A_FN,
        "",
        TO_A_STMT,
        MK,
        "mk(new S(), 7);",
        None
    ));
    assert!(!run_full(
        TO_A_FN,
        "",
        TO_A_STMT,
        MK,
        "mk(7, new S());",
        None
    ));
}

#[test]
fn result_of_a_function_calling_on_reaches_its_slot() {
    let top = format!("{TO_A_FN} function outer(v: any, t: any) {{ return toA(v); }}");
    let stmt = "array[i] = outer(array[i], 'x');";
    assert!(run_full(&top, "", stmt, MK, "mk(new S(), 7);", None));
    assert!(!run_full(&top, "", stmt, MK, "mk(7, new S());", None));
}

#[test]
fn callee_declared_further_down_keeps_positions() {
    // The call stands behind a dead-zone check of the `const`.
    let mk = format!("{MK} {}", TO_A.replace("toA", "later"));
    let stmt = "array[i] = later(array[i]);";
    assert!(run_full("", "", stmt, &mk, "mk(new S(), 7);", None));
    assert!(!run_full("", "", stmt, &mk, "mk(7, new S());", None));
    assert!(run_full(
        "",
        "",
        stmt,
        &mk,
        "mk(7, new S());",
        Some("idxself")
    ));
}

#[test]
fn identity_function_keeps_positions() {
    let top = "function same(v: any) { return v; }";
    let stmt = "array[i] = same(array[i]);";
    assert!(!run_full(top, "", stmt, MK, FIRST, None));
    assert!(run_full(top, "", stmt, MK, SECOND, None));
}

#[test]
fn bound_function_result_reaches_the_slot() {
    // The target's call of a bound function is one call for every caller
    // (its results join), so only the presence is asked.
    let top = format!("{TO_A_FN} const bound = toA.bind(null);");
    let stmt = "array[i] = bound(array[i]);";
    assert!(run_full(&top, "", stmt, MK, "mk(new S(), 7);", None));
}

#[test]
fn builtin_conversion_merges() {
    // Object(v) returns an object argument itself (ECMA-262 20.1.1.1); it
    // is no plain call.
    let stmt = "array[i] = Object(array[i]);";
    assert!(run_with("", stmt, SECOND, None));
}

#[test]
fn method_call_merges() {
    let top = format!("{TO_A_FN} const ns: any = {{ toA }};");
    assert!(run_full(
        &top,
        "",
        "array[i] = ns.toA(array[i]);",
        MK,
        "mk(new S(), 7);",
        None
    ));
}

// (b) Other writers of the array reach the slots by their own constraints.

#[test]
fn push_reaches_the_slots() {
    assert!(run_with(
        "array.push(array[0]);",
        SELF,
        "mk(new A());",
        None
    ));
    assert!(run_with(
        "",
        "array[i] = wrap(array[i]); if (len < 2) array.push(array[0]);",
        "mk(new A());",
        None
    ));
}

#[test]
fn sort_reaches_the_slots() {
    assert!(run_with("array.sort();", SELF, FIRST, None));
    assert!(run_with(
        "",
        "array[i] = wrap(array[i]); array.sort();",
        FIRST,
        None
    ));
}

#[test]
fn alias_store_with_a_number_key_reaches_the_slots() {
    assert!(run_with(
        "const al = array; al[len - 1] = al[0];",
        SELF,
        FIRST,
        None
    ));
    assert!(run_with(
        "const al = array;",
        "array[i] = wrap(array[i]); al[i + 1] = al[i];",
        FIRST,
        None
    ));
}

#[test]
fn element_movers_reach_the_slots() {
    assert!(run_with("array.copyWithin(1, 0);", SELF, FIRST, None));
    assert!(run_with("array.fill(array[0]);", SELF, FIRST, None));
    assert!(run_with(
        "const al = array; al.splice(1, 0, al[0]);",
        SELF,
        FIRST,
        None
    ));
    assert!(run_with("array.unshift(0);", SELF, FIRST, None));
    assert!(run_with(
        "Reflect.set(array, 1, array[0]);",
        SELF,
        FIRST,
        None
    ));
}

#[test]
fn define_property_of_a_value_reaches_the_slots() {
    assert!(run_with(
        "Object.defineProperty(array, 1, { value: array[0] });",
        SELF,
        FIRST,
        None
    ));
}

#[test]
fn length_written_then_filled_reaches_the_slots() {
    assert!(run_with(
        "const first = array[0]; array.length = 0; array.push(0, first);",
        SELF,
        FIRST,
        None
    ));
}

// (c) The store is weak: a pass that never ran leaves the old value.

#[test]
fn old_value_stays_after_an_early_break() {
    let top = "const drop = (v: any) => new S();";
    let stmt = "if (i > 0) break; array[i] = drop(array[i]);";
    assert!(run_full(top, "", stmt, MK, SECOND, None));
}

#[test]
fn arguments_object_merges() {
    let mk = "function mk(x?: any, y?: any) { return new P(...mapIn(arguments)); }";
    assert!(run_full("", "", SELF, mk, FIRST, None));
}
