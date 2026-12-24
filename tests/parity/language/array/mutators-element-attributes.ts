// The mutators of an array that has elements with attributes or accessors:
// each step is a Get, a Set that throws, or a Delete that throws. `splice` and
// `copyWithin` moved raw slots instead: they read the slot under a getter and
// overwrote a read-only element; `reverse` ignored a failed Set; `fill` and
// `copyWithin` wrote into a frozen array.
type Kind = () => PropertyDescriptor;
let log: string[] = [];
const kinds: Record<string, Kind> = {
  hidden: () => ({ value: "h", writable: true, enumerable: false, configurable: true }),
  permanent: () => ({ value: "p", writable: true, enumerable: true, configurable: false }),
  readonly: () => ({ value: "r", writable: false, enumerable: true, configurable: true }),
  getter: () => ({ get: () => { log.push("get"); return "got"; }, enumerable: true, configurable: true }),
  setter: () => ({ set: (v: any) => { log.push("set " + String(v)); }, enumerable: true, configurable: true }),
  both: () => ({ get: () => { log.push("get"); return "got"; }, set: (v: any) => { log.push("set " + String(v)); }, enumerable: true, configurable: false }),
  frozen: () => ({ value: "f", writable: false, enumerable: false, configurable: false }),
};
const ops: Record<string, (a: any[]) => any> = {
  reverse: (a) => a.reverse() === a,
  "splice(1,1)": (a) => a.splice(1, 1),
  "splice(3,1)": (a) => a.splice(3, 1),
  "splice(0,0,'x')": (a) => a.splice(0, 0, "x"),
  "splice(3,1,'x')": (a) => a.splice(3, 1, "x"),
  "splice(2,3,'x','y')": (a) => a.splice(2, 3, "x", "y"),
  "splice(5,1)": (a) => a.splice(5, 1),
  "splice(1)": (a) => a.splice(1),
  "splice()": (a) => (a as any).splice(),
  "splice(-3,2)": (a) => a.splice(-3, 2),
  pop: (a) => [a.pop(), a.pop(), a.pop()],
  shift: (a) => a.shift(),
  unshift: (a) => a.unshift("x"),
  "unshift()": (a) => a.unshift(),
  push: (a) => a.push("x"),
  fill: (a) => a.fill("x") === a,
  "fill(x,4)": (a) => a.fill("x", 4) === a,
  copyWithin: (a) => a.copyWithin(0, 2) === a,
  "copyWithin(2,0)": (a) => a.copyWithin(2, 0) === a,
  sort: (a) => a.sort() === a,
  toSpliced: (a) => a.toSpliced(1, 1),
  toReversed: (a) => a.toReversed(),
  "length=2": (a) => { a.length = 2; return a.length; },
};
function show(v: any): string {
  return typeof v === "string" ? v : JSON.stringify(v) ?? String(v);
}
function describe(a: any[]): string {
  const out: string[] = ["len=" + a.length];
  for (const k of Object.getOwnPropertyNames(a)) {
    if (k === "length") continue;
    const d = Object.getOwnPropertyDescriptor(a, k)!;
    const flags = (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
    out.push(k + "=" + (d.get || d.set ? (d.get ? "G" : "") + (d.set ? "S" : "") : show(d.value)) + ":" + flags);
  }
  return out.join(" ");
}
for (const k in kinds) {
  for (const o in ops) {
    const a: any[] = [0, 1, 2, "old", 4, 5];
    Object.defineProperty(a, 3, kinds[k]());
    log = [];
    let r: string;
    try { r = show(ops[o](a)); } catch (e: any) { r = "throws " + e.name; }
    console.log(k + " " + o + ": " + r + " | " + log.join(",") + " | " + describe(a));
  }
}
// Frozen, sealed, non-extensible, and a read-only length.
const states: Record<string, (a: any[]) => void> = {
  frozen: (a) => { Object.freeze(a); }, sealed: (a) => { Object.seal(a); }, fixed: (a) => { Object.preventExtensions(a); },
  length: (a) => { Object.defineProperty(a, "length", { writable: false }); },
};
const plain: Record<string, (a: any[]) => any> = {
  copyWithin: (a) => a.copyWithin(0, 2) === a, "copyWithin hole": (a) => a.copyWithin(3, 1, 2) === a, "copyWithin none": (a) => a.copyWithin(9, 1) === a,
  fill: (a) => a.fill("x") === a, "fill none": (a) => a.fill("x", 9) === a, sort: (a) => a.sort() === a, reverse: (a) => a.reverse() === a, splice: (a) => a.splice(1, 1),
};
for (const s in states) for (const o in plain) {
  const a: any[] = [5, , 3, 1, 9];
  states[s](a);
  let r: string;
  try { r = JSON.stringify(plain[o](a)); } catch (e: any) { r = "throws " + e.name; }
  console.log(s + " " + o + ": " + r + " " + Object.keys(a).join() + " " + JSON.stringify(a));
}
// Far elements.
for (const o of ["splice", "reverse", "copyWithin"]) for (const k of ["readonly", "getter", "hidden"]) {
  const a: any[] = []; a[150000] = "last"; a[0] = "first";
  Object.defineProperty(a, 149999, k === "getter" ? { get: () => "got", enumerable: true, configurable: true } : { value: "v", writable: k !== "readonly", enumerable: k !== "hidden", configurable: true });
  let r: string;
  try { r = JSON.stringify(o === "splice" ? a.splice(149998, 1) : o === "reverse" ? a.reverse().length : a.copyWithin(149998, 149999).length); } catch (e: any) { r = "throws " + e.name; }
  console.log("far " + o + " " + k + ": " + r + " " + a.length + " " + Object.getOwnPropertyNames(a).join() + " " + JSON.stringify(a.slice(149990)) + JSON.stringify(a.slice(0, 3)));
}
// The result of `splice` still comes from the array's own constructor.
{
  const a: any[] = [1, 2, 3];
  Object.defineProperty(a, 1, { get: () => "got", configurable: true, enumerable: true, set() {} });
  (a as any).constructor = { [Symbol.species]: function (n: number) { return { made: n }; } };
  console.log(JSON.stringify(a.splice(0, 2)), a.length);
  const b: any[] = [1, 2, 3];
  Object.defineProperty(b, "constructor", { get() { throw new RangeError("poisoned"); } });
  try { b.splice(0, 1); console.log("no throw"); } catch (e: any) { console.log(e.name, b.length); }
}
// A setter that allocates while `fill` still has stores to do.
{
  const a: any[] = [0, 1, 2, 3];
  let junk: any[] = [];
  Object.defineProperty(a, 0, { set() { for (let i = 0; i < 20000; i++) junk.push({ i }); junk = []; }, get: () => 0, configurable: true, enumerable: true });
  a.fill({ value: "kept" });
  console.log(JSON.stringify(a));
}
// The `constructor` empties the array: an index of its prototype is still there.
{
  const a: any = [1, 2, 3];
  Object.defineProperty(a, 0, { enumerable: false });
  Object.setPrototypeOf(a, { 1: "inherited" });
  Object.defineProperty(a, "constructor", { get() { a.length = 0; } });
  const removed = Array.prototype.splice.call(a, 1, 1);
  console.log(Object.keys(removed).join(), JSON.stringify(removed), a.length);
}
export {};
