// The own keys of `new F()` in the order the stores add them: a chained store
// adds the innermost key first, a comma statement operand by operand.
const log: string[] = [];
const note = (k: string, v: any) => { log.push(k); return v; };
function Chain(this: any, t: number) {
  this.tag = t;
  this.sibling = this.child = this.up = null;
  this.index = 0;
  this.flags = this.lanes = note("v", 0);
}
function Comma(this: any, t: number, o: any) {
  this.tag = t, this.sibling = this.child = this.up = null, this.opt = o || !1, this.lanes = 0;
}
function Mixed(this: any, t: number) {
  this.a = t, note("call", this.a), this.b = Object.keys(this).join();
  this.c = 1;
}
function Again(this: any) {
  this.a = 1, this.b = 2, this.a = this.c = 3;
}
function sum(n: any) { return [n.tag, n.up, n.child, n.sibling, n.lanes, n.index, n.flags, n.opt]; }
for (let i = 0; i < 3; i++) {
  for (const n of [new (Chain as any)(i), new (Comma as any)(i, i), new (Mixed as any)(i), new (Again as any)()]) {
    n.lanes = i;
    n.child = "c" + i;
    console.log(Object.keys(n).join(), JSON.stringify(sum(n)));
  }
}
console.log(log.join());

// A setter on the prototype takes a store of the comma statement.
const got: any[] = [];
Object.defineProperty((Comma as any).prototype, "lanes", { set(v) { got.push(v); }, configurable: true });
const late = new (Comma as any)(9, 0);
console.log(Object.keys(late).join(), got.join(), late.lanes);
Object.defineProperty((Comma as any).prototype, "sibling", { value: 1, writable: false, configurable: true });
try { console.log(Object.keys(new (Comma as any)(1, 0)).join()); } catch (e: any) { console.log(e.constructor.name); }
// Called without `new`, and through Reflect.construct with another prototype.
const plain: any = {};
(Comma as any).call(plain, 1, 2);
console.log(Object.keys(plain).join());
class Other {}
const r = Reflect.construct(Comma as any, [3, 4], Other);
console.log(r instanceof Other, Object.keys(r).join(), r.tag);
