// A variable that gets a built-in object of one class and then a value of
// another calls the methods of the value it holds at that moment.
const map: any = new Map([["a", "map"]]);
const form = (): any => {
  const made = new FormData();
  made.append("a", "form");
  return made;
};

{ let s: any = new FormData(); s.append("a", "form"); console.log("first", s.get("a")); s = map; console.log("then", s.get("a"), s.size); }
{ let s: any = new Headers({ a: "headers" }); console.log("first", s.get("a")); s = new Map([["a", 3]]); console.log("then", s.get("a"), s.size); }
{ let s: any = new URLSearchParams("a=query"); s = new Headers({ a: "headers" }); console.log("headers", s.get("a")); }
{ let s: any = map; s = new FormData(); s.append("a", "late"); console.log("map first", s.get("a"), s.size); }
{ let s: any; s = new Headers({ a: "headers" }); console.log("no initializer", s.get("a")); s = null; s ??= map; console.log("logical", s.get("a"), s.size); }

function closure() {
  let s: any = new FormData();
  const set = () => { s = map; };
  set();
  console.log("closure", s.get("a"), s.size);
}
closure();

let shared: any = new Headers({ a: "headers" });
function replace() { shared = map; }
function read() { return [shared.get("a"), shared.size]; }
console.log("other function", ...read());
replace();
console.log("other function", ...read());

function loop() {
  let s: any = new FormData();
  for (let i = 0; i < 3; i++) {
    console.log("loop", i, s.get("a"), s.size);
    s = i ? new Headers({ a: "headers" }) : map;
  }
}
loop();

function patterns() {
  let s: any = new FormData();
  [s] = [map];
  console.log("array pattern", s.get("a"), s.size);
  let t: any = new FormData();
  ({ t } = { t: map });
  console.log("object pattern", t.get("a"), t.size);
  let u: any = new FormData();
  for (u of [map]) console.log("loop head", u.get("a"), u.size);
  let v: any = new FormData();
  (v as any) = map;
  console.log("assertion", v.get("a"), v.size);
}
patterns();

function parameter(s: Headers | any) { s = map; console.log("parameter", s.get("a"), s.size); }
parameter(new Headers());
const arrow = (s: Headers | any) => { const before = s.get("a"); s = map; return [before, s.get("a"), s.size]; };
console.log("arrow", ...arrow(new Headers({ a: "headers" })));
class Holder {
  method(s: Response | any) { s = { text: () => "own" }; return s.text(); }
  async later() { let s: any = new FormData(); await null; s = map; await null; return [s.get("a"), s.size]; }
  *each() { let s: any = form(); yield s.get("a"); s = map; yield s.get("a"); }
}
console.log("class", new Holder().method(new Response("body")), ...(await new Holder().later()), ...new Holder().each());

function hoisted() {
  const read = () => s.get("a");
  var s: any = new FormData();
  console.log("var", read());
  var s: any = map;
  console.log("var", read());
}
hoisted();

{ let ref: any = new WeakRef(map); console.log("weak", ref.deref() === map); ref = { deref: (...args: number[]) => args.length }; console.log("weak", ref.deref(1, 2)); }

{ let s: any = new TextDecoder(); s = { decode: (text: string) => "own " + text }; console.log("decoder", s.decode("text")); }
{ let s: any = new Proxy({ a: 1 }, { get: () => "trap" }); console.log("proxy", s.a); s = map; console.log("proxy", s.size, s.get("a")); }
{ let keys: any = Object.keys; console.log("static", keys({ a: 1 })); keys = (o: object) => ["own", o]; console.log("static", keys(1)); }
{ let isArray: any = Array.isArray; console.log("static", isArray([])); isArray = () => "own"; console.log("static", isArray([])); }

// A direct eval of a constant text stores into the variables it names.
function evaluated() {
  let s: any = new FormData();
  let t: any = new Headers({ a: "headers" });
  const before = t.get("a");
  eval("s = map; t = map");
  console.log("eval", s.get("a"), s.size, before, t.get("a"), t.size);
}
evaluated();
function evaluatedTwice() {
  let s: any = new FormData();
  eval("eval('s = ' + 'map')");
  let t: any = new FormData();
  eval("\\u0074 = map");
  console.log("eval", s.get("a"), s.size, t.get("a"), t.size);
}
evaluatedTwice();

// The same class again keeps its methods.
{ let s = new Headers({ a: "one" }); console.log("same", s.get("a")); s = new Headers({ a: "two" }); console.log("same", s.get("a")); }

// What a function returns has a class only when every return gives it.
const outer: any = form();
function pick(useForm: boolean): any {
  if (useForm) return outer;
  { const outer = map; return outer; }
}
const picked = pick(false);
console.log("returns", picked.get("a"), picked.size, pick(true).get("a"));
function either(kind: number): any {
  const a: any = new FormData();
  switch (kind) { case 0: return a; }
  for (;;) return new Map([["a", kind]]);
}
const other = either(1);
console.log("returns", other.get("a"), other.size);
function maybe(made: boolean) { if (!made) return null; const s = new Headers({ a: "headers" }); return s; }
const some = maybe(true);
console.log("returns", some!.get("a"), maybe(false));
function* steps() { const s = new FormData(); yield 1; return s; }
const iterator = steps();
console.log("generator", iterator.next().value, iterator.next().done);
