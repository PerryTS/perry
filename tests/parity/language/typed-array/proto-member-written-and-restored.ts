// A typed-array method replaced on a prototype of the chain and put back again:
// the built-in runs again, with the right result, whatever the argument is.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const out = (n: string, v: any) => console.log(n, ArrayBuffer.isView(v) ? Array.from(v as any).join() : String(v));
const one = { valueOf() { return 1; } };
function calls(t: string) {
  for (const [k, make] of [
    ["u8", () => new Uint8Array([3, 1, 2])], ["f32", () => new Float32Array([3, 1, 2])], ["buf", () => Buffer.from([3, 1, 2])],
    ["bag", () => Object.assign(new Int16Array([3, 1, 2]), { extra: 1 })],
  ] as [string, () => any][]) {
    out(t + " " + k + " fill", make().fill(9, 1));
    out(t + " " + k + " fill object", make().fill(one, k === "buf" ? 1 : one));
    out(t + " " + k + " subarray", make().subarray(1));
    out(t + " " + k + " copyWithin", make().copyWithin(0, 1));
    out(t + " " + k + " at", make().at(1));
    out(t + " " + k + " sort", make().sort());
    const a = make(); a.set([8], 1); out(t + " " + k + " set", a);
    out(t + " " + k + " reduce", make().reduce((x: number, y: number) => x + y));
  }
}
const names = ["fill", "subarray", "copyWithin", "at", "sort", "set", "reduce"];
const mine = function (this: any) { return "mine " + this.length; };
calls("before");
const saved = names.map((n) => Object.getOwnPropertyDescriptor(TA, n)!);
for (const n of names) { delete TA[n]; Object.defineProperty(TA, n, { value: mine, configurable: true, writable: true }); }
out("replaced", (new Uint8Array(4) as any).fill(1) + (new Float32Array(3) as any).set([1]) + (Buffer.alloc(2) as any).at(0));
names.forEach((n, i) => { delete TA[n]; Object.defineProperty(TA, n, saved[i]); });
calls("defined back");
for (const n of names) TA[n] = mine;
out("replaced", (new Uint8Array(4) as any).copyWithin(0, 1) + (new Float32Array(3) as any).sort());
names.forEach((n, i) => { TA[n] = saved[i].value; });
calls("assigned back");
for (const P of [Uint8Array.prototype, Float32Array.prototype, Int16Array.prototype] as any[]) for (const n of names) P[n] = mine;
out("kind", (new Uint8Array(4) as any).fill(1) + (new Float32Array(3) as any).fill(1) + (Buffer.alloc(2) as any).at(0));
for (const P of [Uint8Array.prototype, Float32Array.prototype, Int16Array.prototype] as any[]) for (const n of names) delete P[n];
calls("kind deleted");
