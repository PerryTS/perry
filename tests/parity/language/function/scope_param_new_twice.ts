// R-SCOPE-PARAM: `new C(x)` written twice in one function and in a loop: each
// construction seeds its own scope object from its own argument.
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }]; return k.length; }
class Counter {
  next: () => string;
  reset: (o: { n: number; name: string }) => void;
  constructor(state: { n: number; name: string }) {
    let calls = 0;
    this.next = () => { calls++; state = { n: state.n + 1, name: state.name }; return state.name + state.n + "/" + calls; };
    this.reset = (o) => { state = o; calls = 0; };
  }
}
function pair(x: { n: number; name: string }) {
  const a = new Counter(x);
  const b = new Counter(x);
  churn(3000);
  a.next(); a.next();
  const out = [a.next(), b.next()];
  b.reset({ n: 40, name: "r" });
  churn(3000);
  out.push(b.next(), a.next(), String(x.n));
  return out.join(" ");
}
console.log(pair({ n: 0, name: "p" }));
const all: Counter[] = [];
for (let i = 0; i < 300; i++) { all.push(new Counter({ n: i, name: "c" })); if (i % 50 === 0) churn(2000); }
let s = "";
for (let i = 0; i < 300; i += 37) s += all[i].next() + "," + all[i].next() + ";";
console.log(s);
