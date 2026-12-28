//! R-ASSIGN-INDEX: `Object.assign(target, array)` and `{ ...array }`. The
//! own keys under which an Array, an arguments object or a typed array
//! holds its elements are its indices (ECMA-262 10.4.2, 10.4.4, 10.4.5.7
//! [[OwnPropertyKeys]]), and the copy takes the source's own keys one by
//! one (20.1.2.1 Object.assign step 3.a.iii, 7.3.25 CopyDataProperties).
//! So an element arrives under an index key of the target, never under a
//! name, and a named property of the source arrives under its name.
use super::*;

const CLASSES: &str = "class M { go() { return 1; } }\nclass S { go() { return 2; } }\nconst arr: any = [new M()];\narr.foo = new S();\n";

fn reaches_with(src: &str, c: &str, sabotage: Option<&str>) -> bool {
    let pf = facts_with(
        &format!("{CLASSES}{src}"),
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "go" && s.is_call)
        .collect();
    assert!(!v.is_empty(), "no .go call\n{}", pf.dump_text());
    v.iter()
        .any(|s| s.top || s.receivers.iter().any(|r| r.ends_with(&format!(":{c}"))))
}

/// The `.go` call sites hold a receiver of class `c` (or ⊤).
fn reaches(src: &str, c: &str) -> bool {
    reaches_with(src, c, None)
}

const ASSIGN: &str = "const o: any = Object.assign({}, arr);\n";

#[test]
fn an_element_is_no_value_of_a_name_of_the_target() {
    assert!(!reaches(&format!("{ASSIGN}o.bar.go();"), "M"));
    assert!(!reaches(&format!("{ASSIGN}o.foo.go();"), "M"));
}

/// Negative control: the elements are stored under any key.
#[test]
fn sabotage_an_element_is_a_value_of_every_name() {
    assert!(reaches_with(
        &format!("{ASSIGN}o.bar.go();"),
        "M",
        Some("assignindex")
    ));
}

#[test]
fn an_element_is_read_under_an_index_of_the_target() {
    assert!(reaches(&format!("{ASSIGN}o[0].go();"), "M"));
    assert!(reaches(&format!("{ASSIGN}o[\"0\"].go();"), "M"));
    assert!(reaches(&format!("{ASSIGN}o[+process.argv[2]].go();"), "M"));
}

#[test]
fn an_unknown_key_of_the_target_reads_elements_and_names() {
    let read = format!("{ASSIGN}o[process.argv[2]].go();");
    assert!(reaches(&read, "M"));
    assert!(reaches(&read, "S"));
}

#[test]
fn a_named_property_of_the_array_arrives_under_its_name() {
    assert!(reaches(&format!("{ASSIGN}o.foo.go();"), "S"));
}

#[test]
fn an_unknown_key_store_on_the_array_reaches_every_name() {
    let src =
        "arr[process.argv[2]] = new M();\nconst o: any = Object.assign({}, arr);\no.bar.go();";
    assert!(reaches(src, "M"));
}

#[test]
fn a_spread_of_an_array_stores_by_index_too() {
    assert!(!reaches("const o: any = { ...arr };\no.bar.go();", "M"));
    assert!(reaches("const o: any = { ...arr };\no[0].go();", "M"));
    assert!(reaches("const o: any = { ...arr };\no.foo.go();", "S"));
}

#[test]
fn an_index_setter_of_the_target_gets_the_element() {
    let src = "const t: any = { set 0(v: any) { v.go(); } };\nObject.assign(t, arr);";
    assert!(reaches(src, "M"));
}

#[test]
fn an_array_target_gets_the_elements() {
    let src = "const a2: any = Object.assign([], arr);\na2.forEach((x: any) => x.go());";
    assert!(reaches(src, "M"));
}

#[test]
fn an_arguments_object_copies_by_index() {
    let f = "function g(_a: any): any { return Object.assign({}, arguments); }\nconst o: any = g(new M());\n";
    assert!(!reaches(&format!("{f}o.bar.go();"), "M"));
    assert!(reaches(&format!("{f}o[0].go();"), "M"));
}

/// A Map source copies as before: a property stored on the Map arrives.
#[test]
fn control_a_map_source_copies_its_properties() {
    let m = "const m: any = new Map([[1, new M()]]);\nm.extra = new S();\nconst o: any = Object.assign({}, m);\n";
    assert!(reaches(&format!("{m}o.extra.go();"), "S"));
}

/// A Proxy source lists whatever keys its handler names.
#[test]
fn control_a_proxy_source_stores_under_any_key() {
    let src = "const p: any = new Proxy(arr, { ownKeys() { return [\"bar\"]; }, getOwnPropertyDescriptor() { return { value: arr[0], enumerable: true, configurable: true }; }, get() { return arr[0]; } });\nconst o: any = Object.assign({}, p);\no.bar.go();";
    assert!(reaches(src, "M"));
}

/// A Number's String as the key (`String(Math.random())`: "0.5", "NaN",
/// "1e+21") is no index of the Array, yet no name either: the value sits
/// with the elements and arrives in the numeric range of the target, where
/// a Number-valued name, an unknown key and a for-in read it.
#[test]
fn a_number_string_key_arrives_in_the_numeric_range() {
    let pre = "arr[String(Math.random())] = new S();\n";
    assert!(!reaches(&format!("{pre}{ASSIGN}o.bar.go();"), "S"));
    assert!(reaches(&format!("{pre}{ASSIGN}o.NaN.go();"), "S"));
    assert!(reaches(&format!("{pre}{ASSIGN}o[\"0.5\"].go();"), "S"));
    assert!(reaches(
        &format!("{pre}{ASSIGN}o[process.argv[2]].go();"),
        "S"
    ));
    assert!(reaches(
        &format!("{pre}{ASSIGN}for (const k in o) o[k].go();"),
        "S"
    ));
    assert!(reaches(
        &format!("{pre}const p: any = Object.assign([], arr);\np.NaN.go();"),
        "S"
    ));
}

/// Every way to give the Array a key that may be a name reaches the
/// names of the target: a for-in keyed store, a definition, `Reflect.set`,
/// a copy into the Array.
#[test]
fn every_unknown_key_writer_of_the_array_reaches_the_names() {
    for write in [
        "const src: any = { cb: new S() };\nfor (const k in src) arr[k] = src[k];",
        "Object.defineProperty(arr, process.argv[2], { value: new S(), enumerable: true });",
        "Object.defineProperties(arr, { [process.argv[2]]: { value: new S(), enumerable: true } });",
        "Reflect.set(arr, process.argv[2], new S());",
        "Object.assign(arr, { cb: new S() });",
        "Object.entries({ cb: new S() }).forEach(([k, v]) => { arr[k] = v; });",
        "const m: any = new Map([[process.argv[2], new S()]]);\nfor (const [k, v] of m) arr[k] = v;",
    ] {
        assert!(
            reaches(&format!("{write}\n{ASSIGN}o.cb.go();"), "S"),
            "{write}"
        );
    }
}
