// A store under the name of an index ("0") is a store into that element: a
// later method call on it runs the method of the object stored there, on an
// array literal and on what slice() and concat() make of one.
class S {
  v = 5;
  name() {
    return "S" + this.v;
  }
}
class A {
  v = "bee";
  name() {
    return "A" + this.v;
  }
}


{ const o: any = [new S(), new S()]; o["0"] = new A(); console.log("literal", o[0].name(), o[1].name()); }
{ const s: any = [new S(), new S()]; const o = s.slice(); o["0"] = new A(); console.log("slice", o[0].name(), o[1].name(), s[0].name()); }
{ const s: any = [new S(), new S()]; const o = s.concat([]); o["0"] = new A(); console.log("concat", o[0].name(), o[1].name(), s[0].name()); }
{ const s: any = [new S()]; s["0"] = new A(); console.log("before slice", s.slice()[0].name(), s.concat([])[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); s["0"] = new A(); console.log("source after", o[0].name(), s[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Object.assign(o, { 0: new A() }); console.log("assign", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Object.assign(o, [new A()]); console.log("assign array", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Object.defineProperty(o, "0", { value: new A() }); console.log("define", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Object.defineProperties(o, { 0: { value: new A() } }); console.log("defines", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Object.defineProperty(o, "0", { get: () => new A() }); console.log("getter", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Reflect.set(o, "0", new A()); console.log("Reflect.set", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); Reflect.defineProperty(o, "0", { value: new A() }); console.log("Reflect.define", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); [o["0"]] = [new A()]; console.log("destructuring", o[0].name()); }
{ const s: any = [new S()]; const o = s.slice(); for (const k in o) o[k] = new A(); console.log("for-in", o[0].name()); }
{ const s: any = [new S(), new S()]; const o = s.slice(); o["1"] = new A(); o.reverse(); console.log("reverse", o[0].name(), o[1].name()); }

function rest(...r: any[]) {
  const o: any = r.slice();
  o["0"] = new A();
  console.log("rest slice", o[0].name(), o[1].name(), r[0].name());
  for (let i = 0; i < r.length; i++) r[i] = same(r[i]);
  (r as any)["1"] = new A();
  console.log("rest", r[0].name(), r[1].name());
}
function same(x: any) {
  return x;
}
rest(new S(), new S());

function args() {
  const a: any = arguments;
  a["0"] = new A();
  console.log("arguments", a[0].name(), a[1].name(), Array.prototype.slice.call(a)[0].name());
}
(args as any)(new S(), new S());

// A hole reads the index of the prototype, for the array methods as well.
{
  const s: any = [new S(), new S()];
  const p: any = Object.create(Array.prototype);
  p["1"] = new A();
  delete s["1"];
  Object.setPrototypeOf(s, p);
  console.log("hole", s[1].name(), s.slice(1)[0].name(), s.concat([])[1].name(), s.at(1).name());
  console.log("hole map", s.map((z: any) => z.name()).join(" "));
}
