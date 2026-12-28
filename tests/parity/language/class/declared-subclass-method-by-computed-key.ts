const key = (s: string): any => s;
function make(k: string) { class A { m1(o: any, q: any): any { return "A" + k; } } return A; }
function mixin(Base: any, k: string) { class B extends Base { m1(o: any, q: any): any { return "B" + super.m1(o); } } return B as any; }
const make2 = (k: string, Base: any) => mixin(Base, k);
const A1 = make("a"), A2 = make("b"); const B1 = make2("c", A1), B2 = make2("d", B1);
class S extends (B2 as any) { m1(o: any, q: any) { return "S" + super.m1(q, o); } }
const os: any[] = [0, new S()];
const x: any = os[1], z: any = os[0]; const b: any = new B2(), a = [z];
const t = (f: () => any): string => { try { return String(f()); } catch (e: any) { return e.constructor.name + e.message; } };
console.log(x.m1(os[0]), x["m1"](os[0]), x[key("m1")](os[0]), x[key("m1")](...a), b[key("m1")](os[0]), Reflect.apply(x[key("m1")], x, a));
class R extends (B1 as any) { m1(o: any, q: any) { return "R" + super.m1(q, o); } } console.log((new R() as any)[key("m1")](os[0]));
class Q extends S { m1(o: any, q: any) { return "Q" + super.m1(q, o); } } console.log((new Q() as any)[key("m1")](os[0]));
class N extends (B2 as any) { m1(o: any, q: any) { return "N"; } } console.log((new N() as any)[key("m1")](os[0]));
