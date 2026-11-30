//! `Array.isArray` on the web target, in a synchronous body (WASM) and in an async body
//! (emitted as JavaScript).

use super::run_web_source;

// Expected output is Node's.
#[test]
fn array_is_array_matches_node_in_sync_and_async_bodies() {
    assert_eq!(
        run_web_source(
            r#"
function sync(xs: any[], ...rest: any[]): string {
  return [xs.map((x) => Array.isArray(x)).join(), Array.isArray(rest), Array.isArray({})].join(" ");
}
async function inAsync(xs: any[], ...rest: any[]): Promise<string> {
  const out: boolean[] = [];
  for (const x of xs) out.push(Array.isArray(x));
  const r = Array.isArray(await Promise.resolve([1]));
  return [out.join(), Array.isArray(rest), Array.isArray({}), r, typeof r, r === true, r ? "yes" : "no"].join(" ");
}
const xs: any[] = [[], [1], new Uint8Array(1), { length: 1 }, "ab", 1, null, undefined];
console.log(sync(xs, 1));
inAsync(xs, 1).then((v) => console.log(v));
"#
        ),
        "true,true,false,false,false,false,false,false true false\ntrue,true,false,false,false,false,false,false true false true boolean true yes"
    );
}
