// An own property on a typed array instance shadows the prototype method of
// the same name (OrdinaryGet finds the own key first).
const t: any = new Int16Array([1, 2, 3, 4]);
t.subarray = function (a: number, b: number) {
  console.log("own subarray", a, b, this === t);
  return 42;
};
console.log(t.subarray(1, 2));
const u = new Uint8Array([1, 2, 3]);
Object.defineProperty(u, "subarray", { value: () => "defined", configurable: true });
console.log((u as any).subarray(0));
delete (u as any).subarray;
console.log(u.subarray(1).join(","));
const f: any = new Float64Array(2);
f.slice = () => "own slice";
f.set = () => "own set";
console.log(f.slice(0), f.set([1]));
// The same on a receiver the compiler knows is a typed array.
const k = new Int32Array([5, 6, 7]);
(k as any).subarray = function (this: Int32Array, b: number) {
  return "typed own " + b + " " + this.length;
};
console.log(k.subarray(1));
const plain = new Uint16Array([9, 8, 7]);
console.log(plain.subarray(1).join(","), plain.subarray(-1).join(","), plain.subarray().length);
