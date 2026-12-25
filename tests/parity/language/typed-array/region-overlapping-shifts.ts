// Elements moved inside one array and between two views of one buffer, up and
// down, by 1 to 8 places: the copied ranges overlap, or end at the array's end.
type A = any;
function up(a: A, n: number, d: number): void { for (let i = 0; i < n; i++) a[i + d] = a[i]; }
function upFromTop(a: A, n: number, d: number): void { for (let i = n - 1; i >= 0; i--) a[i + d] = a[i]; }
function down(a: A, n: number, d: number): void { for (let i = 0; i < n; i++) a[i] = a[i + d]; }
function downFromTop(a: A, n: number, d: number): void { for (let i = n - 1; i >= 0; i--) a[i] = a[i + d]; }
function pairs(a: A, b: A, g: number, n: number): void {
  for (let j = n; j > 0; j--) { a[g + 2 * j] = b[g + 2 * (j - 1)]; a[g + 1 + 2 * j] = b[g + 1 + 2 * (j - 1)]; }
}
function next(a: Uint32Array, n: number): void { for (let i = 0; i < n; i++) a[i + 1] = a[i]; }
function previous(a: Float64Array, n: number): void { for (let i = 0; i < n; i++) a[i] = a[i + 1]; }
const kinds: [string, any][] = [
  ["Int8", Int8Array], ["Uint8", Uint8Array], ["Clamped", Uint8ClampedArray], ["Int16", Int16Array], ["Uint16", Uint16Array],
  ["Int32", Int32Array], ["Uint32", Uint32Array], ["Float32", Float32Array], ["Float64", Float64Array],
];
const lengths = [0, 1, 7, 8, 9, 15, 16, 17, 35, 36, 37, 40];
function sum(buffer: ArrayBuffer): number {
  const b = new Uint8Array(buffer); let h = 2166136261;
  for (let i = 0; i < b.length; i++) h = Math.imul(h ^ b[i], 16777619) >>> 0;
  return h;
}
function fill(a: A): void { for (let i = 0; i < a.length; i++) a[i] = (i * 37 + 11) % 251; }
for (const [name, T] of kinds) {
  const size = T.BYTES_PER_ELEMENT;
  for (const [form, f] of [["up", up], ["upFromTop", upFromTop], ["down", down], ["downFromTop", downFromTop]] as [string, any][]) {
    let line = "";
    for (let d = 1; d <= 8; d++) {
      let h = 0;
      for (const n of lengths) {
        // The array ends with the last element moved, or one before it.
        for (const short of [0, 1]) {
          const buffer = new ArrayBuffer((n + d + 4) * size);
          fill(new T(buffer));
          f(new T(buffer, 2 * size, Math.max(0, n + d - short)), n, d);
          h = (Math.imul(h, 31) + sum(buffer)) >>> 0;
        }
      }
      line += " " + h;
    }
    console.log(name, form + line);
  }
  let line = "";
  for (let shift = 0; shift < 5; shift++) for (const n of [1, 8, 18, 36]) {
    const buffer = new ArrayBuffer(100 * size);
    fill(new T(buffer));
    pairs(new T(buffer, shift * size, 90), new T(buffer, 2 * size, 90), 3, n);
    line += " " + sum(buffer);
  }
  console.log(name, "views" + line);
}
for (const n of lengths) {
  const a = new Uint32Array(n + 1), b = new Float64Array(n + 1);
  fill(a); fill(b); next(a, n); previous(b, n);
  console.log(n, sum(a.buffer), sum(b.buffer));
}
