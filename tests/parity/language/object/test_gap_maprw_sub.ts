// @ts-nocheck
// MAPRW: Map subclass instances override get/set; a plain Map shares the site.
class Counting extends Map {
  constructor() { super(); this.n = 0; }
  get(k) { this.n++; return "sub:" + super.get(k); }
  set(k, v) { this.n++; return super.set(k, v * 2); }
}
const maps = [new Map(), new Counting()];
for (let i = 0; i < 4; i++) {
  const m = maps[i & 1];
  m.set("a", i);
  console.log(m.get("a"));
}
console.log(maps[1].n);
class Plain extends Map {}
const p = new Plain();
p.set("q", 1);
console.log(p.get("q"), p.set("r", 2) === p);
