// Arguments, getters and replaced methods that allocate in loops while a call
// on a typed array or Buffer is in flight: the looked-up function, the receiver
// and the arguments must live through every collection.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
let sink: any = null;
function churn(x: any, n = 40): any {
  let keep: any[] = [];
  for (let i = 0; i < n; i++) { const o: any = { i, s: "t" + i, a: [i, x] }; if (i % 8 === 0) keep.push(o); sink = o; }
  return keep.length > 0 ? x : null;
}
const show = (v: any) => ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v);
const t = (f: () => any) => { try { return f(); } catch (e: any) { return e.name; } };
const pick = (x: any): any => [x][process.argv.length - 2];
const make: [string, () => any, any][] = [
  ["u8", () => new Uint8Array([3, 1, 2]), Uint8Array.prototype],
  ["f64", () => new Float64Array([3, 1, 2]), Float64Array.prototype],
  ["buf", () => Buffer.from([3, 1, 2]), Uint8Array.prototype],
  ["bag", () => { const v: any = new Uint8Array([3, 1, 2]); v.extra = { z: 1 }; return v; }, Uint8Array.prototype],
];
const names = ["at", "fill", "slice", "subarray", "copyWithin", "indexOf", "join", "set", "map", "toSorted"];
function argsOf(n: string): any[] {
  switch (n) {
    case "join": return ["-" + churn("x", 12)];
    case "set": return [[churn(7, 12), 8]];
    case "map": return [(x: any) => churn(x + 1, 12)];
    case "toSorted": return [(a: any, b: any) => churn(a, 6) - b];
    case "copyWithin": return [churn(0, 12), churn(1, 12)];
    default: return [churn(1, 12)];
  }
}
function calls(tag: string) {
  for (const [k, mk] of make) for (const n of names) {
    const v = pick(mk());
    const key = n.slice(0, 1) + n.slice(1);
    let r = "";
    try { r += show(v[key](...argsOf(n))); } catch (e: any) { r += e.name; }
    try { r += "|" + show(v[key](churn(argsOf(n)[0], 16), churn(undefined, 16))); } catch (e: any) { r += "|" + e.name; }
    console.log(tag, k, n, r, show(v));
  }
  for (const [k, mk] of make) {
    const v = pick(mk());
    const out: any[] = [];
    for (let i = 0; i < 6; i++) {
      out.push(show(v.at(churn(i % 3, 16))), show(v.fill(churn(i, 16), churn(1, 16))), show(v.slice(churn(1, 16))), show(v.subarray(churn(1, 16))),
        show(v.join(churn("-", 16))), show(v.copyWithin(churn(0, 16), churn(1, 16))), show(v.set(churn([i], 16))), show(v.indexOf(churn(i, 16))));
    }
    console.log(tag, k, "named", out.join(";"));
  }
  const b: any = pick(Buffer.from("hey"));
  let hex = "";
  for (let i = 0; i < 6; i++) hex += b.toString(churn("hex", 16)) + b["toString"](churn("base64", 16));
  console.log(tag, hex);
}
calls("declared");
for (const [k, mk, KP] of make) for (const [w, P] of [["shared", TA], ["kind", KP]] as [string, any][]) for (const n of names) {
  const old = Object.getOwnPropertyDescriptor(P, n);
  const key = n.slice(0, 1) + n.slice(1);
  const v = pick(mk());
  // The argument replaces the only reference to the function being called.
  const tagObj = { t: churn("obj" + n, 12) };
  P[n] = function (this: any, ...a: any[]) { churn(a, 12); return tagObj.t + a.length + (this === v) + show(a[0]); };
  const r1 = t(() => v[key](churn("p", 16), churn("q", 16)));
  const r2 = t(() => v[key](...[churn("p", 16), (P[n] = () => "late", churn("q", 16))]));
  Object.defineProperty(P, n, { configurable: true, get(this: any) { const me = this; churn(0, 16); const s = "g" + n; return function (this: any, x: any) { churn(0, 12); return s + x + (this === me); }; } });
  const r3 = t(() => v[key](churn("p", 16)));
  const r4 = t(() => v[key](...[(Object.defineProperty(P, n, { value: () => "late", configurable: true, writable: true }), churn("q", 16))]));
  if (old) Object.defineProperty(P, n, old); else delete P[n];
  console.log("written", k, w, n, r1, r2, r3, r4);
}
{
  const b: any = Buffer.from("hey");
  b.toString = function (e: any) { churn(e, 16); return "own " + e; };
  let s = "";
  for (let i = 0; i < 4; i++) s += b.toString(churn("hex", 16));
  console.log(s);
}
calls("restored");
