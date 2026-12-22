// A computed-key field is an own property defined at its declaration. The
// named fields after it, and a subclass's, read their own values.
const local = Symbol("local");
class WellKnown { x = 1; [Symbol.toStringTag] = "Tag"; y = 2; sum() { return this.x + this.y; } }
class Local { x = 1; [local] = "L"; y = 2; sum() { return this.x + this.y; } }
class Joined { x = 1; ["k" + 1] = "K"; y = 2; z = 3; sum() { return this.x + this.y + this.z; } }
class Index { x = 1; [0] = "zero"; y = 2; sum() { return this.x + this.y; } }
class Sub extends Local { z = 4; total() { return this.sum() + this.z; } }
class Stored { x = 1; [local] = "S"; n: number; constructor(n: number) { this.n = n; } sum() { return this.x + this.n; } }

const kept: any[] = [];
for (let i = 0; i < 3; i++) {
  const a = new WellKnown(), b = new Local(), c = new Joined(), d = new Index(), e = new Sub(), f = new Stored(i);
  b.y += i;
  kept.push(a, b, c, d, e, f);
  console.log(a.sum(), b.sum(), c.sum(), d.sum(), e.total(), f.sum(), a.y, b.y, c.z, d.y, e.y, e.z, f.n);
}
console.log(kept.map((o) => o.sum()).join(), kept.map((o) => o.y).join());
console.log(kept[0], kept[1], kept[2], kept[3], kept[4], kept[5]);
