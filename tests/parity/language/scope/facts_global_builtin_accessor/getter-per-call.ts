// Each read of the binding runs the getter again: a different class per call.
const IntrinsicMap = Map;
class First { marker = 1; }
class Second { marker = 2; }
let reads = 0;
Object.defineProperty(globalThis, "Map", {
  get: () => { reads++; return reads === 1 ? IntrinsicMap : reads === 2 ? First : Second; },
  configurable: true,
  enumerable: true,
});
const a: any = new Map([[1, 2]]);
const b: any = new Map();
const c: any = new Map();
const d: any = new Map();
console.log(a.size, a instanceof IntrinsicMap, b.marker, c.marker, d.marker, reads);
