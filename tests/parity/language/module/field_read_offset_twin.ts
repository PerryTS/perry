// `get` is proven an element read of its receiver. The call of `foo` inlined
// from the helper must not be one, although it stood at the offset of `get`.
import { rd } from "./fixtures/field_read_offset_twin_helper.ts";
class G { d: number[]; constructor(n: number) { this.d = []; for (let i = 0; i < n; i++) this.d.push(i * 3); } get(i: number) { return this.d[i]; } }
function sum(g: G, n: number) { let s = 0; for (let k = 0; k < 3; k++) for (let i = 0; i < n; i++) s += g.get(i); return s; }
console.log(sum(new G(8), 8));
console.log(rd({ d: [7, 8, 9], foo(i: number) { return "own" + i; } }, 1));
