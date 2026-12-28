// parity-env: PERRY_GC_SCHEDULE_SEED=41 PERRY_GC_SCHEDULE_RATE=0.005 PERRY_GC_SCHEDULE_ALLOC_KB=0
// GC roots merged at a phi, one arm the initial `null` (or another constant),
// live across collecting calls, then read after the merge: `o` in `merged`
// (also through a `try`), `cur` in `mergedLoop`. Each stored root is the
// opaque root box until rewrite-statepoints-for-gc; a merge of a box with the
// null constant used to give RS4GC a `.base` phi with a null arm instead.
// Under a seeded, evacuating schedule every collection here moves `o`/`cur`,
// so a merged root that was not relocated reads a moved object's old address.
// (Fields written out: node runs this file with types stripped, which has no
// parameter properties.)
class P {
  x: number;
  tag: string;
  constructor(x: number, tag: string) { this.x = x; this.tag = tag; }
  step(): number { const a = this.x; churn(8); return a + this.tag.length + this.x; }
}
function churn(n: number): number { let s = 0; for (let i = 0; i < n; i++) { const a = [i, { k: i }, "s" + i]; s += a.length; } return s; }
function merged(flag: boolean, i: number): number {
  let o: P | null = null;
  if (flag) o = new P(i, "a" + i); else if (i % 3 === 0) o = new P(-i, "b" + i);
  churn(32);
  return o === null ? 0 : o.x + o.tag.length + o.step();
}
function mergedLoop(n: number): number {
  let cur = new P(0, "s"); let acc = 0;
  for (let i = 0; i < n; i++) { cur = (i & 1) ? new P(i, "o" + i) : new P(-i, "e" + i); churn(16); acc += cur.x + cur.tag.length + cur.step(); }
  return acc;
}
function inTry(i: number): number { try { return merged(i % 2 === 0, i); } catch { return -1; } }
let total = 0; for (let i = 0; i < 3000; i++) total += merged(i % 2 === 0, i) + inTry(i);
console.log(total + mergedLoop(3000));
