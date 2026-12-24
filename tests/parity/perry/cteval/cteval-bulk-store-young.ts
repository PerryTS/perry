// parity-env: PERRY_CTEVAL=1
// fill and reverse rewrite the slots of an imaged module array in bulk. The
// young object they publish must stay reachable: the array lives in the
// program image, which no collector traces unless the cell is remembered.
import { filled, reversed } from "./fixtures/bulk_store.ts";

let keep: unknown[] = [];
function churn(rounds: number): number {
  let total = 0;
  for (let i = 0; i < rounds; i++) {
    const o = { i, s: "churn-" + i, t: [i, i + 1] };
    keep.push(o);
    if (keep.length > 2000) keep = [];
    total += o.t.length;
  }
  return total;
}

const tag = (filled.length * 7).toString();
filled.fill({ tag: "fill-" + tag, n: filled.length } as never);
reversed[0] = { tag: "rev-" + tag, n: 1 } as never;
reversed.reverse();

console.log(churn(3000000));
console.log(JSON.stringify(filled));
console.log(JSON.stringify(reversed));
filled.fill({ tag: "again-" + tag, n: 2 } as never);
console.log(churn(1000000));
console.log(JSON.stringify(filled), JSON.stringify(reversed));
