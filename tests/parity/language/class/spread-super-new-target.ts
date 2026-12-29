// `super(...args)` into a builtin inside a constructor that reads new.target:
// the instance is one of the class under construction, not of the class whose
// constructor contains the `new`.
import * as L from "./fixtures/spread_super/classes.ts";
const N = ["T1", "T2", "T3", "M1", "M2", "M3", "A1", "E1", "P1", "U1", "W1", "S1", "X1"];
class TL extends Set<any> { constructor(...a: any[]) { super(...a); } }
class AL extends Array<any> { x = 1; constructor(...a: any[]) { super(...a); } }
class QL { h: any; g: any; n: any; constructor() { this.n = new.target!.name; this.h = new TL([1, 2]); this.g = new AL(1, 2, 3); } }
class Below extends QL { constructor(...a: any[]) { super(...(a as [])); } }
for (let round = 0; round < 3; round++) {
  for (let k = 0; k < N.length; k++) {
    const q = new L.Q(k);
    console.log(N[k], q.n, q.h.constructor.name, q.h instanceof (L as any)[N[k]], q.h.size ?? q.h.length);
  }
  for (const K of [QL, Below]) { const q = new K(); console.log(q.n, q.h.constructor.name, q.h.size, q.g.constructor.name, q.g.length, q.g.x, q.g instanceof AL); }
}
