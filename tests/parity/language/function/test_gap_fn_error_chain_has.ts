// main exotic-cell arm (Object.create(error) chains) beside FLOOR5B function family has/in/get paths
const out: string[] = [];
const p = (...a: any[]) => out.push(a.map(String).join(" "));

const e = new Error("x");
const o = Object.create(e);
p("o", "message" in o, "stack" in o, "name" in o, "cause" in o, "foo" in o);
p("o.own", o.hasOwnProperty("message"), o.hasOwnProperty("stack"), Object.hasOwn(o, "message"));
p("o.get", o.message, o.name, typeof o.stack);
const e2 = Object.create(o);
p("e2", "message" in e2, "stack" in e2, e2.hasOwnProperty("message"), e2.message);
p("e.own", e.hasOwnProperty("message"), e.hasOwnProperty("stack"), e.hasOwnProperty("name"), "name" in e);

function f(a: number, b: number) { return a + b; }
function g() {}
const te = new TypeError("tt");
Object.setPrototypeOf(f, e);
p("f.in", "name" in f, "length" in f, "message" in f, "stack" in f, "prototype" in f, "foo" in f);
p("f.own", f.hasOwnProperty("name"), f.hasOwnProperty("length"), f.hasOwnProperty("message"), f.hasOwnProperty("prototype"));
p("f.get", f.name, f.length, f.message, typeof f.stack);
Object.setPrototypeOf(g, te);
p("g.in", "name" in g, "length" in g, "message" in g, "stack" in g);
p("g.get", g.name, g.length, g.message);
Object.setPrototypeOf(g, null);
p("g.null", "name" in g, "length" in g, "message" in g, g.hasOwnProperty === undefined);

// an Error used as a function .prototype target
function C() {}
C.prototype = e;
const c = new (C as any)();
p("c", "message" in c, "stack" in c, "name" in c, c.hasOwnProperty("message"), c.message);
function D() {}
Object.setPrototypeOf(D.prototype, e);
const d = new (D as any)();
p("d", "message" in d, "stack" in d, d.hasOwnProperty("message"), d.message, d instanceof Error);
const h = function () {};
h.prototype = Object.create(e);
const hh = new (h as any)();
p("hh", "message" in hh, "stack" in hh, "length" in hh, hh.message);
for (let i = 0; i < 3; i++) p("warm", "message" in f, "length" in f, "message" in o, f.hasOwnProperty("length"), o.hasOwnProperty("stack"));
delete (f as any).name;
p("f.del", "name" in f, f.hasOwnProperty("name"), f.name);
console.log(out.join("\n"));
