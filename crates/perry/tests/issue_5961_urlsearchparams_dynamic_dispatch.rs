//! Regression test for #5961: native URLSearchParams methods were unreachable
//! through dynamically-typed access. The instance is an ordinary object
//! (class_id == 0, `_entries`/`_owner` slots) whose method surface existed
//! only via static type-directed lowering — the moment the receiver's static
//! type was lost (`any`, containers, bundled/minified code), `sp.append(...)`
//! threw "append is not a function" and `typeof sp.append` read `undefined`.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// The #5961 shape: a type-erased receiver must still expose the callable
/// method surface, both as a fused call and as a property read.
#[test]
fn type_erased_searchparams_methods_dispatch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
const u = new URL("https://x.com/p");
const o: any = [u.searchParams][0]; // launder the static type

console.log("T", typeof o.append);

o.append("a", "1");
o.append("b", "two words");
o.set("a", "2");
console.log("GET", o.get("a"), o.get("missing"));
console.log("HAS", o.has("b"), o.has("nope"));
console.log("STR", o.toString());
console.log("SIZE", o.size);
o.delete("b");
console.log("AFTER", u.toString());

// Property-read-then-call (non-fused) must work too, on the receiver the
// call names: the method is not bound to the object it was read from.
const m: any = o.append;
m.call(o, "c", "3");
console.log("CALLED", o.has("c"));
try {
  m("d", "4");
  console.log("UNBOUND returned", o.has("d"));
} catch (e: any) {
  console.log("UNBOUND", e.name, e.code, o.has("d"));
}
"#,
    );
    assert!(stdout.contains("T function"), "typeof: {stdout}");
    assert!(stdout.contains("GET 2 null"), "get: {stdout}");
    assert!(stdout.contains("HAS true false"), "has: {stdout}");
    assert!(stdout.contains("STR a=2&b=two+words"), "toString: {stdout}");
    assert!(stdout.contains("SIZE 2"), "size: {stdout}");
    assert!(
        stdout.contains("AFTER https://x.com/p?a=2"),
        "delete/owner-sync: {stdout}"
    );
    assert!(stdout.contains("CALLED true"), "method.call: {stdout}");
    assert!(
        stdout.contains("UNBOUND TypeError ERR_INVALID_THIS false"),
        "a method without its receiver throws, as in Node: {stdout}"
    );
}
