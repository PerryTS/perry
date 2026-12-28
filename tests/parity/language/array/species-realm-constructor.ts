// A built-in that makes its array with a constructor returns what that
// constructor makes (ECMA-262 10.4.2.3 ArraySpeciesCreate step 8, 23.1.2.1
// Array.from, 23.1.2.3 Array.of): a typed array, a wrapper or a Date when the
// constructor is one of the realm's other than Array.
function describe(r: any): string {
  return [Array.isArray(r), typeof r, Object.prototype.toString.call(r), r.length].join(" ");
}

const calls: [string, (a: any) => any][] = [
  ["slice", (a) => a.slice(1, 3)],
  ["splice", (a) => a.splice(0, 2)],
  ["concat", (a) => a.concat([7])],
  ["map", (a) => a.map((x: number) => x)],
  ["filter", (a) => a.filter((x: number) => x > 0)],
  ["flat", (a) => a.flat()],
  ["flatMap", (a) => a.flatMap((x: number) => [x])],
  ["toSorted", (a) => a.toSorted()],
  ["toSpliced", (a) => a.toSpliced(0, 1)],
  ["with", (a) => a.with(0, 9)],
];
const species: [string, any][] = [
  ["Object", Object],
  ["Number", Number],
  ["Boolean", Boolean],
  ["Date", Date],
  ["Uint8Array", Uint8Array],
  ["Float64Array", Float64Array],
  ["Array", Array],
  ["null", null],
  ["undefined", undefined],
];
for (const [sn, s] of species) {
  for (const [cn, call] of calls) {
    const a: any = [0, 1, 2, 3];
    a.constructor = { [Symbol.species]: s };
    // A typed array's `length` has no setter: the built-in's Set throws.
    try {
      console.log(sn, cn, describe(call(a)));
    } catch (e: any) {
      console.log(sn, cn, e instanceof TypeError ? "TypeError" : "other");
    }
  }
}

// The value read off the result decides a branch.
{
  const a: any = [0, 1, 2, 3];
  a.constructor = { [Symbol.species]: Object };
  const r: any = a.slice(1, 3);
  const f = r.push, g = r.toFixed, n = r.length;
  console.log(f || "no push", g ? "toFixed" : "none", n || "no length", !f);
}
{
  const a: any = [0, 1, 2, 3];
  a.constructor = { [Symbol.species]: Uint8Array };
  const r: any = a.map((x: number) => x);
  const g = r.byteLength, s = r.subarray;
  console.log(g || "no byteLength", s ? "view" : "array");
}
// A species the program reads under a computed name.
{
  const U: any = (globalThis as any)[JSON.parse('"Uint8Array"')];
  const a: any = [0, 1, 2, 3];
  a.constructor = { [Symbol.species]: U };
  const r: any = a.map((x: number) => x);
  const g = r.byteLength, s = r.subarray;
  console.log(g || "no byteLength", s ? "view" : "array");
}
// A bound constructor of the realm.
{
  const a: any = [0, 1, 2, 3];
  a.constructor = { [Symbol.species]: Uint8Array.bind(null) };
  const r: any = a.map((x: number) => x);
  const g = r.byteLength, s = r.subarray;
  console.log(g || "no byteLength", s ? "view" : "array");
}
{
  const a: any = [0, 1, 2, 3];
  a.constructor = { [Symbol.species]: Array.bind(null) };
  const r: any = a.slice(1, 3);
  const p = r.push;
  console.log(Array.isArray(r), p ? "push" : "none", r.length);
}
// The species set with defineProperty, under a computed key, on the prototype.
{
  const a: any = [0, 1, 2, 3];
  Object.defineProperty(a, "constructor", { value: { [Symbol.species]: Uint8Array } });
  console.log(describe(a.map((x: number) => x)));
  const b: any = [0, 1, 2, 3];
  const k = ["constr", "uctor"].join("");
  b[k] = { [Symbol.species]: Float64Array };
  console.log(describe(b.map((x: number) => x)));
  const c: any = [0, 1, 2, 3];
  const p: any = Object.create(Array.prototype);
  p.constructor = { [Symbol.species]: Object };
  Object.setPrototypeOf(c, p);
  console.log(describe(c.slice(1, 3)), describe(Array.prototype.slice.call(c, 0, 1)));
}
// Array.of and Array.from construct their receiver.
{
  const r: any = Array.of.call(Date, 1, 2);
  const g = r.getTime;
  console.log(Array.isArray(r), g ? "date" : "array", r.length);
  const s: any = Array.from.call(Object, [1, 2]);
  console.log(Array.isArray(s), typeof s, s.length);
  const t: any = Array.from.call(Date, { length: 2, 0: 5, 1: 6 });
  const gt = t.getTime;
  console.log(Array.isArray(t), gt ? "date" : "array", t[0], t[1], t.length);
  try {
    Array.from.call(Uint8Array, [1, 2]);
    console.log("no throw");
  } catch (e: any) {
    console.log(e instanceof TypeError);
  }
  const u: any = Array.from.call(Array, [1, 2]);
  console.log(Array.isArray(u), u.length);
  const v: any = Array.of.call({}, 1, 2);
  console.log(Array.isArray(v), v.length);
}
