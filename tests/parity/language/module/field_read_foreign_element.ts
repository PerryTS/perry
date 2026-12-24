// `this.d[i]` in the helper stands at the offset of `ints[i]` here. The read
// `g.get(i)` becomes must not take the typed-array proof of `ints[i]`.
import { G } from "./fixtures/field_read_foreign_element_helper.ts";
const ints = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
function it(k: number) { let s = 0; for (let i = 0; i < 8; i++) s = (s + ints[i]) | 0; return s + k; }
console.log(it(1));
function go(g: G) { let s = ""; for (let k = 0; k < 2; k++) for (let i = 0; i < 8; i++) s += g.get(i) + ","; return s; }
console.log(go(new G(3)));
