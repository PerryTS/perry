// R-TA-INT-LANE / R-TA-STORE-LANE: an element store whose key may be a string
// at run time. The exit stores an ordinary property, which gets the value
// itself: an exact int32 as its Number, any other value unconverted.
function put(a: any, i: any, v: any) { a[i] = v | 0; }
function keep(a: any, i: any, v: any) { return (a[i] = v | 0); }
function sum(a: any, i: any, v: any) { a[i] = (v | 0) + (v | 0); }
function raw(a: any, i: any, v: any) { a[i] = v * 0.5; }
const kinds = [Int8Array, Uint8Array, Int16Array, Uint16Array, Int32Array, Uint32Array, Uint8ClampedArray, Float32Array, Float64Array];
for (const K of kinds) {
  const a: any = new K(4);
  put(a, 1, 300.7); put(a, "foo", 300.7); put(a, "2", -5); put(a, 9, 1); put(a, -1, 77); put(a, 1.5, 78);
  const r = [keep(a, 3, 1e10), keep(a, "bar", 2147483648), keep(a, "0", "17")];
  sum(a, "big", 2147483647); sum(a, 0, 2147483647);
  raw(a, "half", 3); raw(a, 2, 5);
  console.log(K.name, Array.from(a).join(","), a.foo, a.bar, a.big, a.half, a["-1"], a["1.5"], a[9], r.join(","), Object.keys(a).join(","));
}
// One kind, so the owner is proven: an element copied under a key that may be
// a string. A read that missed gives `undefined`, which the exit's property
// and the assignment's value get as it is; the element gets 0.
const u = new Uint8Array(4);
const s = new Uint8Array(4);
for (let q = 0; q < 4; q++) s[q] = 10 + q;
function cp(k: any, i: number): void { u[k] = s[i]; }
function cpv(k: any, i: number): any { return (u[k] = s[i]); }
function cpn(k: number, i: number): any { return (u[k] = s[i]); }
function add(k: any, i: number): any { return (u[k] = s[i] + 1); }
function pv(k: any, v: any): any { return (u[k] = v | 0); }
u[3] = 9;
cp(0, 1); cp("miss", 99); cp("hit", 2); cp(3, 99);
const rs = [cpv(1, 3), cpv(1, 99), cpv("m2", 99), cpv("h2", 0), cpn(2, 99), cpn(2, 1), cpn(7, 99), add("a1", 99), add("a2", 1), add(2, 99), pv("p", 300.5), pv(0, 300.5), pv(8, 1)];
console.log(Array.from(u).join(","), (u as any).miss, (u as any).hit, (u as any).m2, (u as any).h2, (u as any).a1, (u as any).a2, (u as any).p, "miss" in u, "m2" in u);
console.log(rs.map(String).join(","), Object.keys(u).join(","));
