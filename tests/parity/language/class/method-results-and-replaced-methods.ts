// Calls of private methods with a Boolean result, and calls of public methods
// that something replaced, on receivers whose class the compiler knows.
class Gate {
  #open = true;
  #n = 0;
  #isOpen() { return this.#open; }
  #positive(n: number) { return n > 0; }
  #both(n: number) { return this.#isOpen() && this.#positive(n); }
  #maybe(n: any) { if (n > 2) return true; }
  #text(n: number) { return n ? "yes" : ""; }
  #throws(n: number): boolean { if (n === 3) throw new RangeError("three"); return n !== 1; }
  #never(): boolean { return !this.#open; }
  walk(n: any) {
    let out = "";
    if (this.#positive(n)) out += "p";
    if (!this.#positive(n)) out += "q";
    if (this.#both(n)) out += "b";
    if (this.#maybe(n)) out += "m"; else out += "n";
    if (this.#text(n)) out += "t";
    out += this.#positive(n) ? 1 : 0;
    out += this.#both(n) && "x";
    out += this.#never() || "y";
    while (this.#positive(n - this.#n)) this.#n++;
    try { if (this.#throws(n)) out += "w"; } catch (e) { out += (e as Error).message; }
    out += this.#positive(n);
    this.#open = n !== 2;
    return out + this.#n;
  }
}
const gate = new Gate();
for (const n of [0, 1, 2, 3, -1, NaN, "5", undefined, 2]) console.log(String(n), gate.walk(n));

// Replaced on the instance, on the prototype, and overridden.
class Shape {
  #side = 3;
  area() { return this.#side * this.#side; }
  twice() { return this.area() * 2; }
  grow(n: number) { this.#side += n; return this; }
}
class Square extends Shape {
  #side = "square";
  area() { return super.area() + 100; }
  name() { return this.#side; }
}
const shape = new Shape(), square = new Square();
const line = () => [shape.area(), shape.twice(), square.area(), square.twice(), square.name()].join();
console.log(line());
(shape as any).area = () => 7;
console.log(line());
const area = Shape.prototype.area;
Shape.prototype.area = function () { return area.call(this) + 0.5; };
console.log(line());
delete (shape as any).area;
console.log(line(), shape.grow(2).area(), square.grow(1).twice());

// A getter that changes the shape of its own object between two accesses.
class Moves {
  [key: string]: any;
  a = 1;
  #p = 10;
  #q = { v: 20 };
  get noisy() {
    this["k" + this.#p] = this.#p;
    if (this.#p === 12) delete (this as any).a;
    if (this.#p === 13) Object.defineProperty(this, "b", { value: 1, enumerable: false });
    return this.#p;
  }
  step() {
    const before = this.#p;
    const seen = this.noisy;
    this.#p = before + 1;
    this.#q = { v: this.#q.v + seen };
    return [before, seen, this.#p, this.#q.v].join();
  }
}
const moves = new Moves();
for (let i = 0; i < 6; i++) console.log(moves.step(), Object.keys(moves).join());

// One method with a receiver the compiler knows and one it does not.
class Shared {
  total = 0;
  names: string[] = [];
  add(n: number, name: string) { this.total += n; this.names.push(name); return this.total; }
}
const shared = new Shared();
const other: any = { names: [], total: "s" };
const unknown = JSON.parse('{"total":5,"names":["j"]}');
for (let i = 0; i < 4; i++) {
  shared.add(i, "n" + i);
  Shared.prototype.add.call(other, i, "o" + i);
  Shared.prototype.add.call(unknown, i, "u" + i);
}
console.log(JSON.stringify([shared, other, unknown]));
