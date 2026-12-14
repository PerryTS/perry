// R-UNBORN-PROTO-MISS: symbol-key misses on a plain object, and the
// conversions that read them.
const o: any = { a: 1 };
const r = [o[Symbol.iterator], o[Symbol.toPrimitive], o[Symbol.toStringTag], o[Symbol("x")]];
const str = `${o}`;
const cat = o + "";
const tag = Object.prototype.toString.call(o);
console.log(r.map((x) => typeof x).join(","), str, cat, tag);
