// A store through a value that is a builtin constructor or namespace beside
// another object lands on whichever object the value is at run time
// (10.1.9.2). Every later read of that member sees it (10.1.8.1): a call, a
// call whose arguments hold a function, a value read.
const c: any = JSON.parse("{}");
const out: string[] = [];

const n: any = c.a ? c : Number;
n.parseFloat = () => "assigned";
out.push("assign " + Number.parseFloat("1.5"));
Object.defineProperty(n, "parseInt", { value: () => "defined", configurable: true, writable: true });
out.push("define " + Number.parseInt("7"));
Object.assign(n, { isInteger: () => "assigned" });
out.push("Object.assign " + Number.isInteger(1));
const k = c.a ? "zz" : "isNaN";
n[k] = () => "computed";
out.push("constant key " + Number.isNaN(1));
Reflect.set(n, "isFinite", () => "reflected");
out.push("Reflect.set " + Number.isFinite(1));
const p: any = Number.parseFloat;
out.push("value " + p("1.5") + " " + (Number.parseFloat === parseFloat) + " " + parseFloat("1.5"));

function put(r: any) {
  r.isArray = () => "by parameter";
}
put(JSON.parse("{}"));
put(Array);
out.push("parameter " + Array.isArray(1));

const both: any[] = [JSON.parse("{}"), String];
for (const r of both) r.fromCharCode = () => "by element";
out.push("element " + String.fromCharCode(65));

const m: any = c.a ? c : Math;
m.max = () => "assigned";
out.push("function argument " + Math.max(1, (() => 2)()) + " " + typeof Math.max + " " + Math.min(1, 2));

const d: any = c.a ? c : Date;
d.now = () => "assigned";
out.push("Date " + Date.now() + " " + typeof Date.UTC(2020, 0));

const s: any = c.a ? c : Symbol;
s.for = () => "assigned";
out.push("Symbol " + String(Symbol.for("x")));

const pr: any = c.a ? c : Promise;
pr.resolve = () => "assigned";
out.push("Promise " + String(Promise.resolve(1)));


// KEEP: a mixed store of another key leaves the member alone.
const o: any = c.a ? c : Object;
o.other = () => "other";
out.push("other key " + Object.keys({ a: 1 }).join(","));
o.keys = () => "assigned";
out.push("Object " + Object.keys((() => ({ a: 1 }))()));

for (const line of out) console.log(line);
