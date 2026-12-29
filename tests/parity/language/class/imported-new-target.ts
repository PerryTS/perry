// A class of another module sees the constructed class as new.target, also
// inside another construction, and after its parent is replaced.
import { Root, Implicit, Implicit2, Reads, UnderReads, UnderReads2, ArrowReads, FieldReads, Eval, MyErr, MyArr, MyEl, Mixed2, Relinked, RelinkedImplicit, NestedNew, DefaultReads, UnderDefault, relink } from "./fixtures/imported_new_target/classes.ts";
import { Far, Farther, FarReads } from "./fixtures/imported_new_target/below.ts";
const p = (l: string, o: any) => console.log(l, o.constructor.name, Object.getPrototypeOf(o).constructor.name, JSON.stringify(o));
const make = (tag: string) => {
  p(tag + " root", new Root(1)); p(tag + " implicit", new Implicit(2)); p(tag + " implicit2", new Implicit2(3));
  p(tag + " reads", new Reads()); p(tag + " under", new UnderReads()); p(tag + " under2", new UnderReads2()); p(tag + " arrow", new ArrowReads());
  p(tag + " field", new FieldReads()); p(tag + " function", new Eval()); p(tag + " expression", new MyEl()); p(tag + " mixin", new Mixed2());
  p(tag + " far", new Far(9)); p(tag + " farther", new Farther(9)); p(tag + " far reads", new FarReads());
  p(tag + " default", new DefaultReads()); p(tag + " under default", new UnderDefault()); p(tag + " default given", new DefaultReads(4));
  const e = new MyErr("m"); console.log(tag, e instanceof MyErr, e instanceof Error, e.code, String(e));
  const a = new MyArr(); a.push(1); console.log(tag, a instanceof MyArr, a.length, a.extra);
};
make("top");
class Outer { constructor() { make("in"); console.log(new.target!.name); } }
new Outer();
class Outer2 extends Reads { x: any; constructor() { super(); this.x = new NestedNew(Implicit); p("nested", this.x.inner); } }
p("outer2", new Outer2());
p("nested reads", new NestedNew(Reads)); p("nested under2", new NestedNew(UnderReads2));
for (let i = 0; i < 3; i++) { p("relinked " + i, new Relinked(i)); p("relinked implicit " + i, new RelinkedImplicit(i)); if (i === 0) relink(); }
class Outer3 { constructor() { p("relinked in", new Relinked(7)); p("relinked implicit in", new RelinkedImplicit(8)); } }
new Outer3();
p("reflect", Reflect.construct(UnderReads, [], Farther)); p("reflect root", Reflect.construct(Root, [1], Implicit));
let n = 0;
for (let i = 0; i < 1000; i++) { n += new Farther(i).x + new Root(i).r; if (new UnderReads2().t !== "UnderReads2") n = NaN; }
console.log(n);
