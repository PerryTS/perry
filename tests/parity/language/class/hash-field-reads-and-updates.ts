// Reads, compound writes and ++ of private fields.
const attempt = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
class Counter {
  #n = 0;
  #s = "s";
  #big = 1n;
  #any: any = { valueOf: () => 4 };
  static #made = 0;
  static made() {
    return ++Counter.#made + Counter.#made++;
  }
  add(x: any) {
    this.#n += x;
    return this.#n;
  }
  bump() {
    return [this.#n++, ++this.#n, this.#n--, --this.#n].join();
  }
  text(x: any) {
    return (this.#s += x);
  }
  grow() {
    return [this.#big++, ++this.#big, this.#big--].join();
  }
  convert() {
    return [this.#any++, this.#any, --this.#any].join();
  }
  of(other: any) {
    return other.#n++ + other.#n;
  }
  arrow() {
    return [1, 2].map((x) => (this.#n += x)).join();
  }
  late(f: () => void) {
    this.#any = { valueOf: () => (f(), 1) };
    return this.#any++ + this.#any;
  }
  static is(o: any) {
    return #n in o;
  }
}
const c = new Counter();
console.log(c.add(2), c.add(1.5), c.bump(), c.text(1), c.text("t"), c.grow(), c.convert());
console.log(c.of(c), c.of(new Counter()), c.arrow(), Counter.made(), Counter.made());
console.log(c.late(() => c.add(100)), c.add(0), Counter.is(c), Counter.is({}));
console.log(c.add("x"), c.add(1), c.bump());
for (const other of [{}, null, 5, Object.create(c), new Proxy(c, {})]) {
  console.log(attempt(() => c.of(other)));
  console.log(attempt(() => Counter.prototype.add.call(other, 1)));
  console.log(attempt(() => Counter.prototype.bump.call(other)));
}

class Early {
  seen = attempt(() => this.up());
  #late = 5;
  up() {
    return this.#late++;
  }
}
const early = new Early();
console.log(early.seen, early.up(), early.up());

class Returns {
  constructor(o?: any) {
    return o;
  }
}
class Stamped extends Returns {
  #mark = 1;
  static bump(o: any) {
    o.#mark++;
    return ++o.#mark;
  }
}
const plain = {};
new Stamped(plain);
console.log(Stamped.bump(plain), Stamped.bump(plain), attempt(() => new Stamped(plain)));
console.log(attempt(() => Stamped.bump(new Returns())));

class Base {
  #x = 1;
  up() {
    return ++this.#x;
  }
}
class Derived extends Base {
  #x = 10;
  both() {
    return this.up() * 100 + this.#x++;
  }
}
const d = new Derived();
console.log(d.both(), d.both(), new Base().up());

const make = () =>
  class {
    #v = 0;
    up(o: any) {
      return ++o.#v;
    }
  };
const [A, B] = [make(), make()];
const a = new A();
console.log(a.up(a), a.up(a), attempt(() => a.up(new B())));
Object.freeze(a);
console.log(a.up(a));

class Accessors {
  #v = 1;
  get #w() {
    return this.#v * 2;
  }
  set #w(x) {
    this.#v = x;
  }
  get #ro() {
    return 1;
  }
  up() {
    return [this.#w++, ++this.#w, (this.#w += 1)].join();
  }
  bad() {
    // @ts-ignore
    return this.#ro++;
  }
}
const acc = new Accessors();
console.log(acc.up(), attempt(() => acc.bad()));

class Kept {
  #count = 0;
  #last: any = null;
  run(n: number) {
    for (let i = 0; i < n; i++) {
      this.#last = { i, prev: this.#last && this.#last.i, text: "t" + i };
      this.#count++;
      this.#count += this.#last.text.length;
    }
    return this.#count + this.#last.text + this.#last.prev;
  }
}
console.log(new Kept().run(500));
