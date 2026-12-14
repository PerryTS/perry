// A subclass method shadows the %TypedArray%.prototype builtin of the same
// name: x.fill(...) on a class instance runs the class method.
class X extends Uint8Array {
  fill(v: number, s?: number, e?: number): this {
    console.log("X.fill", v);
    return super.fill(v + 1, s, e);
  }
  join(sep?: string): string {
    return "X.join:" + super.join(sep);
  }
}
const x = new X(4);
x.fill(1);
console.log(Array.from(x).join(","));
console.log(x.join("-"));
const y: Uint8Array = new X(2);
y.fill(5, 1);
console.log(Array.from(y).join(","), y instanceof X);
class F32 extends Float32Array {
  subarray(b?: number, e?: number): Float32Array {
    console.log("F32.subarray", b, e);
    return new Float32Array([b ?? 0]);
  }
  at(i: number): number | undefined {
    return 100 + i;
  }
}
const g = new F32(3);
console.log(g.subarray(1, 2).length, g.at(0), g.fill(2).join(","));
