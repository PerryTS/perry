// `Object.defineProperties(o, m)` / `Object.create(p, m)` with the descriptor
// map in a `var` (acorn's `prototypeAccessors`). The accessors read below are
// the ones of the map that is there when the define runs: the literal's, or
// what an assignment, a hoisted `undefined`, a closure or an added key made of
// it (ECMA-262 20.1.2.3.1, 14.3.2, 10.2.11).
function make(): any {
  function P(this: any, n: any) { this.n = n; }
  P.prototype.rd = function () { return this.a; };
  return P;
}
function show(name: string, P: any, n: any = 1) {
  const o = new P(n);
  console.log(name, o.rd(), o.a, typeof o.b, "a" in o, Object.keys(P.prototype).join());
}
const get = (v: any) => ({ get: function () { return v; }, configurable: true });

// one declaration, the getters stored into the descriptors
var P0 = make();
var m0: any = { a: { configurable: true }, b: { configurable: true, enumerable: true } };
m0.a.get = function () { return this.n + 1; };
m0.b.get = function () { return "b"; };
Object.defineProperties(P0.prototype, m0);
show("plain", P0); show("plain", P0, 2);

// a map per call of a function
function perCall(tag: string) {
  const P = make();
  var m: any = { a: { configurable: true } };
  m.a.get = function () { return tag + this.n; };
  Object.defineProperties(P.prototype, m);
  return P;
}
show("per call", perCall("x")); show("per call", perCall("y"), 2);

// Object.create, and a setter
var m1: any = { a: { get() { return "created"; }, set(v: any) { console.log("set", v); } } };
var o1: any = Object.create({ z: 1 }, m1);
o1.a = 5; console.log("create", o1.a, o1.z, Object.keys(o1).length);

// a closure that reads the var before its declaration ran
var P2 = make();
var early = () => typeof m2;
console.log("early", early());
var m2: any = { a: get("after early") };
Object.defineProperties(P2.prototype, m2);
show("early", P2); console.log("early", early());

// assigned again
var P3 = make();
var m3: any = { b: get("b") };
if (P3.length === 1) m3 = { a: get("second") };
Object.defineProperties(P3.prototype, m3);
show("assigned", P3);

// declared twice
var P4 = make();
var m4: any = { b: get("b") };
var m4: any = { a: get("twice") };
Object.defineProperties(P4.prototype, m4);
show("twice", P4);

// the define runs before the declaration, then after it
var P5 = make();
function put() {
  try { Object.defineProperties(P5.prototype, m5); } catch (e: any) { console.log("late", e.constructor.name); }
}
put(); show("late", P5);
var m5: any = { a: get("late") };
put(); show("late", P5);

// the declaration does not run
var P6 = make();
if (P6.length === 2) { var m6: any = { a: get("never") }; }
try { Object.defineProperties(P6.prototype, m6); } catch (e: any) { console.log("skipped", e.constructor.name); }
show("skipped", P6);

// a map per iteration
var P7 = make();
for (var i = 0; i < 3; i++) {
  var m7: any = { a: get("run " + i) };
  Object.defineProperties(P7.prototype, m7);
  show("loop", P7);
}

// a closure writes the var
var P8 = make();
var m8: any = { b: get("b") };
function swap() { m8 = { a: get("closure") }; }
swap();
Object.defineProperties(P8.prototype, m8);
show("closure", P8);

// keys added before the define: by name, computed, by a callee, by a hoisted function
var Pa = make();
var ma: any = { b: get("b") };
ma.a = get("added");
Object.defineProperties(Pa.prototype, ma);
show("added", Pa);
var Pb = make();
var mb: any = { b: get("b") };
for (const k of "a,z".split(",")) mb[k] = get("computed " + k);
Object.defineProperties(Pb.prototype, mb);
show("computed", Pb); console.log(new Pb(1).z);
var Pc = make();
var mc: any = { b: get("b") };
Object.assign(mc, { a: get("assigned"), c: { value: 3 } });
Object.defineProperties(Pc.prototype, mc);
show("callee", Pc); console.log(new Pc(1).c);
var Pd = make();
var md: any = { b: get("b") };
add();
Object.defineProperties(Pd.prototype, md);
show("hoisted", Pd);
function add() { md.a = get("hoisted"); }

// a getter of the map adds a key while the map is read: not in this define
var Pe = make();
var me: any = {
  get b() { me.a = get("grown"); return { value: "B", configurable: true }; },
};
Object.defineProperties(Pe.prototype, me); show("grown", Pe);
Object.defineProperties(Pe.prototype, me); show("grown", Pe);

// the descriptor changes after the define: no effect
var Pf = make();
var mf: any = { a: { configurable: true } };
Object.defineProperties(Pf.prototype, mf);
mf.a.get = function () { return "too late"; };
show("after", Pf);
