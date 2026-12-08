// #15122: an object rest excludes a computed key from the copy itself, so the
// source getter for that key runs once (declaration and assignment forms).
let n = 0;
const src = { get a() { n++; return 1; }, b: 2 };
const k = "a";
const { [k]: x, ...rest } = src;
console.log(n, x, JSON.stringify(rest));
let m = 0;
const src2 = { get a() { m++; return 1; }, b: 2, [Symbol.for("s")]: 3 };
let y: any, rest2: any;
({ [k]: y, ...rest2 } = src2);
console.log(m, y, JSON.stringify(rest2));
let p = 0;
const sym = Symbol.for("s");
const src3: any = { get [sym]() { p++; return 4; }, c: 5 };
const { [sym]: z, ...rest3 } = src3;
console.log(p, z, JSON.stringify(rest3), Object.getOwnPropertySymbols(rest3).length);
const { [0]: zero, ...rest4 } = { 0: "a", 1: "b" } as any;
console.log(zero, JSON.stringify(rest4));
