// TypedArray(...) with a newTarget creates its object from
// newTarget.prototype (OrdinaryCreateFromConstructor via
// GetPrototypeFromConstructor): methods on F.prototype win.
function F() {}
F.prototype = Object.create(Uint16Array.prototype);
F.prototype.fill = function (this: any, v: number) {
  console.log("F.fill", v, this.length);
  return this;
};
const r: any = Reflect.construct(Uint16Array, [3], F);
console.log(Object.getPrototypeOf(r) === F.prototype, r instanceof F, r instanceof Uint16Array, r.length);
r.fill(7);
console.log(Array.from(r).join(","));
class G {}
(G.prototype as any).describe = function (this: any) { return "G:" + this.length; };
const s: any = Reflect.construct(Int8Array, [[1, 2]], G);
console.log(Object.getPrototypeOf(s) === G.prototype, s.describe(), s[1], Int8Array.prototype.join.call(s, "+"));
