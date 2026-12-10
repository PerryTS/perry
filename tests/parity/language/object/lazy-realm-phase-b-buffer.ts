// Lazy realm step 2: Buffer stays a phase-B global, but binding it no longer
// births Uint8Array. Its two edges to Uint8Array (constructor and prototype)
// are made when first needed and must answer exactly as `class Buffer extends
// Uint8Array` does, whichever door is used first.
// The constructor edge first, before anything touched Uint8Array.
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
