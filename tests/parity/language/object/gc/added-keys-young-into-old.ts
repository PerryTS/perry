// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=1 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// Stores that add keys to objects of every age: the values are young objects,
// arrays and strings, the receivers were just born or survived collections.
// A collection may run before, between and after the adds of one object.
// These two hold every added key, which gives the keys a fixed slot in the
// whole program: only then does a store site have a path of its own.
const all: any = { keya: 0, keyb: 0, keyc: 0, keyd: 0, keye: 0 };
const allPoint: any = { tag: 0, first: 0, second: 0, third: 0, fourth: 0 };
let churned = 0;
function churn(n: number) { for (let i = 0; i < n; i++) churned += [i, { i }].length; }
function fill(o: any, i: number) {
  o.keya = { at: i };
  o.keyb = [i, { deep: i }];
  o.keyc = "text of " + i;
  o.keyd = i;
  o.keye = () => o.keyd + i;
}
function check(o: any, i: number): number {
  const ok = o.keya.at === i && o.keyb[0] === i && o.keyb[1].deep === i && o.keyc === "text of " + i
    && o.keyd === i && o.keye() === i + i && Object.keys(o).join() === "keya,keyb,keyc,keyd,keye";
  return ok ? 0 : 1;
}
class Point {
  tag = "p";
  set(i: number) { const s: any = this; s.first = { at: i }; s.second = [i, { deep: i }]; s.third = "text of " + i; s.fourth = i; }
}
function checkPoint(p: any, i: number): number {
  return p.tag === "p" && p.first.at === i && p.second[1].deep === i && p.third === "text of " + i && p.fourth === i
    && Object.keys(p).join() === "tag,first,second,third,fourth" ? 0 : 1;
}
const tests: Record<string, (n: number) => number> = {
  bornNow(n) {
    let bad = 0; const kept: any[] = [];
    for (let i = 0; i < n; i++) { const o: any = {}; fill(o, i); kept.push(o); }
    churn(50);
    for (let i = 0; i < n; i++) bad += check(kept[i], i);
    return bad;
  },
  old(n) {
    let bad = 0; const kept: any[] = [];
    for (let i = 0; i < n; i++) { const o: any = {}; kept.push(o); }
    churn(200);
    for (let i = 0; i < n; i++) { const o: any = kept[i]; fill(o, i); }
    churn(200);
    for (let i = 0; i < n; i++) bad += check(kept[i], i);
    return bad;
  },
  halfFilledThenOld(n) {
    let bad = 0; const kept: any[] = [];
    for (let i = 0; i < n; i++) { const o: any = {}; o.keya = { at: -1 }; o.keyb = null; kept.push(o); }
    churn(200);
    for (let i = 0; i < n; i++) { const o: any = kept[i]; fill(o, i); }
    churn(200);
    for (let i = 0; i < n; i++) bad += check(kept[i], i);
    return bad;
  },
  collectionsBetweenAdds(n) {
    let bad = 0; const kept: any[] = [];
    for (let i = 0; i < n; i++) {
      const o: any = {}; kept.push(o);
      o.keya = { at: i }; churn(5); o.keyb = [i, { deep: i }]; churn(5); o.keyc = "text of " + i; churn(5); o.keyd = i; o.keye = () => o.keyd + i;
    }
    churn(100);
    for (let i = 0; i < n; i++) bad += check(kept[i], i);
    return bad;
  },
  methods(n) {
    let bad = 0; const kept: any[] = [];
    for (let i = 0; i < n; i++) { const p: any = new Point(); if (i & 1) p.set(i); kept.push(p); }
    churn(200);
    for (let i = 0; i < n; i += 2) { const p: any = kept[i]; p.set(i); }
    churn(200);
    for (let i = 0; i < n; i++) bad += checkPoint(kept[i], i);
    return bad;
  },
};
for (const name in tests) console.log(name, "wrong:", tests[name](200));
console.log(churned, Object.keys(all).length + Object.keys(allPoint).length);
