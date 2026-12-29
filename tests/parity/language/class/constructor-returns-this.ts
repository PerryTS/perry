// What a constructor of another module returns: its own this, another object,
// a primitive, or nothing.
import { Root, ReturnsOther, UnderOther, ReturnsThis, ReturnsPrim, DerivedPrim, Throws, UnderThis, ReturnsProxy, ReturnsNull } from "./fixtures/returned_this/classes.ts";
const p = (l: string, o: any) => console.log(l, Object.getPrototypeOf(o).constructor.name, JSON.stringify(o));
class Below extends UnderThis { c: any; constructor(x: any) { super(x); this.c = x; } }
class BelowOther extends UnderOther { #s = 5; c = 1; constructor(o?: any) { super(o); } s() { return this.#s; } static has(o: any) { return #s in o; } }
for (let i = 0; i < 3; i++) {
  p("this", new ReturnsThis(i)); p("under this", new UnderThis(i)); console.log(new UnderThis(i).q()); p("below", new Below(i)); console.log(new Below(i).q());
  p("primitive", new ReturnsPrim(i));
  for (const K of [DerivedPrim, ReturnsNull] as any[]) try { new K(i); console.log("no error"); } catch (e: any) { console.log(e.name); }
  const o: any = { z: i };
  console.log(new ReturnsOther(o) === o, new UnderOther(o) === o, UnderOther.has(o), JSON.stringify(o), new UnderOther().p());
  const o2: any = { y: i };
  console.log(new BelowOther(o2) === o2, BelowOther.has(o2), UnderOther.has(o2), JSON.stringify(o2), new BelowOther().s());
  const q: any = new ReturnsProxy(i); console.log(ReturnsProxy.has(q), q.r, q instanceof ReturnsProxy);
  try { new Throws(-1); } catch (e: any) { console.log(e.name, e.message); }
}
let n = 0; for (let i = 0; i < 20000; i++) { const b = new Below(i); n += b.a + b.b + b.c + b.q() + new Root(i).r; } console.log(n);
