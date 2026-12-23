// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=17148 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// #17148: the constructor `%TypedArray%.of` calls, and the `valueOf` of each
// element, can collect and move the values still to be stored. The callback of
// `from` can move an array-like source that is still being read.
const TypedArray: any = Object.getPrototypeOf(Uint8Array);
function churn(): number {
  const kept: any[] = [];
  for (let i = 0; i < 30; i++) kept.push({ i, s: "k" + i });
  return kept.length;
}
function Custom(this: any, n: number) {
  churn();
  return new Int16Array(n);
}
const boxed = (n: number) => ({ valueOf() { churn(); return n; } });
for (let round = 0; round < 5; round++) {
  const made = TypedArray.of.call(Custom, boxed(1), "2" + round, boxed(3), 4);
  console.log(made.constructor.name, made.length, made.join());
}
console.log(Uint8Array.from([boxed(1), boxed(2)] as any, (x: any) => { churn(); return x; }).join());
for (const C of [Uint8Array, Int16Array, Custom] as any[]) {
  const from = () => TypedArray.from.call(
    C,
    { length: 4, 0: boxed(5), 1: "6", 2: boxed(7), 3: 8 },
    (x: any, i: number) => { churn(); return i === 1 ? boxed(60) : x; },
  );
  console.log(from().join(), from().join());
}
