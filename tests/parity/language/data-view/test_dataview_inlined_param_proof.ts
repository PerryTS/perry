// A DataView parameter of an inlined helper reads through the caller's
// parameter: byteLength and getUint32 in a loop must keep every spec path
// (detached and resizable buffers, own and relinked byteLength, subclasses,
// a redefined prototype getter, non-DataView values at the same site).
function out(label: string, f: () => unknown): void {
  try { console.log(label, String(f())); }
  catch (e) { console.log(label, "throws", (e as Error).constructor.name); }
}
function hashAt(view: DataView, p: number): number {
  const h = view.getUint32(p, true);
  if (p + 8 <= view.byteLength) {
    return (Math.imul(h, 0x9e3779b1) ^ Math.imul(view.getUint32(p + 4, true), 0x85ebca6b)) >>> 17;
  }
  return Math.imul(h, 0x9e3779b1) >>> 17;
}
function scan(view: DataView, n: number): number {
  let acc = 0;
  for (let p = 0; p + 4 <= n; p++) acc = (acc + hashAt(view, p)) | 0;
  return acc;
}
function lenLoop(view: DataView, n: number): string {
  const r: string[] = [];
  for (let i = 0; i < n; i++) {
    try { r.push(String(hashAt(view, 0)) + ":" + String(view.byteLength)); } catch (e) { r.push((e as Error).constructor.name); }
  }
  return r.join(",");
}
const ab = new ArrayBuffer(64);
const u8 = new Uint8Array(ab);
for (let i = 0; i < 64; i++) u8[i] = (i * 37 + 11) & 255;
const dv = new DataView(ab);
out("plain", () => scan(dv, 64));
out("offset view", () => scan(new DataView(ab, 5, 40), 40));
out("short view", () => scan(new DataView(ab, 60), 4));
// Detached during the loop.
const ab2 = new ArrayBuffer(32);
const dv2 = new DataView(ab2);
out("detach before", () => { ab2.slice(0); return lenLoop(dv2, 2); });
const ab3 = new ArrayBuffer(32);
const dv3 = new DataView(ab3);
out("detached", () => { ab3.transfer(); return lenLoop(dv3, 2); });
// Resizable buffer, length-tracking and fixed views.
const rab = new ArrayBuffer(16, { maxByteLength: 64 });
const track = new DataView(rab);
const fixed = new DataView(rab, 0, 12);
out("track", () => scan(track, 16));
rab.resize(40);
out("track grown", () => scan(track, 40) + "/" + track.byteLength);
out("fixed grown", () => scan(fixed, 12));
rab.resize(8);
out("fixed oob", () => lenLoop(fixed, 2));
out("track shrunk", () => lenLoop(track, 2));
// Own byteLength property and a relinked prototype.
const own = new DataView(new ArrayBuffer(16));
Object.defineProperty(own, "byteLength", { value: 4 });
out("own byteLength", () => lenLoop(own, 2));
const relinked = new DataView(new ArrayBuffer(16));
Object.setPrototypeOf(relinked, Object.create(DataView.prototype, { byteLength: { get() { return 2; } } }));
out("relinked", () => lenLoop(relinked, 2));
// A subclass with its own getter and method.
class DV extends DataView {
  get byteLength(): number { return 5; }
  getUint32(o: number, le?: boolean): number { return 7 + super.getUint32(o, le); }
}
out("subclass", () => lenLoop(new DV(new ArrayBuffer(16)), 2));
// Non-DataView values reaching the same parameter.
out("typed array", () => lenLoop(new Uint8Array(16) as any as DataView, 1));
out("plain object", () => lenLoop({ byteLength: 9, getUint32: (o: number) => o + 0.5 } as any as DataView, 1));
out("undefined", () => lenLoop(undefined as any as DataView, 1));
// Last: redefine the prototype getter for every view.
const desc = Object.getOwnPropertyDescriptor(DataView.prototype, "byteLength")!;
Object.defineProperty(DataView.prototype, "byteLength", { get() { return 6; }, configurable: true });
out("proto getter", () => lenLoop(dv, 2) + "/" + scan(dv, 64));
Object.defineProperty(DataView.prototype, "byteLength", desc);
out("restored", () => scan(dv, 64));
