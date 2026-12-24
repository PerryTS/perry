// `fill` in the helper stands at the offset of the `fill` of `a`, whose Array is
// stored as int32 words; the helper's Array holds 0.5.
import { mk } from "./fixtures/at_rest_fill_offset_twin_helper.ts";
const a = new Array(8).fill(0);
function put(i: number, v: number) { a[i & 7] = v & 255; }
function get(i: number): number { return a[i & 7] | 0; }
let s = 0;
for (let i = 0; i < 100; i++) { put(i, i * 3); s = (s + get(i + 1)) | 0; }
console.log(s, a.length);
const b: any = mk(); console.log(JSON.stringify(b), b[1], b.indexOf(0.5), b.join());
