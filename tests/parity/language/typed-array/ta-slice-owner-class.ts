// R-TA-SLICE-OWNER (ta_slice.rs): a class body's own implicit
// `prototype.constructor` is a definition on the class's prototype, not on
// a typed-array object: it must not refuse the plain slice below (C18,
// proven). The subclass instance's own slice is refused (S3: its
// constructor is the class).
class Rgb extends Uint8Array {
  red(): number {
    return this[0];
  }
}
class Pal extends Uint8Array {
  constructor(n: number) {
    super(n);
  }
}
function c18(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) {
    r[i] = (r[i] + 1) & 255;
    s = (s * 31 + r[i]) >>> 0;
  }
  return s;
}
const u = new Uint8Array(48);
for (let i = 0; i < u.length; i++) u[i] = i * 11;
const r = u.slice(4, 36);
console.log("C18", c18(r), r.length, u[4]);
const x = new Rgb(4);
x[0] = 9;
const xs = x.slice();
console.log("sub", xs.constructor.name, xs.length, (xs as any).red(), new Pal(3).slice().constructor.name);
