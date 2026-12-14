// R-UNBORN-PROTO-MISS: Object.prototype members read after a miss still
// come from the born prototype.
const o: any = { a: 1 };
const m1 = o.allowNegative;
const m2 = o.whatever;
const s = o.toString();
const h = o.hasOwnProperty("a");
const c = o.constructor === Object;
const v = o.valueOf() === o;
const p = o.__proto__ === Object.prototype;
const e = o.propertyIsEnumerable("a");
const l = o.toLocaleString();
const t = [typeof o.__defineGetter__, typeof o.__defineSetter__, typeof o.__lookupGetter__, typeof o.__lookupSetter__, typeof o.isPrototypeOf];
console.log(m1, m2, s, h, c, v, p, e, l, t.join(","));
console.log(Object.getOwnPropertyNames(Object.prototype).sort().join(","));
