// A module-level array literal of constants in an imported module is imaged
// into the binary by compile-time evaluation (the entry module is never a
// candidate, so the arrays live in fixtures/imaged_fill_slots.ts), so it is
// old from the start. A bulk rebuild (fill,
// reverse) of it must still remember the fresh young child it now holds, or
// the next minor collection loses that child.

import { fillSlots, reverseSlots } from "./fixtures/imaged_fill_slots.ts";

let sink: any[] = [];

// Allocation pressure: several minors' worth of short-lived garbage.
function churn(round: number): number {
  let total = 0;
  for (let k = 0; k < 6; k++) {
    sink = [];
    for (let i = 0; i < 20000; i++) {
      sink.push({ a: i, b: round, c: 'x' + (i & 255) });
    }
    total += sink.length;
  }
  sink = [];
  return total;
}

function fillRound(round: number): string {
  fillSlots.fill({ v: round, tag: 'fill' + round });
  churn(round);
  let sum = 0;
  let bad = 0;
  for (let i = 0; i < fillSlots.length; i++) {
    const e = fillSlots[i];
    if (e === null || typeof e !== 'object' || e.v !== round || e.tag !== 'fill' + round) bad++;
    else sum += e.v;
  }
  return round + ':' + sum + ':' + bad;
}

function reverseRound(round: number): string {
  const half = reverseSlots.length / 2;
  reverseSlots.fill({ v: round, tag: 'first' + round }, 0, half);
  reverseSlots.fill({ v: -round, tag: 'second' + round }, half);
  reverseSlots.reverse();
  churn(round);
  let bad = 0;
  let sum = 0;
  for (let i = 0; i < reverseSlots.length; i++) {
    const e = reverseSlots[i];
    const wantFirst = i >= half;
    if (e === null || typeof e !== 'object') { bad++; continue; }
    if (wantFirst ? (e.v !== round || e.tag !== 'first' + round) : (e.v !== -round || e.tag !== 'second' + round)) bad++;
    else sum += e.v;
  }
  reverseSlots.reverse();
  churn(round + 1);
  for (let i = 0; i < reverseSlots.length; i++) {
    const e = reverseSlots[i];
    const wantFirst = i < half;
    if (e === null || typeof e !== 'object') { bad++; continue; }
    if (wantFirst ? (e.v !== round || e.tag !== 'first' + round) : (e.v !== -round || e.tag !== 'second' + round)) bad++;
  }
  return round + ':' + sum + ':' + bad;
}

const out: string[] = [];
for (let r = 1; r <= 12; r++) {
  out.push('fill ' + fillRound(r));
  out.push('reverse ' + reverseRound(r));
}
console.log(out.join('\n'));
