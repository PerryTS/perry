// The relative-index arguments of Array.prototype.{at,slice,splice,fill,
// toSpliced,with,copyWithin,indexOf,includes} are ToIntegerOrInfinity(arg)
// whatever the receiver is: an Array, an array-like, `arguments`, a string or
// a typed array reached through call/apply (ECMA-262 23.1.3).
const A: any = Array.prototype;
function show(run: () => any): string {
  try {
    return JSON.stringify(run(), (_k, v) => (v === undefined ? "<u>" : v));
  } catch (e: any) {
    return e.constructor.name;
  }
}
const make: any = {
  arr: () => [1, 2, 3, 4],
  like: () => ({ 0: 1, 1: 2, 2: 3, 3: 4, length: 4 }),
  args: () => (function (..._r: any[]) { return arguments; })(1, 2, 3, 4),
  str: () => "1234",
  u8: () => new Uint8Array([1, 2, 3, 4]),
};
const label = (i: any): string =>
  typeof i === "symbol" ? "symbol" : typeof i === "bigint" ? i + "n"
    : i === undefined ? "undefined" : Object.is(i, -0) ? "-0"
    : typeof i === "number" ? String(i)
    : i !== null && typeof i === "object" ? i.constructor.name : JSON.stringify(i);
const indices: any[] = [
  0, -0, 1, -1, 2.9, -2.9, 0.5, -0.5, 4, 5, -4, -5, 1e20, -1e20, NaN, Infinity, -Infinity,
  undefined, null, true, false, "1", "-1", " 2 ", "0x2", "", "x", "1e0",
  { valueOf() { return 1; } }, { toString() { return "2"; } }, [1], [], new Number(-1), new Date(1),
  { [Symbol.toPrimitive]() { return "1"; } },
  Symbol("s"), 1n, { valueOf() { return 1n; } }, { valueOf() { throw new RangeError("v"); } },
  { valueOf() { return {}; }, toString() { return {}; } },
];
for (const kind in make) {
  const writes = kind !== "str" && kind !== "u8";
  for (const i of indices) {
    const out = [
      show(() => A.at.call(make[kind](), i)),
      show(() => A.at.apply(make[kind](), [i])),
      show(() => A.slice.call(make[kind](), i)),
      show(() => A.slice.call(make[kind](), 0, i)),
      show(() => A.slice.apply(make[kind](), [i, i])),
      show(() => A.toSpliced.call(make[kind](), i, 1)),
      show(() => A.indexOf.call(make[kind](), kind === "str" ? "2" : 2, i)),
      show(() => A.includes.call(make[kind](), kind === "str" ? "2" : 2, i)),
    ];
    if (writes) {
      out.push(
        show(() => A.fill.call(make[kind](), 9, i)),
        show(() => A.fill.call(make[kind](), 9, 1, i)),
        show(() => { const o = make[kind](); return [A.splice.call(o, i, 1), o, o.length]; }),
        show(() => { const o = make[kind](); return [A.splice.call(o, 1, i, "n"), o, o.length]; }),
        show(() => A.copyWithin.call(make[kind](), 0, i)),
      );
    }
    console.log(kind, label(i), out.join(" "));
  }
}
// Omitted arguments.
for (const kind in make) {
  console.log(kind, show(() => A.at.call(make[kind]())), show(() => A.slice.call(make[kind]())),
    show(() => A.toSpliced.call(make[kind]())));
}
// The methods called directly on an Array and a typed array.
for (const i of ["1", { valueOf() { return -1; } }, null, 1n, Symbol("d")] as any[]) {
  const a: any = [1, 2, 3, 4];
  const u: any = new Uint8Array([1, 2, 3, 4]);
  console.log("direct", label(i), show(() => a.at(i)), show(() => a.slice(i)), show(() => a.fill(9, i)),
    show(() => a.splice(i, 1)), show(() => u.at(i)), show(() => u.slice(i)), show(() => u.fill(9, i)));
}
// Order: length, then each index left to right, once; then the elements.
function traced(log: string[]): any {
  return new Proxy({ 0: "a", 1: "b", length: 2 } as any, {
    get(t, k) { log.push("get " + String(k)); return t[k]; },
    has(t, k) { log.push("has " + String(k)); return k in t; },
    set(t, k, v) { log.push("set " + String(k)); t[k] = v; return true; },
  });
}
function getters(log: string[]): any {
  return { get length() { log.push("length"); return 2; }, get 0() { log.push("0"); return "a"; }, get 1() { log.push("1"); return "b"; } };
}
const idx = (log: string[], name: string, n: number): any => ({ valueOf() { log.push(name); return n; } });
for (const recv of [traced, getters]) {
  for (const m of ["slice", "at", "fill", "splice"]) {
    const log: string[] = [];
    const first = idx(log, "i0", 0);
    const second = idx(log, "i1", 1);
    const r = show(() => m === "fill" ? (A.fill.call(recv(log), "z", first, second), 0) : A[m].call(recv(log), first, second));
    console.log(m, r, log.join());
  }
}
// The conversions run for an empty receiver too.
for (const m of ["at", "slice", "splice"]) {
  const log: string[] = [];
  A[m].call({ length: 0 }, idx(log, "i0", 0), idx(log, "i1", 0));
  console.log("empty", m, log.join());
}
{
  const log: string[] = [];
  A.fill.call({ length: 0 }, 1, idx(log, "i0", 0), idx(log, "i1", 0));
  console.log("empty fill", log.join(), show(() => A.fill.call({ length: 0 }, 1, 1n)));
}
// valueOf that changes the receiver: the length is the one read before it.
for (const kind of ["arr", "like", "args"]) {
  const shrink = (o: any, n: number) => ({ valueOf() { o.length = 1; if (kind !== "arr") { delete o[1]; delete o[2]; } return n; } });
  const grow = (o: any, n: number) => ({ valueOf() { o[1] = "w"; o[4] = "new"; return n; } });
  for (const change of [shrink, grow]) {
    const run = (f: (o: any, i: any) => any) => show(() => { const o = make[kind](); const r = f(o, change(o, 1)); return [r === o ? "self" : r, o]; });
    console.log("change", kind, change === shrink ? "shrink" : "grow",
      run((o, i) => A.at.call(o, i)), run((o, i) => A.slice.call(o, i)), run((o, i) => A.slice.call(o, 0, i)),
      run((o, i) => A.fill.call(o, 7, i)), run((o, i) => A.splice.call(o, i, 1)), run((o, i) => A.splice.call(o, 0, i)));
  }
}
// Operands stay live across conversions that allocate.
{
  const churn = (n: number): any => ({ valueOf() { let s: any[] = []; for (let i = 0; i < 2000; i++) s.push({ i, t: "x" + i }); return s.length && n; } });
  let bad = 0;
  for (let r = 0; r < 200; r++) {
    const like: any = { 0: { v: r }, 1: { v: r + 1 }, 2: { v: r + 2 }, get length() { churn(0).valueOf(); return 3; } };
    if (A.at.call(like, churn(1)).v !== r + 1) bad++;
    const s = A.slice.call(like, churn(1), churn(3));
    if (s.length !== 2 || s[0].v !== r + 1 || s[1].v !== r + 2) bad++;
    const f: any = { length: 2 };
    if (A.fill.call(f, { v: "f" + r }, churn(0), churn(2)) !== f || f[1].v !== "f" + r) bad++;
    const p: any = { 0: { v: r }, 1: { v: r + 1 }, length: 2 };
    const d = A.splice.call(p, churn(0), churn(1), { v: "n" + r });
    if (d[0].v !== r || p[0].v !== "n" + r || p[1].v !== r + 1) bad++;
    if (A.slice.call("ab" + r, churn(0), churn(2)).join("") !== "ab") bad++;
  }
  console.log("live", bad);
}
