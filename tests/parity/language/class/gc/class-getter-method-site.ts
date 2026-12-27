// parity-env: PERRY_GC_SCHEDULE_SEED=41
// A class getter read at a method-call site (`l.push(...)` on a receiver whose
// type is not known) runs inside the runtime's class prototype chain walk.
// The getter allocates enough to collect, so a moving collection relocates the
// receiver and the key while the walk is on the stack; the read must continue
// with the moved receiver, not the copy from before the getter.
let sink: any[] = [];
function churn(): void {
  for (let i = 0; i < 300; i++) sink[i] = { a: i, b: [i, i + 1] };
  sink = [];
}
const seen: number[] = [];
class Log {
  get push(): any {
    churn();
    return (e: any): void => {
      seen[seen.length] = e.a + e.b;
    };
  }
}
function add(l: any, i: number): void {
  l.push({ a: i, b: 2 });
}
const plain: any[] = [];

const log = new Log();
for (let i = 0; i < 6; i++) add(log, i);
let total = 0;
for (let i = 0; i < seen.length; i++) total += seen[i];
console.log(total + plain.length);
