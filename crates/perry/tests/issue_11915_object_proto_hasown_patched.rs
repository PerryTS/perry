#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

#[test]
fn object_prototype_hasownproperty_replacement_is_a_type_error_and_call_still_works() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
const original = Object.prototype.hasOwnProperty;
try {
  Object.prototype.hasOwnProperty = ((key: PropertyKey) => "patched:" + String(key)) as any;
  console.log("no throw");
} catch (e) {
  console.log(e instanceof TypeError);
}
console.log(Object.prototype.hasOwnProperty === original);
console.log(Object.prototype.hasOwnProperty.call({ x: 1 }, "x"));
"#,
    );
    assert_eq!(stdout, "true\ntrue\ntrue\n");
}
