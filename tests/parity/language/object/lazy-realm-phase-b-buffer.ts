// Lazy realm step 2: Buffer stays a phase-B global, but binding it no longer
// births Uint8Array. Its two edges to Uint8Array (constructor and prototype)
// are made when first needed and must answer exactly as `class Buffer extends
// Uint8Array` does, whichever door is used first.
// The constructor edge first, before anything touched Uint8Array.

let bornB: any;
const keep: { i: number; s: string }[] = [];
for (let i = 0; i < 50; i++) {
  keep.push({ i, s: "v" + i });
  if (i === 10) {
    console.log("ctor edge", Object.getPrototypeOf(Buffer) === Uint8Array);
    // A static inherited through that edge.
    console.log("BYTES_PER_ELEMENT", (Buffer as any).BYTES_PER_ELEMENT);
    // The prototype edge.
    console.log("proto edge", Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype);
    const b = Buffer.from("hello");
    console.log("instance", b instanceof Uint8Array, b instanceof Buffer, b.length, b.toString("hex"));
    console.log("inherited", typeof (b as any).map, b.subarray(1, 3).toString(), Array.from(b.slice(0, 2)));
    console.log("chain", Object.getPrototypeOf(Object.getPrototypeOf(b)) === Uint8Array.prototype);
    // A subclass of Buffer's parent seen through Buffer.
    class Sub extends Uint8Array {}
    console.log("sub", new Sub(2) instanceof Uint8Array, Object.getPrototypeOf(Sub) === Uint8Array);
    const g: any = globalThis;
    console.log("global Buffer", typeof g.Buffer, g.Buffer === Buffer, "Buffer" in g);
    console.log("isBuffer", Buffer.isBuffer(b), Buffer.isBuffer(new Uint8Array(1)));
    console.log("concat", Buffer.concat([b, Buffer.from([33])]).toString());
    bornB = b;
  }
}
let sum = 0;
for (const k of keep) sum += k.i + k.s.length;
console.log("keep", keep.length, sum, keep[0].s, keep[49].s);
console.log("after buf", Object.getPrototypeOf(bornB) === Buffer.prototype, Buffer.from("hello") instanceof Buffer, Object.getPrototypeOf(Buffer.from("x")) === Object.getPrototypeOf(bornB), bornB instanceof Uint8Array, bornB.toString("hex"));
console.log("after edges", Object.getPrototypeOf(Buffer) === Uint8Array, Object.getPrototypeOf(Buffer.prototype) === Uint8Array.prototype, Buffer.isBuffer(bornB), Buffer.byteLength("hello"), Buffer.concat([bornB, Buffer.from("!")]).toString());
