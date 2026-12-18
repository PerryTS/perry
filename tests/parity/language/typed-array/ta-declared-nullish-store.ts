// A type annotation cannot establish the receiver of an indexed access.
// Compare the stable part of the write error. Read error wording varies by engine.
function writeError(e: any): string {
  return e.name + " " + e.message.split(" (")[0];
}

function setOne(d: Uint8Array, i: number, x: number): void { "use strict"; d[i] = x; }
function setAny(d: any, i: number, x: number): void { d[i] = x; }
function getAny(d: any, i: number): any { return d[i]; }
function read(d: Uint8Array, i: number): number { return d[i]; }
function add(d: Uint8Array, i: number, x: number): void { d[i] += x; }
function increment(d: Uint8Array, i: number): void { d[i]++; }
function setInt(d: Int32Array, i: number, x: number): void { d[i] = x; }
function setFloat(d: Float64Array, i: number, x: number): void { d[i] = x; }
function setBuffer(d: Buffer, i: number, x: number): void { d[i] = x; }
function setLiteral(d: Uint8Array): void { d[1] = 7; }
function setBufferLiteral(d: Buffer): void { d[1] = 7; }
const sloppy = new Function("d", "i", "x", "d[i] = x;");

const recvs: any[] = [new Uint8Array(4).subarray(1), undefined, null];
const ints: any[] = [new Int32Array(3), undefined, null];
const floats: any[] = [new Float64Array(3), undefined, null];
const buffers: any[] = [Buffer.alloc(3), undefined, null];
for (let r = 0; r < 3; r++) {
  const d = recvs[r];
  try { setOne(d, 1, 7); console.log("setOne", r, "no throw"); } catch (e: any) { console.log("setOne", r, writeError(e)); }
  try { setAny(d, 1, 7); console.log("setAny", r, "no throw"); } catch (e: any) { console.log("setAny", r, writeError(e)); }
  try { console.log("getAny", r, getAny(d, 1)); } catch (e: any) { console.log("getAny", r, e.name); }
  try { console.log("read", r, read(d, 1)); } catch (e: any) { console.log("read", r, e.name); }
  try { add(d, 1, 3); console.log("add", r, d[1]); } catch (e: any) { console.log("add", r, e.name); }
  try { increment(d, 1); console.log("increment", r, d[1]); } catch (e: any) { console.log("increment", r, e.name); }
  try { setInt(ints[r], 1, -3); console.log("int", r, "no throw"); } catch (e: any) { console.log("int", r, writeError(e)); }
  try { setFloat(floats[r], 1, 1.5); console.log("float", r, "no throw"); } catch (e: any) { console.log("float", r, writeError(e)); }
  try { setBuffer(buffers[r], 1, 9); console.log("buffer", r, "no throw"); } catch (e: any) { console.log("buffer", r, writeError(e)); }
  if (r === 0) console.log("stored", ints[r][1], floats[r][1], buffers[r][1]);
  try { setLiteral(d); console.log("literal", r, "no throw"); } catch (e: any) { console.log("literal", r, writeError(e)); }
  try { setBufferLiteral(buffers[r]); console.log("bufferLiteral", r, "no throw"); } catch (e: any) { console.log("bufferLiteral", r, writeError(e)); }
  try { sloppy(d, 1, 8); console.log("sloppy", r, "no throw"); } catch (e: any) { console.log("sloppy", r, writeError(e)); }
}

class Holder {
  data: Uint8Array = new Uint8Array(2);
  store(i: number, x: number): void { this.data[i] = x; }
}
const holder = new Holder();
holder.data = undefined as any;
try { holder.store(1, 7); console.log("field no throw"); } catch (e: any) { console.log("field", writeError(e)); }
