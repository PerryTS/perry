// A function that takes a `number[]` beside typed arrays tests its arguments on
// entry. The test must see every change of the array between two calls.
function mix(lr: number[], off: number, P: Int32Array, S: Int32Array): number {
  let n: number;
  let l = lr[off];
  let r = lr[off + 1];
  l ^= P[0];
  let i = 0;
  while (i < 4) {
    n = S[l >>> 28];
    n += S[0x10 | ((l >> 16) & 0xf)];
    r ^= n ^ P[++i];
    n = S[r >>> 28];
    n ^= S[0x20 | ((r >> 8) & 0xf)];
    l ^= n ^ P[++i];
  }
  lr[off] = r ^ P[5];
  lr[off + 1] = l;
  return l + r;
}
const P = new Int32Array(6);
const S = new Int32Array(64);
for (let i = 0; i < P.length; i++) P[i] = (i * 40503 + 7) | 0;
for (let i = 0; i < S.length; i++) S[i] = (i * 2654435761) | 0;
const show = (label: string, a: any): void => console.log(label, a.length, JSON.stringify(Array.from(a)));

const a: number[] = [1.5, 2.5, 3.5, 4.5];
mix(a, 0, P, S); show("numbers", a);
mix(a, 0, P, S); show("again", a);
(a as any)[3] = "far";
mix(a, 0, P, S); show("string elsewhere", a);
(a as any)[1] = "7";
mix(a, 0, P, S); show("string in use", a);
a[1] = 7; a[3] = 4;
mix(a, 0, P, S); show("numbers once more", a);
(a as any)[1] = { valueOf() { return 8; } };
mix(a, 0, P, S); show("object in use", a);
delete a[0];
mix(a, 0, P, S); show("hole", a);
a.length = 1;
mix(a, 0, P, S); show("shortened", a);
a.length = 5;
mix(a, 0, P, S); show("lengthened", a);

const b: number[] = [];
for (let i = 0; i < 40; i++) b.push(i / 4);
mix(b, 0, P, S); show("pushed", b);
(b as any).push(null);
mix(b, 0, P, S); show("null pushed", b);
b.pop();
mix(b, 0, P, S); show("popped", b);
(b as any).fill("s", 1, 12);
mix(b, 0, P, S); show("filled", b);
b.splice(1, 11);
mix(b, 0, P, S); show("spliced", b);
(b as any).unshift(undefined);
mix(b, 0, P, S); show("unshifted", b);
b.sort();
mix(b, 0, P, S); show("sorted", b);

const c: number[] = [1, 2, 3];
let gets = 0;
Object.defineProperty(c, 0, { get() { gets++; return 5; }, set() { }, enumerable: true, configurable: true });
mix(c, 0, P, S); show("getter", c); console.log("getter ran", gets > 0);
const d: number[] = [1, 2, 3];
Object.freeze(d);
try { mix(d, 0, P, S); } catch (e) { console.log((e as Error).name); }
show("frozen", d);
