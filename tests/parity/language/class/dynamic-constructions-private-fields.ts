// A private method keeps the class off a fixed layout. The first instance comes
// from a construction that names no class, and has its private fields where
// `new` puts them.
class Branded {
  #a = 1; #b = "b"; #c = [1]; #d = 4; #e = { e: 5 }; #f = 6;
  #twice(n: number) { return n * 2; }
  run() {
    this.#f += this.#twice(this.#d);
    this.#c.push(this.#f);
    this.#e = { e: this.#e.e + 1 };
    return [this.#a, this.#b, this.#c, this.#d, this.#e.e, this.#f].join();
  }
}
class Child extends Branded {
  #g = 7; #h = "h"; #i = [9]; #j = 10;
  more() {
    this.#g += this.#i.length + this.#j;
    return this.run() + "|" + this.#g + this.#h + this.#i;
  }
}
const kinds: any[] = [Branded, Child, Object];
const at = process.argv.length - 2;
const make = (K: any, how: number) => how ? new K() : Reflect.construct(K, []);
const made = [make(kinds[at], 0), make(kinds[at], 0), make(kinds[at], 1), new Branded()] as Branded[];
const children = [make(kinds[at + 1], 0), make(kinds[at + 1], 1), new Child()] as Child[];
const junk: object[] = [];
for (let i = 0; i < 2000; i++) junk.push({ i, s: "x" + i });
for (const b of made) console.log(b.run(), b.run(), Object.keys(b).length);
for (const c of children) console.log(c.more(), c.run(), c.more());
console.log(junk.length);
