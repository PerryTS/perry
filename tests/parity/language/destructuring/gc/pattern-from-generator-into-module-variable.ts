// parity-env: PERRY_GC_SCHEDULE_SEED=41 PERRY_GC_SCHEDULE_ALLOC_KB=0
// The generator is live across the suspended step only through the pattern's
// own iterator record, the one GC root of `next()`.
let target: any;
function* pair(): any {
  yield { n: 1 };
  yield { n: 2 };
}
function assign(): any {
  [target] = pair();
  return target;
}
function assignLocal(): any {
  let local: any;
  [local] = pair();
  return local;
}
let sum = 0;
for (let i = 0; i < 40; i++) sum += assign().n + assignLocal().n;
console.log(sum, target);
