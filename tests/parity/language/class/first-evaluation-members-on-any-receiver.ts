// A member borrowed from the first evaluation keeps it on any receiver, also inside a static method of another evaluation.
function make(k: string) {
  let n = 0;
  class A {
    cap() { return k + ++n; }
    get acc() { return k + ++n; }
    has(o: any) { return A.name + k + n + (o ? "" : "-"); }
    static run(o: any, from: any) { const own = k + n; const get = Object.getOwnPropertyDescriptor(from, "acc")!.get!; return [own, from.cap.call(o), get.call(o), from.has.call(o, o), Reflect.get(from, "acc", o), k + n].join(); }
    run(o: any, from: any) { return [from.cap.call(o), from.has.apply(o, [0]), k + n].join(); }
  }
  return A as any;
}
const A = make("a"), B = make("b"), C = make("c");
const receivers: any = { plain: {}, array: [], fn() {}, none: undefined, number: 1, created: Object.create(B.prototype), first: Object.create(A.prototype), of: new B(), own: new A() };
for (const name of Object.keys(receivers)) for (const from of [A, B]) for (const by of [B, C]) { const o = receivers[name]; let r: any; try { r = [by.run(o, from.prototype), new by().run(o, from.prototype)].join(" "); } catch (e) { r = String(e); } console.log(name, r); }
