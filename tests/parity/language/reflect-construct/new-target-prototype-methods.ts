// An object a builtin constructor made for another new target has that
// new target's `prototype`: its members come from there.
function map1() {
  function F(this: any) {}
  F.prototype = Object.create(Map.prototype);
  F.prototype.get = function (x: any) { return "own get " + x; };
  const m: any = Reflect.construct(Map, [], F as any);
  console.log("map get", m.get("a"), m.size, m.has("a"));
}
function map2() {
  class G extends Map { get(x: any): any { return "G " + x; } }
  const m: any = Reflect.construct(Map, [], G as any);
  console.log("map class", m.get("a"));
}
function map3() {
  function G(this: any) {}
  G.prototype.get = function (x: any) { return "plain " + x; };
  const m: any = Reflect.construct(Map, [], G as any);
  console.log("map plain", m.get("a"), typeof m.set);
  try { m.set(1, 2); console.log("no error"); } catch (e: any) { console.log(e.name); }
}
function set1() {
  function F(this: any) {}
  F.prototype = Object.create(Set.prototype);
  F.prototype.has = function (x: any) { return "own has " + x; };
  const s: any = Reflect.construct(Set, [], F as any);
  console.log("set has", s.has(1), s.size);
}
function weak1() {
  function F(this: any) {}
  F.prototype = Object.create(WeakMap.prototype);
  F.prototype.get = function () { return "own weak get"; };
  const s: any = Reflect.construct(WeakMap, [], F as any);
  console.log("weakmap", s.get({}));
}
function array1() {
  function F(this: any) {}
  F.prototype = Object.create(Array.prototype);
  F.prototype.push = function (x: any) { return "own push " + x; };
  F.prototype.map = function () { return "own map"; };
  const a: any = Reflect.construct(Array, [], F as any);
  console.log("array", a.push(1), a.length, a.map((x: any) => x));
}
function array2() {
  function F(this: any) {}
  F.prototype = Object.create(Array.prototype);
  F.prototype.pop = function () { return "own pop"; };
  F.prototype.fill = function () { return "own fill"; };
  F.prototype.includes = function () { return "own includes"; };
  const a: any = Reflect.construct(Array, [3], F as any);
  console.log("array quiet", a.pop(), a.fill(0), a.includes(1), a.length);
}
function array3() {
  function F(this: any) {}
  F.prototype = Object.create(Array.prototype);
  F.prototype.foo = "foo of the prototype";
  F.prototype.bar = function () { return "bar called"; };
  const a: any = Reflect.construct(Array, [], F as any);
  console.log("array other keys", a.foo, a.bar(), a.baz);
}
function view1() {
  function F(this: any) {}
  F.prototype = Object.create(DataView.prototype);
  F.prototype.getInt8 = function (x: any) { return "own getInt8 " + x; };
  const d: any = Reflect.construct(DataView, [new ArrayBuffer(8)], F as any);
  console.log("dataview", d.getInt8(0));
}
function regexp1() {
  function F(this: any) {}
  F.prototype = Object.create(RegExp.prototype);
  F.prototype.test = function (x: any) { return "own test " + x; };
  const r: any = Reflect.construct(RegExp, ["a"], F as any);
  console.log("regexp", r.test("a"));
}
function promise1() {
  function F(this: any) {}
  F.prototype = Object.create(Promise.prototype);
  F.prototype.then = function () { return "own then"; };
  const r: any = Reflect.construct(Promise, [() => {}], F as any);
  console.log("promise", r.then());
}
function url1() {
  function F(this: any) {}
  F.prototype = Object.create(URL.prototype);
  F.prototype.toJSON = function () { return "own toJSON"; };
  const u: any = Reflect.construct(URL, ["http://a.b/c"], F as any);
  console.log("url", u.toJSON());
}
function mixed(m: any) { return m.get("a"); }

function kept() {
  // The prototype of the constructor itself, or a new target without one.
  function N(this: any) {}
  N.prototype = null as any;
  function K(this: any) {}
  K.prototype = Map.prototype as any;
  const n: any = Reflect.construct(Map, [[["a", 1]]], N as any);
  const k: any = Reflect.construct(Map, [[["a", 2]]], K as any);
  const d: any = Reflect.construct(Map, [[["a", 3]]]);
  console.log("kept", n.get("a"), k.get("a"), d.get("a"), new Map([["a", 4]]).get("a"));
}
function mix() {
  function F(this: any) {}
  F.prototype = Object.create(Map.prototype);
  F.prototype.get = function (x: any) { return "mixed " + x; };
  console.log(mixed(new Map([["a", 5]])), mixed(Reflect.construct(Map, [], F as any)));
}

map1(); map2(); map3(); set1(); weak1(); array1(); array2(); array3();
view1(); regexp1(); promise1(); url1(); kept(); mix();
export {};
