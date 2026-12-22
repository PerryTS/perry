// `mk` is inlined twice: one Array may be stored as int32 words, the other may
// not. `fill3` is inlined with an Array that was never such a birth.
function mk() { return new Array(8).fill(0); }
const a: number[] = mk();
function put(i: number, v: number) { a[i & 7] = v & 255; }
function get(i: number): number { return a[i & 7] | 0; }
let s = 0;
for (let i = 0; i < 100; i++) { put(i, i * 3); s = (s + get(i + 1)) | 0; }
console.log(s, a.length);
const b: any = mk(); b[1] = 0.5; console.log(JSON.stringify(b), b[1], b.indexOf(0.5), b.join());
function fill3(x: any) { return x.fill(3); }
const c: any = fill3(new Array(8)); for (let i = 0; i < 9; i++) c[i & 7] = i | 0;
console.log(JSON.stringify(fill3([1, 2])), c[0], fill3({ fill(n: number) { return "own" + n; } }));
