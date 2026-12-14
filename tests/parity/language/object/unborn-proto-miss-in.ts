// R-UNBORN-PROTO-MISS: `in` after a missing read, and listed keys via `in`.
const o: any = { a: 1 };
const miss = o.allowNegative;
const r = ["allowNegative" in o, "a" in o, "toString" in o, "hasOwnProperty" in {}, "__proto__" in o, "nope" in {}];
console.log(miss, r.join(","));
console.log(Reflect.has(o, "valueOf"), Reflect.has(o, "zzz"));
