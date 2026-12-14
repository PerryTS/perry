// R-UNBORN-CALL excludes receivers off their default chain: a relinked
// [[Prototype]] and an own method (both live in the cell's property bag).
const s: any = new Int32Array(2);
Object.setPrototypeOf(s, { fill(v: number) { console.log("relinked fill", v); return 2; } });
console.log(s.fill(4));
const o: any = new Float64Array(2);
o.fill = function (v: number) { console.log("own fill", v); return 3; };
console.log(o.fill(5));
const t: any = new Uint8ClampedArray(2);
t.set = function () { console.log("own set"); return 4; };
console.log(t.set([1]));
console.log(new Uint16Array(3).fill(6).subarray(1).join(","));
