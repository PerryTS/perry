// `__defineGetter__` / `__defineSetter__` under a name the compiler does not know, and under known names
// (ECMA-262 B.2.2.2 / B.2.2.3): reads, stores, `this`, enumeration, delete, freeze, throws, lookups.
const word = (s: string): string => JSON.parse(JSON.stringify(s));
class X { n = 1; hi(): string { return "X" + this.n; } }
class Y { n = 2; hi(): string { return "Y" + this.n; } }
class Point {
  x: any = 1;
  y: any = 2;
  sum(): any { return this.x + this.y; }
}

// a getter through an unknown name replaces a data field and a class field
const o: any = { witness: new X(), kept: new X(), calls: 0 };
o.__defineGetter__(word("witness"), function (this: any) { this.calls++; return new Y(); });
console.log(o.witness.hi(), o.kept.hi(), o.calls);
const pt: any = new Point();
pt.__defineGetter__(word("x"), function (this: any) { return this.y * 10; });
console.log(pt.sum(), pt.x);
pt.y = 5;
console.log(pt.sum());
const loose: any = new Point();
for (let i = 0; i < 3; i++) loose.x += 1;
console.log(loose.sum());

// a new name: enumerated, in, keys, JSON, copies
o.__defineGetter__(word("fresh"), () => "made");
const names: string[] = [];
for (const k in o) names.push(k);
console.log(names.join(), "fresh" in o, Object.keys(o).length, o.hasOwnProperty("fresh"));
const seen: string[] = [];
for (const k in o) seen.push(typeof o[k]);
console.log(seen.join());
console.log(JSON.stringify(pt), { ...pt }.x, Object.assign({}, pt).x);

// a setter through an unknown name: the value goes to it, a read gives undefined
const s: any = { slot: 1, log: [] as string[] };
s.__defineSetter__(word("slot"), function (this: any, v: any) { v.n = "changed"; this.log.push(v.hi()); });
const given = new X();
s.slot = given;
console.log(given.n, s.log.join(), s.slot);
s.__defineGetter__(word("slot"), () => "now read");
console.log(s.slot);

// both under known names, in a loop over known names, and literal
const kn: any = { a: 1, b: 2, c: 3 };
for (const k of ["a", "b"]) kn.__defineGetter__(k, function (this: any) { return k + this.c; });
kn.__defineSetter__("c2", function (this: any, v: number) { this.c = v * 2; });
kn.c2 = 21;
console.log(kn.a, kn.b, kn.c, kn.c2);
console.log(Object.keys(kn).join());

// throws of the getter and the setter reach the access
const t: any = {};
t.__defineGetter__(word("bad"), () => { throw new Y(); });
t.__defineSetter__(word("bad"), (v: any) => { throw new X(); });
try { t.bad; } catch (e: any) { console.log("get", e.hi()); }
try { t.bad = 1; } catch (e: any) { console.log("set", e.hi()); }
try { t.__defineGetter__(word("no"), 5); } catch (e: any) { console.log(e instanceof TypeError); }
try { t.__defineGetter__(word("no"), { w: 1 }); } catch (e: any) { console.log(e instanceof TypeError); }
console.log("no" in t);

// lookups, delete, frozen receivers, inheritance
const g = o.__lookupGetter__(word("fresh"));
console.log(g(), o.__lookupGetter__("kept"), typeof (Object.getOwnPropertyDescriptor(o, "fresh") as any).get);
console.log(delete o.fresh, o.fresh, "fresh" in o);
const fz: any = Object.freeze({ a: 1 });
try { fz.__defineGetter__(word("a"), () => 2); } catch (e: any) { console.log(e instanceof TypeError); }
console.log(fz.a);
const base: any = { v: 1 };
const child: any = Object.create(base);
child.own = 7;
base.__defineGetter__(word("v"), function (this: any) { return this.own; });
console.log(child.v, base.v);
Point.prototype.sum = function () { return "patched"; };
(Point.prototype as any).__defineGetter__(word("area"), function (this: any) { return this.y * 3; });
console.log((new Point() as any).area, new Point().sum());

// receivers that are functions, arrays and classes
function fn(): number { return 1; }
(fn as any).__defineGetter__(word("tag"), function (this: any) { return typeof this; });
const arr: any = [1, 2, 3];
arr.__defineGetter__(word("last"), function (this: any) { return this[this.length - 1]; });
(X as any).__defineGetter__(word("make"), function (this: any) { return new this().hi(); });
console.log((fn as any).tag, arr.last, arr.length, (X as any).make);
