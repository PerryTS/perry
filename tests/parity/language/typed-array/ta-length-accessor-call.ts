// %TypedArray%.prototype.length is an accessor: `ta.length` reads a number and
// calling that number throws a TypeError, it is never a method call.
const a: any = new Uint8Array(3);
try {
  console.log("no throw", a.length());
} catch (e) {
  console.log("TypeError", e instanceof TypeError);
}
const f = new Float64Array(2);
try {
  console.log("no throw", (f as any).length(1));
} catch (e) {
  console.log("TypeError", e instanceof TypeError);
}
const name = "length";
try {
  console.log("no throw", (new Int32Array(4) as any)[name]());
} catch (e) {
  console.log("TypeError", e instanceof TypeError);
}
console.log(a.length, f.length, typeof Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "length")!.get);
