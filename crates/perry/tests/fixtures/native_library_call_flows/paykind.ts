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
