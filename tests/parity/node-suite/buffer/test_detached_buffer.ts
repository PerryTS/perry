const backing = new ArrayBuffer(12);
const buf = Buffer.from(backing, 2, 4);
backing.transfer();
console.log(buf.length, buf.byteLength, buf.byteOffset);
console.log("string", buf.toString(), buf.toString("hex", 0, 3));
console.log("json", JSON.stringify(buf.toJSON()));
console.log("copy", Buffer.from(buf).length);
console.log(buf);
try {
  Buffer.from(backing);
} catch (e) {
  console.log("backing", (e as Error).name);
}
try {
  buf.fill(1);
} catch (e) {
  console.log("fill", (e as Error).name);
}
try {
  buf.slice();
} catch (e) {
  console.log("slice", (e as Error).name);
}
