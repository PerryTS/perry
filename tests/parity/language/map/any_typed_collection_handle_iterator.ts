// Regression: any-typed `.keys()` / `.entries()` / `.values()` on a Web `Headers` returned an EMPTY
// iterator, while `.has()` / `.get()` and the computed form `headers["keys"]()` worked.
function anyOf(x: any): any { return x; }
const h = new Headers();
h.append("x-api-key", "secret");
h.append("content-type", "application/json");
// Type erased through a wrapper property — the shape that dropped auth headers.
const z: any = anyOf({ values: h }).values;

const keys = [...z.keys()].sort();
const values = [...z.values()].sort();
let entryCount = 0;
for (const _e of z.entries()) entryCount++;
// `yield*` delegation over the any-typed entries (the exact SDK merge shape).
function* deleg(hh: any) { yield* hh.entries(); }
const delegCount = [...deleg(z)].length;

console.log(
  "keys=" + JSON.stringify(keys) +
  " values=" + JSON.stringify(values) +
  " entries=" + entryCount +
  " deleg=" + delegCount +
  " has=" + z.has("x-api-key")
);
