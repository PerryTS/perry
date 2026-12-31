// Private fields of receivers whose class the compiler knows: every way to
// allocate the object, every order of the fields, every kind of value.
class Wide {
  first = "f";
  #a = 1;
  second = "s";
  #b = "b";
  #c: number[] = [];
  #d: object | null = null;
  #e = -0;
  #f = 1.5;
  #g = 10n;
  #h = true;
  #i: undefined | string;
  third = "t";
  #j = { deep: { n: 1 } };
  param: string;
  other: number;
  constructor(param: string, other = 7) {
    this.param = param;
    this.other = other;
    this.#a += other;
  }
  add(n: number) {
    this.#a += n;
    this.#c.push(n);
    this.#e--;
    this.#f *= 2;
    this.#g++;
    this.#h = !this.#h;
    this.#i = "i" + n;
    this.#d = { n };
    this.#j.deep.n += n;
    return this;
  }
  show() {
    return JSON.stringify([
      this.first, this.#a, this.second, this.#b, this.#c, this.#d, Object.is(this.#e, -0), this.#e,
      this.#f, String(this.#g), this.#h, this.#i, this.third, this.#j, this.param, this.other,
    ]);
  }
}
class WideChild extends Wide {
  #a = "child a";
  own = 1;
  #z = [1, 2, 3];
  constructor(p: string) {
    super(p, 1);
    this.#z.push(4);
  }
  both() {
    return this.#a + this.#z.length + this.own + this.show();
  }
}
const wides: Wide[] = [new Wide("new"), new WideChild("child")];
wides.push(Reflect.construct(Wide, ["reflect"]));
wides.push(Reflect.construct(WideChild, ["reflect child"]) as Wide);
wides.push(Reflect.construct(Wide, ["other target"], WideChild) as Wide);
for (const K of [Wide, WideChild]) wides.push(new (K as any)("value"));
class Late extends (((k: any) => k)(Wide) as typeof Wide) {
  #late = "late";
  tail() { return this.#late + this.show(); }
}
const late = new Late("late");
wides.push(late);
for (const w of wides) console.log(w.add(1).add(2).show(), Object.keys(w).join());
console.log((wides[1] as WideChild).both(), late.tail());

// Numbers that a raw slot must not confuse with a tagged value.
class Numbers {
  #n = 0;
  #seen = 0;
  set(v: number) { this.#n = v; this.#seen++; return this.#n; }
  add(v: number) { this.#n += v; return this.#n; }
  get n() { return this.#n; }
  get seen() { return this.#seen; }
}
const numbers = new Numbers();
for (const v of [1, -0, 0.1, NaN, Infinity, -Infinity, 2 ** 53, -(2 ** 31), 5e-324]) {
  const got = numbers.set(v);
  console.log(Object.is(got, v), Object.is(numbers.n, v), numbers.n);
}
console.log(numbers.add(1), numbers.set(Infinity), numbers.add(-Infinity), numbers.set(3), numbers.seen);

// A field that starts as a Number and takes something else later.
class Turns {
  #v: any = 0;
  put(v: any) { this.#v = v; return typeof this.#v; }
  bump() { this.#v++; return this.#v; }
  get() { return this.#v; }
}
const turns = new Turns();
console.log(turns.put("4"), turns.bump(), turns.put({ valueOf: () => 9 }), turns.bump(), turns.put(null), turns.bump());
console.log(turns.put(1n), turns.bump(), turns.put(undefined), turns.bump(), turns.put([1]), turns.get());

// Frozen, sealed and reshaped objects keep writable private fields.
class Frozen {
  open = 1;
  #n = 1;
  #o: any = null;
  step() { this.#n += 1; this.#o = { n: this.#n }; return [this.#n, this.#o.n]; }
}
for (const change of [
  (o: any) => Object.freeze(o),
  (o: any) => Object.seal(o),
  (o: any) => { delete o.open; },
  (o: any) => { o.extra = 1; o.more = 2; o.again = 3; },
  (o: any) => Object.defineProperty(o, "open", { get: () => 5 }),
  (o: any) => Object.setPrototypeOf(o, Object.create(Frozen.prototype)),
]) {
  const o = new Frozen();
  o.step();
  change(o);
  console.log(o.step(), o.step(), Object.keys(o).join());
}

// The value outlives collections, and so does the receiver.
class Chain {
  #next: Chain | null = null;
  #items: { id: number }[] = [];
  #label = "";
  grow(depth: number): number {
    this.#label = "l" + depth;
    if (depth > 0) {
      this.#next = new Chain();
      this.#items.push({ id: depth }, { id: depth + 1 });
      const junk: object[] = [];
      for (let i = 0; i < 50; i++) junk.push({ i, s: "x" + i });
      const below = this.#next.grow(depth - 1);
      return below + this.#items.length + this.#items[0].id + junk.length + this.#label.length;
    }
    return this.#items.length;
  }
  total(): number {
    let n = 0;
    for (let c: Chain | null = this; c; c = c.#next) n += c.#items.length + c.#label.length;
    return n;
  }
}
const chain = new Chain();
console.log(chain.grow(60), chain.total());

// More fields than one word of layout facts covers.
class Many {
  #f0 = 0; #f1 = 1; #f2 = 2; #f3 = 3; #f4 = 4; #f5 = 5; #f6 = 6; #f7 = 7; #f8 = 8; #f9 = 9;
  #g0 = "0"; #g1 = "1"; #g2 = "2"; #g3 = "3"; #g4 = "4"; #g5 = "5"; #g6 = "6"; #g7 = "7"; #g8 = "8"; #g9 = "9";
  #h0 = 0; #h1 = 1; #h2 = 2; #h3 = 3; #h4 = 4; #h5 = 5; #h6 = 6; #h7 = 7; #h8 = 8; #h9 = 9;
  #i0 = 0; #i1 = 1; #i2 = 2; #i3 = 3; #i4 = 4;
  run() {
    this.#f9 += this.#h9; this.#i4 += this.#f1; this.#h3 = this.#i4 * 2; this.#g9 += this.#g0;
    return [this.#f0, this.#f2, this.#f3, this.#f4, this.#f5, this.#f6, this.#f7, this.#f8, this.#f9, this.#g1, this.#g2,
      this.#g3, this.#g4, this.#g5, this.#g6, this.#g7, this.#g8, this.#g9, this.#h0, this.#h1, this.#h2, this.#h3,
      this.#h4, this.#h5, this.#h6, this.#h7, this.#h8, this.#i0, this.#i1, this.#i2, this.#i3, this.#i4].join();
  }
}
console.log(new Many().run());
const many = Reflect.construct(Many, []) as Many;
console.log(many.run(), many.run());
