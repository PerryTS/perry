import { sum, opt } from "natx";

// `bytes`: the library reads the span during the call; the view and its
// elements keep every fact.
class B { data = new Uint8Array([1, 2, 3, 4]); }
const b = new B();
console.log("sum", sum(b.data), sum(b.data.subarray(1)), sum(new Float32Array(1)), sum(new ArrayBuffer(3)));
console.log("after", b.data.length, b.data[0] + 1, b.data.subarray(2).length);
// `number?`: a number or undefined; an omitted argument is undefined.
console.log("opt", opt(undefined), opt(), opt(3), opt(2.5));
// Anything else is a TypeError at the boundary.
try {
  sum({ length: 2 } as any);
  console.log("bytes no throw");
} catch (e: any) {
  console.log("bytes", e instanceof TypeError);
}
try {
  sum(undefined as any);
  console.log("undefined no throw");
} catch (e: any) {
  console.log("undefined", e instanceof TypeError);
}
try {
  opt("3" as any);
  console.log("opt no throw");
} catch (e: any) {
  console.log("opt", e instanceof TypeError);
}
// The boundary check is a throw path of the call: with the call as the try
// body's only operation, the catch runs and its store reaches the read.
let r: any = 0;
try {
  r = opt("4" as any);
} catch {
  r = "caught";
}
console.log("only", typeof r, r);
let s: any = 0;
try {
  s = sum(7 as any);
} catch {
  s = "caught";
}
console.log("only", typeof s, s);
