// R-TA-BIRTH-PRIM: new K(x) with x any primitive makes an owner of ToIndex(x)
// length, or throws (ECMA-262 23.2.5.1, 7.1.22).
const on = process.argv.length > 0;
const pick = <A, B>(a: A, b: B): A | B => (on ? a : b);
function show(name: string, make: () => any): void {
  try {
    const a = make();
    a[0] = 300;
    a[7] = 9;
    a[8] = 5;
    console.log(name, a.length, a.byteLength, a.buffer.byteLength, a.byteOffset, a[0], a[7], a[8], a[-1]);
  } catch (e) {
    console.log(name, (e as Error).name, (e as Error).message);
  }
}
const digits = [8, 12];
const longText = "0000000000000000000000000008";
const values: [string, any][] = [
  ["undefined", undefined], ["null", null], ["true", true], ["false", false],
  ["'8'", "8"], ["built '8'", String(digits[0])], ["built '12'", "" + digits[1]],
  ["long", longText], ["''", ""], ["' 8 '", " 8 "], ["'0x8'", "0x8"], ["'abc'", "abc"],
  ["'8.9'", "8.9"], ["'-1'", "-1"], ["NaN", NaN], ["-0.5", -0.5], ["-0", -0], ["8.9", 8.9],
  ["-1", -1], ["Infinity", Infinity], ["bigint", 8n], ["symbol", Symbol("s")],
];
for (const [n, v] of values) {
  show("u8 " + n, () => new Uint8Array(v));
  show("f64 " + n, () => new Float64Array(v));
  show("c8 " + n, () => new Uint8ClampedArray(v));
  show("i32 " + n, () => new Int32Array(v));
}
for (const [n, v] of values) {
  try {
    const b = Buffer.alloc(v);
    b[0] = 300;
    console.log("alloc", n, b.length, b[0], b[8]);
  } catch (e) {
    console.log("alloc", n, (e as Error).name);
  }
}
// Each kind of argument at a site of its own, so each birth is proven alone.
const u = new Uint8Array(undefined as any);
u[0] = 1;
console.log("u", u.length, u[0]);
const z = new Uint16Array(null as any);
z[0] = 1;
console.log("z", z.length, z[0]);
const t = new Int32Array(true as any);
t[0] = 2 ** 31;
t[1] = 5;
console.log("t", t.length, t[0], t[1]);
const s = new Uint8Array(String(digits[0]) as any);
s[7] = 257;
s[8] = 1;
console.log("s", s.length, s[7], s[8]);
// The length side: the argument's Numbers are 8 alone, the length is 0.
const eightOrNot = pick(undefined, 8);
const e = new Uint8Array(eightOrNot as any);
e[3] = 7;
console.log("e", e.length, e[3], e[0]);
let sum = 0;
for (let i = 0; i < 8; i++) sum += e[i] === undefined ? 1 : 0;
console.log("e loop", sum);
const e2 = new Float64Array(pick(null, 8) as any);
for (let i = 0; i < 8; i++) e2[i] = i;
console.log("e2", e2.length, e2[7]);
const e3 = new Uint8Array(pick("3", 8) as any);
for (let i = 0; i < 8; i++) e3[i] = i + 1;
console.log("e3", e3.length, e3[2], e3[3], e3.join());
// Objects stay what they are.
const vo = new Uint8Array({ valueOf() { return 8; } } as any);
vo[0] = 1;
console.log("valueOf", vo.length, vo[0]);
const list = new Uint8Array(pick([1, 2, 3], undefined) as any);
list[1] = 9;
console.log("list", list.length, list[0], list[1], list[3]);
const ab = new ArrayBuffer(4);
const view = new Uint8Array(ab);
view[1] = 5;
const view2 = new Uint8Array(pick(ab, 8) as any);
view2[2] = 6;
console.log("view", view2.length, view2[1], view[2]);
const view3 = new Uint8Array(pick(ab, undefined) as any);
view3[3] = 7;
console.log("view3", view3.length, view[3]);
