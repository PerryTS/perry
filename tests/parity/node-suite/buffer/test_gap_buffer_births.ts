// Buffer.concat, Buffer.from(arrayBuffer, offset[, length]) and slice of such
// a Buffer are Buffers: the methods of Buffer.prototype return their value.
function total(b: Buffer) {
  let t = 0;
  for (let i = 0; i + 4 <= b.length; i += 4) t += b.readUInt32LE(i);
  return t;
}
function wide(b: Buffer) {
  let s: any = 0;
  s = b.readBigUInt64LE(0);
  return typeof s + " " + s;
}
function text(b: Buffer) {
  let s: any = 0;
  s = b.toString("hex");
  return s;
}
function same(b: Buffer, o: Buffer) {
  let s: any = 0;
  s = b.equals(o);
  return s;
}
const chunks = [Buffer.from("abcdefgh"), Buffer.from([255, 254, 253, 252, 251, 250, 249, 248])];
const ab = new ArrayBuffer(16);
new Uint8Array(ab).fill(0xf1);

function concat() {
  const b = Buffer.concat(chunks);
  console.log("concat", total(b), wide(b), text(b), same(b, chunks[0]), b.constructor.name);
}
function concatLength() {
  const b = Buffer.concat(chunks, 12);
  console.log("concat length", total(b), wide(b), text(b), Buffer.isBuffer(b));
}
function fromOffset() {
  const b = Buffer.from(ab, 4);
  console.log("from offset", total(b), wide(b), text(b), b instanceof Buffer);
}
function fromLength() {
  const b = Buffer.from(ab, 4, 8);
  b.write("zz", 1);
  console.log("from length", total(b), wide(b), text(b), new Uint8Array(ab)[5]);
}
function sliced() {
  const b = Buffer.concat(chunks).slice(8, 16);
  console.log("slice", total(b), wide(b), text(b), b.toJSON().type);
}
function direct() {
  let t = 0;
  for (let i = 0; i < 2; i++) t += Buffer.concat(chunks).readUInt32LE(8);
  console.log("direct", t);
}
concat();
concatLength();
fromOffset();
fromLength();
sliced();
direct();
