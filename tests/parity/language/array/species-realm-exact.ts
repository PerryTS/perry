// ArraySpeciesCreate (ECMA-262 10.4.2.3): the constructor and its species are
// read once per call; a species that throws ends the call; what the species
// returns is the result, whatever object it is.
let ctorReads = 0, speciesReads = 0, constructs = 0;
const holder: any = {
  get [Symbol.species]() {
    speciesReads++;
    return function (this: any, n: number) {
      constructs++;
      this.made = n;
    };
  },
};
const a: any = [0, 1, 2, 3];
Object.defineProperty(a, "constructor", {
  get() {
    ctorReads++;
    return holder;
  },
});
const r1: any = a.slice(1, 3);
console.log(ctorReads, speciesReads, constructs, Array.isArray(r1), r1.made, r1.length, r1[0], r1[1]);
const r2: any = a.map((x: number) => x * 2);
console.log(ctorReads, speciesReads, constructs, r2.made, r2.length, r2[3]);
const r3: any = a.filter((x: number) => x > 1);
console.log(ctorReads, speciesReads, constructs, r3.made, r3.length, r3[0]);

// A species that throws.
function thrower(s: any, label: string) {
  const b: any = [0, 1, 2, 3];
  b.constructor = { [Symbol.species]: s };
  try {
    const r: any = b.slice(1, 3);
    console.log(label, "no throw", typeof r);
  } catch (e: any) {
    console.log(label, e instanceof TypeError, e instanceof RangeError, e && e.tag);
  }
}
thrower(function () { throw { tag: "mine" }; }, "program");
thrower(Symbol, "Symbol");
thrower(BigInt, "BigInt");
thrower(Math.max, "not a constructor");
thrower(42, "a number");
thrower(Promise, "Promise");
thrower(Map, "Map");
thrower(ArrayBuffer, "ArrayBuffer");

// A species that returns another object: that object is the result.
{
  const other: any = { tag: "other" };
  const b: any = [0, 1, 2, 3];
  b.constructor = { [Symbol.species]: function () { return other; } };
  const r: any = b.slice(1, 3);
  console.log(r === other, r.tag, r.length, r[0], r[1], Array.isArray(r));
  const view = new Uint8Array(8);
  const c: any = [3, 4, 5];
  c.constructor = { [Symbol.species]: function () { return view; } };
  const q: any = c.map((x: number) => x + 1);
  console.log(q === view, view[0], view[1], view[2], q.length);
  const arr: any[] = [];
  const d: any = [1, 2];
  d.constructor = { [Symbol.species]: function () { return arr; } };
  const p: any = d.concat([3]);
  console.log(p === arr, arr.length, arr.join());
}
// A species whose result is frozen: the element define throws.
{
  const b: any = [0, 1];
  b.constructor = { [Symbol.species]: function () { return Object.freeze({}); } };
  try {
    b.slice(0, 1);
    console.log("no throw");
  } catch (e: any) {
    console.log(e instanceof TypeError);
  }
}
