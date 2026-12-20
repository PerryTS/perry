// Plain-JS (PutValue form) stores into a proven Uint8Array owner with a key
// that may be a string or a symbol at run time (R-TA-STORE-LANE).
const u = new Uint8Array(4);
const s = new Uint8Array(4);
for (let q = 0; q < 4; q++) s[q] = 10 + q;
const sym = Symbol("k");
function put(k, a, b) { u[k] = (a | 0) + (b | 0); }
function copy(k, i) { u[k] = s[i]; }
function bits(k, a) { u[k] = a >>> 1; }
export function run() {
  // Calls through a mixed table: one call site sees every key kind.
  const calls = [[put, 1, 3, 4], [put, "foo", 2147483647, 2147483647], [put, sym, 2147483647, 1],
    [copy, 0, 1], [copy, "bar", 9999], [copy, sym, 2],
    [bits, 2, -1], [bits, "baz", -1], [bits, 1.5, -1], [bits, -0, 9], [bits, "2", 15]];
  for (let n = 0; n < calls.length; n++) { const c = calls[n]; c[0](c[1], c[2], c[3]); }
  return [Array.from(u).join(","), String(u.foo), String(u.bar), String("bar" in u), String(u.baz), String(u[sym]), Object.keys(u).join(",")].join(" | ");
}
