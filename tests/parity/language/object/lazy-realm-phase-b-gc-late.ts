// Lazy realm step 2: late births under a moving GC. %TypedArray% is born early
// and then tenured; Uint8Array and Buffer are born late (old closure -> young
// prototype); the first WeakRef / FinalizationRegistry gets a young target
// under allocation pressure. Nothing before the loop touches typed arrays.
let keep: any = null, f64: any = null, wr: any = null, target: any = null, fr: any = null, bufOk = "";
for (let i = 0; i < 600000; i++) {
  keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
  if (i === 50000) f64 = new Float64Array([1.5]);
  if (i === 300000) {
    const b = Buffer.from([7, 8]);
    bufOk = [Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype, Object.getPrototypeOf(Buffer) === Uint8Array, b[1]].join(",");
  }
  if (i === 350000) {
    target = { t: i };
    wr = new WeakRef(target);
    fr = new FinalizationRegistry(() => {});
    fr.register({ x: i }, "h");
  }
}
console.log("f64", f64[0], Object.getPrototypeOf(Float64Array) === Object.getPrototypeOf(Uint8Array));
console.log("buf", bufOk, Buffer.from("hi").toString("hex"), Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype);
console.log("weak", wr.deref() === target, wr.deref().t, typeof fr.register);
console.log("last", keep.v);
