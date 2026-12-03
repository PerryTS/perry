//! `Array.prototype.keys` / `entries` / `values` and array literal holes on the web target.

use super::run_web_source;

// The iterators an array's `keys()`, `entries()` and `values()` return, spread, walked by
// `for...of` and stepped with `next()`; a hole in a literal counts in its length and is
// not an element, with and without a spread beside it. An own `values` is the one called.
// Expected output is Node's.
#[test]
fn array_iterators_and_holes_match_node() {
    assert_eq!(
        run_web_source(
            r#"
const xs = [10, 20, 30];
console.log([...xs.keys()].join(","), [...xs.entries()].map((e) => e.join(":")).join(","), [...xs.values()].join(","));
let sum = 0;
for (const [i, v] of xs.entries()) sum += i * v;
const it = xs.values();
console.log(sum, it.next().value, it.next().value, typeof it.next);
const h = [1, , 3];
console.log(h.length, 0 in h, 1 in h, 2 in h, h.join("-"));
const s = [...xs, , 4];
console.log(s.length, 3 in s, s.join("-"));
const own = [1];
(own as any).values = () => [8, 9];
console.log([...own.values()].join(","));
"#
        ),
        "0,1,2 0:10,1:20,2:30 10,20,30\n80 10 20 function\n3 true false true 1--3\n5 false 10-20-30--4\n8,9"
    );
}

// Non-literal array destructuring lowers element reads to two-operand
// `arrayRecordIndex(cursor, position)` in both the WASM and async JS emitters.
#[test]
fn array_destructuring_handles_positional_array_record_index_in_sync_and_async() {
    let source = r#"
function make(): any { return [10, 20, 30, 40]; }
function syncDestructure(): string {
  const [first, , third, ...rest] = make();
  let left: any, right: any;
  [left, , right] = make();
  return [first, third, rest.join("|"), left, right].join(",");
}
async function asyncDestructure(): Promise<string> {
  const [first, , third, ...rest] = make();
  let left: any, right: any;
  [left, , right] = make();
  return [first, third, rest.join("|"), left, right].join(",");
}
console.log(syncDestructure());
asyncDestructure().then((v) => console.log(v)).catch((e) => console.log("threw " + e));
"#;
    let ast = perry_parser::parse_typescript(source, "destr.ts").unwrap();
    let hir = perry_hir::lower::lower_module(&ast, "destr", "destr.ts").unwrap();
    let hir_dump = format!("{hir:?}");
    assert!(
        hir_dump.contains("method: \"arrayRecordIndex\", args: [LocalGet(")
            && hir_dump.contains("), Integer(2)]"),
        "fixture must exercise two-operand arrayRecordIndex(cursor, pos): {hir_dump}"
    );
    assert_eq!(run_web_source(source), "10,30,40,10,30\n10,30,40,10,30");
}
