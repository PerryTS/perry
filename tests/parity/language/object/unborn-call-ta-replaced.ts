// R-UNBORN-CALL: %TypedArray%.prototype is born (reached through Int8Array)
// and its fill replaced while Uint32Array's kind prototype is still unborn:
// the born link is read from structure, so the call runs the replacement.
const TAP: any = Object.getPrototypeOf(Int8Array.prototype);
const orig = TAP.fill;
TAP.fill = function (this: any, v: number) {
  console.log("replaced fill", v, this.length);
  return orig.call(this, v + 1);
};
const a = new Uint32Array(3).fill(5);
console.log(Array.from(a).join(","));
const g = new Float32Array(2);
g.fill(1);
console.log(Array.from(g).join(","));
TAP.fill = orig;
console.log(new Int16Array(2).fill(4).join(","));
// A method installed on an unborn-looking kind prototype after its birth.
(Uint16Array.prototype as any).join = function () { return "own join"; };
console.log(new Uint16Array(2).join("-"), new Int32Array(2).join("-"));
