// Every store form over every array state; prints the whole visible result.
type F = [string, (a: any, i: number, v: any) => void];
const forms: F[] = [
  ["idx", (a: any, i: number, v: any) => { a[i] = v; }],
  ["idxArr", (a: any[], i: number, v: any) => { a[i] = v; }],
  ["const4", (a: any[], _i: number, v: any) => { a[4] = v; }],
  ["atLen", (a: any[], _i: number, v: any) => { a[a.length] = v; }],
  ["push", (a: any[], _i: number, v: any) => { a.push(v); }],
  ["pushNum", (a: any[], i: number, _v: any) => { a.push(i + 0.5); }],
  ["pushBool", (a: any[], i: number, _v: any) => { a.push(i > 2); }],
];
const log: string[] = [];
const states: [string, () => any][] = [
  ["full", () => [1, 2, 3, 4]],
  ["room", () => { const a: any[] = [1, 2, 3, 4, 5]; a.pop(); return a; }],
  ["objs", () => { const a: any[] = [{ x: 1 }, { x: 2 }, { x: 3 }, { x: 4 }, { x: 5 }]; a.pop(); return a; }],
  ["strs", () => { const a: any[] = ["a", "b", "c", "d", "e"]; a.length = 4; return a; }],
  ["empty", () => []],
  ["emptyRoom", () => { const a: any[] = [{ x: 1 }]; a.pop(); return a; }],
  ["holes", () => { const a: any[] = [1, , 3, , 5, , 7]; return a; }],
  ["deleted", () => { const a: any[] = [1, 2, 3, 4, 5, 6]; delete a[2]; delete a[4]; return a; }],
  ["newArray", () => new Array(6)],
  ["sparse", () => { const a: any[] = [1]; a[5000000] = 2; return a; }],
  ["frozen", () => Object.freeze([1, 2, 3, 4])],
  ["sealed", () => Object.seal([1, 2, 3, 4])],
  ["sealedHole", () => { const a: any[] = [1, 2, , 4]; return Object.seal(a); }],
  ["noExt", () => Object.preventExtensions([1, 2, 3, 4])],
  ["noExtRoom", () => { const a: any[] = [1, 2, 3, 4, 5]; a.pop(); return Object.preventExtensions(a); }],
  ["lenRO", () => Object.defineProperty([1, 2, 3, 4], "length", { writable: false })],
  ["lenRORoom", () => { const a: any[] = [1, 2, 3, 4, 5]; a.pop(); return Object.defineProperty(a, "length", { writable: false }); }],
  ["elemRO", () => Object.defineProperty([1, 2, 3, 4, 5], "2", { writable: false })],
  ["elemAcc", () => Object.defineProperty([1, 2, 3, 4], "2", { get() { return "g"; }, set(v) { log.push("set2 " + String(typeof v)); }, configurable: true, enumerable: true })],
  ["grown", () => { const a: any[] = []; for (let i = 0; i < 40; i++) a.push({ x: i }); a.length = 4; return a; }],
];
function show(a: any): string {
  const ks = Object.keys(a).map((k) => k + ":" + (typeof a[k] === "object" ? JSON.stringify(a[k]) : String(a[k])));
  return a.length + " [" + ks.join(",") + "] after=" + String(a[a.length]);
}
const values: [string, () => any][] = [["num", () => 9.5], ["int", () => 7], ["str", () => "s" + log.length], ["obj", () => ({ y: 1, z: [2] })], ["undef", () => undefined], ["nan", () => NaN], ["big", () => 12345678901234567890n]];
function round(tag: string): void {
  for (const [sn, mk] of states) for (const [fn, f] of forms) for (const [vn, val] of values) for (const i of [2, 4]) {
    if ((fn !== "idx" && fn !== "idxArr") && i === 4 && vn !== "obj") continue;
    const a = mk();
    let r = "ok";
    log.length = 0;
    try { f(a, i, val()); f(a, i + 1, val()); } catch (e: any) { r = e.constructor.name; }
    let s = "";
    for (let k = 0; k < Math.min(a.length, 8); k++) s += k in a ? "x" : "_";
    console.log(tag, sn, fn, vn, i, r, show(a), s, log.join("|"));
  }
}
round("plain");
// An alias held across growth sees the grown array.
for (const [fn, f] of forms) {
  const a: any[] = [{ x: 0 }], b = a, box = { a };
  for (let i = 1; i < 300; i++) f(b, i, { x: i });
  console.log("alias", fn, a.length === b.length, box.a.length, a[a.length - 1] === b[b.length - 1], JSON.stringify(a.slice(-2)));
}
// Many young values into an old array.
const old: any[] = [];
for (let i = 0; i < 20000; i++) old.push({ i, s: "k" + i });
for (let r = 0; r < 5; r++) {
  for (let i = 0; i < 20000; i++) forms[i % 2][1](old, i, { i, s: "k" + (i + r) });
  for (let i = 0; i < 200; i++) forms[3 + (i % 2)][1](old, 0, { i: old.length, s: "z" + old.length });
}
let sum = 0, wrong = 0;
for (let i = 0; i < old.length; i++) { sum += old[i].s.length; if (old[i].i !== i) wrong++; }
console.log("old", old.length, sum, wrong);
// A setter and a read-only property on the prototype meet a store to a hole.
const acc = { set(v: any) { log.push("proto " + typeof v); }, get() { return "p"; }, configurable: true };
const withSetter = Object.create(Array.prototype, { "2": acc, "4": acc });
const withRO = Object.create(Array.prototype, { "4": { value: "ro", writable: false, configurable: true } });
const base = states.slice();
for (const [name, proto] of [["setter", withSetter], ["protoRO", withRO]] as [string, any][]) {
  states.length = 0;
  for (const [sn, mk] of base) {
    if (["frozen", "sealed", "sealedHole", "noExt", "noExtRoom", "sparse"].includes(sn)) continue;
    states.push([sn, () => Object.setPrototypeOf(mk(), proto)]);
  }
  round(name);
}
