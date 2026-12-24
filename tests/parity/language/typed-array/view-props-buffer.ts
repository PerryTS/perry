// Restore the shared prototype before printing, since Node's stdout uses Buffer.
const previous = Object.getPrototypeOf(Uint8Array.prototype);
Object.setPrototypeOf(Int16Array.prototype, { length: "abc" });
const a: any = new Int16Array(2);
console.log(a.length + 1);
Object.setPrototypeOf(Int16Array.prototype, null);
const z: any = new Int16Array(2);
console.log(z.length, z.length === undefined, z.length + 1);

function metadata(view: any) {
  return [view.length, view.byteLength, view.byteOffset, typeof view.buffer]
    .map(x => String(x)).join(" ");
}

Object.setPrototypeOf(Uint8Array.prototype, {
  length: "xyz", byteLength: 17, byteOffset: 13, buffer: "shadow"
});
const x: any = new Uint8Array(2);
const y: any = Buffer.alloc(3);
const saved = [x.length + 1, y.length + 1, metadata(x), metadata(y)];
Object.setPrototypeOf(Uint8Array.prototype, null);
const n: any = new Uint8Array(2);
const o: any = Buffer.alloc(3);
const absent = [n.length === undefined, o.length === undefined, metadata(n), metadata(o)];
Object.setPrototypeOf(Uint8Array.prototype, previous);
console.log(saved.join(), absent.join(), metadata(x), metadata(y));
