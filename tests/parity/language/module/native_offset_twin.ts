function h(m: any): any {                m.has("a"); return 1; }
// The padding above is the test: `has` here and `getInt8` in the helper stand at
// one source offset, and `rd` is inlined into this module with its offsets. The
// proven `Map.prototype.has` call says nothing about the object's own `getInt8`.
import { rd } from "./fixtures/native_offset_twin_helper.ts";
const m = new Map<string, number>([["a", 1]]);
const own: any = { getInt8(i: number) { return "own" + i; } };
console.log(h(m));
console.log(rd(own));
console.log(rd(new DataView(new ArrayBuffer(4))));
