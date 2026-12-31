// One class declaration evaluated more than once gives different classes: each
// refuses the instances of the others, whether or not it captures something.
const attempt = (label: string, f: () => unknown) => {
  try { console.log(label, f()); } catch (e) { console.log(label, (e as Error).constructor.name); }
};
function factory(tag: string) {
  return class Box {
    #x = 1;
    #tag = tag;
    #add(n: number) { return this.#x + n; }
    has(o: any) { return #x in o; }
    read(o: any) { return o.#x; }
    write(o: any, v: number) { o.#x = v; return o.#x; }
    bump(o: any) { o.#x += 2; return o.#x; }
    call(o: any) { return o.#add(10); }
    tag(o: any) { return o.#tag; }
  };
}
function declared(tag: string) {
  class Decl {
    #x = 1;
    #tag = tag;
    #add(n: number) { return this.#x + n; }
    has(o: any) { return #x in o; }
    read(o: Decl) { return o.#x; }
    write(o: Decl, v: number) { o.#x = v; return o.#x; }
    bump(o: Decl) { o.#x += 2; return o.#x; }
    call(o: Decl) { return o.#add(10); }
    tag(o: Decl) { return o.#tag; }
  }
  return new Decl();
}
class Root { base = 0; }
const mixin = (Base: any, tag: string) => class extends Base {
  #x = 1;
  #tag = tag;
  #add(n: number) { return this.#x + n; }
  has(o: any) { return #x in o; }
  read(o: any) { return o.#x; }
  write(o: any, v: number) { o.#x = v; return o.#x; }
  bump(o: any) { o.#x += 2; return o.#x; }
  call(o: any) { return o.#add(10); }
  tag(o: any) { return o.#tag; }
};
function cross(kind: string, a: any, b: any) {
  for (const [name, on, arg] of [["a,a", a, a], ["a,b", a, b], ["b,a", b, a], ["b,b", b, b]] as [string, any, any][]) {
    attempt(`${kind} ${name} has`, () => on.has(arg));
    attempt(`${kind} ${name} read`, () => on.read(arg));
    attempt(`${kind} ${name} write`, () => on.write(arg, 5));
    attempt(`${kind} ${name} bump`, () => on.bump(arg));
    attempt(`${kind} ${name} call`, () => on.call(arg));
    attempt(`${kind} ${name} tag`, () => on.tag(arg));
  }
}
cross("factory", new (factory("a"))(), new (factory("b"))());
cross("declared", declared("a"), declared("b"));
cross("mixin", new (mixin(Root, "a"))(), new (mixin(Root, "b"))());
const twice = mixin(mixin(Root, "in"), "out");
cross("stacked", new twice(), new (mixin(Root, "c"))());
// The class stands in the loop itself: one evaluation for each turn.
const made: any[] = [];
for (let i = 0; i < 3; i++) {
  class InLoop {
    #x = i;
    #add(n: number) { return this.#x + n; }
    read(o: InLoop) { return o.#x; }
    write(o: InLoop, v: number) { o.#x = v; return o.#x; }
    call(o: InLoop) { return o.#add(10); }
  }
  made.push(new InLoop());
}
for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) {
  attempt(`loop ${i},${j} read`, () => made[i].read(made[j]));
  attempt(`loop ${i},${j} write`, () => made[i].write(made[j], 7));
  attempt(`loop ${i},${j} call`, () => made[i].call(made[j]));
}

// The same with classes that capture nothing.
const t = (f: () => unknown) => { try { return String(f()); } catch (e) { return (e as Error).constructor.name; } };
function plainDecl() {
  class Decl {
    #x = 1; #add(n: number) { return this.#x + n; }
    has(o: any) { return #x in o; } read(o: Decl) { return o.#x; }
    write(o: Decl, v: number) { o.#x = v; return o.#x; } call(o: Decl) { return o.#add(10); }
  }
  return new Decl();
}
function fieldsOnly() {
  class Slots { #x = 1; read(o: Slots) { return o.#x; } write(o: Slots, v: number) { o.#x = v; return o.#x; } }
  return new Slots();
}
const expr = () => new (class { #x = 1; read(o: any) { return o.#x; } write(o: any, v: number) { o.#x = v; return o.#x; } })();
const arrow = () => { class A { #x = 1; read(o: A) { return o.#x; } } class B extends A { #y = 2; ready(o: B) { return o.#y; } } return new B(); };
const turns: any[] = [];
for (let i = 0; i < 2; i++) { class L { #x = 1; #m() { return 5; } read(o: L) { return o.#x; } call(o: L) { return o.#m(); } } turns.push(new L()); }
const pair = (n: string, a: any, b: any) => {
  const out = [a.constructor === b.constructor];
  const r: string[] = [];
  for (const m of ["has", "read", "ready", "write", "call"]) if (m in a) r.push(m, t(() => a[m](a, 3)), t(() => a[m](b, 3)), t(() => b[m](a, 3)));
  console.log(n, out[0], r.join(" "));
};
pair("declared", plainDecl(), plainDecl());
pair("fieldsOnly", fieldsOnly(), fieldsOnly());
pair("expr", expr(), expr());
pair("arrow", arrow(), arrow());
pair("loop", turns[0], turns[1]);
const px = plainDecl(), py = plainDecl();
console.log(t(() => px.read(py)), t(() => px.write(py, 4)), t(() => px.call(py)), px.has(py));
const p = fieldsOnly(), q = fieldsOnly();
console.log(t(() => p.read(q)), t(() => p.write(q, 4)), t(() => p.read(p)));
