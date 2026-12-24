// A call of a member the receiver does not have throws a TypeError
// (EvaluateCall, ECMA-262 13.3.6.2), for a Proxy as for any object, with a
// computed, a named, a numeric or a symbol key; `?.()` gives undefined. The
// `get` trap runs once, before the arguments.
const t = (n: string, f: () => any) => { let r: string; try { r = "value " + String(f()); } catch (e: any) { r = e.constructor.name + ": " + e.message; } console.log(n + " | " + r); };
const kind = (n: string, f: () => any) => { let r: string; try { r = "value " + String(f()); } catch (e: any) { r = e.constructor.name; } console.log(n + " | " + r); };
const trap = (v: any) => new Proxy({}, { get: () => v });
const call = (r: any, k: any) => r[k](), call2 = (r: any, k: any) => r[k](1, "b"), spread = (r: any, k: any, a: any[]) => r[k](...a);
const opt = (r: any, k: any) => r[k]?.(), opt2 = (r: any, k: any) => r?.[k]?.(1), named = (r: any) => r.nope(), namedSpread = (r: any, a: any[]) => r.nope(...a), namedOpt = (r: any) => r.nope?.();
let ran = 0; const arg = () => ++ran, observed = (r: any, k: any) => r[k](arg());
const S = Symbol("sym"), rt = "" + process.argv.length;
const keys: [string, any][] = [["str", "nope" + rt], ["sym", S], ["num", 7], ["neg", -1.5], ["space", "a b"], ["empty", ""], ["lone", "\ud800" + rt], ["unicode", "é"], ["bool", true], ["nan", NaN], ["null", null], ["object", { toString: () => "gone" }]];
const proxies: [string, any][] = [["{}", new Proxy({}, {})], ["[]", new Proxy([1], {})], ["fn", new Proxy(function () {}, {})], ["proxy", new Proxy(new Proxy({}, {}), {})], ["null proto", new Proxy(Object.create(null), {})],
  ["trap undefined", trap(undefined)], ["trap null", trap(null)], ["trap 1", trap(1)], ["trap str", trap("s")], ["trap true", trap(true)], ["trap 5n", trap(5n)], ["trap obj", trap({})], ["trap fn", trap(function (this: any, ...a: any[]) { return "called " + a.length; })], ["trap proxy", trap(new Proxy(() => "wrapped", {}))]];
for (const [n, r] of proxies) {
  for (const [kn, k] of keys) {
    t(`${n} ${kn} call`, () => call(r, k)); t(`${n} ${kn} call2`, () => call2(r, k)); t(`${n} ${kn} spread`, () => spread(r, k, [1, 2])); t(`${n} ${kn} observed`, () => observed(r, k));
    if (!n.startsWith("trap") || n === "trap undefined" || n === "trap null") { t(`${n} ${kn} opt`, () => opt(r, k)); t(`${n} ${kn} opt2`, () => opt2(r, k)); }
  }
  t(`${n} named`, () => named(r)); t(`${n} named spread`, () => namedSpread(r, [1]));
}
t("named opt", () => namedOpt(proxies[0][1]));
console.log(ran);
// Every other kind of receiver.
const others: [string, any][] = [["string", "abc"], ["number", 5], ["bool", true], ["bigint", 5n], ["symbol", Symbol("q")], ["null", null], ["undefined", undefined], ["array", [1, 2]], ["function", function f() {}], ["class", class K {}], ["instance", new (class I { a = 1; })()], ["object", {}], ["null proto", Object.create(null)], ["map", new Map()], ["date", new Date(0)], ["regexp", /a/], ["error", new Error("m")], ["u8", new Uint8Array(2)], ["promise", Promise.resolve(1)], ["over proxy", Object.create(proxies[0][1])]];
for (const [n, r] of others) for (const [kn, k] of keys) { kind(`${n} ${kn} call`, () => call(r, k)); kind(`${n} ${kn} spread`, () => spread(r, k, [1])); }

// The trap runs once and before the arguments; a method found by a numeric or
// odd key still runs with the Proxy as `this`.
const seen: string[] = [], h = { get(a: any, b: any, c: any) { seen.push(String(b)); return Reflect.get(a, b, c); } };
const tag = (n: string, f: () => any) => { seen.length = 0; t(n, f); console.log("  " + seen.join()); };
class C { 3() { return "three" + (this instanceof C); } static 4() { return "four"; } "a b"() { return "ab"; } }
const id = (x: any): any => x, pc = id(new Proxy(new C(), h)), pC = id(new Proxy(C, h)), pa = id(new Proxy([() => "el"], h)), po = id(new Proxy({}, h)), pn = id(new Proxy({ 2: 5, x: null }, h));
const three = id(3), four = id(4), zero = id(0), nine = id(9), two = id(2), x = id("x"), z = id("z"), ab = id("a b");
tag("num method", () => pc[three]()); tag("static num", () => pC[four]()); tag("element", () => pa[zero]()); tag("missing element", () => pa[nine]()); tag("non-function", () => pn[two]()); tag("null member", () => pn[x]());
tag("missing", () => po[z]()); tag("missing named", () => po.zed()); tag("observed", () => po[z](seen.push("arg"))); tag("named observed", () => po.zed(seen.push("arg"))); tag("space", () => pc[ab]()); tag("spread", () => po[z](...[1]));
const q = new Proxy({} as any, h);
tag("const named", () => q.zed()); tag("const args", () => q.zed(1)); tag("const observed", () => q.zed(seen.push("arg"))); tag("const keyed", () => q[z]()); tag("const spread", () => q.zed(...[1])); tag("const opt", () => q.zed?.()); tag("const inherited", () => q.hasOwnProperty("a"));
const rv = Proxy.revocable({} as any, {}); rv.revoke(); kind("revoked", () => rv.proxy[z]()); kind("revoked opt", () => rv.proxy[z]?.());

// The language's own calls of an optional member still allow it to be absent.
const mk = (extra: any = {}) => { let i = 0; const it: any = { next: () => ({ value: i++, done: i > 4 }), [Symbol.iterator]() { return p; }, ...extra }; const p: any = new Proxy(it, {}); return p; };
kind("break", () => { let s = 0; for (const v of mk()) { s += v; if (v === 2) break; } return s; });
kind("throw", () => { for (const _ of mk()) throw new RangeError("x"); });
kind("destructure", () => { const [a, b] = mk(); return a + "," + b; }); kind("collect", () => [...mk(), ...Array.from(mk()), new Set(mk()).size].join());
kind("no next", () => { for (const _ of { [Symbol.iterator]: () => new Proxy({}, {}) } as any) break; return "ran"; });
kind("yield* return", () => { function* g(): any { yield* mk(); } const it = g(); it.next(); return JSON.stringify(it.return(5)); }); kind("yield* throw", () => { function* g(): any { yield* mk(); } const it = g(); it.next(); return it.throw(new Error("e")); });
const pl: any = proxies[0][1], bare: any = proxies[4][1];
kind("convert", () => [`${pl}`, +pl, pl + 1, [pl].join(), "a".concat(pl), JSON.stringify({ pl, bare }), pl == "[object Object]"].join("|")); kind("bare str", () => `${bare}`); kind("bare num", () => +bare); kind("date", () => +new Date(pl));
(async () => {
  try { console.log("await", typeof (await pl)); } catch (e: any) { console.log("await", e.constructor.name); }
  try { let n = 0; for await (const v of mk()) { n += v; if (v === 1) break; } console.log("for await", n); } catch (e: any) { console.log("for await", e.constructor.name); }
  console.log("all", (await Promise.all(mk())).length);
})();
