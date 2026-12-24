// Classes of one factory that name each other and bindings the factory changes
// after a class was evaluated.

function factory(mode: number) {
  const seen: any[] = [];
  let count = 0;
  let label = "first";
  const early = () => new A(1).describe();
  if (mode === 0) return { none: true } as any;
  class A {
    v: number;
    constructor(v: number) { this.v = v; }
    describe() { return `${label}/${count}/${this.v}/${later}`; }
    toB() { count++; return new B(this.v + 1); }
    static of(v: number) { return new A(v); }
    static total() { return count; }
  }
  seen.push(new A(0).v);
  label = "second";
  class B extends A {
    describe() { return "B:" + super.describe() + ":" + tail(this.v); }
    toC() { return new C(this); }
  }
  const later = `later${mode}`;
  if (mode === 1) return { A, B, early, seen, get: () => label };
  label = "third";
  function tail(x: number) { return x * 2 + offset; }
  var offset = 100;
  class C {
    static made = 0;
    from: any;
    constructor(from: any) { this.from = from; C.made += 1; count += 10; }
    back() { return [new A(count), new B(offset), C.made]; }
  }
  for (let i = 0; i < 3; i++) {
    label += i;
    seen.push(new A(i).describe());
    if (i === mode - 2) return { A, B, C, early, seen, get: () => label };
  }
  offset = 200;
  return { A, B, C, early, seen, get: () => label };
}

const show = (o: any) => {
  if (o.none) return "none";
  const out: any[] = [o.early(), new o.A(3).describe(), o.A.of(4).toB().describe(), o.A.total(), o.seen.join(), o.get()];
  if (o.C) {
    const c = o.A.of(5).toB().toC();
    out.push(c.from.describe(), c.back().map((x: any) => (typeof x === "number" ? x : x.describe())).join(), o.C.made);
  }
  return out.join(" | ");
};
const kept = [0, 1, 2, 3, 9].map(factory);
for (const o of kept) console.log(show(o));
for (const o of kept) console.log(show(o));
console.log(kept[3].A === kept[4].A, new kept[3].A(1) instanceof kept[4].A, new kept[2].B(1) instanceof kept[2].A);

(function () {
  let state = "a";
  const table = [1];
  class Once {
    read() { return [state, table.length, last, new Peer().read()].join(); }
    static peek() { return state + last; }
  }
  try { new Once().read(); } catch (e: any) { console.log(e.constructor.name); }
  state = "b";
  table.push(2);
  class Peer { read() { return state + Once.name; } }
  const last = "z";
  console.log(new Once().read(), Once.peek());
  state = "c";
  console.log(new Once().read(), Once.peek());
})();
