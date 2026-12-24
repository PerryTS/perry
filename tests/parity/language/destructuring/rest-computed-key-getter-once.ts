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
// The key expression and its ToPropertyKey run once, in pattern order.
const log: string[] = [];
const keyObj = { toString() { log.push("toString"); return "a"; } };
const key = () => { log.push("key"); return keyObj; };
const src5 = { get a() { log.push("get a"); return 1; }, get b() { log.push("get b"); return 2; } };
const { [key()]: k5, ...rest5 } = src5;
console.log(log.join(","), k5, JSON.stringify(rest5));
log.length = 0;
let k6: any, rest6: any;
const result6 = ({ [key()]: k6, ...rest6 } = src5);
console.log(log.join(","), k6, JSON.stringify(rest6), result6 === src5);
log.length = 0;
let k7: any, rest7: any;
({ [key()]: k7, ...rest7 } = src5);
console.log(log.join(","), k7, JSON.stringify(rest7));
// Nested patterns and parameters.
log.length = 0;
const { inner: { [key()]: k8, ...rest8 } } = { inner: src5 };
console.log(log.join(","), k8, JSON.stringify(rest8));
log.length = 0;
let k9: any, rest9: any;
const result9 = ({ inner: { [key()]: k9, ...rest9 } } = { inner: src5 });
console.log(log.join(","), k9, JSON.stringify(rest9), result9.inner === src5);
log.length = 0;
function f({ [key()]: a, ...others }: any) { return [a, JSON.stringify(others)]; }
console.log(f(src5).join(" "), log.join(","));
// A numeric key excludes its string form, and a string key its numeric one.
const { [1]: one, ...rest10 } = { "1": "x", 2: "y" } as any;
const { ["2"]: two, ...rest11 } = { 1: "x", 2: "y" } as any;
console.log(one, JSON.stringify(rest10), two, JSON.stringify(rest11));
