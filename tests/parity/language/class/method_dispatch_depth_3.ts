// A method call performs its Get and Call at any recursion depth (ECMA-262 13.3.6). The generic
// dispatcher once stopped at 512 nested calls and returned one shared empty object without reading
// or calling the method, so a deep fused call through a Proxy (or any receiver that reaches ...
const p: any = new Proxy({ step(n: number): any { return p.step(n + 1); } }, {});
let result = "none";
try {
  p.step(0);
  result = "returned";
} catch (e) {
  result = e instanceof RangeError ? "RangeError" : "other";
}
console.log(result);
console.log("after", p.step === p.step);
