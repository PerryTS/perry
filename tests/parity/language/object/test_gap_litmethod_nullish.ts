// LITMETHOD: a proven own-method call on a receiver that may be undefined/null.
// The nullish edge throws the member read's TypeError before any argument runs.
function mk(a: number) {
  return { a, m(x: number) { return x + this.a; } };
}
const pool: any[] = [mk(1), mk(2), undefined, mk(3), null];
let log: string[] = [];
function arg(v: number) { log.push("arg" + v); return v; }
let s = 0;
for (let i = 0; i < 10; i++) {
  const o = pool[i % 5];
  try {
    s += o.m(arg(i));
  } catch (e: any) {
    log.push((e instanceof TypeError) + ":" + e.message);
  }
}
console.log(s);
console.log(log.join("|"));
// a hole read past the end
const p2 = [mk(10), mk(20)];
for (let i = 0; i < 3; i++) {
  const o = p2[i];
  try { console.log(o.m(i)); } catch (e: any) { console.log(e instanceof TypeError, e.message); }
}
