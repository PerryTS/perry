// R-SCOPE-PARAM: a derived constructor whose parameter is captured and written
// by closures made before and after `super(...)` returns.
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }]; return k.length; }
class Base {
  log: string[] = [];
  make: () => { id: number };
  constructor(make: () => { id: number }) { this.make = make; this.log.push("base:" + make().id); churn(1500); }
}
class Derived extends Base {
  step: () => number;
  constructor(item: { id: number }, other: { id: number } = { id: item.id * 2 }) {
    let turns = 0;
    super(() => { turns++; item = { id: item.id + 1 }; return item; });
    this.step = () => { turns++; const t = item; item = other; other = t; return item.id * 1000 + other.id + turns / 100; };
    churn(1500);
    this.log.push("derived:" + item.id + ":" + other.id);
  }
}
const d = new Derived({ id: 3 });
churn(4000);
console.log(d.log.join(" "), d.make().id, d.step(), d.step(), d.make().id);
const e = new Derived({ id: 10 }, { id: 77 });
console.log(e.log.join(" "), e.step(), e.make().id, d.step());
class Deeper extends Derived {
  constructor(seed: { id: number }) {
    let n = 0;
    super(seed, seed);
    this.make = () => { n++; seed = { id: seed.id + n }; return seed; };
  }
}
const f = new Deeper({ id: 5 });
console.log(f.log.join(" "), f.make().id, f.make().id, f.step());
