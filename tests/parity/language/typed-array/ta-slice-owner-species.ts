// R-TA-SLICE-OWNER program-wide species attacks (ta_slice.rs S1/S2): a
// write of `constructor` onto a typed-array prototype or of @@species onto a
// typed-array constructor or %TypedArray%, by a store, defineProperty,
// Reflect.defineProperty, setPrototypeOf, or a computed key. No slice in
// this program is proven. C6: the species returns a view over a buffer the
// program holds and transfers in the middle of the loop over the result;
// with PERRY_FACTS_SABOTAGE=sliceowner that result is claimed as a fresh
// owner and the verify build exits 86.
function sum(r: any): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + (r[i] | 0)) >>> 0;
  return s;
}
function show(label: string, r: any): void {
  console.log(label, r.BYTES_PER_ELEMENT, r.length, sum(r), r.constructor.name);
}
function fill(u: any, k: number): any {
  for (let i = 0; i < u.length; i++) u[i] = (i * k + 1) & 127;
  return u;
}

// C6: species returns a shared view; the buffer is transferred mid-loop.
const ab = new ArrayBuffer(64);
const shared = new Uint8Array(ab, 0, 32);
function c6loop(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < 32; i++) {
    if (i === 10) (ab as any).transfer();
    s = (s * 31 + (r[i] | 0)) >>> 0;
  }
  return s;
}
{
  const u = new Uint8Array(32);
  for (let i = 0; i < u.length; i++) u[i] = i * 3 + 1;
  Object.defineProperty(Uint8Array, Symbol.species, {
    configurable: true,
    get() {
      return function () {
        return shared;
      };
    },
  });
  const r = u.slice();
  console.log("C6", r === shared, c6loop(r), r.length);
}
// C4: Uint8Array.prototype.constructor replaced.
{
  const u = fill(new Int8Array(6), 5);
  (Int8Array.prototype as any).constructor = Float64Array;
  show("C4", u.slice());
}
// C7: @@species on %TypedArray%.
{
  const TA = Object.getPrototypeOf(Int16Array);
  Object.defineProperty(TA, Symbol.species, {
    configurable: true,
    get() {
      return Uint32Array;
    },
  });
  const u = fill(new Int16Array(5), 7);
  show("C7", u.slice());
}
// C13: defineProperty of constructor on a typed-array prototype.
{
  Object.defineProperty(Uint16Array.prototype, "constructor", { value: Float32Array });
  show("C13", fill(new Uint16Array(4), 9).slice());
}
// C14: Reflect.defineProperty of @@species on a constructor.
{
  Reflect.defineProperty(Int32Array, Symbol.species, {
    get() {
      return Uint8Array;
    },
  });
  show("C14", fill(new Int32Array(4), 11).slice());
}
// C15: setPrototypeOf on a constructor: @@species found on the new parent.
{
  Object.setPrototypeOf(Float32Array, { [Symbol.species]: Uint8ClampedArray });
  show("C15", fill(new Float32Array(4), 13).slice());
}
// C20: a computed key that may name `constructor` on a typed-array prototype.
function pk(i: number): string {
  return i === 3 ? "constructor" : "p" + i;
}
{
  for (let i = 0; i < 4; i++) (Uint32Array.prototype as any)[pk(i)] = Int8Array;
  show("C20", fill(new Uint32Array(4), 17).slice());
}
