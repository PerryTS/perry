// A setter inherited through a class whose parent is a run-time value runs
// for a store on an instance that lost a key to `delete`, for every store form.
function makeBase(tag: string) {
  return class Base {
    x: any;
    constructor() { this.x = 1; }
    set w(v: any) { (this as any)._w = tag + v; }
    get g() { return tag; }
    get only() { return "only" + tag; }
  };
}
const extend = (B: any) => class extends B {};
const Base: any = makeBase("a");
const Child: any = extend(Base);
const GrandChild: any = extend(Child);

const show = (label: string, o: any) =>
  console.log(label, o._w, Object.keys(o).join(), Object.prototype.hasOwnProperty.call(o, "w"));
const fresh = (C: any) => { const o = new C(); delete o.x; return o; };
const key = process.argv.length > 90 ? "x" : "w";

for (const [name, C] of [["base", Base], ["child", Child], ["grandchild", GrandChild]] as any[]) {
  let o = fresh(C); o.w = 5; show(name + " named", o);
  o.w = 6; show(name + " named again", o);
  o = fresh(C); o[key] = 5; show(name + " computed", o);
  o = fresh(C); console.log(Reflect.set(o, "w", 5)); show(name + " Reflect.set", o);
  o = fresh(C); Object.assign(o, { w: 5 }); show(name + " assign", o);
  o = fresh(C);
  try { o.only = 1; console.log("no throw"); } catch (e: any) { console.log(e instanceof TypeError); }
  console.log(Reflect.set(o, "only", 1), Object.keys(o).join(), o.only, o.g);
  const r: any = {};
  console.log(Reflect.set(fresh(C), "w", 7, r), r._w, Object.keys(r).join());
  const viaCreate = Object.create(fresh(C)); viaCreate.w = 8; show(name + " create", viaCreate);
  o = fresh(C); o.x = 2; o.w = 9; show(name + " re-added", o);
}

// The step to the prototype is the prototype, not the parent class.
const d = fresh(Child);
console.log(Reflect.getPrototypeOf(d) === Child.prototype, Object.getPrototypeOf(d) === Child.prototype);
Base.s = "static"; Object.defineProperty(Base, "ro", { value: 1, writable: false });
d.s = "own"; d.ro = 2;
console.log(d.s, d.ro, Base.s, Object.keys(d).join());
