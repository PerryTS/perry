//! #10917 / #10821 row 4 -- the unresolved-namespace stub is an ordinary
//! object.
//!
//! The stub was `NULL_OBJECT_BYTES`, a `.rodata` byte array laid out like an
//! `ObjectHeader` and handed to JS under `POINTER_TAG`, with no `GcHeader`.
//! `try_read_gc_header` read the 8 bytes the linker placed before it as the
//! header -- in the v0.5.1631 binary the tail of a string literal, `"nts]"`,
//! i.e. `obj_type == 110`, a kind that does not exist. So the stub, which is
//! meant to be an empty object, answered `JSON.stringify` with `""` and threw
//! on `String()`, and did so differently on a build whose literal layout
//! differed.
//!
//! The stub itself is checked beside it (`object/null_stub.rs`). A handle whose
//! prototype has a constructor never answers with the stub, and that is what
//! this program checks: a hash names node's `Hash`.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

/// `handle.constructor` on a common-registry handle takes the constructor of
/// the handle's prototype (`http_handle_prototype::constructor_or_stub`).
#[test]
fn the_constructor_of_a_handle_is_its_class_not_the_stub() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stdout = compile_and_run(
        dir.path(),
        &[],
        r#"
import * as crypto from "node:crypto";
const c: any = crypto.createHash("sha256").constructor;
console.log("typeof", typeof c, c.name);
console.log("json", JSON.stringify(c));
console.log("nested", JSON.stringify({ a: c }));
console.log("keys", JSON.stringify(Object.keys(c)));
console.log("brand", Object.prototype.toString.call(c));
console.log("string", String(c).startsWith("function Hash("));
console.log("stable", c === crypto.createHash("md5").constructor);
const m = new Map<any, number>([[c, 1]]);
console.log("map", m.get(crypto.createHash("sha1").constructor));
"#,
    );
    assert_eq!(
        stdout,
        "typeof function Hash\n\
         json undefined\n\
         nested {}\n\
         keys []\n\
         brand [object Function]\n\
         string true\n\
         stable true\n\
         map 1\n"
    );
}
